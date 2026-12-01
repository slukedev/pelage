//! The window root until the control layer lands: the Material surface colour edge to edge,
//! the content, and the toast layer over it. Content keeps to the system bars through
//! [`SidebarMetrics`], published from the window's insets as on iPhone.

use gpui::{
    AnyElement, AnyView, App, ElementId, IntoElement, ParentElement, Rgba, SharedString,
    StyleRefinement, Styled, Window, WindowBackgroundAppearance, WindowOptions, div, px,
};

use crate::controls::toast::toast_layer;
use crate::core::element::{ComposedElement, composed_element};
use crate::core::sidebar::SidebarMetrics;
use crate::core::theme::{Appearance, Theme};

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
        id: "ng-root".into(),
        child: Some(child.into_any_element()),
    }
}

pub struct NativeRoot {
    id: ElementId,
    child: Option<AnyElement>,
}

impl NativeRoot {
    /// The large title of the sidebar's root list once navigation lands; ignored until then.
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
}

impl ComposedElement for NativeRoot {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        publish_safe_area(window, cx);
        div()
            .relative()
            .size_full()
            .bg(surface(cx))
            .children(self.child.take())
            .child(toast_layer())
            .into_any_element()
    }
}

composed_element!(NativeRoot);

/// The system bars, cutout and keyboard as [`SidebarMetrics`], where content on every platform
/// starts.
fn publish_safe_area(window: &mut Window, cx: &mut App) {
    let viewport = window.viewport_size();
    let visible = window.fully_visible_bounds();
    let metrics = SidebarMetrics {
        left: visible.left(),
        top: visible.top(),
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

/// Replays `view` from GPUI's cache; `fresh` draws it anew.
pub fn native_cached(view: impl Into<AnyView>, style: StyleRefinement, fresh: bool) -> AnyElement {
    let view = view.into();
    if fresh {
        view.into_any_element()
    } else {
        view.cached(style).into_any_element()
    }
}

/// `child` drawn at `opacity`.
pub fn native_opacity(opacity: f32, child: impl Styled + IntoElement) -> AnyElement {
    child.opacity(opacity).into_any_element()
}

pub type NativeCached = AnyElement;
pub type NativeOpacity = AnyElement;

/// The whole activity, edge to edge: Android draws no title bar, and content keeps to the
/// system bars through the window's insets.
pub fn window_options() -> WindowOptions {
    WindowOptions {
        titlebar: None,
        window_background: WindowBackgroundAppearance::Opaque,
        ..Default::default()
    }
}
