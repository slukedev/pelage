use gpui::{
    AnyElement, AnyView, App, Bounds, DispatchPhase, EntityId, IntoElement, MouseDownEvent,
    ParentElement, Pixels, SharedString, StyleRefinement, Styled, Window, div,
};

use crate::controls::toast::toast_layer;
use crate::core::element::wrapper_element;
use crate::platform::windows::surface::WinHost;
use crate::platform::windows::{menus, sidebar};

/// The window's content, with the menu bar on top once menus are installed. Commits the hosted
/// controls once per frame.
pub fn native_root(child: impl IntoElement) -> NativeRoot {
    NativeRoot {
        child: div()
            .size_full()
            .flex()
            .flex_col()
            .child(menus::menu_bar())
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(child)
                    .child(toast_layer()),
            )
            .into_any_element(),
    }
}

/// Replays `view` from GPUI's cache, its hosted controls left placed; `fresh` draws it anew.
pub fn native_cached(
    view: impl Into<AnyView>,
    style: StyleRefinement,
    fresh: bool,
) -> NativeCached {
    let view = view.into();
    NativeCached {
        owner: view.entity_id(),
        fresh,
        child: if fresh {
            view.into_any_element()
        } else {
            view.cached(style).into_any_element()
        },
    }
}

pub struct NativeCached {
    owner: EntityId,
    fresh: bool,
    child: AnyElement,
}

impl NativeCached {
    fn paint(&mut self, _: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let host = WinHost::get(window, cx);
        let from = host.placed();
        self.child.paint(window, cx);
        host.keep(self.owner, from, self.fresh);
    }
}

wrapper_element!(NativeCached);

/// `child` drawn at `opacity`, the controls it hosts faded with it.
pub fn native_opacity(opacity: f32, child: impl Styled + IntoElement) -> NativeOpacity {
    NativeOpacity {
        opacity,
        child: child.opacity(opacity).into_any_element(),
    }
}

pub struct NativeOpacity {
    opacity: f32,
    child: AnyElement,
}

impl NativeOpacity {
    fn paint(&mut self, _: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let host = WinHost::get(window, cx);
        let outer = host.alpha();
        host.set_alpha(outer * self.opacity);
        self.child.paint(window, cx);
        host.set_alpha(outer);
    }
}

wrapper_element!(NativeOpacity);

pub struct NativeRoot {
    child: AnyElement,
}

impl NativeRoot {
    /// Linux only, the header bar's title; set the window's title elsewhere.
    pub fn title(self, _: impl Into<SharedString>) -> Self {
        self
    }

    /// Linux only; ignored elsewhere.
    pub fn subtitle(self, _: impl Into<SharedString>) -> Self {
        self
    }

    /// Linux only, a control at the header bar's start; ignored elsewhere.
    pub fn header_start(self, _: impl IntoElement) -> Self {
        self
    }

    /// Linux only, a control at the header bar's end; ignored elsewhere.
    pub fn header_end(self, _: impl IntoElement) -> Self {
        self
    }

    /// Linux only; ignored elsewhere.
    pub fn header_bar(self, _: bool) -> Self {
        self
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let host = WinHost::get(window, cx);
        host.inspect(|surface, _| surface.sync(window, cx));
        // A click on GPUI's content takes the keyboard back from whichever island had it.
        let shared = host.inspect(|surface, _| surface.shared().clone());
        window.on_mouse_event(move |_: &MouseDownEvent, phase, _, _| {
            if phase == DispatchPhase::Capture {
                shared.focus_gpui();
            }
        });
        menus::flush(cx);
        self.child.paint(window, cx);
        sidebar::sync(window, cx, bounds);
        host.commit();
    }
}

wrapper_element!(NativeRoot, before_layout: WinHost::get);
