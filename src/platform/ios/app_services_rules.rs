//! `native_gpui::system` on iOS: the decisions that need no UIKit, kept apart so their tests run
//! on any host. What iOS shares with macOS is in `platform::apple::app_services::rules`.

#![cfg_attr(not(target_os = "ios"), allow(dead_code))]

use crate::core::system::{DeviceKind, ShareOutcome};
use crate::platform::apple::app_services::rules::{
    STATUS_AUTHORIZED, STATUS_EPHEMERAL, STATUS_PROVISIONAL,
};

/// `UIUserInterfaceIdiom` values.
pub(crate) const IDIOM_PAD: isize = 1;
pub(crate) const IDIOM_MAC: isize = 5;

/// `UNNotificationSetting.enabled`.
pub(crate) const SETTING_ENABLED: isize = 2;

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
    use crate::platform::apple::app_services::rules::{STATUS_DENIED, STATUS_NOT_DETERMINED};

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
