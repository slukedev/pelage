//! The session bus every service here shares, the time limits on it, and what its errors mean.
//!
//! One connection lives for the whole process: the Unity launcher forgets a badge and the
//! screen saver drops an inhibition when the connection that set them closes.

use std::future::Future;
use std::os::raw::c_ulong;
use std::pin::pin;
use std::sync::OnceLock;
use std::time::Duration;

use ashpd::WindowIdentifier;
use ashpd::zbus::{self, DBusError};
use futures_util::future::{Either, select};
use gpui::{BackgroundExecutor, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::core::system::SystemError;

/// The longest a D-Bus method call may take before it fails.
pub(super) const CALL_TIMEOUT: Duration = Duration::from_secs(5);
/// The longest a request that may show the user a prompt may take.
pub(super) const PROMPT_TIMEOUT: Duration = Duration::from_secs(120);

pub(super) const PORTAL_DESTINATION: &str = "org.freedesktop.portal.Desktop";
pub(super) const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";

static SESSION: OnceLock<zbus::Connection> = OnceLock::new();

/// The shared session connection, made on first use. Method calls on it time out after
/// [`CALL_TIMEOUT`].
pub(super) async fn session() -> Result<zbus::Connection, SystemError> {
    if let Some(connection) = SESSION.get() {
        return Ok(connection.clone());
    }
    let connection = zbus::connection::Builder::session()
        .map_err(|error| bus_error(&error, "D-Bus"))?
        .method_timeout(CALL_TIMEOUT)
        .build()
        .await
        .map_err(|error| bus_error(&error, "D-Bus"))?;
    Ok(SESSION.get_or_init(|| connection).clone())
}

/// Whether a session bus can be reached at all, without connecting: the connection exists, or
/// `DBUS_SESSION_BUS_ADDRESS` is set, or `$XDG_RUNTIME_DIR/bus` exists.
pub(super) fn session_bus_configured() -> bool {
    SESSION.get().is_some()
        || std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|value| !value.is_empty())
        || std::env::var_os("XDG_RUNTIME_DIR")
            .map(std::path::PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .is_some_and(|dir| dir.join("bus").exists())
}

/// `future`, or a [`SystemError::Failed`] naming `what` once `limit` passes.
pub(super) async fn within<T>(
    executor: &BackgroundExecutor,
    limit: Duration,
    what: &str,
    future: impl Future<Output = Result<T, SystemError>>,
) -> Result<T, SystemError> {
    let timer = executor.timer(limit);
    match select(pin!(future), timer).await {
        Either::Left((result, _)) => result,
        Either::Right(((), _)) => Err(SystemError::Failed(format!(
            "{what} did not answer within {} s",
            limit.as_secs()
        ))),
    }
}

/// As [`within`], blocking the calling thread on zbus's own reactor; never the UI thread.
pub(super) fn block_within<T>(
    limit: Duration,
    what: &str,
    future: impl Future<Output = Result<T, SystemError>>,
) -> Result<T, SystemError> {
    async_io::block_on(async {
        match select(pin!(future), async_io::Timer::after(limit)).await {
            Either::Left((result, _)) => result,
            Either::Right(_) => Err(SystemError::Failed(format!(
                "{what} did not answer within {} s",
                limit.as_secs()
            ))),
        }
    })
}

/// The window's X11 id; Wayland gives none, as GPUI does not export an xdg-foreign handle.
pub(super) fn xid(window: &Window) -> Option<c_ulong> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Xlib(xlib) => Some(xlib.window),
        RawWindowHandle::Xcb(xcb) => Some(c_ulong::from(xcb.window.get())),
        _ => None,
    }
}

pub(super) fn identifier(xid: Option<c_ulong>) -> Option<WindowIdentifier> {
    xid.map(WindowIdentifier::from_xid)
}

