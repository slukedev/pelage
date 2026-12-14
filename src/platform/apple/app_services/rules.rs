//! The decisions macOS and iOS share that need no framework: how `UserNotifications` and
//! Security framework answers map to this crate's types, and how a bundle's `Info.plist` names
//! the app. Kept apart so their tests run on any host, and so the two platforms cannot drift.

#![cfg_attr(not(any(target_os = "macos", target_os = "ios")), allow(dead_code))]

use crate::core::system::{
    AppInfo, NotificationPermission, SECRET_MAX_BYTES, SystemError, normalize_os_app_id,
};

/// `UNAuthorizationStatus` values.
pub(crate) const STATUS_NOT_DETERMINED: isize = 0;
pub(crate) const STATUS_DENIED: isize = 1;
pub(crate) const STATUS_AUTHORIZED: isize = 2;
pub(crate) const STATUS_PROVISIONAL: isize = 3;
pub(crate) const STATUS_EPHEMERAL: isize = 4;

/// `UNErrorCodeNotificationsNotAllowed`.
pub(crate) const NOTIFICATIONS_NOT_ALLOWED: isize = 1;

/// What a notification center's authorization status means here: `.ephemeral` (App Clips)
/// counts as granted. `None` for a status this build does not know.
pub(crate) fn notification_permission(status: isize) -> Option<NotificationPermission> {
    match status {
        STATUS_NOT_DETERMINED => Some(NotificationPermission::NotDetermined),
        STATUS_DENIED => Some(NotificationPermission::Denied),
        STATUS_AUTHORIZED | STATUS_EPHEMERAL => Some(NotificationPermission::Granted),
        STATUS_PROVISIONAL => Some(NotificationPermission::Provisional),
        _ => None,
    }
}

/// System Settings' page for an app's notifications. The id follows `AppInfo`'s rules
/// (letters, digits, `-` and `.`), so it needs no escaping in the query.
#[cfg_attr(target_os = "ios", allow(dead_code))]
pub(crate) fn notification_settings_url(bundle_id: &str) -> String {
    format!("x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={bundle_id}")
}

/// [`notification_permission`], with a status this build does not know as a failure.
pub(crate) fn known_permission(status: isize) -> Result<NotificationPermission, SystemError> {
    notification_permission(status).ok_or_else(|| {
        SystemError::Failed(format!(
            "unknown notification authorization status {status}"
        ))
    })
}

/// What a notification center error means. Only its domain and code are read, so nothing the
/// notification held reaches the message.
pub(crate) fn notification_error(in_un_domain: bool, code: isize) -> SystemError {
    if in_un_domain && code == NOTIFICATIONS_NOT_ALLOWED {
        SystemError::Denied
    } else if in_un_domain {
        SystemError::Failed(format!("the notification center refused it (code {code})"))
    } else {
        SystemError::Failed(format!("the notification center failed (code {code})"))
    }
}

/// `NSOperatingSystemVersion` as `major.minor`, with `.patch` when it is not zero. Empty when
/// the major version is not positive.
pub(crate) fn os_version(major: isize, minor: isize, patch: isize) -> String {
    if major <= 0 {
        return String::new();
    }
    let minor = minor.max(0);
    if patch > 0 {
        format!("{major}.{minor}.{patch}")
    } else {
        format!("{major}.{minor}")
    }
}

/// What the main bundle's `Info.plist` says about the app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BundleFields {
    pub id: Option<String>,
    pub display_name: Option<String>,
    pub name: Option<String>,
    pub executable: Option<String>,
    pub short_version: Option<String>,
    pub version: Option<String>,
}

