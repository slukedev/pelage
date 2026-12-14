//! What `pelage::system` is asked for, and the checks every platform shares: app identity,
//! directories, notifications, sharing, keep awake, secure storage, the clipboard and dropped
//! files, the tray and taskbar, and the device's power, network and thermal state.
//!
//! Every app input is validated here, before any platform code runs, so a bad input is the same
//! [`SystemError::InvalidInput`] on every platform and never reaches the OS.
//!
//! The module is private to the crate: apps see only what `pelage::system` re-exports.

use std::fmt;

mod actions;
mod activation;
mod app;
mod background;
mod clipboard;
mod dirs;
mod hub;
mod lifecycle;
mod links;
mod notification;
mod phase;
mod secure;
mod share;
mod state;
mod tray;

pub use actions::NotificationAction;
#[cfg_attr(
    not(any(target_os = "macos", target_os = "ios")),
    allow(unused_imports)
)]
pub(crate) use actions::category_id;
pub use activation::{Activation, NotificationResponse};
#[allow(unused_imports)]
pub(crate) use activation::{
    FORWARD_MAX_BYTES, Target, activations_for, check_incoming_path, dbus_name, dbus_path,
    decode_forward, encode_forward, targets_from_args, targets_from_urls,
};
#[cfg(target_os = "linux")]
pub(crate) use app::app_info_from_exe;
pub use app::{AppInfo, DeviceKind, Os, SystemInfo};
pub(crate) use app::{AppInfoStore, normalize_os_app_id};
pub use background::{BackgroundRun, REFRESH_INTERVAL_MAX, REFRESH_INTERVAL_MIN, RefreshSchedule};
#[allow(unused_imports)]
pub(crate) use background::{FinishRun, refresh_identifier, set_handler, start_run};
pub use clipboard::{ClipboardContent, ClipboardOptions};
pub(crate) use clipboard::{
    ClipboardWrite, check_paths, classify_text, image_as_png, resolve_dropped, resolve_paths,
};
pub use dirs::AppDirs;
#[cfg(target_os = "android")]
pub(crate) use dirs::android_dirs;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) use dirs::apple_dirs;
pub(crate) use dirs::create_app_dirs;
#[cfg(any(target_os = "android", test))]
pub(crate) use dirs::create_private_dir;
#[cfg(target_os = "windows")]
pub(crate) use dirs::windows_dirs;
#[cfg(target_os = "linux")]
pub(crate) use dirs::{XdgEnv, xdg_dirs};
#[cfg(target_os = "windows")]
pub(crate) use hub::bring_forward;
#[cfg(all(test, target_os = "linux"))]
pub(crate) use hub::take_all as take_all_activations;
pub(crate) use hub::{deliver as deliver_activation, subscribe as subscribe_activations};
pub(crate) use lifecycle::validate_awake_reason;
pub use lifecycle::{Attention, LoginItemStatus};
pub use links::OPEN_URL_MAX_BYTES;
pub(crate) use links::{check_open_url, validate_app_schemes};
pub use notification::{Notification, NotificationId, NotificationPermission};
pub(crate) use notification::{PreparedNotification, clamp_badge};
pub use phase::AppPhase;
#[allow(unused_imports)]
pub(crate) use phase::desktop_phase;
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "ios", test))]
pub(crate) use secure::SECRET_MAX_BYTES;
pub use secure::Secret;
pub(crate) use secure::{validate_account, validate_secret, validate_service, variant_service};
pub(crate) use share::{RevealRequest, ShareRequest};
pub use share::{ShareItem, ShareOutcome};
pub(crate) use state::StateUpdate;
pub use state::{NetworkState, PowerState, Reachability, SystemState, ThermalState};
#[cfg(target_os = "linux")]
pub(crate) use tray::RgbaIcon;
pub use tray::{TaskbarProgress, Tray, TrayEvent, TrayIcon, TrayMenuItem};

/// Why a system call did not do what was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SystemError {
    /// This platform has no such thing. [`supports`](crate::system::supports) says so up front.
    Unsupported,
    /// The platform has it, but not now: no bundle id, no portal, no daemon. The text says what
    /// is missing.
    Unavailable(String),
    /// The user or a policy said no.
    Denied,
    /// The input was rejected before anything reached the OS. The text says which rule it broke.
    InvalidInput(&'static str),
    /// The OS call failed. The text is safe to show and never holds a secret.
    Failed(String),
    /// The secure store is locked: the keychain, keyring or credential storage opens only once
    /// the user unlocks it (after a restart, or a keyring they locked or did not unlock when
    /// asked). Nothing was read or changed; try again later. Distinct from a missing secret,
    /// which [`SecureStore::load`](crate::system::SecureStore::load) answers as `None`.
    Locked,
}

