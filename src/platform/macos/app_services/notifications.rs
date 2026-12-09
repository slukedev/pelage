//! Notifications through `UNUserNotificationCenter`, which needs the app bundle. Its
//! completion handlers only send on a channel the returned task waits on.

use gpui::{App, Task, Window};
use objc2::rc::Retained;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSString, NSURL};
use objc2_user_notifications::UNUserNotificationCenter;

use super::require_app_bundle;
use crate::core::system::{
    NotificationId, NotificationPermission, PreparedNotification, SystemError,
};
use crate::platform::apple::app_services::notifications::{
    permission, post, present_in_foreground, request_permission, withdraw, withdraw_all,
};
use crate::platform::apple::app_services::rules::notification_settings_url;

/// The app's notification center. Checks for the app bundle first: without one the center
/// raises an Objective-C exception, which aborts the process.
fn center() -> Result<Retained<UNUserNotificationCenter>, SystemError> {
    require_app_bundle()?;
    let center = UNUserNotificationCenter::currentNotificationCenter();
    present_in_foreground(&center);
    Ok(center)
}

pub(crate) fn notification_permission(
    cx: &App,
) -> Task<Result<NotificationPermission, SystemError>> {
    match center() {
        Ok(center) => cx.background_executor().spawn(permission(&center)),
        Err(error) => Task::ready(Err(error)),
    }
}

pub(crate) fn request_notification_permission(
    _: &Window,
    cx: &App,
) -> Task<Result<NotificationPermission, SystemError>> {
    match center() {
        Ok(center) => cx.background_executor().spawn(request_permission(&center)),
        Err(error) => Task::ready(Err(error)),
    }
}

/// [`SystemError::Denied`] when the user has not allowed notifications.
pub(crate) fn notify(
    notification: PreparedNotification,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    match center() {
        Ok(center) => cx.background_executor().spawn(post(&center, &notification)),
        Err(error) => Task::ready(Err(error)),
    }
}

pub(crate) fn withdraw_notification(id: NotificationId, _: &App) -> Task<Result<(), SystemError>> {
    Task::ready(center().map(|center| withdraw(&center, &id)))
}

pub(crate) fn withdraw_all_notifications(_: &App) -> Task<Result<(), SystemError>> {
    Task::ready(center().map(|center| withdraw_all(&center)))
}

/// The app's page under Notifications in System Settings.
pub(crate) fn open_notification_settings(_: &Window, _: &App) -> Task<Result<(), SystemError>> {
    let opened = require_app_bundle().and_then(|()| {
        let id = crate::system::app_info().id;
        let url = NSURL::URLWithString(&NSString::from_str(&notification_settings_url(&id)))
            .ok_or_else(|| SystemError::Failed("the System Settings link is not valid".into()))?;
        if NSWorkspace::sharedWorkspace().openURL(&url) {
            Ok(())
        } else {
            Err(SystemError::Unavailable("System Settings".into()))
        }
    });
    Task::ready(opened)
}

/// Sets the delegate that reports clicks. Without a bundle there is no notification center,
/// and so nothing to click.
pub(crate) fn listen_for_activations(_: &App) {
    let _ = center();
}
