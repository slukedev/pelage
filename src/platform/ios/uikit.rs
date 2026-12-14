use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;

use gpui::{Bounds, Pixels, Window};
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, Sel};
use objc2::{ClassType, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{MainThreadMarker, NSObject};
use objc2_ui_kit::{UIEvent, UIResponder, UIView, UIViewAutoresizing, UIViewController};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// Runs app code that UIKit calls, aborting on a panic: unwinding through UIKit is undefined, and
/// realizer state a panic left half-updated is not safe to keep using.
pub(crate) fn guard<R>(run: impl FnOnce() -> R) -> R {
    match catch_unwind(AssertUnwindSafe(run)) {
        Ok(value) => value,
        Err(_) => {
            eprintln!("pelage: panic in a UIKit callback; aborting");
            std::process::abort()
        }
    }
}

define_class!(
    /// A slot's clipping box: touches that land on it and not on its control fall through to GPUI.
    #[unsafe(super(UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGContainer"]
    pub struct Container;

    impl Container {
        #[unsafe(method(hitTest:withEvent:))]
        fn hit_test(&self, point: CGPoint, event: *mut UIEvent) -> *mut UIView {
            // SAFETY: forwards UIKit's own arguments to the superclass implementation.
            let hit: *mut UIView = unsafe { msg_send![super(self), hitTest: point, withEvent: event] };
            if ptr::eq(hit.cast_const().cast::<Container>(), self) {
                ptr::null_mut()
            } else {
                hit
            }
        }
    }
);

impl Container {
    pub fn new(mtm: MainThreadMarker, frame: CGRect, clips: bool) -> Retained<Self> {
        // SAFETY: `initWithFrame:` is UIView's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![Self::alloc(mtm), initWithFrame: frame] };
        this.setClipsToBounds(clips);
        this
    }

    pub fn autoresize(&self) {
        self.setAutoresizingMask(
            UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
        );
    }
}

/// The view GPUI renders into, which hosts every UIKit control of its window.
pub fn gpui_view(window: &Window) -> Retained<UIView> {
    let handle = HasWindowHandle::window_handle(window)
        .expect("gpui's iOS window always exposes a UIKit window handle");
    let RawWindowHandle::UiKit(uikit) = handle.as_raw() else {
        unreachable!("the iOS realizer saw a non-UIKit window handle");
    };
    // SAFETY: the handle carries the live GPUIView of this window, retained here for the caller.
    unsafe { Retained::retain(uikit.ui_view.as_ptr().cast::<UIView>()) }
        .expect("gpui's UIKit handle always carries the view it renders into")
}

/// The view controller over [`gpui_view`], which presents and parents UIKit's controllers.
pub(crate) fn gpui_controller(window: &Window) -> Retained<UIViewController> {
    let handle = HasWindowHandle::window_handle(window)
        .expect("gpui's iOS window always exposes a UIKit window handle");
    let RawWindowHandle::UiKit(uikit) = handle.as_raw() else {
        unreachable!("the iOS realizer saw a non-UIKit window handle");
    };
    let controller = uikit
        .ui_view_controller
        .expect("gpui's UIKit handle always carries its view controller");
    // SAFETY: the handle carries the live root view controller of this window.
    unsafe { Retained::retain(controller.as_ptr().cast::<UIViewController>()) }
        .expect("the view controller pointer is not null")
}

pub fn to_rect(bounds: Bounds<Pixels>) -> CGRect {
    CGRect::new(
        CGPoint::new(bounds.origin.x.to_f64(), bounds.origin.y.to_f64()),
        CGSize::new(bounds.size.width.to_f64(), bounds.size.height.to_f64()),
    )
}

/// Scrolls the scroll view `view` is in until `view` shows above the keyboard, with UIKit's
/// own margin around it.
pub(crate) fn reveal(view: &UIView) {
    let mut parent = view.superview();
    while let Some(at) = parent {
        if let Some(scroller) = at.downcast_ref::<objc2_ui_kit::UIScrollView>() {
            let mut rect = view.convertRect_toView(view.bounds(), Some(scroller));
            rect.origin.y -= REVEAL_MARGIN;
            rect.size.height += 2. * REVEAL_MARGIN;
            scroller.scrollRectToVisible_animated(rect, true);
            return;
        }
        parent = at.superview();
    }
}

const REVEAL_MARGIN: f64 = 8.;

/// Ends editing in hosted fields so a touch on GPUI's content takes the keyboard away from them.
pub fn focus_gpui(window: &Window) {
    let view = gpui_view(window);
    for child in view.subviews().iter() {
        if child.isKindOfClass(Container::class()) {
            child.endEditing(false);
        }
    }
}

/// Sends a one-argument setter that UIKit answers by forwarding, as `UITextField` does some of
/// `UITextInputTraits`: objc2's debug check looks for the method on the class and would refuse.
///
/// # Safety
///
/// `selector` takes exactly one argument of type `T`, passed as the C ABI passes `T`, and
/// returns nothing.
pub(crate) unsafe fn send_forwarded<T: Copy>(receiver: &UIView, selector: Sel, value: T) {
    // SAFETY: `objc_msgSend` is called through the signature the caller vouches for.
    unsafe {
        let send: unsafe extern "C-unwind" fn(*const UIView, Sel, T) =
            std::mem::transmute(objc2::ffi::objc_msgSend as unsafe extern "C-unwind" fn());
        send(receiver, selector, value);
    }
}

thread_local! {
    static FITTING: RefCell<HashMap<(&'static str, u64), CGSize>> = RefCell::new(HashMap::new());
    static FITTING_GENERATION: Cell<u64> = const { Cell::new(0) };
}

/// A `0.0` or negative axis is UIKit declaring that axis free.
pub fn fitting_size(
    class: &'static str,
    measure: impl FnOnce(MainThreadMarker) -> CGSize,
) -> CGSize {
    fitting_size_keyed(class, 0, measure)
}

/// A control's measured size, kept until the text size, bold text or contrast changes.
pub fn fitting_size_keyed(
    class: &'static str,
    key: u64,
    measure: impl FnOnce(MainThreadMarker) -> CGSize,
) -> CGSize {
    if let Some(size) = FITTING.with_borrow(|cache| cache.get(&(class, key)).copied()) {
        return size;
    }
    let mtm = MainThreadMarker::new().expect("fitting_size is main-thread only");
    let size = measure(mtm);
    FITTING.with_borrow_mut(|cache| {
        // Keyed by content, so text that keeps changing would grow it without end.
        if cache.len() >= FITTING_LIMIT {
            cache.clear();
        }
        cache.insert((class, key), size)
    });
    size
}

const FITTING_LIMIT: usize = 512;

/// Every cached size is stale: Dynamic Type, Bold Text or the display scale changed.
pub(crate) fn forget_fitting_sizes() {
    FITTING.with_borrow_mut(HashMap::clear);
    FITTING_GENERATION.set(FITTING_GENERATION.get() + 1);
}

/// Bumped by [`forget_fitting_sizes`], so a measure memoized elsewhere can tell it is stale.
pub(crate) fn fitting_generation() -> u64 {
    FITTING_GENERATION.get()
}
