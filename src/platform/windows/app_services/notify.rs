//! Notifications through the Windows App SDK's `AppNotificationManager`, which works without a
//! package: `Register` records the app's identity for the current user on first use.
//!
//! A click on a notification while the app runs brings its front window forward. A click after
//! the app quit starts it again with `----AppNotificationActivated:` on its command line (an
//! MSIX package declares that through its toast activator), and the app opens as it always
//! does; which notification was clicked is not reported.

use std::sync::{Mutex, OnceLock, PoisonError};

use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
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

/// Wakes the UI thread when a notification is clicked; `NotificationInvoked` runs on a thread
/// of the Windows App SDK's.
static CLICKS: OnceLock<UnboundedSender<()>> = OnceLock::new();

/// Starts the UI-thread task that brings the front window forward on each click.
fn listen_for_clicks(cx: &App) {
    CLICKS.get_or_init(|| {
        let (clicks, mut clicked) = unbounded();
        cx.spawn(async move |cx| {
            while clicked.next().await.is_some() {
                cx.update(bring_forward);
            }
        })
        .detach();
        clicks
    });
}

fn bring_forward(cx: &mut App) {
    let front = cx
        .active_window()
        .or_else(|| cx.window_stack().and_then(|stack| stack.first().copied()))
        .or_else(|| cx.windows().first().copied());
    if let Some(window) = front {
        let _ = window.update(cx, |_, window, _| window.activate_window());
    }
}

fn winrt_error(context: &str) -> impl FnOnce(winui::windows_core::Error) -> SystemError + '_ {
    move |error| os_error(context, error.code().0)
}

/// The default manager, registered for this process. `NotificationInvoked` gets a handler
/// first: an unpackaged app must have one before `Register`, or a click starts a second
/// instance.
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
            .NotificationInvoked(|_, _| {
                if let Some(clicks) = CLICKS.get() {
                    let _ = clicks.unbounded_send(());
                }
            })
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
    listen_for_clicks(cx);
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
            .RemoveByTagAndGroupAsync(id.as_str(), NOTIFICATION_GROUP)
            .and_then(|removal| removal.join())
            .map_err(winrt_error(
                "AppNotificationManager.RemoveByTagAndGroupAsync",
            ))
    })
}
