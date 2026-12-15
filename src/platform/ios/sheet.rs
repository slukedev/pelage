//! A GPUI window presented as a page sheet: its view controller goes up from the frontmost
//! controller over the asking window, with UIKit's detents, grabber and swipe to dismiss. A sheet
//! with a title or buttons sits in a navigation controller whose bar holds them: Cancel as the
//! close button, the primary action as the prominent confirm button, as SwiftUI's
//! `cancellationAction` and `confirmationAction` show on iOS 26 and later.
//!
//! A swipe down removes the GPUI window, which resolves the sheet's task. While the content has
//! edits the sheet is modal in presentation, and a swipe asks the content instead. Removing the
//! window any other way dismisses the controller (gpui-ios does, for a dialog window).
//!
//! Every sheet sits in a navigation controller, its bar hidden on a root page without chrome.
//! A page pushed with [`SheetHandle::push_page`] is a GPUI window of its own whose controller
//! UIKit pushes, so the back button, its long-press menu and the edge swipe are UIKit's; the
//! controller's delegate hears what UIKit popped and closes those windows.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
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
    UINavigationControllerDelegate, UIPresentationController, UISheetPresentationController,
    UISheetPresentationControllerDetent, UISheetPresentationControllerDetentResolutionContext,
    UIViewController,
};

use crate::controls::sheet::{
    Chrome, Detent, Mount, Sheet, SheetHandle, SheetPage, SheetStyle, mark_sheet_window,
};
use crate::platform::ios::host::defer;
use crate::platform::ios::uikit::{gpui_controller, guard};

thread_local! {
    /// Each presented sheet's dismissal delegate, which UIKit holds only weakly.
    static DELEGATES: RefCell<Vec<(AnyWindowHandle, Retained<SheetDelegate>)>> =
        const { RefCell::new(Vec::new()) };
    /// Each sheet's navigation delegate, held for the same reason.
    static NAV_DELEGATES: RefCell<Vec<(AnyWindowHandle, Retained<PagesDelegate>)>> =
        const { RefCell::new(Vec::new()) };
}

/// Pushes and pops a sheet's navigation controller for [`SheetHandle`].
pub(crate) trait PageNavigator {
    fn push(&self, page: AnyWindowHandle, cx: &mut App);
    /// Pops `count` pages, animated as UIKit pops. Answers how many of them were still waiting
    /// to be pushed, which UIKit never showed, so the caller closes them itself.
    fn pop(&self, count: usize, cx: &mut App) -> usize;
    /// Enables or disables the action of the page at `depth` (1 is the first pushed page).
    fn page_primary_enabled(&self, depth: usize, enabled: bool);
}

/// Pages pushed while another push is still animating. UIKit defers such a push until the first
/// one lands, and its `didShow` for the first then counts one page too few, so a page pushed right
/// after another had its window closed under it. They wait here, and `didShow` pushes the next.
#[derive(Default)]
struct Pushes {
    waiting: RefCell<VecDeque<Retained<UIViewController>>>,
    /// A push of ours is animating: set when it starts, cleared when UIKit shows the page.
    animating: Cell<bool>,
}

impl Pushes {
    fn push_now(&self, navigation: &UINavigationController, controller: &UIViewController) {
        self.animating.set(true);
        navigation.pushViewController_animated(controller, true);
    }
}

struct Navigator {
    navigation: Weak<UINavigationController>,
    pushes: Rc<Pushes>,
}

impl PageNavigator for Navigator {
    fn push(&self, page: AnyWindowHandle, cx: &mut App) {
        let Some(navigation) = self.navigation.load() else {
            return;
        };
        let Ok(controller) = page.update(cx, |_, window, _| gpui_controller(window)) else {
            return;
        };
        let mut waiting = self.pushes.waiting.borrow_mut();
        if self.pushes.animating.get() || !waiting.is_empty() {
            waiting.push_back(controller);
            log::info!(
                "sheet: a page push waits for the one animating ({} waiting)",
                waiting.len()
            );
            return;
        }
        drop(waiting);
        self.pushes.push_now(&navigation, &controller);
    }

    fn pop(&self, count: usize, _: &mut App) -> usize {
        let dropped = {
            let mut waiting = self.pushes.waiting.borrow_mut();
            let dropped = count.min(waiting.len());
            let keep = waiting.len() - dropped;
            waiting.truncate(keep);
            dropped
        };
        let count = count - dropped;
        let Some(navigation) = self.navigation.load() else {
            return dropped;
        };
        let controllers = navigation.viewControllers();
        let len = controllers.len();
        if count == 0 || len < 2 {
            return dropped;
        }
        if count >= len - 1 {
            let _ = navigation.popToRootViewControllerAnimated(true);
        } else {
            let to = controllers.objectAtIndex(len - 1 - count);
            let _ = navigation.popToViewController_animated(&to, true);
        }
        dropped
    }

