//! A GPUI window presented as a page sheet: its view controller goes up from the frontmost
//! controller over the asking window, with UIKit's detents, grabber and swipe to dismiss. A sheet
//! with a title or buttons sits in a navigation controller whose bar holds them: Cancel as the
//! close button, the primary action as the prominent confirm button, as SwiftUI's
//! `cancellationAction` and `confirmationAction` show on iOS 26 and later.
//!
//! A swipe down removes the GPUI window, which resolves the sheet's task. While the content has
//! edits the sheet is modal in presentation, and a swipe asks the content instead. Removing the
//! window any other way dismisses the controller (gpui-ios does, for a dialog window).

use std::cell::RefCell;
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use gpui::{AnyWindowHandle, App, AsyncWindowContext, Window};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::CGFloat;
use objc2_foundation::{MainThreadMarker, NSArray, NSObject, NSString};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIAction, UIAdaptivePresentationControllerDelegate, UIBarButtonItem,
    UIBarButtonItemStyle, UIBarButtonSystemItem, UIModalPresentationStyle, UINavigationController,
    UIPresentationController, UISheetPresentationController, UISheetPresentationControllerDetent,
    UISheetPresentationControllerDetentResolutionContext, UIViewController,
};

use crate::controls::sheet::{Chrome, Detent, Mount, Sheet, SheetHandle, SheetStyle};
use crate::platform::ios::host::defer;
use crate::platform::ios::uikit::{gpui_controller, guard};

thread_local! {
    /// Each presented sheet's dismissal delegate, which UIKit holds only weakly.
    static DELEGATES: RefCell<Vec<(AnyWindowHandle, Retained<SheetDelegate>)>> =
        const { RefCell::new(Vec::new()) };
}

/// The sheet's one surface: the grouped background a form sheet's list shows, resolved under the
/// sheet's own traits, which UIKit gives a presented sheet and not the page under it.
pub(crate) fn surface(window: &Window) -> gpui::Hsla {
    use objc2_ui_kit::UITraitEnvironment;
    let traits = crate::platform::ios::uikit::gpui_view(window).traitCollection();
    let color = objc2_ui_kit::UIColor::systemGroupedBackgroundColor()
        .resolvedColorWithTraitCollection(&traits);
    crate::platform::ios::system::color::from_uicolor(&color)
        .unwrap_or_else(crate::platform::ios::system::tokens::window_background)
}