impl fmt::Display for SystemError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("not supported on this platform"),
            Self::Unavailable(what) => write!(f, "unavailable: {what}"),
            Self::Denied => f.write_str("denied by the user or a policy"),
            Self::InvalidInput(rule) => write!(f, "invalid input: {rule}"),
            Self::Failed(what) => write!(f, "failed: {what}"),
            Self::Locked => f.write_str("locked until the user unlocks it"),
        }
    }
}

impl std::error::Error for SystemError {}

/// What a platform may or may not do, asked with
/// [`supports`](crate::system::supports) so an app can hide what it cannot offer.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum Capability {
    Notifications,
    Badge,
    Share,
    RevealInFileManager,
    LaunchAtLogin,
    KeepAwake,
    RequestAttention,
    SecureStorage,
    /// Copying and pasting text and links.
    Clipboard,
    /// Copying and pasting images, as PNG.
    ClipboardImages,
    /// Copying and pasting files.
    ClipboardFiles,
    /// A clipboard change count to compare, asked without reading the clipboard.
    ClipboardChanges,
    /// A status item in the menu bar, notification area or system tray.
    Tray,
    /// Progress on the app's Dock tile or taskbar button.
    TaskbarProgress,
    /// Low power mode and the power source, reported as they change.
    Power,
    /// Network reachability, reported as it changes.
    Network,
    /// The device's thermal state, reported as it changes.
    Thermal,
    /// Buttons on a notification ([`NotificationAction`]).
    NotificationActions,
    /// A reply field on a notification ([`NotificationAction::reply`]); without it a reply
    /// action is a button.
    NotificationReplies,
    /// [`open_notification_settings`](crate::system::open_notification_settings).
    NotificationSettings,
    /// Whether the app is active, inactive or in the background
    /// ([`observe_app_phase`](crate::system::observe_app_phase)).
    Lifecycle,
    /// Work the system runs now and then while the app is in the background or not running
    /// ([`register_background_refresh`](crate::system::register_background_refresh)).
    BackgroundRefresh,
}

impl Capability {
    /// Every capability, in declaration order.
    pub fn all() -> &'static [Capability] {
        &[
            Self::Notifications,
            Self::Badge,
            Self::Share,
            Self::RevealInFileManager,
            Self::LaunchAtLogin,
            Self::KeepAwake,
            Self::RequestAttention,
            Self::SecureStorage,
            Self::Clipboard,
            Self::ClipboardImages,
            Self::ClipboardFiles,
            Self::ClipboardChanges,
            Self::Tray,
            Self::TaskbarProgress,
            Self::Power,
            Self::Network,
            Self::Thermal,
            Self::NotificationActions,
            Self::NotificationReplies,
            Self::NotificationSettings,
            Self::Lifecycle,
            Self::BackgroundRefresh,
        ]
    }
}

/// One line of text: no control characters at all, at most `max_bytes`, and not blank when
/// `required`.
pub(crate) fn check_line(
    text: &str,
    max_bytes: usize,
    required: bool,
    rules: TextRules,
) -> Result<(), SystemError> {
    if required && text.trim().is_empty() {
        return Err(SystemError::InvalidInput(rules.blank));
    }
    if text.len() > max_bytes {
        return Err(SystemError::InvalidInput(rules.too_long));
    }
    if text.chars().any(char::is_control) {
        return Err(SystemError::InvalidInput(rules.control));
    }
    Ok(())
}

/// Text that may span lines: as [`check_line`], except that line feeds, carriage returns and
/// tabs are allowed.
pub(crate) fn check_text(
    text: &str,
    max_bytes: usize,
    required: bool,
    rules: TextRules,
) -> Result<(), SystemError> {
    if required && text.trim().is_empty() {
        return Err(SystemError::InvalidInput(rules.blank));
    }
    if text.len() > max_bytes {
        return Err(SystemError::InvalidInput(rules.too_long));
    }
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(SystemError::InvalidInput(rules.control));
    }
    Ok(())
}

/// The messages a text check answers with, one per rule.
#[derive(Copy, Clone)]
pub(crate) struct TextRules {
    pub(crate) blank: &'static str,
    pub(crate) too_long: &'static str,
    pub(crate) control: &'static str,
}

#[cfg(test)]
pub(crate) mod testing {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    /// A fresh directory under the system's temp dir, removed with everything in it on drop.
    pub(crate) struct TempDir(PathBuf);

