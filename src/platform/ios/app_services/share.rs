//! The share sheet, `UIActivityViewController`, presented over the window's top-most controller:
//! a sheet on iPhone, a popover from the middle of the window where the size class makes it one.
//! One share sheet at a time.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use block2::RcBlock;
use futures_channel::oneshot;
use gpui::{App, Task, Window};
use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{MainThreadMarker, NSArray, NSError, NSString, NSURL};
use objc2_ui_kit::{UIActivityViewController, UIPopoverArrowDirection, UIView};

use crate::core::system::{ShareItem, ShareOutcome, ShareRequest, SystemError};
use crate::platform::ios::app_services_rules::share_answer;
use crate::platform::ios::feedback::present_settled;
use crate::platform::ios::uikit::{gpui_view, guard};

/// Whether a share sheet is up or on its way.
static SHARING: AtomicBool = AtomicBool::new(false);

/// This call's claim on the one share sheet, given back when it drops.
struct Claim;

impl Claim {
    fn take() -> Option<Self> {
        SHARING
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
            .then_some(Self)
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        SHARING.store(false, Ordering::Release);
    }
}

type Answer = Result<ShareOutcome, SystemError>;

pub(super) fn share(request: ShareRequest, window: &Window, cx: &App) -> Task<Answer> {
    let Some(claim) = Claim::take() else {
        return Task::ready(Err(SystemError::Unavailable(
            "another share sheet is open".into(),
        )));
    };
    let handle = window.window_handle();
    let background = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        let items = background.spawn(async move { request.resolve() }).await?;
        let shown = handle
            .update(cx, |_, window, _| present(&items, window, claim))
            .map_err(|_| SystemError::Unavailable("the window is closed".into()))??;
        // A sheet torn down without an answer drops its handler, and with it the sender.
        shown.await.unwrap_or(Ok(ShareOutcome::Cancelled))
    })
}

fn present(
    items: &[ShareItem],
    window: &Window,
    claim: Claim,
) -> Result<oneshot::Receiver<Answer>, SystemError> {
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| SystemError::Failed("the share sheet runs on the main thread".into()))?;
    let items = items
        .iter()
        .map(activity_item)
        .collect::<Result<Vec<_>, _>>()?;
    let items = NSArray::from_retained_slice(&items);
    // SAFETY: an array of `NSString` and `NSURL`, which the share sheet takes as items, and no
    // custom activities.
    let controller = unsafe {
        UIActivityViewController::initWithActivityItems_applicationActivities(
            UIActivityViewController::alloc(mtm),
            &items,
            None,
        )
    };

    let (sender, receiver) = oneshot::channel();
    let pending = Rc::new(Cell::new(Some((sender, claim))));
    let answered = pending.clone();
    let done = RcBlock::new(
        move |activity: *mut NSString, completed: Bool, _: *mut NSArray, _: *mut NSError| {
            guard(|| {
                if let Some(outcome) = share_answer(completed.as_bool(), !activity.is_null()) {
                    if let Some((sender, _claim)) = answered.take() {
                        let _ = sender.send(Ok(outcome));
                    }
                }
            });
        },
    );
    // SAFETY: a block of the handler's exact signature; the controller copies it.
    unsafe { controller.setCompletionWithItemsHandler(RcBlock::as_ptr(&done)) };

    let host = gpui_view(window);
    anchor(&controller, &host);
    present_settled(
        &host,
        Retained::into_super(controller),
        Box::new(move || {
            if let Some((sender, _claim)) = pending.take() {
                let _ = sender.send(Err(SystemError::Unavailable(
                    "nothing to present the share sheet from".into(),
                )));
            }
        }),
    );
    Ok(receiver)
}

/// Where the size class makes the sheet a popover (iPad, a wide window), UIKit raises an
/// exception unless it has an anchor: the middle of the window, without an arrow.
fn anchor(controller: &UIActivityViewController, host: &UIView) {
    if let Some(popover) = controller.popoverPresentationController() {
        let bounds = host.bounds();
        let middle = CGPoint::new(
            bounds.origin.x + bounds.size.width / 2.,
            bounds.origin.y + bounds.size.height / 2.,
        );
        popover.setSourceView(Some(host));
        popover.setSourceRect(CGRect::new(middle, CGSize::new(0., 0.)));
        popover.setPermittedArrowDirections(UIPopoverArrowDirection::empty());
    }
}

/// One item as the share sheet takes it: text as `NSString`, links and files as `NSURL`.
fn activity_item(item: &ShareItem) -> Result<Retained<AnyObject>, SystemError> {
    let object: Retained<AnyObject> = match item {
        ShareItem::Text(text) => {
            Retained::into_super(Retained::into_super(NSString::from_str(text)))
        }
        ShareItem::Url(url) => {
            let url = NSURL::URLWithString(&NSString::from_str(url)).ok_or(
                SystemError::InvalidInput("the link is not one iOS can read"),
            )?;
            Retained::into_super(Retained::into_super(url))
        }
        ShareItem::File(path) => {
            let path = path
                .to_str()
                .ok_or(SystemError::InvalidInput("the file path is not UTF-8"))?;
            let url = NSURL::fileURLWithPath(&NSString::from_str(path));
            Retained::into_super(Retained::into_super(url))
        }
    };
    Ok(object)
}
