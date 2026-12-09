//! Notifications through the Windows App SDK's `AppNotificationManager`, which works without a
//! package: `Register` records the app's identity for the current user on first use.
//!
//! A click on a notification or one of its buttons while the app runs brings its front window
//! forward and is reported to `on_activation`. A click after the app quit starts it again with
//! `----AppNotificationActivated:` on its command line (an MSIX package declares that through
//! its toast activator); `AppInstance.GetActivatedEventArgs` then names the click, which
//! [`report_launch`] reports once the app listens. What a click reports, its `Argument` and
//! the reply field's text, comes from another process and is parsed as untrusted.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{App, Task};
use winui::bindings::{
    AppInstance, AppNotification, AppNotificationActivatedEventArgs, AppNotificationManager,
    ExtendedActivationKind,
};
use winui::windows_core::{HSTRING, Interface};

use super::os_error;
use crate::core::system::{
    Activation, NotificationId, NotificationPermission, PreparedNotification, SystemError,
    bring_forward, deliver_activation,
};
use crate::platform::windows::activation_rules::{REPLY_INPUT, parse_toast_argument, toast_extras};
use crate::platform::windows::app_services_rules::{
    NOTIFICATION_GROUP, notification_permission, toast_payload,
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

/// Reports a click to the app: the notification, the button and any reply text, each checked.
fn report(args: &AppNotificationActivatedEventArgs) {
    let Ok(argument) = args.Argument() else {
        return;
    };
    let reply = args
        .UserInput()
        .and_then(|input| input.Lookup(&HSTRING::from(REPLY_INPUT)))
        .ok()
        .map(|text| text.to_string_lossy());
    if let Some(response) = parse_toast_argument(&argument, reply.as_deref()) {
        deliver_activation(Activation::Notification(response), false);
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
            .NotificationInvoked(|_, args| {
                // A panic must not unwind into the Windows App SDK's frames.
                let _ = catch_unwind(AssertUnwindSafe(|| {
                    if let Some(args) = args.as_ref() {
                        report(args);
                    }
                    if let Some(clicks) = CLICKS.get() {
                        let _ = clicks.unbounded_send(());
                    }
                }));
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
        let payload = toast_payload(
            notification.title(),
            notification.subtitle(),
            notification.body(),
            notification.sound(),
            &toast_extras(notification.id(), notification.actions()),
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

pub(super) fn withdraw_all(cx: &App) -> Task<Result<(), SystemError>> {
    with_manager(cx, |manager| {
        manager
            .RemoveAllAsync()
            .and_then(|removal| removal.join())
            .map_err(winrt_error("AppNotificationManager.RemoveAllAsync"))
    })
}

/// Registers for clicks, then reports the click that launched this process, if one did. The
/// handler must be in place before `Register`, or Windows would start a second process for
/// the next click.
pub(super) fn listen(cx: &App) {
    static LISTENING: AtomicBool = AtomicBool::new(false);
    if LISTENING.swap(true, Ordering::AcqRel) {
        return;
    }
    with_manager(cx, |_| {
        report_launch();
        Ok(())
    })
    .detach();
}

/// The click a notification launched this process with, reported once.
fn report_launch() {
    let launch = AppInstance::GetCurrent()
        .and_then(|instance| instance.GetActivatedEventArgs())
        .ok();
    let Some(launch) = launch else {
        return;
    };
    if launch.Kind().ok() != Some(ExtendedActivationKind::AppNotification) {
        return;
    }
    let args = launch
        .Data()
        .and_then(|data| data.cast::<AppNotificationActivatedEventArgs>());
    if let Ok(args) = args {
        report(&args);
    }
}
