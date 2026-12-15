use gpui::{
    AnyElement, AnyView, App, Bounds, DispatchPhase, EntityId, IntoElement, MouseDownEvent,
    ParentElement, Pixels, SharedString, StyleRefinement, Styled, TitlebarOptions, Window,
    WindowBackgroundAppearance, WindowOptions, div,
};

use crate::controls::toast::toast_layer;
use crate::core::element::wrapper_element;
use crate::platform::macos::appkit::focus_gpui;
use crate::platform::macos::host::NativeHost;

pub fn native_root(child: impl IntoElement) -> NativeRoot {
    NativeRoot {
        child: div()
            .relative()
            .size_full()
            .child(child)
            .child(toast_layer())
            .into_any_element(),
    }
}

/// Replays `view` from gpui's cache, its hosted AppKit views left placed; `fresh` draws it anew.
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
        let host = NativeHost::get(window, cx);
        let from = host.placed();
        self.child.paint(window, cx);
        host.keep(self.owner, from, self.fresh);
    }
}

wrapper_element!(NativeCached);

/// `child` drawn at `opacity`, the AppKit views it hosts faded with it.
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
        let host = NativeHost::get(window, cx);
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

    /// Linux only, the sidebar's header bar title; ignored elsewhere.
    pub fn sidebar_title(self, _: impl Into<SharedString>) -> Self {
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

    fn paint(&mut self, _: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        window.on_mouse_event(|_: &MouseDownEvent, phase, window, _| {
            if phase == DispatchPhase::Capture {
                focus_gpui(window);
            }
        });
        self.child.paint(window, cx);
        NativeHost::get(window, cx).commit();
    }
}

wrapper_element!(NativeRoot, before_layout: NativeHost::get);

pub fn window_options() -> WindowOptions {
    WindowOptions {
        window_background: WindowBackgroundAppearance::Transparent,
        titlebar: Some(TitlebarOptions {
            appears_transparent: true,
            ..Default::default()
        }),
        ..Default::default()
    }
}
