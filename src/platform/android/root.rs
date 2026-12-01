//! The window root: the Material surface colour edge to edge, the content, and the toast layer
//! over it, then the frame's hosted controls committed into the batch Kotlin applies. Content
//! keeps to the system bars through [`SidebarMetrics`], published from the window's insets as on
//! iPhone.

use gpui::{
    AnyElement, AnyView, App, Bounds, EntityId, IntoElement, ParentElement, Pixels, Rgba,
    SharedString, StyleRefinement, Styled, Window, WindowBackgroundAppearance, WindowOptions, div,
    px,
};

use crate::controls::toast::toast_layer;
use crate::core::element::wrapper_element;
use crate::core::sidebar::SidebarMetrics;
use crate::core::theme::{Appearance, Theme};
use crate::platform::android::host::NativeHost;
use crate::platform::android::{a11y, dialogs, menus, sidebar};

/// Material 3's baseline `surface`; dynamic colour arrives with the theme feed.
fn surface(cx: &App) -> Rgba {
    match Theme::global(cx).appearance {
        Appearance::Dark => gpui::rgb(0x141218),
        Appearance::Light => gpui::rgb(0xfef7ff),
    }
}

/// The window's content over Android's surface colour, edge to edge.
pub fn native_root(child: impl IntoElement) -> NativeRoot {
    NativeRoot {
        child: div()
            .relative()
            .size_full()
            .child(child)
            .child(toast_layer())
            .into_any_element(),
        title: None,
    }
}

pub struct NativeRoot {
    child: AnyElement,
    title: Option<SharedString>,
}

impl NativeRoot {
    /// The large title over the sidebar's list.
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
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
        window.paint_quad(gpui::fill(bounds, surface(cx)));
        self.child.paint(window, cx);
        sidebar::sync(self.title.as_ref(), window, cx);
        menus::sync(window, cx);
        a11y::sync(window, cx);
        dialogs::sync(window, cx);
        let host = NativeHost::get(window, cx);
        host.commit();
        host.finish_frame();
        publish_safe_area(window, cx);
    }
}

wrapper_element!(NativeRoot);

/// The system bars, cutout and keyboard as [`SidebarMetrics`], where content on every platform
/// starts.
fn publish_safe_area(window: &mut Window, cx: &mut App) {
    let viewport = window.viewport_size();
    let visible = window.fully_visible_bounds();
    // A sidebar's pages sit under their top app bar.
    let bar = if sidebar::installed(window, cx) {
        px(sidebar::APP_BAR)
    } else {
        px(0.)
    };
    let metrics = SidebarMetrics {
        left: visible.left(),
        top: visible.top() + bar,
        right: viewport.width - visible.right(),
        bottom: viewport.height - visible.bottom(),
        thickness: px(0.),
        collapsed: true,
    };
    if cx.try_global::<SidebarMetrics>() == Some(&metrics) {
        return;
    }
    let handle = window.window_handle();
    cx.defer(move |cx| {
        cx.set_global(metrics);
        let _ = handle.update(cx, |_, window, _| window.refresh());
    });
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
        let host = NativeHost::get(window, cx);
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
        let host = NativeHost::get(window, cx);
        let outer = host.alpha();
        host.set_alpha(outer * self.opacity);
        self.child.paint(window, cx);
        host.set_alpha(outer);
    }
}

wrapper_element!(NativeOpacity);

/// The whole activity, edge to edge: Android draws no title bar, and content keeps to the
/// system bars through the window's insets.
pub fn window_options() -> WindowOptions {
    WindowOptions {
        titlebar: None,
        window_background: WindowBackgroundAppearance::Opaque,
        ..Default::default()
    }
}
