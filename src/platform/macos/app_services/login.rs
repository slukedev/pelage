//! Launch at login through `SMAppService.mainAppService`, off the main thread: each call is a
//! round trip to the system's login items service.

use gpui::{App, Task, Window};
use objc2_service_management::SMAppService;

use super::{require_app_bundle, rules};
use crate::core::system::{LoginItemStatus, SystemError};

/// The app's login item as System Settings shows it. Without an app bundle there is no login
/// item to ask about.
pub(crate) fn launch_at_login(cx: &App) -> Task<Result<LoginItemStatus, SystemError>> {
    if let Err(error) = require_app_bundle() {
        return Task::ready(Err(error));
    }
    cx.background_executor().spawn(async move {
        // SAFETY: neither call takes an argument; `SMAppService` is not bound to a thread.
        let status = unsafe { SMAppService::mainAppService().status() };
        Ok(rules::login_status(status.0))
    })
}

/// Registers or unregisters the app. Registering can leave it
/// [`LoginItemStatus::RequiresApproval`] until the user allows it under Login Items in System
/// Settings; the system tells the user, and the app may point them there.
pub(crate) fn set_launch_at_login(
    enabled: bool,
    _: &Window,
    cx: &App,
) -> Task<Result<LoginItemStatus, SystemError>> {
    if let Err(error) = require_app_bundle() {
        return Task::ready(Err(error));
    }
    cx.background_executor().spawn(async move {
        // SAFETY: none of these calls takes an argument; `SMAppService` is not bound to a
        // thread.
        let (changed, status) = unsafe {
            let service = SMAppService::mainAppService();
            let changed = if enabled {
                service.registerAndReturnError()
            } else {
                service.unregisterAndReturnError()
            };
            (changed, service.status().0)
        };
        match changed {
            Ok(()) => Ok(rules::login_status(status)),
            Err(error) => rules::login_change_error(enabled, error.code(), status),
        }
    })
}
