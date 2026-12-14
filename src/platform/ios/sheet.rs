//! A GPUI window presented as a page sheet: its view controller goes up from the frontmost
//! controller over the asking window, with UIKit's detents, grabber and swipe to dismiss. A swipe
//! down removes the GPUI window, which resolves the sheet's task. Removing the window any other
//! way dismisses the controller (gpui-ios does, for a dialog window).

use std::cell::RefCell;
use std::ptr::NonNull;

use block2::RcBlock;
use gpui::{AnyWindowHandle, App, AsyncWindowContext, Window};
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::CGFloat;
use objc2_foundation::{MainThreadMarker, NSArray, NSObject};
use objc2_ui_kit::{
    UIAdaptivePresentationControllerDelegate, UIModalPresentationStyle, UIPresentationController,
    UISheetPresentationControllerDetent, UISheetPresentationControllerDetentResolutionContext,
};

use crate::controls::sheet::{Detent, Sheet};
use crate::platform::ios::host::defer;
use crate::platform::ios::uikit::{gpui_controller, guard};

thread_local! {
    /// Each presented sheet's dismissal delegate, which UIKit holds only weakly.
    static DELEGATES: RefCell<Vec<(AnyWindowHandle, Retained<SheetDelegate>)>> =
        const { RefCell::new(Vec::new()) };
}

pub(crate) fn present(parent: &Window, sheet_window: AnyWindowHandle, sheet: &Sheet, cx: &mut App) {
    let mtm = MainThreadMarker::new().expect("gpui runs its windows on the main thread");
    let open = cx.windows();
    DELEGATES.with_borrow_mut(|delegates| delegates.retain(|(handle, _)| open.contains(handle)));
    let Ok((controller, async_cx)) = sheet_window.update(cx, |_, window, cx| {
        (gpui_controller(window), window.to_async(cx))
    }) else {
        return;
    };
    let mut presenter = gpui_controller(parent);
    while let Some(next) = presenter.presentedViewController() {
        presenter = next;
    }
    controller.setModalPresentationStyle(UIModalPresentationStyle::PageSheet);
    controller.setModalInPresentation(!sheet.dismissible);
    if let Some(presentation) = controller.sheetPresentationController() {
        let detents: Vec<Retained<UISheetPresentationControllerDetent>> = sheet
            .detents
            .iter()
            .map(|detent| detent_for(mtm, *detent))
            .collect();
        let refs: Vec<&UISheetPresentationControllerDetent> =
            detents.iter().map(|detent| &**detent).collect();
        presentation.setDetents(&NSArray::from_slice(&refs));
        presentation.setPrefersGrabberVisible(sheet.shows_grabber());
        presentation.setPrefersEdgeAttachedInCompactHeight(true);
    }
    if let Some(presentation) = controller.presentationController() {
        let delegate = SheetDelegate::new(mtm, async_cx);
        // SAFETY: the delegate is weak in UIKit and kept in `DELEGATES` until the sheet is gone.
        unsafe { presentation.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
        DELEGATES.with_borrow_mut(|delegates| delegates.push((sheet_window, delegate)));
    }
    presenter.presentViewController_animated_completion(&controller, true, None);
}

fn detent_for(
    mtm: MainThreadMarker,
    detent: Detent,
) -> Retained<UISheetPresentationControllerDetent> {
    match detent {
        Detent::Medium => UISheetPresentationControllerDetent::mediumDetent(mtm),
        Detent::Large => UISheetPresentationControllerDetent::largeDetent(mtm),
        Detent::Height(height) => {
            let height = CGFloat::from(f32::from(height));
            let resolver = RcBlock::new(
                move |_: NonNull<
                    ProtocolObject<dyn UISheetPresentationControllerDetentResolutionContext>,
                >| { height },
            );
            UISheetPresentationControllerDetent::customDetentWithIdentifier_resolver(
                None, &resolver, mtm,
            )
        }
    }
}

define_class!(
    /// Hears a sheet swiped away and closes its GPUI window a turn later.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGSheetDelegate"]
    #[ivars = AsyncWindowContext]
    struct SheetDelegate;

    unsafe impl NSObjectProtocol for SheetDelegate {}

    unsafe impl UIAdaptivePresentationControllerDelegate for SheetDelegate {
        #[unsafe(method(presentationControllerDidDismiss:))]
        fn did_dismiss(&self, _presentation: &UIPresentationController) {
            guard(|| defer(self.ivars(), |window, _| window.remove_window()))
        }
    }
);

impl SheetDelegate {
    fn new(mtm: MainThreadMarker, cx: AsyncWindowContext) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(cx);
        // SAFETY: NSObject's `init`.
        unsafe { msg_send![super(this), init] }
    }
}
