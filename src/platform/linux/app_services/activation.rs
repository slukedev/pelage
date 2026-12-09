//! Activations on Linux: clicks on notifications and their buttons, reported by the
//! Notification portal's or the notification server's `ActionInvoked`, and links and files
//! from the command line, from a second launch, or from the desktop through
//! `org.freedesktop.Application`, which the first instance serves under its app id.
//!
//! Signals and method calls can come from any client on the session bus, so a signal counts
//! only when its sender owns the service's name right then, ids must be ones this process
//! posted (or follow the id rules, for the portal, which keeps the app's own), and every link
//! and path is checked again here.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use ashpd::zbus::{self, MatchRule, MessageStream, fdo, message::Type, zvariant};
use futures_util::StreamExt;
use gpui::App;

use super::bus::{self, PORTAL_DESTINATION, PORTAL_PATH};
use super::notify;
use crate::core::system::{
    Activation, NotificationResponse, SystemError, Target, activations_for, dbus_name, dbus_path,
    deliver_activation, targets_from_args, targets_from_urls,
};
use crate::system::Instance;

const APPLICATION_INTERFACE: &str = "org.freedesktop.Application";
/// How long a launch waits to learn whether it is the first.
const CLAIM_TIMEOUT: Duration = Duration::from_secs(5);

/// Starts listening for clicks on the app's notifications, once per process. Runs on the
/// background executor for the life of the app.
pub(super) fn listen(cx: &App) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::AcqRel) || !bus::session_bus_configured() {
        return;
    }
    cx.background_executor()
        .spawn(async {
            if let Err(error) = listen_for_clicks().await {
                log::debug!("pelage::system: no notification clicks: {error}");
                STARTED.store(false, Ordering::Release);
            }
        })
        .detach();
}

pub(super) async fn listen_for_clicks() -> Result<(), SystemError> {
    let connection = bus::session().await?;
    let portal_rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface(notify::PORTAL_INTERFACE)
        .and_then(|rule| rule.path(PORTAL_PATH))
        .and_then(|rule| rule.member("ActionInvoked"))
        .map(|rule| rule.build())
        .map_err(|error| bus::bus_error(&error, "the Notification portal"))?;
    let server_rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface(notify::SERVER_NAME)
        .and_then(|rule| rule.path(notify::SERVER_PATH))
        .map(|rule| rule.build())
        .map_err(|error| bus::bus_error(&error, "the notification server"))?;
    let portal = MessageStream::for_match_rule(portal_rule, &connection, Some(64))
        .await
        .map_err(|error| bus::bus_error(&error, "the Notification portal"))?;
    let server = MessageStream::for_match_rule(server_rule, &connection, Some(64))
        .await
        .map_err(|error| bus::bus_error(&error, "the notification server"))?;
    let mut signals = futures_util::stream::select(portal, server);
    while let Some(message) = signals.next().await {
        let Ok(message) = message else { continue };
        let header = message.header();
        let (Some(sender), Some(member)) = (header.sender(), header.member()) else {
            continue;
        };
        let from_portal = header.interface().map(|i| i.as_str()) == Some(notify::PORTAL_INTERFACE);
        let owner = if from_portal {
            PORTAL_DESTINATION
        } else {
            notify::SERVER_NAME
        };
        if !owned_by(&connection, owner, sender.as_str()).await {
            continue;
        }
        let response = match (from_portal, member.as_str()) {
            (true, "ActionInvoked") => message
                .body()
                .deserialize::<(String, String, Vec<zvariant::OwnedValue>)>()
                .ok()
                .and_then(|(id, action, parameters)| portal_response(&id, &action, &parameters)),
            (false, "ActionInvoked") => {
                message.body().deserialize::<(u32, String)>().ok().and_then(
                    |(server_id, action)| {
                        let id = notify::our_id(server_id)?;
                        NotificationResponse::from_platform(&id, Some(&action), None)
                    },
                )
            }
            (false, "NotificationClosed") => {
                if let Ok((server_id, _reason)) = message.body().deserialize::<(u32, u32)>() {
                    notify::forget_server_id(server_id);
                }
                None
            }
            _ => None,
        };
        if let Some(response) = response {
            deliver_activation(Activation::Notification(response), true);
        }
    }
    Ok(())
}

