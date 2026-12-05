//! `native_gpui::system` on iOS: the decisions that need no UIKit, kept apart so their tests run
//! on any host.

#![cfg_attr(not(target_os = "ios"), allow(dead_code))]

use crate::core::system::{
    AppInfo, DeviceKind, NotificationPermission, SECRET_MAX_BYTES, ShareOutcome, SystemError,
    normalize_os_app_id,
};

/// `UNAuthorizationStatus` values.
pub(crate) const STATUS_NOT_DETERMINED: isize = 0;
pub(crate) const STATUS_DENIED: isize = 1;
pub(crate) const STATUS_AUTHORIZED: isize = 2;
pub(crate) const STATUS_PROVISIONAL: isize = 3;
pub(crate) const STATUS_EPHEMERAL: isize = 4;

/// `UNNotificationSetting.enabled`.
pub(crate) const SETTING_ENABLED: isize = 2;

/// `UNErrorCodeNotificationsNotAllowed`.
pub(crate) const NOTIFICATIONS_NOT_ALLOWED: isize = 1;

/// `UIUserInterfaceIdiom` values.
pub(crate) const IDIOM_PAD: isize = 1;
pub(crate) const IDIOM_MAC: isize = 5;

/// Security framework results.
pub(crate) const ERR_SEC_SUCCESS: i32 = 0;
pub(crate) const ERR_SEC_USER_CANCELED: i32 = -128;
pub(crate) const ERR_SEC_DUPLICATE_ITEM: i32 = -25299;
pub(crate) const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
pub(crate) const ERR_SEC_INTERACTION_NOT_ALLOWED: i32 = -25308;
pub(crate) const ERR_SEC_MISSING_ENTITLEMENT: i32 = -34018;

/// What a notification center's authorization status means here. `None` for a status this
/// build does not know.
pub(crate) fn permission(status: isize) -> Option<NotificationPermission> {
    match status {
        STATUS_NOT_DETERMINED => Some(NotificationPermission::NotDetermined),
        STATUS_DENIED => Some(NotificationPermission::Denied),
        STATUS_AUTHORIZED | STATUS_EPHEMERAL => Some(NotificationPermission::Granted),
        STATUS_PROVISIONAL => Some(NotificationPermission::Provisional),
        _ => None,
    }
}

/// Whether a posted notification reaches the user: granted, provisionally (quietly, in
/// Notification Center) or for an App Clip's ephemeral session. A status not yet decided
/// would post into nothing.
pub(crate) fn may_post(status: isize) -> bool {
    matches!(
        status,
        STATUS_AUTHORIZED | STATUS_PROVISIONAL | STATUS_EPHEMERAL
    )
}

/// Whether the app icon may show a badge: the app may notify and the user left badges on.
pub(crate) fn may_badge(status: isize, badge_setting: isize) -> bool {
    may_post(status) && badge_setting == SETTING_ENABLED
}

/// Whether the badge may change to `count`: clearing always may, since it shows nothing; a
/// count needs [`may_badge`].
pub(crate) fn may_set_badge(count: Option<u32>, status: isize, badge_setting: isize) -> bool {
    count.is_none() || may_badge(status, badge_setting)
}

/// The count `setBadgeCount:` takes: `0` clears the badge.
pub(crate) fn badge_count(count: Option<u32>) -> isize {
    count.map_or(0, |count| isize::try_from(count).unwrap_or(isize::MAX))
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

/// The share sheet's answer to one call of its completion handler, or `None` while it is still
/// up: cancelling inside an activity, such as closing Mail's compose sheet, returns to the
/// share sheet with that activity named and nothing completed.
pub(crate) fn share_answer(completed: bool, activity_named: bool) -> Option<ShareOutcome> {
    if completed {
        Some(ShareOutcome::Shared)
    } else if activity_named {
        None
    } else {
        Some(ShareOutcome::Cancelled)
    }
}

pub(crate) fn device_kind(idiom: isize) -> DeviceKind {
    match idiom {
        IDIOM_PAD => DeviceKind::Tablet,
        IDIOM_MAC => DeviceKind::Desktop,
        _ => DeviceKind::Phone,
    }
}

/// `26.1`, or `26.1.2` when there is a patch level.
pub(crate) fn os_version(major: isize, minor: isize, patch: isize) -> String {
    if major <= 0 {
        String::new()
    } else if patch > 0 {
        format!("{major}.{minor}.{patch}")
    } else {
        format!("{major}.{minor}")
    }
}

/// What the main bundle's Info.plist says about the app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BundleFields {
    pub id: Option<String>,
    pub display_name: Option<String>,
    pub name: Option<String>,
    pub executable: Option<String>,
    pub short_version: Option<String>,
    pub version: Option<String>,
}

/// The app's identity from its bundle: `None` without a valid bundle identifier. The name is
/// the first of `CFBundleDisplayName`, `CFBundleName` and `CFBundleExecutable` that is set; the
/// version is `CFBundleShortVersionString`, and `CFBundleVersion` is the build when it differs.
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
    let version = set(fields.short_version)
        .or_else(|| build.clone())
        .unwrap_or_else(|| "0.0.0".to_owned());
    let build = build.filter(|build| *build != version);
    let info = AppInfo {
        id,
        name,
        version,
        build,
    };
    info.validate().is_ok().then_some(info)
}

