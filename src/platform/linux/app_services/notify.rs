//! Notifications through the Notification portal or a notification server
//! (`org.freedesktop.Notifications`), whichever this session has.
//!
//! A sandboxed app (Flatpak, Snap) tries the portal first: the portal knows its app id. An
//! unsandboxed app tries the server first, as the portal has no app id for it and backends
//! attribute its notifications to nothing; each falls back to the other. Neither has a
//! subtitle, so it opens the body on its own line, nor a thread, which is dropped.
//!
//! The server numbers notifications itself, so the server path maps our ids to its numbers in
//! memory: the most recent [`REMEMBERED_IDS`], for this process only. Its posts and withdrawals
//! run one at a time, so two posts of one id cannot both miss the other's number.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard, PoisonError};

use ashpd::zbus::{self, zvariant};

use super::bus::{self, Fault, PORTAL_DESTINATION, PORTAL_PATH};
use crate::core::system::{NotificationId, PreparedNotification, SystemError};

const PORTAL_INTERFACE: &str = "org.freedesktop.portal.Notification";
const SERVER_NAME: &str = "org.freedesktop.Notifications";
const SERVER_PATH: &str = "/org/freedesktop/Notifications";
const MISSING: &str = "a notification service (xdg-desktop-portal or a notification server such as GNOME Shell \
     or Plasma)";

/// How many ids the server path remembers, so a repost replaces and a withdraw finds it.
const REMEMBERED_IDS: usize = 256;

/// Where notifications go.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(super) enum Backend {
    /// `org.freedesktop.portal.Notification` at this interface version.
    Portal { version: u32 },
    /// `org.freedesktop.Notifications`; `markup` when its body takes markup.
    Server { markup: bool },
}

static BACKEND: Mutex<Option<Backend>> = Mutex::new(None);
static IDS: Mutex<IdMap> = Mutex::new(IdMap::new());
/// Held across a server call and the [`IDS`] update that follows it.
static SERVER_CALLS: futures_util::lock::Mutex<()> = futures_util::lock::Mutex::new(());

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The backend to use, probed once and remembered until a call finds it gone.
pub(super) async fn backend(connection: &zbus::Connection) -> Result<Backend, SystemError> {
    if let Some(backend) = *lock(&BACKEND) {
        return Ok(backend);
    }
    let backend = probe(connection, ashpd::is_sandboxed()).await?;
    *lock(&BACKEND) = Some(backend);
    Ok(backend)
}

/// Forgets the backend after `error`, if it says the service went away.
fn forget_if_gone(error: &zbus::Error) {
    if bus::fault(error) == Fault::Missing {
        *lock(&BACKEND) = None;
    }
}

async fn probe(connection: &zbus::Connection, sandboxed: bool) -> Result<Backend, SystemError> {
    let found = if sandboxed {
        match probe_portal(connection).await {
            Some(found) => Some(found),
            None => probe_server(connection).await,
        }
    } else {
        match probe_server(connection).await {
            Some(found) => Some(found),
            None => probe_portal(connection).await,
        }
    };
    found.unwrap_or_else(|| Err(SystemError::Unavailable(MISSING.into())))
}

/// `None` when the portal is not there; an error when the bus itself failed.
async fn probe_portal(connection: &zbus::Connection) -> Option<Result<Backend, SystemError>> {
    let reply = connection
        .call_method(
            Some(PORTAL_DESTINATION),
            PORTAL_PATH,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &(PORTAL_INTERFACE, "version"),
        )
        .await;
    match reply {
        Ok(message) => {
            let version = message
                .body()
                .deserialize::<zvariant::OwnedValue>()
                .ok()
                .and_then(|value| u32::try_from(value).ok())
                .unwrap_or(1);
            Some(Ok(Backend::Portal { version }))
        }
        Err(error) if bus::interface_absent(&error) => None,
        Err(error) => Some(Err(bus::bus_error(&error, MISSING))),
    }
}

async fn probe_server(connection: &zbus::Connection) -> Option<Result<Backend, SystemError>> {
    let reply = connection
        .call_method(
            Some(SERVER_NAME),
            SERVER_PATH,
            Some(SERVER_NAME),
            "GetCapabilities",
            &(),
        )
        .await;
    match reply {
        Ok(message) => {
            let capabilities: Vec<String> = message.body().deserialize().unwrap_or_default();
            Some(Ok(Backend::Server {
                markup: capabilities.iter().any(|c| c == "body-markup"),
            }))
        }
        Err(error) if bus::fault(&error) == Fault::Missing => None,
        Err(error) => Some(Err(bus::bus_error(&error, MISSING))),
    }
}