    impl TempDir {
        pub(crate) fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "pelage-system-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self(path)
        }

        pub(crate) fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: TextRules = TextRules {
        blank: "blank",
        too_long: "long",
        control: "control",
    };

    #[test]
    fn display_names_each_error() {
        assert_eq!(
            SystemError::Unsupported.to_string(),
            "not supported on this platform"
        );
        assert_eq!(
            SystemError::Unavailable("no portal".into()).to_string(),
            "unavailable: no portal"
        );
        assert_eq!(
            SystemError::Denied.to_string(),
            "denied by the user or a policy"
        );
        assert_eq!(
            SystemError::InvalidInput("too long").to_string(),
            "invalid input: too long"
        );
        assert_eq!(
            SystemError::Failed("boom".into()).to_string(),
            "failed: boom"
        );
        assert_eq!(
            SystemError::Locked.to_string(),
            "locked until the user unlocks it"
        );
    }

    #[test]
    fn system_error_is_a_std_error() {
        let error: Box<dyn std::error::Error + Send + Sync> = Box::new(SystemError::Denied);
        assert_eq!(error.to_string(), "denied by the user or a policy");
    }

    /// The variant declared last.
    const LAST: Capability = Capability::BackgroundRefresh;

    /// Its place in declaration order. The match has no wildcard, so a new variant stops this
    /// test compiling: give it the next number, make it [`LAST`], and list it in `all()`.
    fn declared_at(capability: Capability) -> usize {
        match capability {
            Capability::Notifications => 0,
            Capability::Badge => 1,
            Capability::Share => 2,
            Capability::RevealInFileManager => 3,
            Capability::LaunchAtLogin => 4,
            Capability::KeepAwake => 5,
            Capability::RequestAttention => 6,
            Capability::SecureStorage => 7,
            Capability::Clipboard => 8,
            Capability::ClipboardImages => 9,
            Capability::ClipboardFiles => 10,
            Capability::ClipboardChanges => 11,
            Capability::Tray => 12,
            Capability::TaskbarProgress => 13,
            Capability::Power => 14,
            Capability::Network => 15,
            Capability::Thermal => 16,
            Capability::NotificationActions => 17,
            Capability::NotificationReplies => 18,
            Capability::NotificationSettings => 19,
            Capability::Lifecycle => 20,
            Capability::BackgroundRefresh => 21,
        }
    }

    #[test]
    fn all_capabilities_are_listed_once_in_order() {
        let listed: Vec<usize> = Capability::all().iter().copied().map(declared_at).collect();
        let expected: Vec<usize> = (0..=declared_at(LAST)).collect();
        assert_eq!(listed, expected);
    }

    #[test]
    fn a_line_rejects_every_control_character() {
        for c in ['\0', '\n', '\r', '\t', '\u{1b}', '\u{7f}', '\u{85}'] {
            assert_eq!(
                check_line(&format!("a{c}b"), 64, true, RULES),
                Err(SystemError::InvalidInput("control")),
                "{c:?}"
            );
        }
    }

    #[test]
    fn text_allows_line_breaks_and_tabs_only() {
        assert_eq!(check_text("a\nb\r\nc\td", 64, true, RULES), Ok(()));
        for c in ['\0', '\u{1b}', '\u{7}', '\u{7f}', '\u{9b}'] {
            assert_eq!(
                check_text(&format!("a{c}b"), 64, true, RULES),
                Err(SystemError::InvalidInput("control")),
                "{c:?}"
            );
        }
    }

    #[test]
    fn required_text_rejects_blank() {
        assert_eq!(
            check_line("", 64, true, RULES),
            Err(SystemError::InvalidInput("blank"))
        );
        assert_eq!(
            check_line(" \u{3000}", 64, true, RULES),
            Err(SystemError::InvalidInput("blank"))
        );
        assert_eq!(
            check_text("\n\t", 64, true, RULES),
            Err(SystemError::InvalidInput("blank"))
        );
        assert_eq!(check_text("", 64, false, RULES), Ok(()));
    }

    #[test]
    fn length_is_counted_in_bytes() {
        let at_limit = "é".repeat(32);
        assert_eq!(check_line(&at_limit, 64, true, RULES), Ok(()));
        assert_eq!(
            check_line(&format!("{at_limit}a"), 64, true, RULES),
            Err(SystemError::InvalidInput("long"))
        );
    }

    #[test]
    fn bidi_controls_are_kept() {
        assert_eq!(
            check_line("abc\u{202e}def\u{2066}", 64, true, RULES),
            Ok(())
        );
    }
}
