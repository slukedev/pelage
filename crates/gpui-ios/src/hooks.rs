//! The public hooks a UIKit realizer uses to host native views over a GPUI window.

use crate::{guard, window::WindowState};
use block2::RcBlock;
use gpui::WindowInsets;
use objc2::{
    ClassType, MainThreadMarker, msg_send,
    rc::{Retained, Weak as ObjcWeak},
    runtime::{AnyClass, ProtocolObject},
};
use objc2_ui_kit::{
    UITraitAccessibilityContrast, UITraitChangeRegistration, UITraitCollection,
    UITraitDisplayScale, UITraitEnvironment, UITraitHorizontalSizeClass, UITraitLayoutDirection,
    UITraitLegibilityWeight, UITraitPreferredContentSizeCategory, UITraitUserInterfaceStyle,
    UITraitVerticalSizeClass, UIView, UIViewController,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::{Cell, RefCell},
    ptr::NonNull,
    rc::{Rc, Weak},
};

/// A trait of the window's `UITraitCollection` that [`NativeWindow::observe_traits`] can watch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Trait {
    UserInterfaceStyle,
    PreferredContentSizeCategory,
    AccessibilityContrast,
    LegibilityWeight,
    LayoutDirection,
    HorizontalSizeClass,
    VerticalSizeClass,
    DisplayScale,
}

impl Trait {
    fn class(self) -> &'static AnyClass {
        match self {
            Self::UserInterfaceStyle => UITraitUserInterfaceStyle::class(),
            Self::PreferredContentSizeCategory => UITraitPreferredContentSizeCategory::class(),
            Self::AccessibilityContrast => UITraitAccessibilityContrast::class(),
            Self::LegibilityWeight => UITraitLegibilityWeight::class(),
            Self::LayoutDirection => UITraitLayoutDirection::class(),
            Self::HorizontalSizeClass => UITraitHorizontalSizeClass::class(),
            Self::VerticalSizeClass => UITraitVerticalSizeClass::class(),
            Self::DisplayScale => UITraitDisplayScale::class(),
        }
    }
}

type InsetsCallback = Rc<RefCell<dyn FnMut(&WindowInsets)>>;

#[derive(Default)]
pub(crate) struct Observers {
    next_id: Cell<u64>,
    insets: RefCell<Vec<(u64, InsetsCallback)>>,
}

impl Observers {
    pub(crate) fn insets_changed(&self, insets: &WindowInsets) {
        let callbacks: Vec<InsetsCallback> = self
            .insets
            .borrow()
            .iter()
            .map(|(_, callback)| callback.clone())
            .collect();
        for callback in callbacks {
            if let Ok(mut callback) = callback.try_borrow_mut() {
                callback(insets);
            }
        }
    }
}

/// Unsubscribes when dropped.
#[must_use = "dropping a Subscription unsubscribes"]
pub struct Subscription(pub(crate) Option<Box<dyn FnOnce()>>);

impl Subscription {
    /// Keeps the subscription for the window's lifetime.
    pub fn detach(mut self) {
        self.0.take();
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(unsubscribe) = self.0.take() {
            unsubscribe();
        }
    }
}

/// A GPUI window's UIKit side: the root `GPUIView` (where hosted UIKit views go), its view
/// controller (for presenting), its traits and its insets.
///
/// Get one from anything with a window handle, such as `gpui::Window`. Main thread only.
/// Callbacks never run inside a GPUI update: they run on a later main-queue turn when UIKit
/// reports a change while GPUI is on the stack.
///
/// It does not keep the window alive, so callbacks may capture it freely. Once the window
/// closes, getters return `None` and everything else does nothing.
#[derive(Clone)]
pub struct NativeWindow {
    window: Weak<WindowState>,
}

impl NativeWindow {
    /// The UIKit window behind `handle`, or `None` off the main thread or for a handle that is
    /// not a gpui_ios window.
    pub fn from_window_handle(handle: &impl HasWindowHandle) -> Option<Self> {
        MainThreadMarker::new()?;
        let RawWindowHandle::UiKit(handle) = handle.window_handle().ok()?.as_raw() else {
            return None;
        };
        // SAFETY: a UiKit window handle's `ui_view` is a live UIView while the handle is
        // borrowed; it is only read here, on the main thread, and then checked to be a GPUIView.
        let view: &UIView = unsafe { handle.ui_view.cast::<UIView>().as_ref() };
        WindowState::from_view(view).map(|window| Self {
            window: Rc::downgrade(&window),
        })
    }

    fn open(&self) -> Option<Rc<WindowState>> {
        self.window.upgrade().filter(|window| !window.is_closed())
    }

    /// The root view. Hosted UIKit views are its subviews; UIKit hit testing sends touches on
    /// them to them and touches anywhere else to GPUI.
    pub fn view(&self) -> Option<Retained<UIView>> {
        Some(Retained::into_super(self.open()?.view.clone()))
    }