/// What a Keychain call's status means when it is not success, or one the caller handles
/// itself (not found, duplicate). Messages name the Keychain and the code, never the item.
pub(crate) fn keychain_error(status: i32) -> SystemError {
    match status {
        ERR_SEC_INTERACTION_NOT_ALLOWED => {
            SystemError::Unavailable("the Keychain, until the device is first unlocked".into())
        }
        ERR_SEC_MISSING_ENTITLEMENT => {
            SystemError::Unavailable("a Keychain entitlement; sign the app".into())
        }
        ERR_SEC_USER_CANCELED => SystemError::Denied,
        status => SystemError::Failed(format!("the Keychain failed (OSStatus {status})")),
    }
}

/// A stored secret larger than this crate writes came from elsewhere and is not handed out.
pub(crate) fn stored_secret_fits(len: usize) -> bool {
    len <= SECRET_MAX_BYTES
}

/// `UIApplication.idleTimerDisabled` shared by every live keep-awake guard: the first guard
/// turns the idle timer off, the last one dropped puts back what was there before the first.
#[derive(Debug, Default)]
pub(crate) struct IdleTimer {
    holders: usize,
    before: bool,
}

impl IdleTimer {
    /// A guard is made; `disabled` is the flag as it is now. Answers the value to set, if any.
    pub(crate) fn acquire(&mut self, disabled: bool) -> Option<bool> {
        self.holders += 1;
        if self.holders == 1 {
            self.before = disabled;
            (!disabled).then_some(true)
        } else {
            None
        }
    }