    fn page_primary_enabled(&self, depth: usize, enabled: bool) {
        let Some(navigation) = self.navigation.load() else {
            return;
        };
        let controllers = navigation.viewControllers();
        if depth == 0 || depth >= controllers.len() {
            return;
        }
        let item = controllers.objectAtIndex(depth).navigationItem();
        if let Some(primary) = item.rightBarButtonItem() {
            primary.setEnabled(enabled);
        }
    }
}

/// Opens a pushed page's GPUI window, drawn as a sheet's content is, under the page's bar.
pub(crate) fn open_page<V: gpui::Render + 'static>(
    handle: &SheetHandle,
    page: SheetPage,
    _window: &mut Window,
    cx: &mut App,
    build: impl FnOnce(&SheetHandle, &mut Window, &mut gpui::Context<V>) -> V + 'static,
) -> Option<AnyWindowHandle> {
    use gpui::{AppContext, Bounds, WindowBounds, WindowKind, WindowOptions, px, size};
    let options = WindowOptions {
        kind: WindowKind::Dialog,
        titlebar: None,
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(390.), px(600.)),
            cx,
        ))),
        ..WindowOptions::default()
    };
    let held = handle.clone();
    let opened = cx
        .open_window(options, move |window, cx| {
            mark_sheet_window(window.window_handle().window_id(), true);
            let content = cx.new(|cx| build(&held, window, cx));
            cx.new(|cx| {
                crate::platform::apple::sheet_frame::SheetRoot::page(held.clone(), content, cx)
            })
        })
        .ok()?;
    let window: AnyWindowHandle = opened.into();
    apply_page(handle, window, &page, cx);
    Some(window)
}

/// Sets a pushed page's bar from `page`: when it opens, and again from
/// [`SheetHandle::replace_top_page`].
pub(crate) fn apply_page(
    handle: &SheetHandle,
    window: AnyWindowHandle,
    page: &SheetPage,
    cx: &mut App,
) {
    let _ = window.update(cx, |_, window, cx| {
        let controller = gpui_controller(window);
        let item = controller.navigationItem();
        item.setTitle(Some(&NSString::from_str(&page.title)));
        set_subtitle(&item, page.subtitle.as_deref());
        // UIKit also turns the edge swipe off while the back button is hidden.
        item.setHidesBackButton_animated(!page.can_pop, true);
        item.setLeftBarButtonItem(None);
        item.setRightBarButtonItem(None);
        page_buttons(&item, page, handle, &window.to_async(cx));
    });
}

