//! The window root: the Material surface colour edge to edge, the content, and the toast layer
//! over it, then the frame's hosted controls committed into the batch Kotlin applies. Content
//! keeps to the system bars through [`SidebarMetrics`], published from the window's insets as on
//! iPhone.

use gpui::{
    AnyElement, AnyView, App, Bounds, EntityId, IntoElement, ParentElement, Pixels, SharedString,
    StyleRefinement, Styled, Window, WindowBackgroundAppearance, WindowOptions, div, px,
};

use crate::controls::toast::toast_layer;
use crate::core::element::wrapper_element;
use crate::core::sidebar::SidebarMetrics;
use std::cell::Cell;

use crate::core::value::{Layer, hash_of};
use crate::platform::android::batch::{Kind, Prop};
use crate::platform::android::feedback::alert;
use crate::platform::android::host::NativeHost;
use crate::platform::android::navigation::NativeNavigation;
use crate::platform::android::system::tokens;
use crate::platform::android::{a11y, chrome, dialogs, menus, sheet, sidebar};

/// The window's content over Android's surface colour, edge to edge.
pub fn native_root(child: impl IntoElement) -> NativeRoot {
    NativeRoot {
        title: None,
        child: div()
            .relative()
            .size_full()
            .child(sheet::occluded(child))
            .child(sheet::sheet_layer())
            .child(toast_layer())
            .into_any_element(),
    }
}

pub struct NativeRoot {
    title: Option<SharedString>,
    child: AnyElement,
}

impl NativeRoot {
    /// The window's title in a Material 3 Expressive large flexible top app bar under the
    /// status bar. Content starts below it ([`SidebarMetrics::top`]); a `native_form` under it
    /// collapses it as it scrolls, and content scrolling under it tints it. With a sidebar the
    /// title heads the sidebar's list instead, and each page has its own small top app bar.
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

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        window.paint_quad(gpui::fill(bounds, tokens::window_background()));
        SCROLLED.set(0.);
        let navigation = sidebar::installed(window, cx);
        let tabs = NativeNavigation::get(window, cx).is_some();
        TOP_BAR.set(self.title.is_some() || navigation || tabs);
        self.child.paint(window, cx);
        // A sidebar's pages sit under their own top app bar, which Kotlin draws and titles; with
        // tabs the bar names the page painted, with a back arrow once it is pushed.
        let insets = chrome::tab_insets(window, cx);
        let bar = if navigation {
            Some(px(sidebar::APP_BAR))
        } else {
            chrome::page_title(window, cx)
                .or_else(|| self.title.clone().map(|title| (title, false)))
                .map(|(title, back)| top_bar(&title, back, insets, window, cx))
        };
        sidebar::sync(self.title.as_ref(), SCROLLED.get(), window, cx);
        chrome::sync(SCROLLED.get(), window, cx);
        sheet::sync(window, cx);
        menus::sync(window, cx);
        a11y::sync(window, cx);
        dialogs::sync(window, cx);
        alert::paint(window, cx);
        let host = NativeHost::get(window, cx);
        host.commit();
        host.finish_frame();
        publish_safe_area(bar.unwrap_or_default(), insets, window, cx);
    }
}

wrapper_element!(NativeRoot);

/// The large flexible top app bar's expanded height, under the status bar
/// (`TopAppBarDefaults.LargeFlexibleAppBarWithoutSubtitleExpandedHeight`).
const TOP_BAR_HEIGHT: f32 = 120.;

thread_local! {
    /// How far GPUI's scroll areas are scrolled this frame, in dp: the top bar tints when
    /// anything is.
    static SCROLLED: Cell<f32> = const { Cell::new(0.) };
    /// Whether the root painting now shows a top app bar.
    static TOP_BAR: Cell<bool> = const { Cell::new(false) };
}

/// Whether content is being painted under a top app bar.
pub(crate) fn has_top_bar() -> bool {
    TOP_BAR.get()
}

/// A GPUI scroll area under the root is scrolled `by` dp from its top.
pub(crate) fn scrolled(by: f32) {
    SCROLLED.set(SCROLLED.get().max(by));
}

/// Places the top app bar over the status bar and the bar's room, beside a navigation rail;
/// returns the room it takes.
fn top_bar(
    title: &SharedString,
    back: bool,
    (left, right, _): (f32, f32, f32),
    window: &mut Window,
    cx: &mut App,
) -> Pixels {
    let top = window.fully_visible_bounds().top();
    let bounds = Bounds::new(
        gpui::point(px(left), px(0.)),
        gpui::size(
            window.viewport_size().width - px(left + right),
            top + px(TOP_BAR_HEIGHT),
        ),
    );
    let host = NativeHost::get(window, cx);
    let node = host.place::<NativeRoot>(
        hash_of("ng-top-app-bar"),
        Kind::TopAppBar,
        Layer::Above,
        bounds,
        bounds,
    );
    host.props(node, |props| {
        props
            .str(Prop::Title, title)
            .bool(Prop::Activatable, back)
            .f64(Prop::Value, f64::from(SCROLLED.get()));
    });
    px(TOP_BAR_HEIGHT)
}

/// The system bars, cutout, keyboard, top app bar and navigation bar or rail as
/// [`SidebarMetrics`], where content on every platform starts.
fn publish_safe_area(
    bar: Pixels,
    (left, right, bottom): (f32, f32, f32),
    window: &mut Window,
    cx: &mut App,
) {
    let viewport = window.viewport_size();
    let visible = window.fully_visible_bounds();
    let metrics = SidebarMetrics {
        left: visible.left().max(px(left)),
        top: visible.top() + bar,
        right: (viewport.width - visible.right()).max(px(right)),
        bottom: (viewport.height - visible.bottom()).max(px(bottom)),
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
