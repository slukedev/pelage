//! `UIAlertController`, one at a time per process: a second alert waits for the first to close.
//! Each resolves exactly once: by its button, or as its cancel button when its window or scene
//! is torn down.

use std::cell::{Cell, OnceCell, RefCell};
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use futures_channel::oneshot;
use std::time::{Duration, Instant};

use gpui::{App, Pixels, Point, Task, Window};
use objc2::Message;
use objc2::rc::{Retained, Weak as ObjcWeak};
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
    MainThreadMarker, NSNotification, NSNotificationCenter, NSOperationQueue, NSString,
};
use objc2_ui_kit::{
    UIAlertAction, UIAlertActionStyle, UIAlertController, UIAlertControllerStyle,
    UISceneDidDisconnectNotification, UIView, UIViewController,
    UIViewControllerTransitionCoordinator, UIViewControllerTransitionCoordinatorContext,
};

use crate::controls::alert::{Alert, AlertRole};
use crate::core::alert::{AlertKeys, chosen};
use crate::platform::ios::rules::{AlertShape, Turns, alert_shape, preferred_action};
use crate::platform::ios::uikit::{gpui_view, guard};

/// The answer a presented alert owes its task. Dropped unanswered, as when its window closes and
/// takes the alert with it, it answers as the cancel button.
struct Answer {
    serial: u64,
    sender: Cell<Option<oneshot::Sender<Option<usize>>>>,
    cancel: Option<usize>,
}

impl Answer {
    fn give(&self, index: Option<usize>) {
        if let Some(sender) = self.sender.take() {
            let _ = sender.send(index);
        }
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        self.give(self.cancel);
        // The alert up went without a button, with its window: the next one may come in, once
        // UIKit has finished releasing this one.
        if SHOWN.with_borrow(|shown| shown.as_ref().is_some_and(|s| s.serial == self.serial)) {
            SHOWN.set(None);
            let block = RcBlock::new(|| guard(next));
            // SAFETY: the main queue copies the block and runs it on the main thread.
            unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&block) };
        }
    }
}

/// An alert waiting its turn, holding everything it needs to be shown.
struct Pending {
    controller: Retained<UIAlertController>,
    answer: Rc<Answer>,
    host: ObjcWeak<UIView>,
}

/// The alert up: UIKit owns it, and its actions own the answer, so a window that closes takes
/// both with it.
struct Shown {
    serial: u64,
    controller: ObjcWeak<UIAlertController>,
    answer: std::rc::Weak<Answer>,
}

thread_local! {
    static TURNS: RefCell<Turns<Pending>> = RefCell::new(Turns::default());
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
    static SERIAL: Cell<u64> = const { Cell::new(0) };
    static TOUCH: Cell<Option<(Point<Pixels>, Instant)>> = const { Cell::new(None) };
    static TEARDOWN: OnceCell<Retained<ProtocolObject<dyn NSObjectProtocol>>> =
        const { OnceCell::new() };
}

/// Where the last touch on GPUI content landed: an action sheet rises from the control that
/// asked for it.
pub(crate) fn touched(at: Point<Pixels>) {
    TOUCH.set(Some((at, Instant::now())));
}

/// A touch this recent asked for the alert; an older one was something else.
const TOUCH_ASKS: Duration = Duration::from_secs(2);

