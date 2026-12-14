//! Secure storage through `oo7`: the Secret Service's default collection over an encrypted
//! session (`dh-ietf1024-sha256-aes128-cbc-pkcs7`) when unsandboxed, and inside a sandbox the
//! app's own keyring file, encrypted with a key from the Secret portal.
//!
//! A Secret Service that offers only the `plain` algorithm is refused: it would send every
//! secret over the bus in the clear, readable by any process that can monitor the session bus.
//! `oo7`'s own `Service::new` falls back to plain silently, so it is not used.
//!
//! Items carry `service`, `account`, `application` (the app id) and `xdg:schema`, and are
//! found by `service`, `account` and `xdg:schema`; their label is `<app name>: <account>`.
//!
//! Calls run one at a time, as a sandboxed keyring file refuses a write when another changed it
//! since it was read. The Secret Service session is opened once and kept, and opened again
//! after any call that failed. A sandboxed call reads the keyring file afresh, so it sees what
//! another instance of the app wrote.
//!
//! `oo7` unwraps some answers it does not expect, so every call runs through [`isolated`].

use std::collections::HashMap;
use std::future::Future;
use std::panic::AssertUnwindSafe;

use futures_util::FutureExt;
use futures_util::lock::Mutex;
use oo7::dbus::{self, Collection, Service};

use super::bus::{self, Fault};
use crate::core::system::{Secret, SystemError};

/// The `xdg:schema` of this crate's items.
pub(super) const SCHEMA: &str = "dev.pelage.Secret";
const MISSING: &str = "a Secret Service (GNOME Keyring, KWallet or KeePassXC)";
const UNEXPECTED: &str = "the Secret Service answered unexpectedly";

/// The Secret Service session, kept between calls; the lock also runs calls one at a time.
static SESSION: Mutex<Option<Service>> = Mutex::new(None);

/// Runs `operation` on the store, one call at a time, inside [`isolated`]. Any failure drops
/// the kept session, so the next call opens a new one.
async fn with_store<T, F>(operation: impl FnOnce(Store) -> F) -> Result<T, SystemError>
where
    F: Future<Output = Result<T, SystemError>>,
{
    let mut session = SESSION.lock().await;
    let result = isolated(async {
        let store = open(&mut session).await?;
        operation(store).await
    })
    .await;
    if result.is_err() {
        *session = None;
    }
    result
}

/// `future`, with a panic inside it turned into [`SystemError::Failed`], so an answer `oo7`
/// does not expect fails the call instead of the background thread. Needs `panic = "unwind"`,
/// Rust's default.
async fn isolated<T>(
    future: impl Future<Output = Result<T, SystemError>>,
) -> Result<T, SystemError> {
    AssertUnwindSafe(future)
        .catch_unwind()
        .await
        .unwrap_or_else(|_| Err(SystemError::Failed(UNEXPECTED.into())))
}

/// Where items are kept.
enum Store {
    /// The Secret Service's default collection, over an encrypted session.
    Service(Collection),
    /// The sandboxed app's keyring file.
    File(oo7::Keyring),
}

/// The attributes an item is found by.
pub(super) fn lookup<'a>(service: &'a str, account: &'a str) -> HashMap<&'static str, &'a str> {
    HashMap::from([
        ("service", service),
        ("account", account),
        (oo7::XDG_SCHEMA_ATTRIBUTE, SCHEMA),
    ])
}

/// The attributes an item is saved with: [`lookup`]'s and the app id.
pub(super) fn attributes<'a>(
    service: &'a str,
    account: &'a str,
    app_id: &'a str,
) -> HashMap<&'static str, &'a str> {
    let mut attributes = lookup(service, account);
    attributes.insert("application", app_id);
    attributes
}

pub(super) fn label(app_name: &str, account: &str) -> String {
    format!("{app_name}: {account}")
}

