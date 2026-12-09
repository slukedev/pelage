//! What macOS and iOS share of `UNUserNotificationCenter`: the delegate that shows notifications
//! while the app is in front and reports what the user clicked, building and posting a request
//! with its actions' category, and reading the settings. The
//! center's completion handlers run on queues of its own; they only send plain values down a
//! channel, so the futures here are `Send` and hold no Objective-C object.

use std::cell::{OnceCell, RefCell};
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, PoisonError};

use block2::{DynBlock, RcBlock};
use futures_channel::oneshot;
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, define_class, msg_send};
use objc2_foundation::{MainThreadMarker, NSArray, NSError, NSObject, NSSet, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNErrorDomain, UNMutableNotificationContent, UNNotification,
    UNNotificationAction, UNNotificationActionOptions, UNNotificationCategory,
    UNNotificationCategoryOptions, UNNotificationDefaultActionIdentifier,
    UNNotificationDismissActionIdentifier, UNNotificationPresentationOptions,
    UNNotificationRequest, UNNotificationResponse, UNNotificationSettings, UNNotificationSound,
    UNTextInputNotificationAction, UNTextInputNotificationResponse, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};

use super::rules::{known_permission, notification_error};
use crate::core::system::{
    Activation, NotificationAction, NotificationId, NotificationPermission, NotificationResponse,
    PreparedNotification, SystemError, category_id, deliver_activation,
};

/// Runs a completion handler's body. A panic must not unwind into the framework's frames; the
/// panic hook has reported it, and the dropped reply fails the waiting task.
fn callback(run: impl FnOnce()) {
    let _ = catch_unwind(AssertUnwindSafe(run));
}

/// The sending half of a channel, for a block the system may call from any thread, more than
/// once or never. The first answer wins; a block dropped unanswered closes the channel.
pub(crate) struct Reply<T>(Arc<Mutex<Option<oneshot::Sender<T>>>>);

impl<T> Clone for Reply<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Reply<T> {
    pub(crate) fn new() -> (Self, oneshot::Receiver<T>) {
        let (sender, receiver) = oneshot::channel();
        (Self(Arc::new(Mutex::new(Some(sender)))), receiver)
    }

    pub(crate) fn send(&self, value: T) {
        let sender = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(sender) = sender {
            // An error only means the task was dropped.
            let _ = sender.send(value);
        }
    }
}

pub(crate) fn no_answer() -> SystemError {
    SystemError::Failed("the notification center did not answer".into())
}

define_class!(
    // SAFETY: `NSObject` has no subclassing requirements and `Presenter` does not implement
    // `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "NGNotificationPresenter"]
    struct Presenter;

    unsafe impl NSObjectProtocol for Presenter {}

    unsafe impl UNUserNotificationCenterDelegate for Presenter {
        // Without it the system shows nothing while the app is in front. Called on any queue.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _: &UNUserNotificationCenter,
            _: &UNNotification,
            completion: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            callback(|| {
                completion.call((UNNotificationPresentationOptions::Banner
                    | UNNotificationPresentationOptions::List
                    | UNNotificationPresentationOptions::Sound,));
            });
        }

        // A click on a notification or one of its actions; on the main thread. The system
        // waits for `completion` before it suspends an app it launched in the background.
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            completion: &DynBlock<dyn Fn()>,
        ) {
            callback(|| {
                if let Some(response) = read_response(response) {
                    deliver_activation(Activation::Notification(response), false);
                }
            });
            callback(|| completion.call(()));
        }
    }
);

/// What the user did, from the response: which request, which action (none for the
/// notification itself, nothing at all for a dismissal) and the text of a reply.
fn read_response(response: &UNNotificationResponse) -> Option<NotificationResponse> {
    let action = response.actionIdentifier();
    // SAFETY: the framework's constant identifiers, valid for the process.
    let (default, dismiss) = unsafe {
        (
            UNNotificationDefaultActionIdentifier,
            UNNotificationDismissActionIdentifier,
        )
    };
    if action.isEqualToString(dismiss) {
        return None;
    }
    let action = (!action.isEqualToString(default)).then(|| action.to_string());
    let id = response.notification().request().identifier().to_string();
    let reply = response
        .downcast_ref::<UNTextInputNotificationResponse>()
        .map(|text| text.userText().to_string());
    NotificationResponse::from_platform(&id, action.as_deref(), reply.as_deref())
}