/// Posts `notification`; `app_id` names the app's desktop entry, `app_name` the sender.
pub(super) async fn post(
    connection: &zbus::Connection,
    backend: Backend,
    notification: &PreparedNotification,
    app_id: &str,
    app_name: &str,
) -> Result<(), SystemError> {
    let text = body_text(notification.subtitle(), notification.body());
    let result = match backend {
        Backend::Portal { version } => {
            let options =
                portal_options(notification.title(), &text, notification.sound(), version);
            connection
                .call_method(
                    Some(PORTAL_DESTINATION),
                    PORTAL_PATH,
                    Some(PORTAL_INTERFACE),
                    "AddNotification",
                    &(notification.id().as_str(), options),
                )
                .await
                .map(drop)
        }
        Backend::Server { markup } => {
            let _serial = SERVER_CALLS.lock().await;
            let id = notification.id().as_str();
            let replaces = lock(&IDS).get(id).unwrap_or(0);
            let body = if markup { escape_markup(&text) } else { text };
            let hints = server_hints(app_id, notification.sound());
            let actions: Vec<&str> = Vec::new();
            let reply = connection
                .call_method(
                    Some(SERVER_NAME),
                    SERVER_PATH,
                    Some(SERVER_NAME),
                    "Notify",
                    &(
                        app_name,
                        replaces,
                        "",
                        notification.title(),
                        body.as_str(),
                        actions,
                        hints,
                        -1i32,
                    ),
                )
                .await;
            reply.and_then(|message| {
                let server_id: u32 = message.body().deserialize()?;
                lock(&IDS).insert(id, server_id);
                Ok(())
            })
        }
    };
    result.map_err(|error| {
        forget_if_gone(&error);
        bus::bus_error(&error, MISSING)
    })
}

/// Removes the notification `id`; one already gone, or never posted, is not an error.
pub(super) async fn withdraw(
    connection: &zbus::Connection,
    backend: Backend,
    id: &NotificationId,
) -> Result<(), SystemError> {
    let result = match backend {
        Backend::Portal { .. } => connection
            .call_method(
                Some(PORTAL_DESTINATION),
                PORTAL_PATH,
                Some(PORTAL_INTERFACE),
                "RemoveNotification",
                &(id.as_str(),),
            )
            .await
            .map(drop),
        Backend::Server { .. } => {
            let _serial = SERVER_CALLS.lock().await;
            let Some(server_id) = lock(&IDS).remove(id.as_str()) else {
                return Ok(());
            };
            connection
                .call_method(
                    Some(SERVER_NAME),
                    SERVER_PATH,
                    Some(SERVER_NAME),
                    "CloseNotification",
                    &(server_id,),
                )
                .await
                .map(drop)
        }
    };
    match result {
        Ok(()) => Ok(()),
        // The server answers an error for a notification that is already closed.
        Err(error) if is_reply(&error) && bus::fault(&error) == Fault::Other => Ok(()),
        Err(error) => {
            forget_if_gone(&error);
            Err(bus::bus_error(&error, MISSING))
        }
    }
}

/// Whether the service answered with an error, rather than the call failing on the way.
fn is_reply(error: &zbus::Error) -> bool {
    matches!(error, zbus::Error::MethodError(..) | zbus::Error::FDO(_))
}

/// The body both backends show: the subtitle on its own line above the body.
pub(super) fn body_text(subtitle: Option<&str>, body: &str) -> String {
    match subtitle {
        Some(subtitle) if body.is_empty() => subtitle.to_owned(),
        Some(subtitle) => format!("{subtitle}\n{body}"),
        None => body.to_owned(),
    }
}

/// `AddNotification`'s options: plain-text `body` only (never `markup-body`), normal
/// priority, and on version 2 and later a `silent` sound when asked.
pub(super) fn portal_options<'a>(
    title: &'a str,
    body: &'a str,
    sound: bool,
    version: u32,
) -> HashMap<&'static str, zvariant::Value<'a>> {
    let mut options = HashMap::new();
    options.insert("title", zvariant::Value::from(title));
    if !body.is_empty() {
        options.insert("body", zvariant::Value::from(body));
    }
    options.insert("priority", zvariant::Value::from("normal"));
    if !sound && version >= 2 {
        options.insert("sound", zvariant::Value::from("silent"));
    }
    options
}

/// `Notify`'s hints: normal urgency, the desktop entry, and no sound when asked.
pub(super) fn server_hints(
    app_id: &str,
    sound: bool,
) -> HashMap<&'static str, zvariant::Value<'_>> {
    let mut hints = HashMap::new();
    hints.insert("urgency", zvariant::Value::U8(1));
    hints.insert("desktop-entry", zvariant::Value::from(app_id));
    if !sound {
        hints.insert("suppress-sound", zvariant::Value::Bool(true));
    }
    hints
}

