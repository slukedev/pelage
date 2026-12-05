//! Local notifications and the app badge through `UNUserNotificationCenter`. Its completion
//! handlers run on queues of its own: they only send plain values down a channel, and every
//! call into the center is made from the main thread.

use std::cell::OnceCell;
use std::ptr::NonNull;
use std::sync::Mutex;

use block2::{DynBlock, RcBlock};
use futures_channel::oneshot;
use gpui::{App, Task};
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread, define_class, msg_send};
use objc2_foundation::{MainThreadMarker, NSArray, NSError, NSObject, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNErrorDomain, UNMutableNotificationContent, UNNotification,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationSettings,
    UNNotificationSound, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};

use crate::core::system::{
    NotificationId, NotificationPermission, PreparedNotification, SystemError,
};
use crate::platform::ios::app_services_rules::{
    badge_count, may_post, may_set_badge, notification_error, permission as permission_of,
};
use crate::platform::ios::uikit::guard;

define_class!(
    /// Shows the app's notifications while it is in front, which iOS otherwise holds back.
    #[unsafe(super(NSObject))]
    #[name = "NGNotificationPresenter"]
    struct Presenter;

    unsafe impl NSObjectProtocol for Presenter {}

    unsafe impl UNUserNotificationCenterDelegate for Presenter {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _: &UNUserNotificationCenter,
            _: &UNNotification,
            completion: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            guard(|| {
                completion.call((UNNotificationPresentationOptions::Banner
                    | UNNotificationPresentationOptions::List
                    | UNNotificationPresentationOptions::Sound,));
            });
        }
    }
);

impl Presenter {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(());
        // SAFETY: NSObject's designated initializer.
        unsafe { msg_send![super(this), init] }
    }
}

thread_local! {
    /// The center holds its delegate weakly; this keeps it for the life of the app.
    static PRESENTER: OnceCell<Retained<Presenter>> = const { OnceCell::new() };
}

/// The app's notification center, with [`Presenter`] as its delegate unless the app set one.
fn center() -> Retained<UNUserNotificationCenter> {
    let center = UNUserNotificationCenter::currentNotificationCenter();
    if MainThreadMarker::new().is_some() {
        PRESENTER.with(|presenter| {
            presenter.get_or_init(|| {
                let presenter = Presenter::new();
                if center.delegate().is_none() {
                    center.setDelegate(Some(ProtocolObject::from_ref(&*presenter)));
                }
                presenter
            });
        });
    }
    center
}

/// A sender a completion handler can fill once from whichever queue calls it.
struct Answer<T>(Mutex<Option<oneshot::Sender<T>>>);

impl<T> Answer<T> {
    fn new() -> (Self, oneshot::Receiver<T>) {
        let (sender, receiver) = oneshot::channel();
        (Self(Mutex::new(Some(sender))), receiver)
    }

    fn send(&self, value: T) {
        let sender = match self.0.lock() {
            Ok(mut sender) => sender.take(),
            Err(poisoned) => poisoned.into_inner().take(),
        };
        if let Some(sender) = sender {
            let _ = sender.send(value);
        }
    }
}

fn no_answer() -> SystemError {
    SystemError::Failed("the notification center did not answer".into())
}

/// What an `NSError` from the center means, from its domain and code alone.
fn error_of(error: &NSError) -> SystemError {
    // SAFETY: the framework's constant error domain, valid for the process.
    let domain = unsafe { UNErrorDomain };
    let in_un_domain = domain.is_some_and(|domain| error.domain().isEqualToString(domain));
    notification_error(in_un_domain, error.code())
}

/// The block for a handler that reports only an optional error.
fn error_block(answer: Answer<Option<SystemError>>) -> RcBlock<dyn Fn(*mut NSError)> {
    RcBlock::new(move |error: *mut NSError| {
        guard(|| {
            // SAFETY: null, or an error the center keeps alive for this call.
            let error = unsafe { error.as_ref() }.map(error_of);
            answer.send(error);
        });
    })
}