    /// The scene's root view controller, for presenting alerts, sheets and pickers.
    pub fn view_controller(&self) -> Option<Retained<UIViewController>> {
        Some(Retained::into_super(self.open()?.controller.clone()))
    }

    pub fn trait_collection(&self) -> Option<Retained<UITraitCollection>> {
        Some(self.open()?.view.traitCollection())
    }

    /// The safe area and keyboard insets, in GPUI pixels (points).
    pub fn insets(&self) -> Option<WindowInsets> {
        Some(self.open()?.insets())
    }

    /// Marks the frame being painted as one that moved or resized hosted UIKit views. That
    /// frame's drawable is presented inside the CATransaction carrying the UIKit changes
    /// (`presentsWithTransaction`), so GPUI content and the views over it land on the same
    /// refresh. Other frames present straight from the GPU without waiting on the main thread.
    /// Call it from paint, where the views are committed; it costs one flag.
    pub fn sync_next_present(&self) {
        if let Some(window) = self.open() {
            window.sync_next_present();
        }
    }

    /// Marks the frame being painted as one that added, removed, restacked, showed or hid hosted
    /// UIKit views: it presents as [`Self::sync_next_present`] does, and VoiceOver reads the
    /// hosted views again after it. Frames that only move views should not call it, so
    /// following a scroll never makes VoiceOver walk the view tree. It costs one flag.
    pub fn hosted_views_changed(&self) {
        if let Some(window) = self.open() {
            window.hosted_views_changed();
        }
    }

    /// Draws the frame GPUI has been asked for now, inside the UIKit pass that is running,
    /// rather than on the next display link tick. For content that follows a UIKit view: call
    /// it from a scroll view's `scrollViewDidScroll:` after marking the window dirty, and the
    /// content moves in the same transaction as the scroll. Does nothing inside a GPUI callback
    /// or a frame.
    pub fn draw_now(&self) {
        if let Some(window) = self.open() {
            window.follow_frame();
        }
    }

    /// Whether the general pasteboard holds text or an image, for enabling a Paste command.
    /// It never reads the contents, so it never shows iOS's paste permission prompt; read only
    /// when the person pastes (`cx.read_from_clipboard()`).
    pub fn can_paste(&self) -> bool {
        crate::pasteboard::can_paste()
    }

    /// Calls `callback` after the insets change, once per change.
    pub fn observe_insets(&self, callback: impl FnMut(&WindowInsets) + 'static) -> Subscription {
        let Some(window) = self.open() else {
            return Subscription(None);
        };
        let observers = &window.observers;
        let id = observers.next_id.get();
        observers.next_id.set(id + 1);
        let callback: InsetsCallback = Rc::new(RefCell::new(callback));
        observers.insets.borrow_mut().push((id, callback));
        let window = Rc::downgrade(&window);
        Subscription(Some(Box::new(move || {
            if let Some(window) = window.upgrade() {
                window
                    .observers
                    .insets
                    .borrow_mut()
                    .retain(|(other, _)| *other != id);
            }
        })))
    }

    /// Calls `callback` with the new trait collection after any of `traits` changes, using
    /// `registerForTraitChanges:withHandler:` on the root view.
    pub fn observe_traits(
        &self,
        traits: &[Trait],
        callback: impl FnMut(&UITraitCollection) + 'static,
    ) -> Subscription {
        let Some(window) = self.open() else {
            return Subscription(None);
        };
        let callback = Rc::new(RefCell::new(callback));
        let view = ObjcWeak::from_retained(&window.view);
        let handler = RcBlock::new(
            move |_: NonNull<ProtocolObject<dyn UITraitEnvironment>>,
                  _: NonNull<UITraitCollection>| {
                let callback = callback.clone();
                let view = view.clone();
                crate::platform::defer_on_main(move |_| {
                    let Some(view) = view.load() else { return };
                    if let Ok(mut callback) = callback.try_borrow_mut() {
                        guard(|| callback(&view.traitCollection()));
                    }
                });
            },
        );
        let classes: Vec<&AnyClass> = traits.iter().map(|t| t.class()).collect();
        let traits = crate::window::trait_array(&classes);
        // SAFETY: `registerForTraitChanges:withHandler:` takes an array of UITraitDefinition
        // classes and a handler block, and returns the registration that unregisters it.
        let registration: Retained<ProtocolObject<dyn UITraitChangeRegistration>> = unsafe {
            msg_send![&*window.view, registerForTraitChanges: &*traits, withHandler: &*handler]
        };
        let view = ObjcWeak::from_retained(&window.view);
        Subscription(Some(Box::new(move || {
            if let Some(view) = view.load() {
                // SAFETY: `registration` came from this view's `registerForTraitChanges:`.
                let _: () = unsafe { msg_send![&*view, unregisterForTraitChanges: &*registration] };
            }
        })))
    }
}
