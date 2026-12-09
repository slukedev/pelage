//! Local notifications and the app badge through `UNUserNotificationCenter`. Every call into the
//! center is made from the main thread; its completion handlers only send down a channel.

use std::cell::Cell;

use block2::RcBlock;
use futures_channel::oneshot;
use gpui::{App, Task};
use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2_foundation::{MainThreadMarker, NSDictionary, NSURL};
use objc2_ui_kit::{UIApplication, UIApplicationOpenNotificationSettingsURLString};
use objc2_user_notifications::UNUserNotificationCenter;

use crate::core::system::{
    NotificationId, NotificationPermission, PreparedNotification, SystemError,
};
use crate::platform::apple::app_services::notifications::{
    error_completion, permission as current_permission, post, present_in_foreground,
    request_permission as ask, settings, withdraw as remove, withdraw_all as remove_all,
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

pub(super) fn withdraw_all() -> Result<(), SystemError> {
    remove_all(&center());
    Ok(())
}

/// Sets the delegate that reports clicks; the launch callback is early enough for the click
/// that launched the app.
pub(super) fn listen() {
    let _ = center();
}

/// The app's page in Settings, where its notifications are turned on or off.
pub(super) fn open_settings(cx: &App) -> Task<Result<(), SystemError>> {
    let Some(mtm) = MainThreadMarker::new() else {
        return Task::ready(Err(SystemError::Failed(
            "called off the main thread".into(),
        )));
    };
    // SAFETY: UIKit's constant, valid for the process.
    let link = unsafe { UIApplicationOpenNotificationSettingsURLString };
    let Some(url) = NSURL::URLWithString(link) else {
        return Task::ready(Err(SystemError::Unavailable("Settings".into())));
    };
    let (sender, receiver) = oneshot::channel();
    let sender = Cell::new(Some(sender));
    let done = RcBlock::new(move |opened: Bool| {
        if let Some(sender) = sender.take() {
            let _ = sender.send(opened.as_bool());
        }
    });
    let options = NSDictionary::new();
    // SAFETY: an empty options dictionary and a completion block taking the BOOL UIKit passes.
    unsafe {
        UIApplication::sharedApplication(mtm).openURL_options_completionHandler(
            &url,
            &options,
            Some(&done),
        );
    }
    cx.spawn(async move |_| match receiver.await {
        Ok(true) => Ok(()),
        _ => Err(SystemError::Unavailable("Settings".into())),
    })
}
