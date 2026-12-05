//! Local notifications and the app badge through `UNUserNotificationCenter`. Every call into the
//! center is made from the main thread; its completion handlers only send down a channel.

use gpui::{App, Task};
use objc2::rc::Retained;
use objc2_user_notifications::UNUserNotificationCenter;

use crate::core::system::{
    NotificationId, NotificationPermission, PreparedNotification, SystemError,
};
use crate::platform::apple::app_services::notifications::{
    error_completion, permission as current_permission, post, present_in_foreground,
    request_permission as ask, settings, withdraw as remove,
};
use crate::platform::ios::app_services_rules::{badge_count, may_post, may_set_badge};

/// The app's notification center, showing notifications while the app is in front unless the
/// app set its own delegate.
fn center() -> Retained<UNUserNotificationCenter> {
    let center = UNUserNotificationCenter::currentNotificationCenter();
    present_in_foreground(&center);
    center
}

pub(super) fn permission(cx: &App) -> Task<Result<NotificationPermission, SystemError>> {
    let permission = current_permission(&center());
    cx.spawn(async move |_| permission.await)
}

pub(super) fn request_permission(cx: &App) -> Task<Result<NotificationPermission, SystemError>> {
    let answer = ask(&center());
    cx.spawn(async move |_| answer.await)
}

/// [`SystemError::Denied`] until the user allows notifications; provisional is enough.
pub(super) fn notify(
    notification: PreparedNotification,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    let settings = settings(&center());
    cx.spawn(async move |_| {
        if !may_post(settings.await?.status) {
            return Err(SystemError::Denied);
        }
        let posted = post(&center(), &notification);
        posted.await
    })
}

pub(super) fn withdraw(id: &NotificationId) -> Result<(), SystemError> {
    remove(&center(), id);
    Ok(())
}

pub(super) fn set_badge(count: Option<u32>, cx: &App) -> Task<Result<(), SystemError>> {
    let settings = settings(&center());
    cx.spawn(async move |_| {
        let settings = settings.await?;
        if !may_set_badge(count, settings.status, settings.badge) {
            return Err(SystemError::Denied);
        }
        let (block, done) = error_completion();
        center().setBadgeCount_withCompletionHandler(badge_count(count), Some(&block));
        drop(block);
        done.await
    })
}