/// A portal `ActionInvoked`: the id is the app's own; the action is a button's id or
/// `default`; a reply would be the first parameter, a string.
fn portal_response(
    id: &str,
    action: &str,
    parameters: &[zvariant::OwnedValue],
) -> Option<NotificationResponse> {
    let reply = parameters
        .first()
        .and_then(|value| <&str>::try_from(value).ok())
        .filter(|text| !text.is_empty());
    NotificationResponse::from_platform(id, Some(action), reply)
}

/// Whether `sender`, a unique name, owns `name` now.
async fn owned_by(connection: &zbus::Connection, name: &str, sender: &str) -> bool {
    let Ok(dbus) = fdo::DBusProxy::new(connection).await else {
        return false;
    };
    let Ok(name) = zbus::names::BusName::try_from(name) else {
        return false;
    };
    dbus.get_name_owner(name)
        .await
        .is_ok_and(|owner| owner.as_str() == sender)
}

/// `org.freedesktop.Application`, served by the first instance at its app id's path.
struct Application;

#[zbus::interface(name = "org.freedesktop.Application", crate = "ashpd::zbus")]
impl Application {
    fn activate(&self, _platform_data: HashMap<String, zvariant::OwnedValue>) {
        deliver_activation(Activation::Reopen, true);
    }

    fn open(
        &self,
        uris: Vec<String>,
        _hint: String,
        _platform_data: HashMap<String, zvariant::OwnedValue>,
    ) {
        let targets = targets_from_urls(&uris);
        if targets.is_empty() {
            deliver_activation(Activation::Reopen, true);
            return;
        }
        for activation in activations_for(targets) {
            deliver_activation(activation, true);
        }
    }

    /// The app declares no actions; asking for one brings it forward.
    fn activate_action(
        &self,
        _action_name: String,
        _parameter: Vec<zvariant::OwnedValue>,
        _platform_data: HashMap<String, zvariant::OwnedValue>,
    ) {
        deliver_activation(Activation::Reopen, true);
    }
}

/// See [`crate::system::single_instance`]. Runs the bus calls on a thread of their own,
/// before GPUI exists, and waits at most [`CLAIM_TIMEOUT`].
pub(super) fn single_instance(app_id: &str) -> Result<Instance, SystemError> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let cwd = std::env::current_dir().ok();
    let targets = targets_from_args(&args, cwd.as_deref());
    if !bus::session_bus_configured() {
        deliver_own(targets);
        return Err(SystemError::Unavailable("a D-Bus session bus".into()));
    }
    let name = dbus_name(app_id);
    let path = dbus_path(app_id);
    let (answer, answered) = std::sync::mpsc::channel();
    let forwarded = targets.clone();
    std::thread::Builder::new()
        .name("pelage-instance".into())
        .spawn(move || {
            let _ = answer.send(zbus::block_on(claim(&name, &path, &forwarded)));
        })
        .map_err(|_| SystemError::Failed("could not start a thread".into()))?;
    let result = answered.recv_timeout(CLAIM_TIMEOUT).unwrap_or_else(|_| {
        Err(SystemError::Failed(format!(
            "the session bus did not answer within {} s",
            CLAIM_TIMEOUT.as_secs()
        )))
    });
    if !matches!(result, Ok(Instance::Forwarded)) {
        deliver_own(targets);
    }
    result
}

fn deliver_own(targets: Vec<Target>) {
    if targets.is_empty() {
        return;
    }
    for activation in activations_for(targets) {
        deliver_activation(activation, false);
    }
}

