//! The macOS app services' decisions that need no AppKit: how OS answers and error codes map to
//! this crate's types. Kept apart so their tests can run on any host.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use crate::core::system::{
    AppInfo, Attention, LoginItemStatus, NotificationPermission, SystemError, normalize_os_app_id,
};

/// Why a call that needs an app bundle cannot run from a bare executable.
pub const NEEDS_BUNDLE: &str = "a bundle identifier; run the app from its .app bundle";

/// Whether the process runs from an `.app` bundle with an identifier. `UNUserNotificationCenter`
/// and `SMAppService` raise an Objective-C exception (and so abort) without one; an executable
/// with an embedded `Info.plist` has an identifier but no bundle, so the path is checked too.
pub fn is_app_bundle(identifier: Option<&str>, bundle_path: &str) -> bool {
    let named = identifier.is_some_and(|id| !id.trim().is_empty());
    let folder = bundle_path
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default();
    let app = folder.len() > ".app".len()
        && folder
            .get(folder.len() - ".app".len()..)
            .is_some_and(|extension| extension.eq_ignore_ascii_case(".app"));
    named && app
}

/// The identity in a bundle's `Info.plist`: `CFBundleIdentifier`, `CFBundleDisplayName` else
/// `CFBundleName`, `CFBundleShortVersionString` else `CFBundleVersion`, and `CFBundleVersion` as
/// the build. `None` without a valid identifier or a name.
pub fn bundle_app_info(
    identifier: Option<&str>,
    display_name: Option<&str>,
    name: Option<&str>,
    short_version: Option<&str>,
    version: Option<&str>,
) -> Option<AppInfo> {
    fn set(value: Option<&str>) -> Option<&str> {
        value.map(str::trim).filter(|value| !value.is_empty())
    }
    let id = normalize_os_app_id(set(identifier)?)?;
    let name = set(display_name).or(set(name))?;
    let marketing = set(short_version).or(set(version)).unwrap_or("0.0.0");
    let mut info = AppInfo::new(id, name, marketing);
    if let Some(build) = set(version) {
        info = info.build(build);
    }
    info.validate().ok().map(|()| info)
}

/// `NSOperatingSystemVersion` as `major.minor`, with `.patch` when it is not zero. Empty when
/// the major version is not positive.
pub fn os_version(major: isize, minor: isize, patch: isize) -> String {
    if major <= 0 {
        return String::new();
    }
    let minor = minor.max(0);
    match patch {
        patch if patch > 0 => format!("{major}.{minor}.{patch}"),
        _ => format!("{major}.{minor}"),
    }
}

/// `UNAuthorizationStatus`: `.ephemeral` (App Clips) counts as granted. `None` for a value
/// this build does not know.
pub fn notification_permission(status: isize) -> Option<NotificationPermission> {
    match status {
        0 => Some(NotificationPermission::NotDetermined),
        1 => Some(NotificationPermission::Denied),
        2 | 4 => Some(NotificationPermission::Granted),
        3 => Some(NotificationPermission::Provisional),
        _ => None,
    }
}

/// `UNErrorCodeNotificationsNotAllowed`.
const UN_NOT_ALLOWED: isize = 1;

/// An `NSError` from UserNotifications. Only the code is kept: the description could quote
/// the notification.
pub fn notification_error(in_un_domain: bool, code: isize) -> SystemError {
    if in_un_domain && code == UN_NOT_ALLOWED {
        SystemError::Denied
    } else {
        SystemError::Failed(format!("UserNotifications error {code}"))
    }
}

/// The Dock badge's text: the count as digits, `None` to clear.
pub fn badge_label(count: Option<u32>) -> Option<String> {
    count
        .filter(|&count| count > 0)
        .map(|count| count.to_string())
}

/// `NSRequestUserAttentionType`: `NSCriticalRequest` is 0, `NSInformationalRequest` 10.
pub fn attention_request(attention: Attention) -> usize {
    match attention {
        Attention::Informational => 10,
        Attention::Critical => 0,
    }
}

/// `SMAppServiceStatus`: `.enabled` 1, `.requiresApproval` 2; `.notRegistered` 0, `.notFound`
/// 3 and anything newer read as disabled.
pub fn login_status(status: isize) -> LoginItemStatus {
    match status {
        1 => LoginItemStatus::Enabled,
        2 => LoginItemStatus::RequiresApproval,
        _ => LoginItemStatus::Disabled,
    }
}

