//! Notifications through `UNUserNotificationCenter`, which needs the app bundle. Its
//! completion handlers only send on a channel the returned task waits on.

use gpui::{App, Task, Window};
use objc2::rc::Retained;
use objc2_user_notifications::UNUserNotificationCenter;

use super::require_app_bundle;
use crate::core::system::{
    NotificationId, NotificationPermission, PreparedNotification, SystemError,
};
use crate::platform::apple::app_services::notifications::{
    permission, post, present_in_foreground, request_permission, withdraw,
};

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