/// A page's own Close beside its back button and its action as the confirm button.
fn page_buttons(
    item: &objc2_ui_kit::UINavigationItem,
    page: &SheetPage,
    handle: &SheetHandle,
    cx: &AsyncWindowContext,
) {
    let mtm = MainThreadMarker::new().expect("gpui runs its windows on the main thread");
    let button = |system, label: &str, run: Rc<dyn Fn(&SheetHandle, &mut Window, &mut App)>| {
        let (cx, handle) = (cx.clone(), handle.clone());
        let block = RcBlock::new(move |_: NonNull<UIAction>| {
            guard(|| {
                let (handle, run) = (handle.clone(), run.clone());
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
    if let Some(label) = &page.cancel {
        let system = if page.cancel_done {
            UIBarButtonSystemItem::Done
        } else {
            UIBarButtonSystemItem::Close
        };
        let close = button(
            system,
            label,
            Rc::new(|handle, window, cx| handle.request_dismiss(true, window, cx)),
        );
        if page.cancel_done && page.done_trailing && page.primary.is_none() {
            item.setRightBarButtonItem(Some(&close));
        } else {
            item.setLeftItemsSupplementBackButton(true);
            item.setLeftBarButtonItem(Some(&close));
        }
    }
    if let Some(label) = &page.primary {
        let next = button(
            UIBarButtonSystemItem::Done,
            label,
            Rc::new(|handle, window, cx| handle.activate_primary(window, cx)),
        );
        next.setStyle(UIBarButtonItemStyle::Prominent);
        next.setEnabled(page.primary_enabled);
        item.setRightBarButtonItem(Some(&next));
    }
}

/// Closes a page's GPUI window once UIKit no longer shows it.
pub(crate) fn mark_window_closed(window: AnyWindowHandle, cx: &mut App) {
    mark_sheet_window(window.window_id(), false);
    let _ = window.update(cx, |_, window, _| window.remove_window());
}

/// iOS 26's navigation bar subtitle, where the system has it.
fn set_subtitle(item: &objc2_ui_kit::UINavigationItem, subtitle: Option<&str>) {
    if !item.respondsToSelector(objc2::sel!(setSubtitle:)) {
        return;
    }
    let subtitle = subtitle.map(NSString::from_str);
    // SAFETY: `setSubtitle:` takes an optional NSString, checked to exist above.
    let _: () = unsafe { msg_send![item, setSubtitle: subtitle.as_deref()] };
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

    let chrome = sheet.has_chrome();
    let bar = chrome.then(|| {
        let bar = Bar::install(mtm, &controller, handle, &async_cx);
        bar.apply(&handle.chrome());
        bar
    });
    let navigation = UINavigationController::initWithRootViewController(
        UINavigationController::alloc(mtm),
        &controller,
    );
    // A root page without chrome has no bar; a pushed page always has one.
    navigation.setNavigationBarHidden_animated(!chrome, false);
    let pushes = Rc::new(Pushes::default());
    let pages = PagesDelegate::new(
        mtm,
        handle.clone(),
        !chrome,
        pushes.clone(),
        async_cx.clone(),
    );
    // SAFETY: the delegate is weak in UIKit and kept in `NAV_DELEGATES` until the sheet is gone.
    unsafe { navigation.setDelegate(Some(ProtocolObject::from_ref(&*pages))) };
    NAV_DELEGATES.with_borrow_mut(|delegates| {
        delegates.retain(|(handle, _)| open.contains(handle));
        delegates.push((sheet_window, pages));
    });
    handle.set_navigator(Rc::new(Navigator {
        navigation: Weak::from_retained(&navigation),
        pushes,
    }));
    let presented: Retained<UIViewController> = Retained::into_super(navigation);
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

/// The cancel button's label, whether it is Done and whether it sits trailing, and the
/// primary's label.
type Made = (Option<(String, bool, bool)>, Option<String>);

/// The navigation bar's buttons, kept so a change from the content reaches them.
struct Bar {
    controller: Retained<UIViewController>,
    cancel: RefCell<Option<Retained<UIBarButtonItem>>>,
    primary: RefCell<Option<Retained<UIBarButtonItem>>>,
    /// What the buttons were made for: a change of either remakes them.
    made: RefCell<Option<Made>>,
    mtm: MainThreadMarker,
    cx: AsyncWindowContext,
    handle: SheetHandle,
}

impl Bar {
    fn install(
        mtm: MainThreadMarker,
        controller: &Retained<UIViewController>,
        handle: &SheetHandle,
        cx: &AsyncWindowContext,
    ) -> Rc<Self> {
        let bar = Rc::new(Self {
            controller: controller.clone(),
            cancel: RefCell::new(None),
            primary: RefCell::new(None),
            made: RefCell::new(None),
            mtm,
            cx: cx.clone(),
            handle: handle.clone(),
        });
        bar.remake(&handle.chrome());
        bar
    }

    fn item(
        &self,
        system: UIBarButtonSystemItem,
        label: &str,
        run: fn(&SheetHandle, &mut Window, &mut App),
    ) -> Retained<UIBarButtonItem> {
        let (cx, handle) = (self.cx.clone(), self.handle.clone());
        let block = RcBlock::new(move |_: NonNull<UIAction>| {
            guard(|| {
                let handle = handle.clone();
                defer(&cx, move |window, cx| run(&handle, window, cx));
            })
        });
        // SAFETY: the block is valid for the call, and UIKit copies it into the action.
        let action = unsafe { UIAction::actionWithHandler(RcBlock::as_ptr(&block), self.mtm) };
        let made = UIBarButtonItem::initWithBarButtonSystemItem_primaryAction(
            UIBarButtonItem::alloc(self.mtm),
            system,
            Some(&action),
        );
        made.setAccessibilityLabel(Some(&NSString::from_str(label)), self.mtm);
        made
    }

    /// Makes the buttons the chrome asks for: Cancel as the close button, or Done's checkmark
    /// for a sheet with nothing to lose, and the primary action as the prominent confirm button.
    fn remake(&self, chrome: &Chrome) {
        let trailing = chrome.cancel_done && chrome.done_trailing && chrome.primary.is_none();
        let wanted = (
            chrome
                .cancel
                .as_ref()
                .map(|label| (label.to_string(), chrome.cancel_done, trailing)),
            chrome.primary.as_ref().map(|label| label.to_string()),
        );
        if self.made.borrow().as_ref() == Some(&wanted) {
            return;
        }
        let cancel = wanted.0.as_ref().map(|(label, done, _)| {
            let system = if *done {
                UIBarButtonSystemItem::Done
            } else {
                UIBarButtonSystemItem::Cancel
            };
            self.item(system, label, |handle, window, cx| {
                handle.request_dismiss(true, window, cx)
            })
        });
        let primary = wanted.1.as_ref().map(|label| {
            let made = self.item(UIBarButtonSystemItem::Done, label, |handle, window, cx| {
                handle.activate_primary(window, cx)
            });
            made.setStyle(UIBarButtonItemStyle::Prominent);
            made
        });
        let navigation = self.controller.navigationItem();
        if trailing {
            navigation.setLeftBarButtonItem(None);
            navigation.setRightBarButtonItem(cancel.as_deref());
        } else {
            navigation.setLeftBarButtonItem(cancel.as_deref());
            navigation.setRightBarButtonItem(primary.as_deref());
        }
        *self.cancel.borrow_mut() = cancel;
        *self.primary.borrow_mut() = primary;
        *self.made.borrow_mut() = Some(wanted);
    }

    fn apply(&self, chrome: &Chrome) {
        self.remake(chrome);
        let title = chrome.title.as_deref().map(NSString::from_str);
        self.controller.setTitle(title.as_deref());
        set_subtitle(
            &self.controller.navigationItem(),
            chrome.subtitle.as_deref(),
        );
        if let Some(primary) = &*self.primary.borrow() {
            primary.setEnabled(chrome.primary_enabled);
        }
    }
}

/// What a sheet's navigation controller delegate keeps: the sheet, and whether its root page
/// hides the bar.
struct PagesIvars {
    handle: SheetHandle,
    bare_root: bool,
    pushes: Rc<Pushes>,
    cx: AsyncWindowContext,
}

define_class!(
    /// Hears UIKit show a page after a push or pop. Pages UIKit popped (the back button, its
    /// menu, the edge swipe, or a pop the content asked for) close their GPUI windows.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGSheetPagesDelegate"]
    #[ivars = PagesIvars]
    struct PagesDelegate;

    unsafe impl NSObjectProtocol for PagesDelegate {}

    unsafe impl UINavigationControllerDelegate for PagesDelegate {
        #[unsafe(method(navigationController:willShowViewController:animated:))]
        fn will_show(
            &self,
            navigation: &UINavigationController,
            _shown: &UIViewController,
            animated: bool,
        ) {
            guard(|| {
                // The bar follows the page: hidden only on a bare root.
                let at_root = navigation.viewControllers().len() <= 1;
                let hidden = at_root && self.ivars().bare_root;
                if navigation.isNavigationBarHidden() != hidden {
                    navigation.setNavigationBarHidden_animated(hidden, animated);
                }
            })
        }

        #[unsafe(method(navigationController:didShowViewController:animated:))]
        fn did_show(
            &self,
            navigation: &UINavigationController,
            _shown: &UIViewController,
            _animated: bool,
        ) {
            guard(|| {
                let pushes = &self.ivars().pushes;
                pushes.animating.set(false);
                // Pages still waiting to be pushed are not popped.
                let shown = navigation.viewControllers().len().saturating_sub(1);
                let waiting = pushes.waiting.borrow().len();
                let pages = self.ivars().handle.depth();
                log::info!("sheet: UIKit shows page {shown} of {pages}, {waiting} waiting");
                let popped = self.ivars().handle.truncate_pages(shown + waiting);
                let next = pushes.waiting.borrow_mut().pop_front();
                if let Some(next) = next {
                    pushes.push_now(navigation, &next);
                }
                let windows: Vec<AnyWindowHandle> = popped
                    .into_iter()
                    .filter_map(|entry| entry.window)
                    .collect();
                if windows.is_empty() {
                    return;
                }
                defer(&self.ivars().cx, move |_, cx| {
                    for window in windows {
                        mark_window_closed(window, cx);
                    }
                });
            })
        }
    }
);

impl PagesDelegate {
    fn new(
        mtm: MainThreadMarker,
        handle: SheetHandle,
        bare_root: bool,
        pushes: Rc<Pushes>,
        cx: AsyncWindowContext,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(PagesIvars {
            handle,
            bare_root,
            pushes,
            cx,
        });
        // SAFETY: NSObject's `init`.
        unsafe { msg_send![super(this), init] }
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