/// The app's identity from its bundle; `None` without a valid bundle identifier, or when a
/// value breaks [`AppInfo`]'s rules.
///
/// - The name is the first of `CFBundleDisplayName`, `CFBundleName` and `CFBundleExecutable`
///   that is set, else the identifier's last part.
/// - The version is `CFBundleShortVersionString`, else `CFBundleVersion`, else `0.0.0`.
/// - The build is `CFBundleVersion`, unless it already stands in as the version.
pub(crate) fn bundle_app_info(fields: BundleFields) -> Option<AppInfo> {
    fn set(value: Option<String>) -> Option<String> {
        value
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
    }
    let id = normalize_os_app_id(&set(fields.id)?)?;
    let name = set(fields.display_name)
        .or_else(|| set(fields.name))
        .or_else(|| set(fields.executable))
        .unwrap_or_else(|| id.rsplit('.').next().unwrap_or(&id).to_owned());
    let build = set(fields.version);
    let (version, build) = match set(fields.short_version) {
        Some(version) => (version, build),
        None => (build.unwrap_or_else(|| "0.0.0".to_owned()), None),
    };
    let info = AppInfo {
        id,
        name,
        version,
        build,
    };
    info.validate().is_ok().then_some(info)
}

/// Which keychain holds an item.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(crate) enum Keychain {
    /// The data protection keychain: the only one on iOS; on macOS it needs a signed app with
    /// an application identifier (or keychain access group) entitlement.
    DataProtection,
    /// The macOS file-based login keychain, for builds without that entitlement, such as
    /// `cargo run`.
    #[cfg(target_os = "macos")]
    Login,
}

/// Security framework results.
pub(crate) const ERR_SEC_SUCCESS: i32 = 0;
pub(crate) const ERR_SEC_USER_CANCELED: i32 = -128;
pub(crate) const ERR_SEC_NOT_AVAILABLE: i32 = -25291;
pub(crate) const ERR_SEC_AUTH_FAILED: i32 = -25293;
pub(crate) const ERR_SEC_DUPLICATE_ITEM: i32 = -25299;
pub(crate) const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
pub(crate) const ERR_SEC_INTERACTION_NOT_ALLOWED: i32 = -25308;
pub(crate) const ERR_SEC_MISSING_ENTITLEMENT: i32 = -34018;

/// How a `SecItem` call ended.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum KeychainStatus {
    Done,
    NotFound,
    Duplicate,
    /// The data protection keychain refused a process without the entitlement.
    MissingEntitlement,
    Error(SystemError),
}

/// An `OSStatus` from `SecItemAdd`, `SecItemUpdate`, `SecItemCopyMatching` or
/// `SecItemDelete`. Messages name the Keychain and the code, never the item.
pub(crate) fn keychain_status(status: i32) -> KeychainStatus {
    match status {
        ERR_SEC_SUCCESS => KeychainStatus::Done,
        ERR_SEC_ITEM_NOT_FOUND => KeychainStatus::NotFound,
        ERR_SEC_DUPLICATE_ITEM => KeychainStatus::Duplicate,
        ERR_SEC_MISSING_ENTITLEMENT => KeychainStatus::MissingEntitlement,
        ERR_SEC_USER_CANCELED | ERR_SEC_AUTH_FAILED => KeychainStatus::Error(SystemError::Denied),
        // The device has not been unlocked since it started, or the login keychain is locked
        // and no prompt may show.
        ERR_SEC_INTERACTION_NOT_ALLOWED => KeychainStatus::Error(SystemError::Locked),
        ERR_SEC_NOT_AVAILABLE => {
            KeychainStatus::Error(SystemError::Unavailable("a Keychain".into()))
        }
        status => KeychainStatus::Error(SystemError::Failed(format!(
            "the Keychain failed (OSStatus {status})"
        ))),
    }
}

/// What a process without the Keychain entitlement gets.
pub(crate) fn missing_entitlement() -> SystemError {
    SystemError::Unavailable("a Keychain entitlement; sign the app".into())
}