/// The portal's `parent_window` string: `x11:<hex>`, or empty for none.
pub(super) fn parent_window(xid: Option<c_ulong>) -> String {
    xid.map(|xid| format!("x11:{xid:x}")).unwrap_or_default()
}

/// What a D-Bus failure means for the caller.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(super) enum Fault {
    /// No session bus to talk to.
    NoBus,
    /// Nobody provides the service, interface or method.
    Missing,
    /// The service or a policy refused.
    Denied,
    /// The user dismissed a prompt.
    Cancelled,
    /// Anything else, timeouts included.
    Other,
}

/// What a D-Bus error name means.
pub(super) fn fault_of_name(name: &str) -> Fault {
    match name {
        "org.freedesktop.DBus.Error.ServiceUnknown"
        | "org.freedesktop.DBus.Error.NameHasNoOwner"
        | "org.freedesktop.DBus.Error.UnknownMethod"
        | "org.freedesktop.DBus.Error.UnknownInterface"
        | "org.freedesktop.DBus.Error.UnknownObject"
        | "org.freedesktop.DBus.Error.UnknownProperty"
        | "org.freedesktop.DBus.Error.SpawnServiceNotFound"
        | "org.freedesktop.DBus.Error.SpawnExecFailed"
        | "org.freedesktop.DBus.Error.SpawnChildExited"
        | "org.freedesktop.DBus.Error.NotSupported" => Fault::Missing,
        "org.freedesktop.DBus.Error.AccessDenied"
        | "org.freedesktop.DBus.Error.AuthFailed"
        | "org.freedesktop.portal.Error.NotAllowed" => Fault::Denied,
        "org.freedesktop.portal.Error.Cancelled" => Fault::Cancelled,
        _ => Fault::Other,
    }
}

pub(super) fn fault(error: &zbus::Error) -> Fault {
    match error {
        zbus::Error::MethodError(name, _, _) => fault_of_name(name.as_str()),
        zbus::Error::FDO(error) => fault_of_name(error.name().as_str()),
        zbus::Error::Address(_) | zbus::Error::Connection(..) | zbus::Error::Handshake(_) => {
            Fault::NoBus
        }
        zbus::Error::InterfaceNotFound => Fault::Missing,
        _ => Fault::Other,
    }
}

/// Whether a property read failed because the object does not have the interface: the portal
/// frontend answers `InvalidArgs` for a portal no backend implements.
pub(super) fn interface_absent(error: &zbus::Error) -> bool {
    let name = match error {
        zbus::Error::MethodError(name, _, _) => name.as_str().to_owned(),
        zbus::Error::FDO(error) => error.name().as_str().to_owned(),
        _ => return fault(error) == Fault::Missing,
    };
    name == "org.freedesktop.DBus.Error.InvalidArgs" || fault_of_name(&name) == Fault::Missing
}

pub(super) fn portal_fault(error: &ashpd::Error) -> Fault {
    use ashpd::desktop::ResponseError;
    match error {
        ashpd::Error::Zbus(error) | ashpd::Error::Portal(ashpd::PortalError::ZBus(error)) => {
            fault(error)
        }
        ashpd::Error::Portal(ashpd::PortalError::NotAllowed(_)) => Fault::Denied,
        ashpd::Error::Portal(ashpd::PortalError::Cancelled(_))
        | ashpd::Error::Response(ResponseError::Cancelled) => Fault::Cancelled,
        ashpd::Error::PortalNotFound(_) | ashpd::Error::RequiresVersion(..) => Fault::Missing,
        _ => Fault::Other,
    }
}

/// A short description of a bus error that never carries the service's free-form message,
/// which could echo what was sent: the D-Bus error name, or the local error.
pub(super) fn describe(error: &zbus::Error) -> String {
    match error {
        zbus::Error::MethodError(name, _, _) => name.as_str().to_owned(),
        zbus::Error::FDO(error) => error.name().as_str().to_owned(),
        other => other.to_string(),
    }
}