pub(crate) fn present_alert(
    alert: Alert,
    window: &mut Window,
    cx: &mut App,
) -> Task<Option<usize>> {
    let Some(mtm) = MainThreadMarker::new() else {
        return Task::ready(None);
    };
    watch_teardown(mtm);
    let buttons = alert.resolved_buttons();
    let roles: Vec<AlertRole> = buttons.iter().map(|(_, role)| *role).collect();
    let keys = AlertKeys::of(roles.iter().copied());
    let (sender, receiver) = oneshot::channel();
    let serial = SERIAL.get() + 1;
    SERIAL.set(serial);
    let answer = Rc::new(Answer {
        serial,
        sender: Cell::new(Some(sender)),
        cancel: keys.cancel,
    });
    let host = gpui_view(window);
    let shape = alert_shape(&roles);
    let controller = UIAlertController::alertControllerWithTitle_message_preferredStyle(
        Some(&NSString::from_str(&alert.title)),
        alert.message.as_deref().map(NSString::from_str).as_deref(),
        match shape {
            AlertShape::Alert => UIAlertControllerStyle::Alert,
            AlertShape::ActionSheet => UIAlertControllerStyle::ActionSheet,
        },
        mtm,
    );
    let count = buttons.len();
    let preferred = preferred_action(&roles);
    for (index, (label, role)) in buttons.iter().enumerate() {
        // UIKit allows one cancel action and raises on a second: only the first takes the style.
        let style = match role {
            AlertRole::Cancel if keys.cancel == Some(index) => UIAlertActionStyle::Cancel,
            AlertRole::Destructive => UIAlertActionStyle::Destructive,
            _ => UIAlertActionStyle::Default,
        };
        // The block holds the answer, never the controller: the controller owns its actions.
        let answer = answer.clone();
        let handler = RcBlock::new(move |_: NonNull<UIAlertAction>| {
            guard(|| {
                answer.give(chosen(Some(index), count));
                closed();
            })
        });
        let action = UIAlertAction::actionWithTitle_style_handler(
            Some(&NSString::from_str(label)),
            style,
            Some(&handler),
            mtm,
        );
        controller.addAction(&action);
        if preferred == Some(index) {
            controller.setPreferredAction(Some(&action));
        }
    }
    if shape == AlertShape::ActionSheet {
        if let Some(popover) = controller.popoverPresentationController() {
            if let Some((at, _)) = TOUCH.get().filter(|(_, when)| when.elapsed() < TOUCH_ASKS) {
                popover.setSourceView(Some(&host));
                popover.setSourceRect(CGRect::new(
                    CGPoint::new(f64::from(at.x), f64::from(at.y)),
                    CGSize::new(1., 1.),
                ));
            }
        }
    }
    let pending = Pending {
        controller,
        answer,
        host: ObjcWeak::from_retained(&host),
    };
    if let Some(now) = TURNS.with_borrow_mut(|turns| turns.arrive(pending)) {
        show(now);
    }
    cx.spawn(async move |_| receiver.await.ok().flatten())
}

/// The view controller on top of `host`'s scene, which an alert is presented from.
fn presenter(host: &UIView) -> Option<Retained<UIViewController>> {
    let mut top = host.window()?.rootViewController()?;
    while let Some(presented) = top.presentedViewController() {
        if presented.isBeingDismissed() {
            break;
        }
        top = presented;
    }
    Some(top)
}

/// The controller whose presentation or dismissal is running at `top`, if one is: UIKit
/// refuses to present from `top` until it ends.
fn transitioning(top: &UIViewController) -> Option<Retained<UIViewController>> {
    if top.isBeingPresented() || top.isBeingDismissed() {
        return Some(top.retain());
    }
    // `presenter` stops under a controller only while that one is being dismissed.
    top.presentedViewController()
}

/// How many transitions, or main-queue turns, a presentation waits out before it gives up.
const SETTLE_TRIES: u8 = 8;

/// Presents `controller` from the top of `host`'s scene once no presentation or dismissal is
/// running there. `refused` runs instead when there is nothing to present from, or UIKit still
/// declines after [`SETTLE_TRIES`] waits.
pub(crate) fn present_settled(
    host: &UIView,
    controller: Retained<UIViewController>,
    refused: Box<dyn FnOnce()>,
) {
    settle(ObjcWeak::new(host), controller, refused, SETTLE_TRIES);
}