fn service_error(error: dbus::Error) -> SystemError {
    match error {
        dbus::Error::Dismissed => SystemError::Denied,
        dbus::Error::ZBus(error) | dbus::Error::Service(dbus::ServiceError::ZBus(error)) => {
            match bus::fault(&error) {
                Fault::Missing => SystemError::Unavailable(MISSING.into()),
                Fault::Cancelled => SystemError::Denied,
                _ => bus::bus_error(&error, "the Secret Service"),
            }
        }
        dbus::Error::Service(dbus::ServiceError::IsLocked(_)) => SystemError::Locked,
        dbus::Error::Service(dbus::ServiceError::NoSession(_)) => {
            SystemError::Failed("the Secret Service closed the session".into())
        }
        dbus::Error::Deleted
        | dbus::Error::NotFound(_)
        | dbus::Error::Service(dbus::ServiceError::NoSuchObject(_)) => {
            SystemError::Failed("the keyring or item was removed meanwhile".into())
        }
        dbus::Error::Crypto(_) => {
            SystemError::Failed("the Secret Service session could not be encrypted".into())
        }
        dbus::Error::IO(error) => SystemError::Failed(format!("the Secret Service: {error}")),
    }
}

/// A dismissed unlock prompt leaves the keyring locked: that is [`SystemError::Locked`], not a
/// refusal of this app.
fn unlock_error(error: dbus::Error) -> SystemError {
    match error {
        dbus::Error::Dismissed => SystemError::Locked,
        other => service_error(other),
    }
}

fn keyring_error(error: oo7::Error) -> SystemError {
    match error {
        oo7::Error::DBus(error) => service_error(error),
        oo7::Error::File(oo7::file::Error::Portal(error)) => match bus::portal_fault(&error) {
            Fault::NoBus | Fault::Missing => {
                SystemError::Unavailable("xdg-desktop-portal with the Secret portal".into())
            }
            Fault::Denied | Fault::Cancelled => SystemError::Denied,
            Fault::Other => SystemError::Failed(format!("Secret portal: {error}")),
        },
        oo7::Error::File(oo7::file::Error::Locked) => SystemError::Locked,
        oo7::Error::File(_) => SystemError::Failed("the app's keyring file failed".into()),
    }
}

/// Whether the Secret portal answers, so `oo7::Keyring::new` takes its file backend and never
/// its silent plain fallback.
async fn secret_portal() -> bool {
    let Ok(connection) = bus::session().await else {
        return false;
    };
    connection
        .call_method(
            Some(bus::PORTAL_DESTINATION),
            bus::PORTAL_PATH,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &("org.freedesktop.portal.Secret", "version"),
        )
        .await
        .is_ok()
}

async fn open(session: &mut Option<Service>) -> Result<Store, SystemError> {
    if ashpd::is_sandboxed() && secret_portal().await {
        return oo7::Keyring::new()
            .await
            .map(Store::File)
            .map_err(keyring_error);
    }
    let service = match session {
        Some(service) => service,
        None => session.insert(connect().await?),
    };
    let collection = service.default_collection().await.map_err(service_error)?;
    if collection.is_locked().await.map_err(service_error)? {
        collection.unlock(None).await.map_err(unlock_error)?;
    }
    Ok(Store::Service(collection))
}

async fn connect() -> Result<Service, SystemError> {
    Service::encrypted().await.map_err(|error| match error {
        dbus::Error::ZBus(ref inner) if bus::fault(inner) == Fault::Missing => {
            // The daemon is there but refused the encrypted algorithm, or is not there.
            if is_not_supported(inner) {
                SystemError::Unavailable("a Secret Service that supports encrypted sessions".into())
            } else {
                SystemError::Unavailable(MISSING.into())
            }
        }
        other => service_error(other),
    })
}

fn is_not_supported(error: &oo7::zbus::Error) -> bool {
    bus::describe(error) == "org.freedesktop.DBus.Error.NotSupported"
}

pub(super) async fn save(
    service: &str,
    account: &str,
    secret: &Secret,
    app_id: &str,
    app_name: &str,
) -> Result<(), SystemError> {
    let attributes = attributes(service, account, app_id);
    let label = label(app_name, account);
    let value = oo7::Secret::blob(secret.expose());
    with_store(|store| async move {
        match store {
            Store::Service(collection) => collection
                .create_item(&label, &attributes, value, true, None)
                .await
                .map(drop)
                .map_err(service_error),
            Store::File(keyring) => keyring
                .create_item(&label, &attributes, value, true)
                .await
                .map_err(keyring_error),
        }
    })
    .await
}