/// The [`SystemError`] for a failed call to `service`, a name people can look up.
pub(super) fn bus_error(error: &zbus::Error, service: &str) -> SystemError {
    match fault(error) {
        Fault::NoBus => SystemError::Unavailable("a D-Bus session bus".into()),
        Fault::Missing => SystemError::Unavailable(service.to_owned()),
        Fault::Denied | Fault::Cancelled => SystemError::Denied,
        Fault::Other => SystemError::Failed(format!("{service}: {}", describe(error))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_service_or_method_is_missing() {
        for name in [
            "org.freedesktop.DBus.Error.ServiceUnknown",
            "org.freedesktop.DBus.Error.NameHasNoOwner",
            "org.freedesktop.DBus.Error.UnknownMethod",
            "org.freedesktop.DBus.Error.UnknownInterface",
            "org.freedesktop.DBus.Error.UnknownObject",
        ] {
            assert_eq!(fault_of_name(name), Fault::Missing, "{name}");
        }
    }

    #[test]
    fn refusals_and_cancels_are_told_apart_from_failures() {
        assert_eq!(
            fault_of_name("org.freedesktop.DBus.Error.AccessDenied"),
            Fault::Denied
        );
        assert_eq!(
            fault_of_name("org.freedesktop.portal.Error.NotAllowed"),
            Fault::Denied
        );
        assert_eq!(
            fault_of_name("org.freedesktop.portal.Error.Cancelled"),
            Fault::Cancelled
        );
        assert_eq!(
            fault_of_name("org.freedesktop.DBus.Error.NoReply"),
            Fault::Other
        );
        assert_eq!(fault_of_name(""), Fault::Other);
    }

    #[test]
    fn no_bus_address_is_no_bus() {
        let error = zbus::Error::Address("unset".into());
        assert_eq!(fault(&error), Fault::NoBus);
        assert_eq!(
            bus_error(&error, "a notification service"),
            SystemError::Unavailable("a D-Bus session bus".into())
        );
    }

    #[test]
    fn a_missing_service_is_unavailable_by_its_name() {
        let error = zbus::Error::FDO(Box::new(zbus::fdo::Error::ServiceUnknown(
            "The name is not activatable".into(),
        )));
        assert_eq!(
            bus_error(&error, "a notification service"),
            SystemError::Unavailable("a notification service".into())
        );
    }

    #[test]
    fn failures_name_the_error_but_not_its_message() {
        let error = zbus::Error::FDO(Box::new(zbus::fdo::Error::Failed(
            "secret account name".into(),
        )));
        let SystemError::Failed(text) = bus_error(&error, "the Secret Service") else {
            panic!("expected Failed");
        };
        assert!(text.contains("org.freedesktop.DBus.Error.Failed"));
        assert!(!text.contains("secret account name"));
    }

    #[test]
    fn invalid_args_on_a_property_read_means_the_portal_is_absent() {
        let error = zbus::Error::FDO(Box::new(zbus::fdo::Error::InvalidArgs(
            "No such interface".into(),
        )));
        assert!(interface_absent(&error));
        let other = zbus::Error::FDO(Box::new(zbus::fdo::Error::Failed("x".into())));
        assert!(!interface_absent(&other));
    }

    #[test]
    fn portal_cancel_and_refusal_map_to_their_faults() {
        use ashpd::desktop::ResponseError;
        assert_eq!(
            portal_fault(&ashpd::Error::Response(ResponseError::Cancelled)),
            Fault::Cancelled
        );
        assert_eq!(
            portal_fault(&ashpd::Error::Portal(ashpd::PortalError::NotAllowed(
                String::new()
            ))),
            Fault::Denied
        );
        assert_eq!(portal_fault(&ashpd::Error::NoResponse), Fault::Other);
    }

    #[test]
    fn the_parent_window_is_x11_hex_or_empty() {
        assert_eq!(parent_window(Some(0x2a00007)), "x11:2a00007");
        assert_eq!(parent_window(None), "");
    }
}
