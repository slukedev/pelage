//! The share picker and revealing files in Finder.

use std::cell::RefCell;

use futures_channel::oneshot;
use gpui::{App, Task, Window};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSSharingService, NSSharingServicePicker, NSSharingServicePickerDelegate, NSView, NSWorkspace,
};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSObject, NSObjectProtocol, NSPoint, NSRect, NSRectEdge, NSSize,
    NSString, NSURL,
};

use super::{main_thread, rules};
use crate::core::system::{RevealRequest, ShareItem, ShareOutcome, ShareRequest, SystemError};
use crate::platform::macos::chrome::window_chrome::chrome_host;

struct PickerIvars {
    answer: RefCell<Option<oneshot::Sender<ShareOutcome>>>,
}

define_class!(
    // SAFETY: `NSObject` has no subclassing requirements and `PickerDelegate` does not
    // implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGSystemSharePickerDelegate"]
    #[ivars = PickerIvars]
    struct PickerDelegate;

    unsafe impl NSObjectProtocol for PickerDelegate {}

    unsafe impl NSSharingServicePickerDelegate for PickerDelegate {
        // AppKit calls this once as the picker closes: with the service the user chose, or nil.
        #[unsafe(method(sharingServicePicker:didChooseSharingService:))]
        fn did_choose(&self, _: &NSSharingServicePicker, service: Option<&NSSharingService>) {
            let outcome = match service {
                Some(_) => ShareOutcome::Shared,
                None => ShareOutcome::Cancelled,
            };
            if let Some(answer) = self.ivars().answer.borrow_mut().take() {
                // The task was dropped: nobody waits for the answer.
                let _ = answer.send(outcome);
            }
        }
    }
);

impl PickerDelegate {
    fn new(mtm: MainThreadMarker, answer: oneshot::Sender<ShareOutcome>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(PickerIvars {
            answer: RefCell::new(Some(answer)),
        });
        // SAFETY: `NSObject`'s `init` is its designated initializer.
        unsafe { msg_send![super(this), init] }
    }

    fn answered(&self) -> bool {
        self.ivars().answer.borrow().is_none()
    }
}

// The picker's `delegate` is weak and AppKit's own reference to the picker ends with its menu.
// An answered picker is let go at the next share, never from inside its own callback.
struct OpenPicker {
    _picker: Retained<NSSharingServicePicker>,
    delegate: Retained<PickerDelegate>,
}

thread_local! {
    static OPEN: RefCell<Vec<OpenPicker>> = const { RefCell::new(Vec::new()) };
}

fn string_object(text: &str) -> Retained<AnyObject> {
    Retained::into_super(Retained::into_super(NSString::from_str(text)))
}

fn url_object(url: Retained<NSURL>) -> Retained<AnyObject> {
    Retained::into_super(Retained::into_super(url))
}

/// Text as `NSString`, links as `NSURL`, files as file `NSURL`s.
fn share_objects(items: &[ShareItem]) -> Result<Retained<NSArray>, SystemError> {
    let objects = items
        .iter()
        .map(|item| match item {
            ShareItem::Text(text) => Ok(string_object(text)),
            ShareItem::Url(url) => NSURL::URLWithString(&NSString::from_str(url))
                .map(url_object)
                .ok_or(SystemError::InvalidInput(
                    "the link is not a URL macOS accepts",
                )),
            ShareItem::File(path) => NSURL::from_file_path(path)
                .map(url_object)
                .ok_or_else(|| SystemError::Failed("the file's path is not a file URL".into())),
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(NSArray::from_retained_slice(&objects))
}

fn present_picker(
    mtm: MainThreadMarker,
    items: &NSArray,
    host: &NSView,
    anchor: NSRect,
    answer: oneshot::Sender<ShareOutcome>,
) {
    OPEN.with_borrow_mut(|open| open.retain(|live| !live.delegate.answered()));
    // SAFETY: `items` holds only `NSString` and `NSURL` objects, which the picker takes.
    let picker =
        unsafe { NSSharingServicePicker::initWithItems(NSSharingServicePicker::alloc(), items) };
    let delegate = PickerDelegate::new(mtm, answer);
    picker.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    OPEN.with_borrow_mut(|open| {
        open.push(OpenPicker {
            _picker: picker.clone(),
            delegate,
        });
    });
    // The host view is flipped: `MaxY` puts the picker below the anchor.
    picker.showRelativeToRect_ofView_preferredEdge(anchor, host, NSRectEdge::MaxY);
}

/// Resolves the files off the main thread, then opens the share picker where the pointer is
/// (where the click that asked to share landed), else at the top middle of the window.
/// [`ShareOutcome::Shared`] once the user picks a service; closing the picker, or the window
/// closing under it, is [`ShareOutcome::Cancelled`].
pub(crate) fn share(
    request: ShareRequest,
    window: &Window,
    cx: &App,
) -> Task<Result<ShareOutcome, SystemError>> {
    let resolved = cx
        .background_executor()
        .spawn(async move { request.resolve() });
    window.to_async(cx).spawn(async move |cx| {
        let items = resolved.await?;
        let (host, anchor) = cx
            .update(|window, _| {
                let pointer = window.mouse_position();
                let viewport = window.viewport_size();
                let (x, y) = rules::share_anchor(
                    (pointer.x.to_f64(), pointer.y.to_f64()),
                    (viewport.width.to_f64(), viewport.height.to_f64()),
                );
                let anchor = NSRect::new(NSPoint::new(x, y), NSSize::new(1.0, 1.0));
                (chrome_host(window), anchor)
            })
            .map_err(|_| SystemError::Unavailable("the window closed".into()))?;
        let objects = share_objects(&items)?;
        let (answer, answered) = oneshot::channel();
        // Outside `update`: the picker's menu tracking must not run under GPUI's `App` borrow.
        present_picker(main_thread()?, &objects, &host, anchor, answer);
        Ok(answered.await.unwrap_or(ShareOutcome::Cancelled))
    })
}

/// Resolves the path off the main thread, then opens a Finder window with it selected.
pub(crate) fn reveal_in_file_manager(
    request: RevealRequest,
    _: &Window,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    let resolved = cx
        .background_executor()
        .spawn(async move { request.resolve() });
    cx.spawn(async move |_| {
        let path = resolved.await?;
        let url = NSURL::from_file_path(&path)
            .ok_or_else(|| SystemError::Failed("the path is not a file URL".into()))?;
        NSWorkspace::sharedWorkspace()
            .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
        Ok(())
    })
}
