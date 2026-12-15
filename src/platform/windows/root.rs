use gpui::{
    AnyElement, AnyView, App, Bounds, DispatchPhase, Element, ElementId, Empty, EntityId,
    GlobalElementId, InspectorElementId, IntoElement, LayoutId, MouseDownEvent, ParentElement,
    Pixels, SharedString, StyleRefinement, Styled, Window, div, point, prelude::FluentBuilder, px,
};

use crate::controls::toast::toast_layer;
use crate::core::element::wrapper_element;
use crate::core::sidebar::SidebarMetrics;
use crate::core::theme::Theme;
use crate::platform::windows::palette::chrome;
use crate::platform::windows::sheet::{Occlusion, sheet_layer};
use crate::platform::windows::sidebar::NativeSidebar;
use crate::platform::windows::surface::{WinHost, gpui_hwnd};
use crate::platform::windows::window::windows_build;
use crate::platform::windows::{menus, sidebar, titlebar};

/// The window's content, with the menu bar on top once menus are installed, and a title bar of its
/// own above that when the window extends into its caption. Commits the hosted controls once per
/// frame.
pub fn native_root(child: impl IntoElement) -> NativeRoot {
    NativeRoot {
        content: Some(child.into_any_element()),
        child: None,
        chrome: Pixels::ZERO,
        occlusion: None,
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
    content: Option<AnyElement>,
    child: Option<AnyElement>,
    /// The title bar's height, which the pane starts below with the menu bar.
    chrome: Pixels,
    occlusion: Option<Occlusion>,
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

    /// The title bar, the menu bar, then the content; beside a pane, the content sits on Fluent's
    /// layer, its corner rounded where the pane meets the menu bar, as in WinUI's `NavigationView`.
    fn build(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let content = self
            .content
            .take()
            .unwrap_or_else(|| Empty.into_any_element());
        let extended = titlebar::extended(gpui_hwnd(window), window.scale_factor());
        let pane = NativeSidebar::get(window, cx);
        let colors = chrome(Theme::global(cx).appearance);
        self.chrome = if extended {
            titlebar::height(pane.is_some())
        } else {
            Pixels::ZERO
        };
        let left = pane.as_ref().map(|pane| pane.metrics().left);
        if let Some(pane) = &pane {
            pane.toggle_in_title_bar(extended);
        }
        let title = extended.then(|| titlebar::title_bar(window, cx, pane));
        let (sheets, occlusion) = sheet_layer(window, cx).unzip();
        self.occlusion = occlusion;
        let layer = left.map(|left| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .right_0()
                .left(left)
                .bg(colors.layer)
                .border_t_1()
                .border_l_1()
                .border_color(colors.layer_stroke)
                .rounded_tl(px(8.))
        });
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .when(windows_build() < MICA_BUILD, |root| root.bg(colors.base))
            .children(title)
            .child(menus::menu_bar())
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .children(layer)
                    .child(div().size_full().child(content))
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .right_0()
                            .left(left.unwrap_or_default())
                            .child(toast_layer()),
                    ),
            )
            .children(sheets)
            .into_any_element()
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let Some(child) = self.child.as_mut() else {
            return;
        };
        let host = WinHost::get(window, cx);
        host.inspect(|surface, _| surface.sync(window, cx));
        let content = Bounds::from_corners(
            point(bounds.origin.x, bounds.origin.y + self.chrome),
            bounds.bottom_right(),
        );
        host.inspect(|surface, _| surface.shared().set_content(content));
        // A click on GPUI's content takes the keyboard back from whichever island had it.
        let shared = host.inspect(|surface, _| surface.shared().clone());
        window.on_mouse_event(move |_: &MouseDownEvent, phase, _, _| {
            if phase == DispatchPhase::Capture {
                shared.focus_gpui();
            }
        });
        menus::flush(cx);
        if let Some(occlusion) = &self.occlusion {
            occlusion.apply(window, cx);
        }
        child.paint(window, cx);
        let top = self.chrome + menus::bar_height();
        sidebar::sync(window, cx, top, bounds);
        if NativeSidebar::get(window, cx).is_none() {
            publish_metrics(top, window, cx);
        }
        host.commit();
    }
}

impl Element for NativeRoot {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        WinHost::get(window, cx);
        let mut child = self.build(window, cx);
        let layout = child.request_layout(window, cx);
        self.child = Some(child);
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(child) = self.child.as_mut() {
            child.prepaint(window, cx);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        NativeRoot::paint(self, bounds, window, cx);
    }
}

impl IntoElement for NativeRoot {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

/// Without a sidebar to publish them, the title and menu bars above the content as
/// [`SidebarMetrics::chrome`].
fn publish_metrics(top: Pixels, window: &mut Window, cx: &mut App) {
    let metrics = SidebarMetrics {
        chrome: gpui::size(px(0.), top),
        ..SidebarMetrics::default()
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

/// Windows 11 22H2, the first with Mica as a window backdrop.
const MICA_BUILD: u32 = 22621;
