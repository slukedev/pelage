use gpui::{
    AnyElement, AnyView, App, Bounds, DispatchPhase, EntityId, IntoElement, MouseDownEvent,
    ParentElement, Pixels, SharedString, StyleRefinement, Styled, Window,
    WindowBackgroundAppearance, WindowOptions, div, px,
};

use crate::controls::toast::toast_layer;
use crate::core::element::wrapper_element;
use crate::core::sidebar::SidebarMetrics;
use crate::platform::ios::haptics;
use crate::platform::ios::host::NativeHost;
use crate::platform::ios::navigation::{content_top, navigation_page, set_root_title};
use crate::platform::ios::system::tokens;
use crate::platform::ios::tabs;
use crate::platform::ios::uikit::focus_gpui;

/// iOS gives a window no background of its own, so the root paints the window colour.
pub fn native_root(child: impl IntoElement) -> NativeRoot {
    NativeRoot {
        child: div()
            .relative()
            .size_full()
            .bg(tokens::window_background())
            .child(navigation_page(
                div().size_full().child(child).into_any_element(),
            ))
            .child(toast_layer())
            .into_any_element(),
        title: None,
    }
}

/// Replays `view` from gpui's cache, its hosted UIKit views left placed; `fresh` draws it anew.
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

/// `child` drawn at `opacity`, the UIKit views it hosts faded with it.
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
    title: Option<SharedString>,
}

impl NativeRoot {
    /// Linux's header bar title, and on iPhone the large title of the sidebar's root list; set
    /// the window's title elsewhere.
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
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
        // A touch on GPUI's content takes the keyboard from hosted fields, and wakes the haptic
        // engine so feedback the touch leads to lands without latency.
        window.on_mouse_event(|event: &MouseDownEvent, phase, window, _| {
            if phase == DispatchPhase::Capture {
                crate::platform::ios::feedback::touched(event.position);
                focus_gpui(window);
                haptics::prepare_recent(window);
            }
        });
        set_root_title(window, cx, self.title.clone());
        self.child.paint(window, cx);
        NativeHost::get(window, cx).commit();
        crate::platform::ios::menus::sync(window, cx);
        publish_safe_area(window, cx);
    }
}

/// The safe area and keyboard as [`SidebarMetrics`], where content on every platform starts:
/// an iPhone's sidebar is a pushed list, so the insets are the system's and its bar's; with tabs,
/// the page's bar above and the tab bar below.
fn publish_safe_area(window: &mut Window, cx: &mut App) {
    // The metrics are the app's, and a sheet's own insets are not the page's under it.
    if crate::controls::sheet::is_sheet_window(window) {
        return;
    }
    let viewport = window.viewport_size();
    let visible = window.fully_visible_bounds();
    let bars = tabs::insets(window, cx);
    let top = bars.map(|(top, _)| top).or_else(|| content_top(window, cx));
    let bottom = viewport.height - visible.bottom();
    let metrics = SidebarMetrics {
        left: visible.left(),
        top: top.map_or(visible.top(), |top| top.max(visible.top())),
        right: viewport.width - visible.right(),
        bottom: bars.map_or(bottom, |(_, tab_bar)| tab_bar.max(bottom)),
        chrome: gpui::Size::default(),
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

wrapper_element!(NativeRoot, before_layout: NativeHost::get);

/// The whole scene, edge to edge: iOS draws no title bar, and content keeps to the safe area.
pub fn window_options() -> WindowOptions {
    WindowOptions {
        titlebar: None,
        window_background: WindowBackgroundAppearance::Opaque,
        ..Default::default()
    }
}