const SM_INVALID_SIGNATURE: isize = 3;
const SM_AUTHORIZATION_FAILURE: isize = 4;
const SM_JOB_NOT_FOUND: isize = 6;
const SM_SERVICE_UNAVAILABLE: isize = 7;
const SM_LAUNCH_DENIED_BY_USER: isize = 11;
const SM_ALREADY_REGISTERED: isize = 12;

/// What a failed `register` or `unregister` means, given the code of its `NSError` and the
/// status read right after. A state that already matches the request is success: registering
/// an app that waits for approval, or unregistering one that was never registered.
pub fn login_change_error(
    enabling: bool,
    code: isize,
    status_after: isize,
) -> Result<LoginItemStatus, SystemError> {
    let status = login_status(status_after);
    match (enabling, status) {
        (true, LoginItemStatus::Enabled | LoginItemStatus::RequiresApproval) => return Ok(status),
        (false, LoginItemStatus::Disabled) => return Ok(status),
        _ => {}
    }
    match code {
        SM_ALREADY_REGISTERED if enabling => Ok(LoginItemStatus::Enabled),
        SM_JOB_NOT_FOUND if !enabling => Ok(LoginItemStatus::Disabled),
        SM_LAUNCH_DENIED_BY_USER | SM_AUTHORIZATION_FAILURE => Err(SystemError::Denied),
        SM_INVALID_SIGNATURE => Err(SystemError::Unavailable(
            "a validly signed app bundle".into(),
        )),
        SM_SERVICE_UNAVAILABLE => Err(SystemError::Unavailable("the login items service".into())),
        code => Err(SystemError::Failed(format!(
            "ServiceManagement error {code}"
        ))),
    }
}

/// Which keychain holds this process's items.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Keychain {
    /// The data protection keychain, as on iOS: needs a signed app with an
    /// application identifier (or keychain access group) entitlement.
    DataProtection,
    /// The file-based login keychain, for builds without that entitlement, such as `cargo run`.
    Login,
}

const ERR_SEC_SUCCESS: i32 = 0;
const ERR_SEC_USER_CANCELED: i32 = -128;
const ERR_SEC_NOT_AVAILABLE: i32 = -25291;
const ERR_SEC_AUTH_FAILED: i32 = -25293;
const ERR_SEC_DUPLICATE_ITEM: i32 = -25299;
const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
const ERR_SEC_INTERACTION_NOT_ALLOWED: i32 = -25308;
const ERR_SEC_MISSING_ENTITLEMENT: i32 = -34018;

/// How a `SecItem` call ended.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum KeychainStatus {
    Done,
    NotFound,
    Duplicate,
    /// The data protection keychain refused a process without the entitlement.
    MissingEntitlement,
    Error(SystemError),
}

/// An `OSStatus` from `SecItemAdd`, `SecItemUpdate`, `SecItemCopyMatching` or
/// `SecItemDelete`. The message names the backend and the code, never the item.
pub fn keychain_status(status: i32) -> KeychainStatus {
    match status {
        ERR_SEC_SUCCESS => KeychainStatus::Done,
        ERR_SEC_ITEM_NOT_FOUND => KeychainStatus::NotFound,
        ERR_SEC_DUPLICATE_ITEM => KeychainStatus::Duplicate,
        ERR_SEC_MISSING_ENTITLEMENT => KeychainStatus::MissingEntitlement,
        ERR_SEC_USER_CANCELED | ERR_SEC_AUTH_FAILED => KeychainStatus::Error(SystemError::Denied),
        ERR_SEC_INTERACTION_NOT_ALLOWED => {
            KeychainStatus::Error(SystemError::Unavailable("the keychain is locked".into()))
        }
        ERR_SEC_NOT_AVAILABLE => {
            KeychainStatus::Error(SystemError::Unavailable("no keychain is available".into()))
        }
        status => KeychainStatus::Error(SystemError::Failed(format!("Keychain error {status}"))),
    }
}

