//! The macOS app services' decisions that need no AppKit: how OS answers and error codes map to
//! this crate's types. Kept apart so their tests can run on any host. What macOS shares with iOS
//! is in `platform::apple::app_services::rules`.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use crate::core::system::{Attention, LoginItemStatus, SystemError};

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