#[derive(Copy, Clone)]
struct Settings {
    status: isize,
    badge: isize,
}

fn settings(center: &UNUserNotificationCenter) -> oneshot::Receiver<Settings> {
    let (answer, receiver) = Answer::new();
    let block = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
        guard(|| {
            // SAFETY: the center passes a settings object alive for this call.
            let settings = unsafe { settings.as_ref() };
            answer.send(Settings {
                status: settings.authorizationStatus().0,
                badge: settings.badgeSetting().0,
            });
        });
    });
    center.getNotificationSettingsWithCompletionHandler(&block);
    receiver
}

async fn current_permission() -> Result<NotificationPermission, SystemError> {
    let settings = settings(&center()).await.map_err(|_| no_answer())?;
    permission_of(settings.status).ok_or_else(|| {
        SystemError::Failed(format!(
            "unknown notification authorization status {}",
            settings.status
        ))
    })
}

pub(super) fn permission(cx: &App) -> Task<Result<NotificationPermission, SystemError>> {
    cx.spawn(async move |_| current_permission().await)
}

pub(super) fn request_permission(cx: &App) -> Task<Result<NotificationPermission, SystemError>> {
    let (answer, receiver) = Answer::new();
    let block = RcBlock::new(move |_: Bool, error: *mut NSError| {
        guard(|| {
            // SAFETY: null, or an error the center keeps alive for this call.
            let error = unsafe { error.as_ref() }.map(error_of);
            answer.send(error);
        });
    });
    center().requestAuthorizationWithOptions_completionHandler(
        UNAuthorizationOptions::Alert
            | UNAuthorizationOptions::Sound
            | UNAuthorizationOptions::Badge,
        &block,
    );
    cx.spawn(async move |_| {
        if let Some(error) = receiver.await.map_err(|_| no_answer())? {
            return Err(error);
        }
        // Granted or not, the settings say which, provisional included.
        current_permission().await
    })
}

pub(super) fn notify(
    notification: PreparedNotification,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    let settings = settings(&center());
    cx.spawn(async move |_| {
        let settings = settings.await.map_err(|_| no_answer())?;
        if !may_post(settings.status) {
            return Err(SystemError::Denied);
        }
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(notification.title()));
        if let Some(subtitle) = notification.subtitle() {
            content.setSubtitle(&NSString::from_str(subtitle));
        }
        content.setBody(&NSString::from_str(notification.body()));
        if let Some(thread) = notification.thread() {
            content.setThreadIdentifier(&NSString::from_str(thread));
        }
        if notification.sound() {
            content.setSound(Some(&UNNotificationSound::defaultSound()));
        }
        // No trigger: delivered now. The same identifier replaces an earlier one.
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(notification.id().as_str()),
            &content,
            None,
        );
        let (answer, receiver) = Answer::new();
        let block = error_block(answer);
        center().addNotificationRequest_withCompletionHandler(&request, Some(&block));
        match receiver.await.map_err(|_| no_answer())? {
            None => Ok(()),
            Some(error) => Err(error),
        }
    })
}

pub(super) fn withdraw(id: &NotificationId) -> Result<(), SystemError> {
    let ids = NSArray::from_retained_slice(&[NSString::from_str(id.as_str())]);
    let center = center();
    center.removePendingNotificationRequestsWithIdentifiers(&ids);
    center.removeDeliveredNotificationsWithIdentifiers(&ids);
    Ok(())
}

pub(super) fn set_badge(count: Option<u32>, cx: &App) -> Task<Result<(), SystemError>> {
    let settings = settings(&center());
    cx.spawn(async move |_| {
        let settings = settings.await.map_err(|_| no_answer())?;
        if !may_set_badge(count, settings.status, settings.badge) {
            return Err(SystemError::Denied);
        }
        let (answer, receiver) = Answer::new();
        let block = error_block(answer);
        center().setBadgeCount_withCompletionHandler(badge_count(count), Some(&block));
        match receiver.await.map_err(|_| no_answer())? {
            None => Ok(()),
            Some(error) => Err(error),
        }
    })
}