/// Serves `org.freedesktop.Application` and asks for `name`. Owning it makes this the first
/// instance; finding it owned sends `targets` to the owner instead.
async fn claim(name: &str, path: &str, targets: &[Target]) -> Result<Instance, SystemError> {
    claim_on(&bus::session().await?, name, path, targets).await
}

pub(super) async fn claim_on(
    connection: &zbus::Connection,
    name: &str,
    path: &str,
    targets: &[Target],
) -> Result<Instance, SystemError> {
    use zbus::fdo::{RequestNameFlags, RequestNameReply};

    let missing = |error: zbus::Error| bus::bus_error(&error, "the session bus");
    connection
        .object_server()
        .at(path, Application)
        .await
        .map_err(missing)?;
    let reply = connection
        .request_name_with_flags(name, RequestNameFlags::DoNotQueue.into())
        .await;
    match reply {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {
            Ok(Instance::Primary)
        }
        // zbus reports `Exists` as `NameTaken`.
        Ok(RequestNameReply::Exists | RequestNameReply::InQueue) | Err(zbus::Error::NameTaken) => {
            let _ = connection
                .object_server()
                .remove::<Application, _>(path)
                .await;
            forward(connection, name, path, targets).await?;
            Ok(Instance::Forwarded)
        }
        Err(error) => Err(missing(error)),
    }
}

/// `Open` with the targets as URIs, or `Activate` when there are none.
async fn forward(
    connection: &zbus::Connection,
    name: &str,
    path: &str,
    targets: &[Target],
) -> Result<(), SystemError> {
    let uris = forward_uris(targets);
    let platform_data: HashMap<&str, zvariant::Value<'_>> = HashMap::new();
    let call = if uris.is_empty() {
        connection
            .call_method(
                Some(name),
                path,
                Some(APPLICATION_INTERFACE),
                "Activate",
                &(platform_data,),
            )
            .await
    } else {
        connection
            .call_method(
                Some(name),
                path,
                Some(APPLICATION_INTERFACE),
                "Open",
                &(uris, "", platform_data),
            )
            .await
    };
    call.map(drop)
        .map_err(|error| bus::bus_error(&error, "the running instance"))
}

/// Links as they are, files as `file` URLs.
pub(super) fn forward_uris(targets: &[Target]) -> Vec<String> {
    targets
        .iter()
        .filter_map(|target| match target {
            Target::Url(url) => Some(url.as_str().to_owned()),
            Target::File(path) => url::Url::from_file_path(path).ok().map(String::from),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn a_portal_click_reads_the_button_and_any_reply() {
        let reply = zvariant::OwnedValue::try_from(zvariant::Value::from("On my way")).unwrap();
        let response = portal_response("msg-1", "reply", &[reply]).unwrap();
        assert_eq!(response.id.as_str(), "msg-1");
        assert_eq!(response.action.as_deref(), Some("reply"));
        assert_eq!(response.reply.as_deref(), Some("On my way"));
        let click = portal_response("msg-1", "default", &[]).unwrap();
        assert_eq!(click.action, None);
        assert_eq!(click.reply, None);
    }

    #[test]
    fn a_portal_click_with_a_bad_id_or_action_is_ignored() {
        assert!(portal_response("../x", "default", &[]).is_none());
        assert!(portal_response("ok", "app.quit now", &[]).is_none());
    }

    #[test]
    fn files_are_forwarded_as_file_urls() {
        let targets = [
            Target::Url(url::Url::parse("fieldnotes://a").unwrap()),
            Target::File(PathBuf::from("/tmp/My Notes.fnote")),
        ];
        assert_eq!(
            forward_uris(&targets),
            ["fieldnotes://a", "file:///tmp/My%20Notes.fnote"]
        );
        assert_eq!(targets_from_urls(&forward_uris(&targets)), targets.to_vec());
    }
}