/// Text for a server body that takes markup, so `<`, `>` and `&` show as typed.
pub(super) fn escape_markup(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            c => escaped.push(c),
        }
    }
    escaped
}

/// Our ids to the server's, the most recent [`REMEMBERED_IDS`] kept.
#[derive(Debug, Default)]
pub(super) struct IdMap {
    order: VecDeque<(String, u32)>,
}

impl IdMap {
    pub(super) const fn new() -> Self {
        Self {
            order: VecDeque::new(),
        }
    }

    pub(super) fn get(&self, id: &str) -> Option<u32> {
        self.order
            .iter()
            .find(|(key, _)| key == id)
            .map(|&(_, server)| server)
    }

    pub(super) fn insert(&mut self, id: &str, server: u32) {
        self.remove(id);
        if self.order.len() == REMEMBERED_IDS {
            self.order.pop_front();
        }
        self.order.push_back((id.to_owned(), server));
    }

    pub(super) fn remove(&mut self, id: &str) -> Option<u32> {
        let index = self.order.iter().position(|(key, _)| key == id)?;
        self.order.remove(index).map(|(_, server)| server)
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.order.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_subtitle_opens_the_body_on_its_own_line() {
        assert_eq!(body_text(Some("From Ana"), "Lunch?"), "From Ana\nLunch?");
        assert_eq!(body_text(Some("From Ana"), ""), "From Ana");
        assert_eq!(body_text(None, "Lunch?"), "Lunch?");
        assert_eq!(body_text(None, ""), "");
    }

    #[test]
    fn markup_characters_are_escaped_and_nothing_else() {
        assert_eq!(
            escape_markup("<b>Tom & Jerry</b> \"x\" 'y' é"),
            "&lt;b&gt;Tom &amp; Jerry&lt;/b&gt; \"x\" 'y' é"
        );
        assert_eq!(escape_markup("&amp;"), "&amp;amp;");
    }

    #[test]
    fn portal_options_are_plain_text_and_silent_only_from_version_2() {
        let v1 = portal_options("Hi", "there", false, 1);
        assert_eq!(v1.get("title"), Some(&zvariant::Value::from("Hi")));
        assert_eq!(v1.get("body"), Some(&zvariant::Value::from("there")));
        assert_eq!(v1.get("priority"), Some(&zvariant::Value::from("normal")));
        assert!(!v1.contains_key("markup-body"));
        assert!(!v1.contains_key("sound"));

        let v2 = portal_options("Hi", "", false, 2);
        assert!(!v2.contains_key("body"));
        assert_eq!(v2.get("sound"), Some(&zvariant::Value::from("silent")));

        assert!(!portal_options("Hi", "", true, 2).contains_key("sound"));
    }

    #[test]
    fn server_hints_name_the_desktop_entry_and_suppress_sound_when_silent() {
        let hints = server_hints("com.example.notes", false);
        assert_eq!(
            hints.get("desktop-entry"),
            Some(&zvariant::Value::from("com.example.notes"))
        );
        assert_eq!(hints.get("urgency"), Some(&zvariant::Value::U8(1)));
        assert_eq!(
            hints.get("suppress-sound"),
            Some(&zvariant::Value::Bool(true))
        );
        assert!(!server_hints("a.b", true).contains_key("suppress-sound"));
    }

    #[test]
    fn the_id_map_replaces_forgets_and_stays_bounded() {
        let mut ids = IdMap::new();
        ids.insert("a", 1);
        ids.insert("a", 2);
        assert_eq!(ids.get("a"), Some(2));
        assert_eq!(ids.len(), 1);
        assert_eq!(ids.remove("a"), Some(2));
        assert_eq!(ids.remove("a"), None);

        for n in 0..(REMEMBERED_IDS as u32 + 10) {
            ids.insert(&format!("id-{n}"), n);
        }
        assert_eq!(ids.len(), REMEMBERED_IDS);
        assert_eq!(ids.get("id-0"), None);
        assert_eq!(ids.get("id-9"), None);
        assert_eq!(ids.get("id-10"), Some(10));
    }

    #[test]
    fn reposting_an_id_moves_it_to_the_newest() {
        let mut ids = IdMap::new();
        ids.insert("old", 1);
        for n in 0..(REMEMBERED_IDS as u32 - 1) {
            ids.insert(&format!("id-{n}"), n);
        }
        ids.insert("old", 7);
        ids.insert("one-more", 9);
        assert_eq!(ids.get("old"), Some(7));
        assert_eq!(ids.get("id-0"), None);
    }
}