/// A stored secret larger than this crate writes came from elsewhere and is not handed out.
pub(crate) fn stored_secret_fits(len: usize) -> bool {
    len <= SECRET_MAX_BYTES
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_link_names_the_bundle() {
        assert_eq!(
            notification_settings_url("com.example.notes"),
            "x-apple.systempreferences:com.apple.Notifications-Settings.extension?id=com.example.notes"
        );
    }

    #[test]
    fn every_known_authorization_status_maps_to_a_permission() {
        assert_eq!(
            notification_permission(STATUS_NOT_DETERMINED),
            Some(NotificationPermission::NotDetermined)
        );
        assert_eq!(
            notification_permission(STATUS_DENIED),
            Some(NotificationPermission::Denied)
        );
        assert_eq!(
            notification_permission(STATUS_AUTHORIZED),
            Some(NotificationPermission::Granted)
        );
        assert_eq!(
            notification_permission(STATUS_PROVISIONAL),
            Some(NotificationPermission::Provisional)
        );
        assert_eq!(
            notification_permission(STATUS_EPHEMERAL),
            Some(NotificationPermission::Granted)
        );
    }

    #[test]
    fn an_unknown_authorization_status_fails() {
        assert_eq!(notification_permission(5), None);
        assert_eq!(notification_permission(-1), None);
        assert_eq!(
            known_permission(5),
            Err(SystemError::Failed(
                "unknown notification authorization status 5".into()
            ))
        );
        assert_eq!(
            known_permission(STATUS_DENIED),
            Ok(NotificationPermission::Denied)
        );
    }

    #[test]
    fn notifications_not_allowed_is_denied_only_in_the_user_notifications_domain() {
        assert_eq!(
            notification_error(true, NOTIFICATIONS_NOT_ALLOWED),
            SystemError::Denied
        );
        assert_eq!(
            notification_error(false, NOTIFICATIONS_NOT_ALLOWED),
            SystemError::Failed("the notification center failed (code 1)".into())
        );
        assert_eq!(
            notification_error(true, 1401),
            SystemError::Failed("the notification center refused it (code 1401)".into())
        );
    }

    #[test]
    fn os_version_drops_a_zero_patch() {
        assert_eq!(os_version(26, 0, 0), "26.0");
        assert_eq!(os_version(26, 1, 0), "26.1");
        assert_eq!(os_version(26, 1, 2), "26.1.2");
        assert_eq!(os_version(26, -1, -3), "26.0");
    }

    #[test]
    fn os_version_is_empty_when_unknown() {
        assert_eq!(os_version(0, 1, 2), "");
        assert_eq!(os_version(-1, 2, 3), "");
    }

    fn fields() -> BundleFields {
        BundleFields {
            id: Some("com.example.notes".into()),
            display_name: Some("Notes".into()),
            name: Some("NotesApp".into()),
            executable: Some("notes".into()),
            short_version: Some("1.2.0".into()),
            version: Some("412".into()),
        }
    }

    #[test]
    fn a_full_bundle_gives_its_display_name_version_and_build() {
        assert_eq!(
            bundle_app_info(fields()),
            Some(AppInfo::new("com.example.notes", "Notes", "1.2.0").build("412"))
        );
    }

    #[test]
    fn a_build_equal_to_the_version_is_kept() {
        let fields = BundleFields {
            short_version: Some("7".into()),
            version: Some("7".into()),
            ..fields()
        };
        assert_eq!(bundle_app_info(fields).unwrap().build.as_deref(), Some("7"));
    }

    #[test]
    fn without_a_short_version_the_bundle_version_is_the_version_and_no_build() {
        let fields = BundleFields {
            short_version: Some(" ".into()),
            ..fields()
        };
        let info = bundle_app_info(fields).unwrap();
        assert_eq!(info.version, "412");
        assert_eq!(info.build, None);
    }

    #[test]
    fn a_bundle_without_versions_is_0_0_0() {
        let fields = BundleFields {
            short_version: None,
            version: None,
            ..fields()
        };
        let info = bundle_app_info(fields).unwrap();
        assert_eq!(info.version, "0.0.0");
        assert_eq!(info.build, None);
    }

    #[test]
    fn a_short_version_without_a_bundle_version_has_no_build() {
        let fields = BundleFields {
            version: None,
            ..fields()
        };
        let info = bundle_app_info(fields).unwrap();
        assert_eq!(info.version, "1.2.0");
        assert_eq!(info.build, None);
    }

    #[test]
    fn the_name_falls_back_through_bundle_name_executable_and_id() {
        let fields = BundleFields {
            display_name: Some(" ".into()),
            ..fields()
        };
        assert_eq!(bundle_app_info(fields.clone()).unwrap().name, "NotesApp");
        let fields = BundleFields {
            name: None,
            executable: Some("notes-bin".into()),
            ..fields
        };
        assert_eq!(bundle_app_info(fields.clone()).unwrap().name, "notes-bin");
        let fields = BundleFields {
            executable: None,
            ..fields
        };
        assert_eq!(bundle_app_info(fields).unwrap().name, "notes");
    }

    #[test]
    fn a_bundle_without_an_identifier_has_no_info() {
        let fields = BundleFields {
            id: None,
            ..fields()
        };
        assert_eq!(bundle_app_info(fields), None);
        let blank = BundleFields {
            id: Some("  ".into()),
            ..BundleFields::default()
        };
        assert_eq!(bundle_app_info(blank), None);
    }

    #[test]
    fn an_invalid_bundle_identifier_has_no_info() {
        let fields = BundleFields {
            id: Some("notes".into()),
            ..fields()
        };
        assert_eq!(bundle_app_info(fields), None);
    }

    #[test]
    fn underscores_in_the_identifier_become_hyphens() {
        let fields = BundleFields {
            id: Some("com.example.my_app".into()),
            ..fields()
        };
        assert_eq!(bundle_app_info(fields).unwrap().id, "com.example.my-app");
    }

    #[test]
    fn a_name_with_a_control_character_has_no_info() {
        let fields = BundleFields {
            display_name: Some("No\u{7}tes".into()),
            ..fields()
        };
        assert_eq!(bundle_app_info(fields), None);
    }

    #[test]
    fn keychain_statuses_map() {
        assert_eq!(keychain_status(0), KeychainStatus::Done);
        assert_eq!(keychain_status(-25300), KeychainStatus::NotFound);
        assert_eq!(keychain_status(-25299), KeychainStatus::Duplicate);
        assert_eq!(keychain_status(-34018), KeychainStatus::MissingEntitlement);
        assert_eq!(
            keychain_status(-50),
            KeychainStatus::Error(SystemError::Failed(
                "the Keychain failed (OSStatus -50)".into()
            ))
        );
    }

    #[test]
    fn a_cancelled_or_refused_keychain_prompt_is_denied() {
        assert_eq!(
            keychain_status(ERR_SEC_USER_CANCELED),
            KeychainStatus::Error(SystemError::Denied)
        );
        assert_eq!(
            keychain_status(ERR_SEC_AUTH_FAILED),
            KeychainStatus::Error(SystemError::Denied)
        );
    }

    #[test]
    fn a_locked_keychain_is_locked_and_a_missing_one_unavailable() {
        assert_eq!(
            keychain_status(ERR_SEC_INTERACTION_NOT_ALLOWED),
            KeychainStatus::Error(SystemError::Locked)
        );
        assert!(matches!(
            keychain_status(ERR_SEC_NOT_AVAILABLE),
            KeychainStatus::Error(SystemError::Unavailable(_))
        ));
        assert!(matches!(missing_entitlement(), SystemError::Unavailable(_)));
    }

    #[test]
    fn a_stored_secret_over_the_limit_is_refused() {
        assert!(stored_secret_fits(0));
        assert!(stored_secret_fits(SECRET_MAX_BYTES));
        assert!(!stored_secret_fits(SECRET_MAX_BYTES + 1));
    }
}