/// Where the share picker points when the app gives no anchor: at the pointer when it is over
/// the window's content, which is where the click that asked to share landed; else the middle
/// of the content's top edge. Window coordinates, origin top left.
pub fn share_anchor(pointer: (f64, f64), content: (f64, f64)) -> (f64, f64) {
    let (x, y) = pointer;
    let (width, height) = content;
    let inside =
        x.is_finite() && y.is_finite() && (0.0..=width).contains(&x) && (0.0..=height).contains(&y);
    if inside {
        (x, y)
    } else {
        ((width / 2.0).max(0.0), 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_bundle_needs_an_identifier_and_an_app_folder() {
        assert!(is_app_bundle(
            Some("com.example.notes"),
            "/Applications/Notes.app"
        ));
        assert!(is_app_bundle(
            Some("com.example.notes"),
            "/Applications/Notes.APP/"
        ));
        assert!(!is_app_bundle(None, "/Applications/Notes.app"));
        assert!(!is_app_bundle(Some("  "), "/Applications/Notes.app"));
        assert!(!is_app_bundle(
            Some("com.example.tool"),
            "/Users/me/project/target/debug"
        ));
        assert!(!is_app_bundle(Some("com.example.tool"), "/Users/me/.app"));
        assert!(!is_app_bundle(Some("com.example.tool"), ""));
        assert!(!is_app_bundle(Some("com.example.tool"), "/tmp/Notes.app.d"));
    }

    #[test]
    fn a_multibyte_name_before_the_extension_does_not_panic() {
        assert!(is_app_bundle(
            Some("com.example.x"),
            "/Applications/Café.app"
        ));
        assert!(!is_app_bundle(Some("com.example.x"), "/Applications/é"));
    }

    #[test]
    fn bundle_info_prefers_the_display_name_and_marketing_version() {
        let info = bundle_app_info(
            Some("com.example.notes"),
            Some("Notes"),
            Some("NotesApp"),
            Some("1.4.0"),
            Some("412"),
        )
        .unwrap();
        assert_eq!(info.id, "com.example.notes");
        assert_eq!(info.name, "Notes");
        assert_eq!(info.version, "1.4.0");
        assert_eq!(info.build.as_deref(), Some("412"));
    }

    #[test]
    fn bundle_info_falls_back_to_the_bundle_name_and_build() {
        let info = bundle_app_info(
            Some("com.example.notes"),
            Some(" "),
            Some("Notes"),
            None,
            Some("7"),
        )
        .unwrap();
        assert_eq!(info.name, "Notes");
        assert_eq!(info.version, "7");
        let bare =
            bundle_app_info(Some("com.example.notes"), None, Some("Notes"), None, None).unwrap();
        assert_eq!(bare.version, "0.0.0");
        assert_eq!(bare.build, None);
    }

    #[test]
    fn bundle_info_normalizes_underscores_in_the_identifier() {
        let info =
            bundle_app_info(Some("com.example.my_app"), None, Some("App"), None, None).unwrap();
        assert_eq!(info.id, "com.example.my-app");
    }

    #[test]
    fn bundle_info_is_none_without_a_valid_id_or_a_name() {
        assert_eq!(bundle_app_info(None, None, Some("Notes"), None, None), None);
        assert_eq!(
            bundle_app_info(Some("notes"), None, Some("Notes"), None, None),
            None
        );
        assert_eq!(
            bundle_app_info(Some("com.example.notes"), None, None, None, None),
            None
        );
        assert_eq!(
            bundle_app_info(
                Some("com.example.notes"),
                Some("Bad\u{7}"),
                None,
                None,
                None
            ),
            None
        );
    }

    #[test]
    fn os_version_drops_a_zero_patch() {
        assert_eq!(os_version(26, 1, 0), "26.1");
        assert_eq!(os_version(26, 1, 2), "26.1.2");
        assert_eq!(os_version(26, -1, -3), "26.0");
        assert_eq!(os_version(0, 1, 2), "");
    }

    #[test]
    fn every_authorization_status_maps() {
        assert_eq!(
            notification_permission(0),
            Some(NotificationPermission::NotDetermined)
        );
        assert_eq!(
            notification_permission(1),
            Some(NotificationPermission::Denied)
        );
        assert_eq!(
            notification_permission(2),
            Some(NotificationPermission::Granted)
        );
        assert_eq!(
            notification_permission(3),
            Some(NotificationPermission::Provisional)
        );
        assert_eq!(
            notification_permission(4),
            Some(NotificationPermission::Granted)
        );
        assert_eq!(notification_permission(5), None);
        assert_eq!(notification_permission(-1), None);
    }

    #[test]
    fn not_allowed_is_denied_only_in_the_user_notifications_domain() {
        assert_eq!(notification_error(true, 1), SystemError::Denied);
        assert_eq!(
            notification_error(false, 1),
            SystemError::Failed("UserNotifications error 1".into())
        );
        assert_eq!(
            notification_error(true, 1401),
            SystemError::Failed("UserNotifications error 1401".into())
        );
    }

    #[test]
    fn badge_label_is_digits_and_zero_clears() {
        assert_eq!(badge_label(None), None);
        assert_eq!(badge_label(Some(0)), None);
        assert_eq!(badge_label(Some(7)).as_deref(), Some("7"));
        assert_eq!(badge_label(Some(99_999)).as_deref(), Some("99999"));
    }

    #[test]
    fn attention_maps_to_appkit_request_types() {
        assert_eq!(attention_request(Attention::Critical), 0);
        assert_eq!(attention_request(Attention::Informational), 10);
    }

    #[test]
    fn every_app_service_status_maps() {
        assert_eq!(login_status(0), LoginItemStatus::Disabled);
        assert_eq!(login_status(1), LoginItemStatus::Enabled);
        assert_eq!(login_status(2), LoginItemStatus::RequiresApproval);
        assert_eq!(login_status(3), LoginItemStatus::Disabled);
        assert_eq!(login_status(9), LoginItemStatus::Disabled);
    }

    #[test]
    fn a_failed_register_that_still_needs_approval_is_not_an_error() {
        assert_eq!(
            login_change_error(true, 1, 2),
            Ok(LoginItemStatus::RequiresApproval)
        );
        assert_eq!(
            login_change_error(true, 12, 1),
            Ok(LoginItemStatus::Enabled)
        );
        assert_eq!(
            login_change_error(true, 12, 0),
            Ok(LoginItemStatus::Enabled)
        );
    }

    #[test]
    fn a_failed_unregister_of_nothing_is_disabled() {
        assert_eq!(
            login_change_error(false, 6, 1),
            Ok(LoginItemStatus::Disabled)
        );
        assert_eq!(
            login_change_error(false, 99, 0),
            Ok(LoginItemStatus::Disabled)
        );
        assert_eq!(
            login_change_error(false, 99, 3),
            Ok(LoginItemStatus::Disabled)
        );
    }

    #[test]
    fn service_management_errors_map() {
        assert_eq!(login_change_error(true, 11, 0), Err(SystemError::Denied));
        assert_eq!(login_change_error(true, 4, 0), Err(SystemError::Denied));
        assert!(matches!(
            login_change_error(true, 3, 0),
            Err(SystemError::Unavailable(_))
        ));
        assert!(matches!(
            login_change_error(false, 7, 1),
            Err(SystemError::Unavailable(_))
        ));
        assert_eq!(
            login_change_error(true, 2, 0),
            Err(SystemError::Failed("ServiceManagement error 2".into()))
        );
        assert_eq!(
            login_change_error(false, 12, 1),
            Err(SystemError::Failed("ServiceManagement error 12".into()))
        );
    }

    #[test]
    fn keychain_statuses_map() {
        assert_eq!(keychain_status(0), KeychainStatus::Done);
        assert_eq!(keychain_status(-25300), KeychainStatus::NotFound);
        assert_eq!(keychain_status(-25299), KeychainStatus::Duplicate);
        assert_eq!(keychain_status(-34018), KeychainStatus::MissingEntitlement);
        assert_eq!(
            keychain_status(-128),
            KeychainStatus::Error(SystemError::Denied)
        );
        assert_eq!(
            keychain_status(-25293),
            KeychainStatus::Error(SystemError::Denied)
        );
        assert!(matches!(
            keychain_status(-25308),
            KeychainStatus::Error(SystemError::Unavailable(_))
        ));
        assert!(matches!(
            keychain_status(-25291),
            KeychainStatus::Error(SystemError::Unavailable(_))
        ));
        assert_eq!(
            keychain_status(-50),
            KeychainStatus::Error(SystemError::Failed("Keychain error -50".into()))
        );
    }

    #[test]
    fn the_share_anchor_follows_the_pointer_inside_the_window() {
        assert_eq!(share_anchor((120.0, 40.0), (800.0, 600.0)), (120.0, 40.0));
        assert_eq!(share_anchor((0.0, 0.0), (800.0, 600.0)), (0.0, 0.0));
    }

    #[test]
    fn the_share_anchor_is_the_top_middle_otherwise() {
        assert_eq!(share_anchor((-5.0, 40.0), (800.0, 600.0)), (400.0, 0.0));
        assert_eq!(share_anchor((120.0, 900.0), (800.0, 600.0)), (400.0, 0.0));
        assert_eq!(share_anchor((f64::NAN, 1.0), (800.0, 600.0)), (400.0, 0.0));
        assert_eq!(share_anchor((1.0, 1.0), (-10.0, 600.0)), (0.0, 0.0));
    }
}