pub(crate) fn present(
    parent: &Window,
    sheet_window: AnyWindowHandle,
    sheet: &Sheet,
    handle: &SheetHandle,
    cx: &mut App,
) {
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

    let (presented, bar): (Retained<UIViewController>, Option<Rc<Bar>>) = if sheet.has_chrome() {
        let bar = Bar::install(mtm, &controller, handle, &async_cx);
        bar.apply(&handle.chrome());
        let navigation = UINavigationController::initWithRootViewController(
            UINavigationController::alloc(mtm),
            &controller,
        );
        (Retained::into_super(navigation), Some(bar))
    } else {
        (controller.clone(), None)
    };
    let weak = Weak::from_retained(&presented);
    handle.mount(Mount {
        window: sheet_window,
        close: Rc::new(|window, _| window.remove_window()),
        changed: Some(Rc::new(move |chrome: &Chrome| {
            if let Some(bar) = &bar {
                bar.apply(chrome);
            }
            if let Some(presented) = weak.load() {
                presented.setModalInPresentation(!chrome.dismissible || chrome.has_edits);
            }
        })),
    });

    presented.setModalPresentationStyle(UIModalPresentationStyle::PageSheet);
    presented.setModalInPresentation(!handle.closes_freely());
    let detents = match sheet.style {
        SheetStyle::Sheet => sheet.detents.clone(),
        SheetStyle::Dialog => vec![Detent::Large],
    };
    if let Some(presentation) = presented.sheetPresentationController() {
        let made: Vec<Retained<UISheetPresentationControllerDetent>> = detents
            .iter()
            .map(|detent| detent_for(mtm, *detent, handle))
            .collect();
        let refs: Vec<&UISheetPresentationControllerDetent> =
            made.iter().map(|detent| &**detent).collect();
        presentation.setDetents(&NSArray::from_slice(&refs));
        presentation
            .setPrefersGrabberVisible(sheet.style == SheetStyle::Sheet && sheet.shows_grabber());
        presentation.setPrefersEdgeAttachedInCompactHeight(true);
        if detents.contains(&Detent::Fit) {
            let weak = Weak::from_retained(&presentation);
            handle.on_fit(Rc::new(move || refit(&weak)));
        }
    }
    if let Some(presentation) = presented.presentationController() {
        let delegate = SheetDelegate::new(mtm, async_cx, handle.clone());
        // SAFETY: the delegate is weak in UIKit and kept in `DELEGATES` until the sheet is gone.
        unsafe { presentation.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
        DELEGATES.with_borrow_mut(|delegates| delegates.push((sheet_window, delegate)));
    }
    presenter.presentViewController_animated_completion(&presented, true, None);
}

/// The content changed height: the `Fit` detent is resolved again, animated as UIKit animates
/// any detent change.
fn refit(presentation: &Weak<UISheetPresentationController>) {
    let Some(presentation) = presentation.load() else {
        return;
    };
    let target = presentation.clone();
    let changes = RcBlock::new(move || target.invalidateDetents());
    presentation.animateChanges(&changes);
}

type Height = Rc<dyn Fn() -> CGFloat>;

fn custom(
    mtm: MainThreadMarker,
    identifier: &str,
    height: Height,
) -> Retained<UISheetPresentationControllerDetent> {
    let resolver = RcBlock::new(
        move |context: NonNull<
            ProtocolObject<dyn UISheetPresentationControllerDetentResolutionContext>,
        >| {
            // SAFETY: UIKit passes a live context for the call.
            let most = unsafe { context.as_ref() }.maximumDetentValue();
            height().clamp(1., most.max(1.))
        },
    );
    UISheetPresentationControllerDetent::customDetentWithIdentifier_resolver(
        Some(&NSString::from_str(identifier)),
        &resolver,
        mtm,
    )
}

fn detent_for(
    mtm: MainThreadMarker,
    detent: Detent,
    handle: &SheetHandle,
) -> Retained<UISheetPresentationControllerDetent> {
    match detent {
        Detent::Medium => UISheetPresentationControllerDetent::mediumDetent(mtm),
        Detent::Large => UISheetPresentationControllerDetent::largeDetent(mtm),
        Detent::Height(height) => {
            let height = CGFloat::from(f32::from(height));
            custom(
                mtm,
                &format!("pelage.height.{height}"),
                Rc::new(move || height),
            )
        }
        Detent::Fit => {
            let handle = handle.clone();
            // Before the content has laid out, a modest height it then grows or shrinks to.
            let height = move || {
                let fit = handle.fit();
                CGFloat::from(if fit > 0. { fit } else { 320. })
            };
            custom(mtm, "pelage.fit", Rc::new(height))
        }
    }
}

/// The navigation bar's buttons, kept so a change from the content reaches them.
struct Bar {
    controller: Retained<UIViewController>,
    primary: Option<Retained<UIBarButtonItem>>,
}

impl Bar {
    fn install(
        mtm: MainThreadMarker,
        controller: &Retained<UIViewController>,
        handle: &SheetHandle,
        cx: &AsyncWindowContext,
    ) -> Rc<Self> {
        let chrome = handle.chrome();
        let item = |system: UIBarButtonSystemItem,
                    label: &str,
                    run: fn(&SheetHandle, &mut Window, &mut App)| {
            let (cx, handle) = (cx.clone(), handle.clone());
            let block = RcBlock::new(move |_: NonNull<UIAction>| {
                guard(|| {
                    let handle = handle.clone();
                    defer(&cx, move |window, cx| run(&handle, window, cx));
                })
            });
            // SAFETY: the block is valid for the call, and UIKit copies it into the action.
            let action = unsafe { UIAction::actionWithHandler(RcBlock::as_ptr(&block), mtm) };
            let made = UIBarButtonItem::initWithBarButtonSystemItem_primaryAction(
                UIBarButtonItem::alloc(mtm),
                system,
                Some(&action),
            );
            made.setAccessibilityLabel(Some(&NSString::from_str(label)), mtm);
            made
        };
        let cancel = chrome.cancel.as_ref().map(|label| {
            item(
                UIBarButtonSystemItem::Cancel,
                label,
                |handle, window, cx| handle.request_dismiss(true, window, cx),
            )
        });
        let primary = chrome.primary.as_ref().map(|label| {
            let made = item(UIBarButtonSystemItem::Done, label, |handle, window, cx| {
                handle.activate_primary(window, cx)
            });
            made.setStyle(UIBarButtonItemStyle::Prominent);
            made
        });
        let navigation = controller.navigationItem();
        navigation.setLeftBarButtonItem(cancel.as_deref());
        navigation.setRightBarButtonItem(primary.as_deref());
        Rc::new(Self {
            controller: controller.clone(),
            primary,
        })
    }

    fn apply(&self, chrome: &Chrome) {
        let title = chrome.title.as_deref().map(NSString::from_str);
        self.controller.setTitle(title.as_deref());
        if let Some(primary) = &self.primary {
            primary.setEnabled(chrome.primary_enabled);
        }
    }
}

define_class!(
    /// Hears a sheet swiped away and closes its GPUI window a turn later; hears a swipe on a
    /// sheet that is modal in presentation and asks the content.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGSheetDelegate"]
    #[ivars = (AsyncWindowContext, SheetHandle)]
    struct SheetDelegate;

    unsafe impl NSObjectProtocol for SheetDelegate {}

    unsafe impl UIAdaptivePresentationControllerDelegate for SheetDelegate {
        #[unsafe(method(presentationControllerDidDismiss:))]
        fn did_dismiss(&self, _presentation: &UIPresentationController) {
            guard(|| {
                self.ivars().1.closed();
                defer(&self.ivars().0, |window, _| window.remove_window());
            })
        }

        #[unsafe(method(presentationControllerDidAttemptToDismiss:))]
        fn did_attempt(&self, _presentation: &UIPresentationController) {
            guard(|| {
                let handle = self.ivars().1.clone();
                defer(&self.ivars().0, move |window, cx| {
                    handle.request_dismiss(false, window, cx);
                });
            })
        }
    }
);

impl SheetDelegate {
    fn new(mtm: MainThreadMarker, cx: AsyncWindowContext, handle: SheetHandle) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars((cx, handle));
        // SAFETY: NSObject's `init`.
        unsafe { msg_send![super(this), init] }
    }
}