    /// A guard is dropped. Answers the value to set, if any.
    pub(crate) fn release(&mut self) -> Option<bool> {
        match self.holders {
            0 => None,
            1 => {
                self.holders = 0;
                (!self.before).then_some(false)
            }
            _ => {
                self.holders -= 1;
                None
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn holders(&self) -> usize {
        self.holders
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_known_authorization_status_maps_to_a_permission() {
        assert_eq!(
            permission(STATUS_NOT_DETERMINED),
            Some(NotificationPermission::NotDetermined)
        );
        assert_eq!(
            permission(STATUS_DENIED),
            Some(NotificationPermission::Denied)
        );
        assert_eq!(
            permission(STATUS_AUTHORIZED),
            Some(NotificationPermission::Granted)
        );
        assert_eq!(
            permission(STATUS_PROVISIONAL),
            Some(NotificationPermission::Provisional)
        );
        assert_eq!(
            permission(STATUS_EPHEMERAL),
            Some(NotificationPermission::Granted)
        );
    }

    #[test]
    fn an_unknown_authorization_status_maps_to_none() {
        assert_eq!(permission(5), None);
        assert_eq!(permission(-1), None);
    }

    #[test]
    fn posting_needs_a_decided_yes() {
        assert!(may_post(STATUS_AUTHORIZED));
        assert!(may_post(STATUS_PROVISIONAL));
        assert!(may_post(STATUS_EPHEMERAL));
        assert!(!may_post(STATUS_NOT_DETERMINED));
        assert!(!may_post(STATUS_DENIED));
        assert!(!may_post(42));
    }

    #[test]
    fn a_badge_needs_permission_and_the_badge_setting_on() {
        assert!(may_badge(STATUS_AUTHORIZED, SETTING_ENABLED));
        assert!(may_badge(STATUS_PROVISIONAL, SETTING_ENABLED));
        assert!(!may_badge(STATUS_AUTHORIZED, 1), "badges turned off");
        assert!(!may_badge(STATUS_AUTHORIZED, 0), "badges never asked for");
        assert!(!may_badge(STATUS_DENIED, SETTING_ENABLED));
        assert!(!may_badge(STATUS_NOT_DETERMINED, SETTING_ENABLED));
    }

    #[test]
    fn clearing_the_badge_needs_no_permission() {
        assert!(may_set_badge(None, STATUS_DENIED, 0));
        assert!(may_set_badge(None, STATUS_NOT_DETERMINED, 0));
    }

    #[test]
    fn showing_a_count_needs_badge_permission() {
        assert!(may_set_badge(Some(3), STATUS_AUTHORIZED, SETTING_ENABLED));
        assert!(!may_set_badge(Some(3), STATUS_DENIED, SETTING_ENABLED));
        assert!(!may_set_badge(Some(3), STATUS_AUTHORIZED, 1));
    }

    #[test]
    fn no_badge_count_clears_with_zero() {
        assert_eq!(badge_count(None), 0);
        assert_eq!(badge_count(Some(7)), 7);
        assert_eq!(badge_count(Some(99_999)), 99_999);
    }

    #[test]
    fn notifications_not_allowed_is_denied() {
        assert_eq!(
            notification_error(true, NOTIFICATIONS_NOT_ALLOWED),
            SystemError::Denied
        );
    }

    #[test]
    fn other_notification_errors_fail_with_only_their_code() {
        assert_eq!(
            notification_error(true, 1401),
            SystemError::Failed("the notification center refused it (code 1401)".into())
        );
        assert_eq!(
            notification_error(false, NOTIFICATIONS_NOT_ALLOWED),
            SystemError::Failed("the notification center failed (code 1)".into())
        );
    }

    #[test]
    fn a_completed_activity_is_shared() {
        assert_eq!(share_answer(true, true), Some(ShareOutcome::Shared));
        assert_eq!(share_answer(true, false), Some(ShareOutcome::Shared));
    }

    #[test]
    fn a_dismissed_sheet_is_cancelled() {
        assert_eq!(share_answer(false, false), Some(ShareOutcome::Cancelled));
    }

    #[test]
    fn a_cancelled_activity_leaves_the_sheet_waiting() {
        assert_eq!(share_answer(false, true), None);
    }

    #[test]
    fn an_ipad_is_a_tablet_and_a_mac_a_desktop() {
        assert_eq!(device_kind(IDIOM_PAD), DeviceKind::Tablet);
        assert_eq!(device_kind(IDIOM_MAC), DeviceKind::Desktop);
    }

    #[test]
    fn every_other_idiom_is_a_phone() {
        for idiom in [-1, 0, 2, 3, 6, 99] {
            assert_eq!(device_kind(idiom), DeviceKind::Phone, "{idiom}");
        }
    }

    #[test]
    fn os_version_drops_a_zero_patch() {
        assert_eq!(os_version(26, 0, 0), "26.0");
        assert_eq!(os_version(26, 1, 2), "26.1.2");
    }

    #[test]
    fn os_version_is_empty_when_unknown() {
        assert_eq!(os_version(0, 0, 0), "");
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
    fn the_name_falls_back_through_bundle_name_executable_and_id() {
        let fields = BundleFields {
            display_name: Some(" ".into()),
            ..fields()
        };
        assert_eq!(bundle_app_info(fields.clone()).unwrap().name, "NotesApp");
        let fields = BundleFields {
            name: None,
            ..fields
        };
        assert_eq!(bundle_app_info(fields.clone()).unwrap().name, "notes");
        let fields = BundleFields {
            executable: None,
            ..fields
        };
        assert_eq!(bundle_app_info(fields).unwrap().name, "notes");
    }

    #[test]
    fn the_build_is_the_version_without_a_short_version() {
        let fields = BundleFields {
            short_version: None,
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
    fn a_name_with_a_control_character_has_no_info() {
        let fields = BundleFields {
            display_name: Some("No\u{7}tes".into()),
            ..fields()
        };
        assert_eq!(bundle_app_info(fields), None);
    }

    #[test]
    fn a_locked_keychain_is_unavailable() {
        assert!(matches!(
            keychain_error(ERR_SEC_INTERACTION_NOT_ALLOWED),
            SystemError::Unavailable(_)
        ));
    }

    #[test]
    fn a_missing_entitlement_is_unavailable() {
        assert!(matches!(
            keychain_error(ERR_SEC_MISSING_ENTITLEMENT),
            SystemError::Unavailable(_)
        ));
    }

    #[test]
    fn a_cancelled_keychain_prompt_is_denied() {
        assert_eq!(keychain_error(ERR_SEC_USER_CANCELED), SystemError::Denied);
    }

    #[test]
    fn other_keychain_errors_fail_with_their_status() {
        assert_eq!(
            keychain_error(-50),
            SystemError::Failed("the Keychain failed (OSStatus -50)".into())
        );
    }

    #[test]
    fn a_stored_secret_over_the_limit_is_refused() {
        assert!(stored_secret_fits(0));
        assert!(stored_secret_fits(SECRET_MAX_BYTES));
        assert!(!stored_secret_fits(SECRET_MAX_BYTES + 1));
    }

    #[test]
    fn the_first_guard_disables_the_idle_timer() {
        let mut idle = IdleTimer::default();
        assert_eq!(idle.acquire(false), Some(true));
        assert_eq!(idle.holders(), 1);
    }

    #[test]
    fn only_the_last_guard_dropped_enables_the_idle_timer() {
        let mut idle = IdleTimer::default();
        assert_eq!(idle.acquire(false), Some(true));
        assert_eq!(idle.acquire(true), None);
        assert_eq!(idle.acquire(true), None);
        assert_eq!(idle.release(), None);
        assert_eq!(idle.release(), None);
        assert_eq!(idle.release(), Some(false));
        assert_eq!(idle.holders(), 0);
    }

    #[test]
    fn an_idle_timer_the_app_had_disabled_stays_disabled() {
        let mut idle = IdleTimer::default();
        assert_eq!(idle.acquire(true), None);
        assert_eq!(idle.release(), None);
    }

    #[test]
    fn a_release_without_a_guard_changes_nothing() {
        let mut idle = IdleTimer::default();
        assert_eq!(idle.release(), None);
        assert_eq!(idle.holders(), 0);
    }

    #[test]
    fn guards_after_a_full_release_start_over() {
        let mut idle = IdleTimer::default();
        idle.acquire(true);
        idle.release();
        assert_eq!(idle.acquire(false), Some(true));
        assert_eq!(idle.release(), Some(false));
    }
}