impl Presenter {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(());
        // SAFETY: `NSObject`'s `init` is its designated initializer.
        unsafe { msg_send![super(this), init] }
    }
}

thread_local! {
    // The center holds its delegate weakly; this keeps it for the life of the app.
    static PRESENTER: OnceCell<Retained<Presenter>> = const { OnceCell::new() };
    // The categories this process registered, newest last; the center replaces its whole set
    // on each registration.
    static CATEGORIES: RefCell<Vec<(String, Retained<UNNotificationCategory>)>> =
        const { RefCell::new(Vec::new()) };
}

/// How many action sets stay registered; the oldest goes first.
const CATEGORIES_MAX: usize = 32;

/// Shows notifications while the app is in front and reports clicks to
/// [`on_activation`](crate::system::on_activation), unless the app (or GPUI) already set a
/// delegate: that one decides, and keeps its responses. Only on the main thread, where the app
/// sets its own.
pub(crate) fn present_in_foreground(center: &UNUserNotificationCenter) {
    if MainThreadMarker::new().is_none() {
        return;
    }
    PRESENTER.with(|presenter| {
        if presenter.get().is_some() || center.delegate().is_some() {
            return;
        }
        let new = Presenter::new();
        center.setDelegate(Some(ProtocolObject::from_ref(&*new)));
        let _ = presenter.set(new);
    });
}

/// What an `NSError` from the center means, from its domain and code alone.
fn error_of(error: &NSError) -> SystemError {
    // SAFETY: the framework's constant error domain, valid for the process.
    let domain = unsafe { UNErrorDomain };
    let in_un_domain = domain.is_some_and(|domain| error.domain().isEqualToString(domain));
    notification_error(in_un_domain, error.code())
}

/// A block for a handler that reports only an optional error, and the future of its answer.
pub(crate) fn error_completion() -> (
    RcBlock<dyn Fn(*mut NSError)>,
    impl Future<Output = Result<(), SystemError>> + Send + 'static,
) {
    let (reply, receiver) = Reply::new();
    let block = RcBlock::new(move |error: *mut NSError| {
        callback(|| {
            // SAFETY: null, or an error the center keeps alive for this call.
            reply.send(unsafe { error.as_ref() }.map(error_of));
        });
    });
    let answer = async move {
        match receiver.await.map_err(|_| no_answer())? {
            None => Ok(()),
            Some(error) => Err(error),
        }
    };
    (block, answer)
}

/// The parts of the notification settings this crate reads.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Settings {
    pub status: isize,
    /// Read on iOS, where the badge goes through the center; macOS badges the Dock tile.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub badge: isize,
}

/// Asks the center for its settings now.
pub(crate) fn settings(
    center: &UNUserNotificationCenter,
) -> impl Future<Output = Result<Settings, SystemError>> + Send + 'static {
    let (reply, receiver) = Reply::new();
    let block = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
        callback(|| {
            // SAFETY: the center passes a settings object alive for this call.
            let settings = unsafe { settings.as_ref() };
            reply.send(Settings {
                status: settings.authorizationStatus().0,
                badge: settings.badgeSetting().0,
            });
        });
    });
    center.getNotificationSettingsWithCompletionHandler(&block);
    async move { receiver.await.map_err(|_| no_answer()) }
}

/// The permission as the settings read now.
pub(crate) fn permission(
    center: &UNUserNotificationCenter,
) -> impl Future<Output = Result<NotificationPermission, SystemError>> + Send + 'static {
    let settings = settings(center);
    async move { known_permission(settings.await?.status) }
}

/// Asks for alerts, sounds and badges. The system asks the user only while the answer is not
/// determined; after that it answers at once. The result is read back from the settings, so a
/// provisional or denied state reads as such.
pub(crate) fn request_permission(
    center: &UNUserNotificationCenter,
) -> impl Future<Output = Result<NotificationPermission, SystemError>> + Send + 'static {
    let (reply, receiver) = Reply::new();
    let block = RcBlock::new(move |_: Bool, error: *mut NSError| {
        callback(|| {
            // SAFETY: null, or an error the center keeps alive for this call.
            reply.send(unsafe { error.as_ref() }.map(error_of));
        });
    });
    center.requestAuthorizationWithOptions_completionHandler(
        UNAuthorizationOptions::Alert
            | UNAuthorizationOptions::Sound
            | UNAuthorizationOptions::Badge,
        &block,
    );
    async move {
        if let Some(error) = receiver.await.map_err(|_| no_answer())? {
            return Err(error);
        }
        let current = permission(&UNUserNotificationCenter::currentNotificationCenter());
        current.await
    }
}

