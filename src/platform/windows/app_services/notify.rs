//! Notifications through the Windows App SDK's `AppNotificationManager`, which works without a
//! package: `Register` records the app's identity for the current user on first use.

use std::sync::{Mutex, PoisonError};

use gpui::{App, Task};
use winui::bindings::{AppNotification, AppNotificationManager};

use super::os_error;
use crate::core::system::{
    NotificationId, NotificationPermission, PreparedNotification, SystemError,
};
use crate::platform::windows::app_services_rules::{
    NOTIFICATION_GROUP, notification_permission, toast_xml,
};
use crate::platform::windows::runtime;

struct Registration {
    handler: bool,
    registered: bool,
}

static REGISTRATION: Mutex<Registration> = Mutex::new(Registration {
    handler: false,
    registered: false,
});

fn winrt_error(context: &str) -> impl FnOnce(winui::windows_core::Error) -> SystemError + '_ {
    move |error| os_error(context, error.code().0)
}

/// The default manager, registered for this process. `NotificationInvoked` gets a handler
/// first: an unpackaged app must have one before `Register`, and a click on a notification
/// then brings nothing up but is not lost to a second instance.
fn manager() -> Result<AppNotificationManager, SystemError> {
    if !AppNotificationManager::IsSupported()
        .map_err(winrt_error("AppNotificationManager.IsSupported"))?
    {
        return Err(SystemError::Unavailable(
            "app notifications for this process; Windows does not send them to an elevated app"
                .to_owned(),
        ));
    }
    let manager =
        AppNotificationManager::Default().map_err(winrt_error("AppNotificationManager.Default"))?;
    let mut registration = REGISTRATION.lock().unwrap_or_else(PoisonError::into_inner);
    if !registration.handler {
        let revoker = manager
            .NotificationInvoked(|_, _| {})
            .map_err(winrt_error("AppNotificationManager.NotificationInvoked"))?;
        // The handler stays for the life of the process; revoking it would undo `Register`.
        std::mem::forget(revoker);
        registration.handler = true;
    }
    if !registration.registered {
        manager
            .Register()
            .map_err(winrt_error("AppNotificationManager.Register"))?;
        registration.registered = true;
    }
    Ok(manager)
}

fn current_permission(
    manager: &AppNotificationManager,
) -> Result<NotificationPermission, SystemError> {
    let setting = manager
        .Setting()
        .map_err(winrt_error("AppNotificationManager.Setting"))?;
    notification_permission(setting.0)
}

/// Starts the Windows App Runtime on the UI thread if no control has yet, then runs `work` with
/// the registered manager on the background executor.
fn with_manager<T, F>(cx: &App, work: F) -> Task<Result<T, SystemError>>
where
    T: Send + 'static,
    F: FnOnce(&AppNotificationManager) -> Result<T, SystemError> + Send + 'static,
{
    let background = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        if !cx.update(runtime::ensure) {
            return Err(SystemError::Unavailable(
                "the Windows App Runtime 2.7; install it with the app (docs/windows.md)".to_owned(),
            ));
        }
        background.spawn(async move { work(&manager()?) }).await
    })
}

pub(super) fn permission(cx: &App) -> Task<Result<NotificationPermission, SystemError>> {
    with_manager(cx, current_permission)
}

pub(super) fn post(notification: PreparedNotification, cx: &App) -> Task<Result<(), SystemError>> {
    with_manager(cx, move |manager| {
        if current_permission(manager)? != NotificationPermission::Granted {
            return Err(SystemError::Denied);
        }
        let payload = toast_xml(
            notification.title(),
            notification.subtitle(),
            notification.body(),
            notification.sound(),
        );
        let toast =
            AppNotification::CreateInstance(&payload).map_err(winrt_error("AppNotification"))?;
        toast
            .SetTag(notification.id().as_str())
            .map_err(winrt_error("AppNotification.Tag"))?;
        toast
            .SetGroup(NOTIFICATION_GROUP)
            .map_err(winrt_error("AppNotification.Group"))?;
        manager
            .Show(&toast)
            .map_err(winrt_error("AppNotificationManager.Show"))
    })
}

pub(super) fn withdraw(id: NotificationId, cx: &App) -> Task<Result<(), SystemError>> {
    with_manager(cx, move |manager| {
        manager
            .RemoveByTagAsync(id.as_str())
            .and_then(|removal| removal.join())
            .map_err(winrt_error("AppNotificationManager.RemoveByTagAsync"))
    })
}
