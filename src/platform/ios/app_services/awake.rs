//! Keep awake through `UIApplication.idleTimerDisabled`, one flag for the whole app shared by
//! every live guard.

use std::cell::RefCell;

use objc2_foundation::MainThreadMarker;
use objc2_ui_kit::UIApplication;

use crate::core::system::SystemError;
use crate::platform::ios::app_services_rules::IdleTimer;
use crate::system::AwakeToken;

thread_local! {
    static IDLE: RefCell<IdleTimer> = RefCell::new(IdleTimer::default());
}

/// Holds the idle timer off while it lives. `!Send`: made and dropped on the main thread.
struct IdleGuard {
    mtm: MainThreadMarker,
}

pub(super) fn keep_awake() -> Result<AwakeToken, SystemError> {
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| SystemError::Failed("keep awake runs on the main thread".into()))?;
    let app = UIApplication::sharedApplication(mtm);
    let set = IDLE.with_borrow_mut(|idle| idle.acquire(app.isIdleTimerDisabled()));
    if let Some(disabled) = set {
        app.setIdleTimerDisabled(disabled);
    }
    Ok(Box::new(IdleGuard { mtm }))
}

impl Drop for IdleGuard {
    fn drop(&mut self) {
        // At thread exit the count may already be gone; then so is the app.
        let set = IDLE
            .try_with(|idle| {
                idle.try_borrow_mut()
                    .ok()
                    .and_then(|mut idle| idle.release())
            })
            .ok()
            .flatten();
        if let Some(disabled) = set {
            UIApplication::sharedApplication(self.mtm).setIdleTimerDisabled(disabled);
        }
    }
}
