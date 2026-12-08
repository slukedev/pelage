//! The app badge as a `com.canonical.Unity.LauncherEntry` `Update` signal, which Ubuntu's dock,
//! Dash to Dock and Plasma's task manager read. The desktop decides whether to show it, and it
//! finds the app by its desktop entry, `<app id>.desktop`.

use std::collections::HashMap;

use ashpd::zbus::{self, zvariant};

use super::bus;
use crate::core::system::SystemError;

const INTERFACE: &str = "com.canonical.Unity.LauncherEntry";

/// Sends the count for `desktop_id`'s launcher entry; `None` hides it.
pub(super) async fn update(
    connection: &zbus::Connection,
    desktop_id: &str,
    count: Option<u32>,
) -> Result<(), SystemError> {
    connection
        .emit_signal(
            None::<zbus::names::BusName<'_>>,
            launcher_path(desktop_id),
            INTERFACE,
            "Update",
            &(app_uri(desktop_id), properties(count)),
        )
        .await
        .map_err(|error| bus::bus_error(&error, "the session bus"))
}

/// `application://<id>.desktop`, the launcher entry's name.
pub(super) fn app_uri(desktop_id: &str) -> String {
    format!("application://{desktop_id}.desktop")
}

/// An object path of the app's own: the spec leaves it free, so the id's FNV-1a hash keeps it
/// valid whatever the id holds.
pub(super) fn launcher_path(desktop_id: &str) -> String {
    let hash = desktop_id
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("/com/canonical/unity/launcherentry/{hash}")
}

pub(super) fn properties(count: Option<u32>) -> HashMap<&'static str, zvariant::Value<'static>> {
    HashMap::from([
        ("count", zvariant::Value::I64(i64::from(count.unwrap_or(0)))),
        ("count-visible", zvariant::Value::Bool(count.is_some())),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_uri_names_the_desktop_entry() {
        assert_eq!(
            app_uri("com.example.notes"),
            "application://com.example.notes.desktop"
        );
    }

    #[test]
    fn the_path_is_a_valid_object_path_and_stable_per_id() {
        let path = launcher_path("org.example.App_2");
        assert!(zvariant::ObjectPath::try_from(path.as_str()).is_ok());
        assert_eq!(path, launcher_path("org.example.App_2"));
        assert_ne!(path, launcher_path("org.example.App-2"));
    }

    #[test]
    fn a_count_shows_and_none_hides() {
        let shown = properties(Some(42));
        assert_eq!(shown.get("count"), Some(&zvariant::Value::I64(42)));
        assert_eq!(
            shown.get("count-visible"),
            Some(&zvariant::Value::Bool(true))
        );
        let hidden = properties(None);
        assert_eq!(hidden.get("count"), Some(&zvariant::Value::I64(0)));
        assert_eq!(
            hidden.get("count-visible"),
            Some(&zvariant::Value::Bool(false))
        );
    }
}
