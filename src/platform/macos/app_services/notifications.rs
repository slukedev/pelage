//! Notifications through `UNUserNotificationCenter`. Its completion handlers arrive on a queue
//! of its own; they only send on a channel the returned task waits on.

use std::cell::OnceCell;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, PoisonError};

use block2::RcBlock;
use futures_channel::oneshot;
use gpui::{App, Task, Window};
use objc2::rc::Retained;
use objc2::runtime::{Bool, ProtocolObject};
use objc2::{AnyThread, define_class, msg_send};
use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNErrorDomain, UNMutableNotificationContent, UNNotification,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationSettings,
    UNNotificationSound, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};

use super::{require_app_bundle, rules};
use crate::core::system::{
    NotificationId, NotificationPermission, PreparedNotification, SystemError,
};

/// The sending half of a channel, for a block the system may call from any thread. The first
/// answer wins; the task fails instead of hanging if the system drops the block unanswered.
struct Reply<T>(Arc<Mutex<Option<oneshot::Sender<Result<T, SystemError>>>>>);

impl<T> Clone for Reply<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: Send + 'static> Reply<T> {
    fn channel(cx: &App) -> (Self, Task<Result<T, SystemError>>) {
        let (sender, receiver) = oneshot::channel();
        let task = cx.background_executor().spawn(async move {
            receiver.await.unwrap_or_else(|_| {
                Err(SystemError::Failed(
                    "the notification center did not answer".into(),
                ))
            })
        });
        (Self(Arc::new(Mutex::new(Some(sender)))), task)
    }

    fn send(&self, answer: Result<T, SystemError>) {
        let sender = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(sender) = sender {
            // The task was dropped: nobody waits for the answer.
            let _ = sender.send(answer);
        }
    }
}

define_class!(
    // SAFETY: `NSObject` has no subclassing requirements and `Presenter` does not implement
    // `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "NGSystemNotificationPresenter"]
    struct Presenter;

    unsafe impl NSObjectProtocol for Presenter {}

    unsafe impl UNUserNotificationCenterDelegate for Presenter {
        // Without it macOS shows nothing while the app is frontmost. Called on any queue.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _: &UNUserNotificationCenter,
            _: &UNNotification,
            completion_handler: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            completion_handler.call((UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::List
                | UNNotificationPresentationOptions::Sound,));
        }
    }
);

impl Presenter {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(());
        // SAFETY: `NSObject`'s `init` is its designated initializer.
        unsafe { msg_send![super(this), init] }
    }
}

thread_local! {
    // The center's `delegate` is weak.
    static PRESENTER: OnceCell<Retained<Presenter>> = const { OnceCell::new() };
}

/// Shows notifications while the app is frontmost, unless the app (or GPUI's own
/// notifications) already set a delegate: that one decides, and keeps its responses.
fn present_in_foreground(center: &UNUserNotificationCenter) {
    PRESENTER.with(|presenter| {
        if presenter.get().is_some() || center.delegate().is_some() {
            return;
        }
        let new = Presenter::new();
        center.setDelegate(Some(ProtocolObject::from_ref(&*new)));
        let _ = presenter.set(new);
    });
}

/// The app's notification center. Checks for the app bundle first: without one the center
/// raises an Objective-C exception, which aborts the process.
fn center() -> Result<Retained<UNUserNotificationCenter>, SystemError> {
    require_app_bundle()?;
    let center = UNUserNotificationCenter::currentNotificationCenter();
    present_in_foreground(&center);
    Ok(center)
}

fn un_error(error: &NSError) -> SystemError {
    // SAFETY: `UNErrorDomain` is an immutable NSString constant the framework exports.
    let domain = unsafe { UNErrorDomain };
    let in_domain = domain.is_some_and(|domain| *error.domain() == *domain);
    rules::notification_error(in_domain, error.code())
}

fn read_permission(center: &UNUserNotificationCenter, reply: Reply<NotificationPermission>) {
    let block = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
        // SAFETY: the center passes settings that live for the call.
        let status = unsafe { settings.as_ref() }.authorizationStatus().0;
        reply.send(rules::notification_permission(status).ok_or_else(|| {
            SystemError::Failed(format!(
                "unknown notification authorization status {status}"
            ))
        }));
    });
    center.getNotificationSettingsWithCompletionHandler(&block);
}

pub(crate) fn notification_permission(
    cx: &App,
) -> Task<Result<NotificationPermission, SystemError>> {
    let center = match center() {
        Ok(center) => center,
        Err(error) => return Task::ready(Err(error)),
    };
    let (reply, task) = Reply::channel(cx);
    read_permission(&center, reply);
    task
}

/// Asks for alerts, sounds and badges. The system asks the user only while the answer is not
/// determined; after that it answers at once. The result is read back from the settings, so a
/// provisional or denied state reads as such.
pub(crate) fn request_notification_permission(
    _: &Window,
    cx: &App,
) -> Task<Result<NotificationPermission, SystemError>> {
    let center = match center() {
        Ok(center) => center,
        Err(error) => return Task::ready(Err(error)),
    };
    let (reply, task) = Reply::channel(cx);
    let block = RcBlock::new(move |_: Bool, error: *mut NSError| {
        // SAFETY: when not null, `error` is an NSError that lives for the call.
        if let Some(error) = unsafe { error.as_ref() } {
            reply.send(Err(un_error(error)));
            return;
        }
        read_permission(
            &UNUserNotificationCenter::currentNotificationCenter(),
            reply.clone(),
        );
    });
    center.requestAuthorizationWithOptions_completionHandler(
        UNAuthorizationOptions::Alert
            | UNAuthorizationOptions::Sound
            | UNAuthorizationOptions::Badge,
        &block,
    );
    task
}

/// Posts at once, under the notification's id, so posting the same id again replaces it.
/// [`SystemError::Denied`] when the user has not allowed notifications.
pub(crate) fn notify(
    notification: PreparedNotification,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    let center = match center() {
        Ok(center) => center,
        Err(error) => return Task::ready(Err(error)),
    };
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(notification.title()));
    content.setBody(&NSString::from_str(notification.body()));
    if let Some(subtitle) = notification.subtitle() {
        content.setSubtitle(&NSString::from_str(subtitle));
    }
    if let Some(thread) = notification.thread() {
        content.setThreadIdentifier(&NSString::from_str(thread));
    }
    if notification.sound() {
        content.setSound(Some(&UNNotificationSound::defaultSound()));
    }
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &NSString::from_str(notification.id().as_str()),
        &content,
        None,
    );

    let (reply, task) = Reply::channel(cx);
    let block = RcBlock::new(move |error: *mut NSError| {
        // SAFETY: when not null, `error` is an NSError that lives for the call.
        reply.send(match unsafe { error.as_ref() } {
            Some(error) => Err(un_error(error)),
            None => Ok(()),
        });
    });
    center.addNotificationRequest_withCompletionHandler(&request, Some(&block));
    task
}

/// Removes the notification whether it is still pending or already delivered.
pub(crate) fn withdraw_notification(id: NotificationId, _: &App) -> Task<Result<(), SystemError>> {
    Task::ready(center().map(|center| {
        let ids = NSArray::from_retained_slice(&[NSString::from_str(id.as_str())]);
        center.removePendingNotificationRequestsWithIdentifiers(&ids);
        center.removeDeliveredNotificationsWithIdentifiers(&ids);
    }))
}
