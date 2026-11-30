use gpui::{
    AnyElement, App, Bounds, DispatchPhase, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, KeyDownEvent, LayoutId, Pixels, SharedString, Window, point,
    px,
};

use crate::platform::ios::sidebar::NativeSidebar;

/// The app's content as the pushed page: it slides in from the trailing edge over the list, and
/// sits off screen while the list is up.
pub(crate) fn navigation_page(child: AnyElement) -> NavigationPage {
    NavigationPage { child }
}

pub(crate) struct NavigationPage {
    child: AnyElement,
}

impl Element for NavigationPage {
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
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(sidebar) = NativeSidebar::get(window, cx) else {
            self.child.prepaint(window, cx);
            return;
        };
        let (shown, reduced) = sidebar.navigation().step(window);
        let offset = if reduced {
            if shown > 0. {
                0.
            } else {
                bounds.size.width.into()
            }
        } else {
            let width: f32 = bounds.size.width.into();
            let rtl = sidebar.navigation().is_rtl();
            let distance = width * (1. - shown);
            if rtl { -distance } else { distance }
        };
        window.with_element_offset(point(px(offset), px(0.)), |window| {
            self.child.prepaint(window, cx)
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
        if NativeSidebar::get(window, cx).is_none() {
            return;
        }
        window.on_key_event(|event: &KeyDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            let keystroke = &event.keystroke;
            let modifiers = keystroke.modifiers;
            let back = (keystroke.key == "[" && modifiers.platform && !modifiers.shift)
                || (keystroke.key == "escape"
                    && !modifiers.modified()
                    && window.focused(cx).is_none());
            if !back {
                return;
            }
            if let Some(sidebar) = NativeSidebar::get(window, cx) {
                sidebar.navigation().back();
                cx.stop_propagation();
            }
        });
    }
}

impl IntoElement for NavigationPage {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

/// The root list's large title: the app's own title for its window.
pub(crate) fn set_root_title(window: &Window, cx: &App, title: Option<SharedString>) {
    if let Some(sidebar) = NativeSidebar::get(window, cx) {
        sidebar.navigation().set_root_title(title);
    }
}

/// Where content starts below the navigation bar, when the window has one.
pub(crate) fn content_top(window: &Window, cx: &App) -> Option<Pixels> {
    NativeSidebar::get(window, cx)?
        .navigation()
        .content_top()
        .map(px)
}