pub(super) async fn load(service: &str, account: &str) -> Result<Option<Secret>, SystemError> {
    let lookup = lookup(service, account);
    with_store(|store| async move {
        let value = match store {
            Store::Service(collection) => {
                let items = collection
                    .search_items(&lookup)
                    .await
                    .map_err(service_error)?;
                let Some(item) = items.into_iter().next() else {
                    return Ok(None);
                };
                if item.is_locked().await.map_err(service_error)? {
                    item.unlock(None).await.map_err(unlock_error)?;
                }
                item.secret().await.map_err(service_error)?
            }
            Store::File(keyring) => {
                let items = keyring.search_items(&lookup).await.map_err(keyring_error)?;
                let Some(item) = items.into_iter().next() else {
                    return Ok(None);
                };
                item.secret().await.map_err(keyring_error)?
            }
        };
        Ok(Some(Secret::from(value.as_bytes().to_vec())))
    })
    .await
}

pub(super) async fn delete(service: &str, account: &str) -> Result<bool, SystemError> {
    let lookup = lookup(service, account);
    with_store(|store| async move {
        match store {
            Store::Service(collection) => {
                let items = collection
                    .search_items(&lookup)
                    .await
                    .map_err(service_error)?;
                let found = !items.is_empty();
                for item in items {
                    item.delete(None).await.map_err(service_error)?;
                }
                Ok(found)
            }
            Store::File(keyring) => {
                let items = keyring.search_items(&lookup).await.map_err(keyring_error)?;
                let found = !items.is_empty();
                for item in items {
                    item.delete().await.map_err(keyring_error)?;
                }
                Ok(found)
            }
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_are_found_by_service_account_and_schema() {
        let lookup = lookup("com.example.notes", "ana@example.com");
        assert_eq!(lookup.len(), 3);
        assert_eq!(lookup["service"], "com.example.notes");
        assert_eq!(lookup["account"], "ana@example.com");
        assert_eq!(lookup["xdg:schema"], SCHEMA);
    }

    #[test]
    fn saved_items_also_name_the_app() {
        let attributes = attributes("com.example.notes.sync", "ana", "com.example.notes");
        assert_eq!(attributes.len(), 4);
        assert_eq!(attributes["application"], "com.example.notes");
        assert_eq!(attributes["service"], "com.example.notes.sync");
    }

    #[test]
    fn the_label_names_the_app_and_account() {
        assert_eq!(label("Notes", "ana"), "Notes: ana");
    }

    #[test]
    fn a_panic_inside_oo7_fails_the_call() {
        let panicked = isolated::<()>(async { panic!("an answer oo7 did not expect") });
        assert_eq!(
            panicked.now_or_never(),
            Some(Err(SystemError::Failed(UNEXPECTED.into())))
        );
        assert_eq!(isolated(async { Ok(7) }).now_or_never(), Some(Ok(7)));
    }

    #[test]
    fn a_dismissed_prompt_is_denied() {
        assert_eq!(service_error(dbus::Error::Dismissed), SystemError::Denied);
    }

    #[test]
    fn a_missing_daemon_is_unavailable() {
        let error = dbus::Error::ZBus(oo7::zbus::Error::FDO(Box::new(
            oo7::zbus::fdo::Error::ServiceUnknown("no".into()),
        )));
        assert_eq!(
            service_error(error),
            SystemError::Unavailable(MISSING.into())
        );
    }

    #[test]
    fn a_locked_item_is_locked_and_errors_never_echo_the_service_text() {
        assert_eq!(
            service_error(dbus::Error::Service(dbus::ServiceError::IsLocked(
                "ana".into()
            ))),
            SystemError::Locked
        );
        assert_eq!(unlock_error(dbus::Error::Dismissed), SystemError::Locked);
        assert_eq!(
            keyring_error(oo7::Error::File(oo7::file::Error::Locked)),
            SystemError::Locked
        );
        let text = service_error(dbus::Error::Service(dbus::ServiceError::NoSuchObject(
            "ana".into(),
        )))
        .to_string();
        assert!(!text.contains("ana"));
    }
}