fn settle(
    host: ObjcWeak<UIView>,
    controller: Retained<UIViewController>,
    refused: Box<dyn FnOnce()>,
    tries: u8,
) {
    let Some(top) = host.load().as_deref().and_then(presenter) else {
        refused();
        return;
    };
    let busy = transitioning(&top);
    if busy.is_none() {
        top.presentViewController_animated_completion(&controller, true, None);
        if controller.presentingViewController().is_some() {
            return;
        }
    }
    let Some(tries) = tries.checked_sub(1) else {
        refused();
        return;
    };
    let retry = Rc::new(Cell::new(Some((host, controller, refused))));
    let again = move || {
        if let Some((host, controller, refused)) = retry.take() {
            settle(host, controller, refused, tries);
        }
    };
    if let Some(coordinator) = busy.and_then(|busy| busy.transitionCoordinator()) {
        let again = again.clone();
        let completion = RcBlock::new(
            move |_: NonNull<ProtocolObject<dyn UIViewControllerTransitionCoordinatorContext>>| {
                guard(&again);
            },
        );
        if coordinator.animateAlongsideTransition_completion(None, Some(&completion)) {
            return;
        }
    }
    let block = RcBlock::new(move || guard(&again));
    // SAFETY: the main queue copies the block and runs it on the main thread.
    unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&block) };
}

fn show(pending: Pending) {
    let Some(host) = pending.host.load() else {
        // Its window is gone: dropping the alert answers it as cancelled.
        drop(pending);
        closed();
        return;
    };
    let serial = pending.answer.serial;
    SHOWN.set(Some(Shown {
        serial,
        controller: ObjcWeak::from_retained(&pending.controller),
        answer: Rc::downgrade(&pending.answer),
    }));
    let answer = pending.answer;
    present_settled(
        &host,
        Retained::into_super(pending.controller),
        Box::new(move || {
            answer.give(answer.cancel);
            if SHOWN.with_borrow(|shown| shown.as_ref().is_some_and(|s| s.serial == serial)) {
                SHOWN.set(None);
                next();
            }
        }),
    );
}

/// The alert up has been answered: the next one waiting is presented once it has gone.
fn closed() {
    let Some(shown) = SHOWN.take() else {
        next();
        return;
    };
    match shown
        .controller
        .load()
        .and_then(|controller| controller.transitionCoordinator())
    {
        Some(coordinator) => {
            let completion = RcBlock::new(
                move |_: NonNull<
                    ProtocolObject<dyn UIViewControllerTransitionCoordinatorContext>,
                >| {
                    guard(next);
                },
            );
            coordinator.animateAlongsideTransition_completion(None, Some(&completion));
        }
        None => next(),
    }
}

fn next() {
    if let Some(pending) = TURNS.with_borrow_mut(Turns::closed) {
        show(pending);
    }
}

/// An alert outlives a trip to the background, as iOS keeps it; when the scene is torn down,
/// each one up or waiting is answered as its cancel button.
fn watch_teardown(mtm: MainThreadMarker) {
    TEARDOWN.with(|observer| {
        observer.get_or_init(|| {
            let block = RcBlock::new(move |_: NonNull<NSNotification>| {
                guard(|| cancel_all(mtm));
            });
            // SAFETY: the block takes the notification UIKit posts and is copied by the center;
            // the main queue runs it on the main thread, where these alerts live.
            unsafe {
                NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                    Some(UISceneDidDisconnectNotification),
                    None,
                    Some(&NSOperationQueue::mainQueue()),
                    &block,
                )
            }
        });
    });
}

fn cancel_all(_: MainThreadMarker) {
    let waiting = TURNS.with_borrow_mut(Turns::drain);
    drop(waiting);
    if let Some(shown) = SHOWN.take() {
        if let Some(answer) = shown.answer.upgrade() {
            answer.give(answer.cancel);
        }
        if let Some(controller) = shown.controller.load() {
            controller.dismissViewControllerAnimated_completion(false, None);
        }
    }
}