/// Posts at once, under the notification's id, so posting the same id again replaces it.
pub(crate) fn post(
    center: &UNUserNotificationCenter,
    notification: &PreparedNotification,
) -> impl Future<Output = Result<(), SystemError>> + Send + 'static {
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(notification.title()));
    if let Some(subtitle) = notification.subtitle() {
        content.setSubtitle(&NSString::from_str(subtitle));
    }
    content.setBody(&NSString::from_str(notification.body()));
    if let Some(thread) = notification.thread() {
        content.setThreadIdentifier(&NSString::from_str(thread));
    }
    if !notification.actions().is_empty() {
        let category = register_category(center, notification.actions());
        content.setCategoryIdentifier(&NSString::from_str(&category));
    }
    if notification.sound() {
        content.setSound(Some(&UNNotificationSound::defaultSound()));
    }
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &NSString::from_str(notification.id().as_str()),
        &content,
        None,
    );
    let (block, answer) = error_completion();
    center.addNotificationRequest_withCompletionHandler(&request, Some(&block));
    answer
}

/// The category for `actions`, registered with the center if this process has not yet. Every
/// action opens the app, so its response reaches the app's handler; a reply's send button
/// reads as the action's title. Off the main thread, where the categories are not kept, the
/// set is registered alone.
fn register_category(center: &UNUserNotificationCenter, actions: &[NotificationAction]) -> String {
    let id = category_id(actions);
    let make = || {
        let built: Vec<Retained<UNNotificationAction>> =
            actions.iter().map(native_action).collect();
        UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
            &NSString::from_str(&id),
            &NSArray::from_retained_slice(&built),
            &NSArray::new(),
            UNNotificationCategoryOptions::empty(),
        )
    };
    if MainThreadMarker::new().is_none() {
        center.setNotificationCategories(&NSSet::from_retained_slice(&[make()]));
        return id;
    }
    CATEGORIES.with(|categories| {
        let mut categories = categories.borrow_mut();
        if categories.iter().any(|(known, _)| *known == id) {
            return;
        }
        if categories.len() == CATEGORIES_MAX {
            categories.remove(0);
        }
        categories.push((id.clone(), make()));
        let all: Vec<Retained<UNNotificationCategory>> = categories
            .iter()
            .map(|(_, category)| category.clone())
            .collect();
        center.setNotificationCategories(&NSSet::from_retained_slice(&all));
    });
    id
}

fn native_action(action: &NotificationAction) -> Retained<UNNotificationAction> {
    let mut options = UNNotificationActionOptions::Foreground;
    if action.is_destructive() {
        options |= UNNotificationActionOptions::Destructive;
    }
    let id = NSString::from_str(action.id());
    let title = NSString::from_str(action.title());
    if action.is_reply() {
        let placeholder = NSString::from_str(action.reply_placeholder().unwrap_or_default());
        let reply =
            UNTextInputNotificationAction::actionWithIdentifier_title_options_textInputButtonTitle_textInputPlaceholder(
                &id, &title, options, &title, &placeholder,
            );
        return Retained::into_super(reply);
    }
    UNNotificationAction::actionWithIdentifier_title_options(&id, &title, options)
}

/// Removes every notification the app posted, pending or delivered.
pub(crate) fn withdraw_all(center: &UNUserNotificationCenter) {
    center.removeAllPendingNotificationRequests();
    center.removeAllDeliveredNotifications();
}

/// Removes the notification whether it is still pending or already delivered.
pub(crate) fn withdraw(center: &UNUserNotificationCenter, id: &NotificationId) {
    let ids = NSArray::from_retained_slice(&[NSString::from_str(id.as_str())]);
    center.removePendingNotificationRequestsWithIdentifiers(&ids);
    center.removeDeliveredNotificationsWithIdentifiers(&ids);
}
