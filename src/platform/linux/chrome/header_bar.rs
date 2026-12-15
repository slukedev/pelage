//! `AdwHeaderBar` as a window's titlebar: 46 px, bold centred title, the window controls where
//! `button-layout` puts them, and the primary menu at the end. Dragging it moves the window,
//! a double click maximizes, a right click opens the window manager's menu.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Div, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window,
    WindowButton, WindowButtonLayout, div, prelude::FluentBuilder, px,
};

use crate::platform::linux::controls::{BOLD, shape};
use crate::platform::linux::desktop::Desktop;
use crate::platform::linux::glyph::Glyph;
use crate::platform::linux::settings::DesktopSettings;
use crate::platform::linux::style::Palette;
use crate::platform::linux::tokens::adwaita::metrics as m;

/// Which window controls show at each end of the header bar.
pub(crate) fn button_layout(cx: &App) -> WindowButtonLayout {
    let configured = cx
        .try_global::<DesktopSettings>()
        .and_then(|settings| settings.button_layout.as_deref())
        .and_then(|layout| WindowButtonLayout::parse(layout).ok());
    configured.unwrap_or_else(|| match Desktop::current() {
        Desktop::Gnome => WindowButtonLayout {
            left: [None; 3],
            right: [Some(WindowButton::Close), None, None],
        },
        _ => cx
            .button_layout()
            .unwrap_or_else(WindowButtonLayout::linux_default),
    })
}

pub(crate) struct Bar {
    pub title: Option<SharedString>,
    pub subtitle: Option<SharedString>,
    pub start: Vec<AnyElement>,
    pub end: Vec<AnyElement>,
    pub start_controls: bool,
    pub end_controls: bool,
    pub bg: gpui::Hsla,
    pub active: bool,
}

/// One header bar segment. With a sidebar the bar splits in two, each half its pane's colour.
pub(crate) fn bar(
    id: &'static str,
    parts: Bar,
    palette: &Rc<Palette>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let layout = button_layout(cx);
    let controls = window.window_decorations() != gpui::Decorations::Server
        || crate::platform::linux::window_manager::unmanaged(cx);
    let maximized = window.is_maximized();
    let side = |buttons: &[Option<WindowButton>; 3], show: bool| {
        (show && controls && buttons.iter().any(Option::is_some)).then(|| {
            div()
                .flex()
                .flex_none()
                .gap(px(m::WINDOW_CONTROL_SPACING))
                .children(
                    buttons
                        .iter()
                        .flatten()
                        .map(|&button| control(button, maximized, palette)),
                )
        })
    };
    let leading = side(&layout.left, parts.start_controls);
    let trailing = side(&layout.right, parts.end_controls);
    let content_opacity = if parts.active {
        1.
    } else {
        m::HEADERBAR_BACKDROP_CONTENT_OPACITY
    };

    let title = parts
        .title
        .filter(|_| !Desktop::current().is_kde() || controls);
    // `GtkCenterBox`: the title centered on the bar while the sides leave room, else pushed
    // away from the wider side, and ellipsized once nothing is left. Each side grows from
    // nothing but never below its own content, so the title takes what remains.
    let title = title.map(|title| {
        div()
            .flex()
            .flex_col()
            .flex_shrink(1.)
            .min_w_0()
            .opacity(content_opacity)
            .items_center()
            .justify_center()
            .px(px(m::HEADERBAR_TITLE_PAD_X - m::HEADERBAR_SPACING))
            .child(div().max_w_full().truncate().font_weight(BOLD).child(title))
            .when_some(parts.subtitle, |this, subtitle| {
                this.child(
                    div()
                        .max_w_full()
                        .truncate()
                        .text_size(palette.font_size / 1.2)
                        .text_color(palette.dim())
                        .child(subtitle),
                )
            })
    });
    let side = || {
        div()
            .flex()
            .flex_1()
            .flex_shrink_0()
            .items_center()
            .gap(px(m::HEADERBAR_SPACING))
            .opacity(content_opacity)
    };

    div()
        .id(id)
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(m::HEADERBAR_SPACING))
        .h(px(m::HEADERBAR_TITLEBAR_MIN_HEIGHT))
        .pt(px(m::HEADERBAR_PAD_TOP))
        .pb(px(m::HEADERBAR_PAD_TOP))
        .px(px(m::HEADERBAR_PAD_X))
        .bg(parts.bg)
        .text_color(palette.headerbar_fg)
        .on_mouse_down(MouseButton::Left, |event: &MouseDownEvent, window, _| {
            if event.click_count == 2 {
                window.zoom_window();
            }
        })
        .on_mouse_move(|event: &MouseMoveEvent, window, _| {
            if event.dragging() {
                window.start_window_move();
            }
        })
        .on_mouse_down(MouseButton::Right, |event: &MouseDownEvent, window, _| {
            window.show_window_menu(event.position);
        })
        .child(
            side()
                .children(leading)
                .children(parts.start.into_iter().map(swallow)),
        )
        .children(title)
        .child(
            side()
                .justify_end()
                .children(parts.end.into_iter().map(swallow))
                .children(trailing),
        )
        .into_any_element()
}

/// App content in the bar keeps its own clicks rather than dragging or maximizing the window.
fn swallow(element: AnyElement) -> Div {
    div()
        .flex()
        .flex_none()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_move(|_, _, cx| cx.stop_propagation())
        .child(InBar(element))
}

thread_local! {
    static IN_BAR: Cell<bool> = const { Cell::new(false) };
}

/// Whether the control laying out now sits in a header bar, where Adwaita draws buttons flat.
pub(crate) fn in_header_bar() -> bool {
    IN_BAR.get()
}

/// Marks its child's layout as inside a header bar; controls pick their look while laid out.
struct InBar(AnyElement);

impl IntoElement for InBar {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl gpui::Element for InBar {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, ()) {
        let was = IN_BAR.replace(true);
        let layout = self.0.request_layout(window, cx);
        IN_BAR.set(was);
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<gpui::Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<gpui::Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0.paint(window, cx);
    }
}

fn control(button: WindowButton, maximized: bool, palette: &Palette) -> AnyElement {
    let glyph = match button {
        WindowButton::Close => Glyph::Close,
        WindowButton::Minimize => Glyph::Minimize,
        WindowButton::Maximize if maximized => Glyph::Restore,
        WindowButton::Maximize => Glyph::Maximize,
    };
    let a = &palette.alpha;
    let (rest, hover, active) = (
        palette.fg(a.button),
        palette.fg(a.button_hover),
        palette.fg(a.button_active),
    );
    let side = px(m::WINDOW_CONTROL_MIN_WIDTH + 2. * m::WINDOW_CONTROL_PAD);
    let circle = px(m::ICON_SIZE + 2. * m::WINDOW_CONTROL_CIRCLE_PAD);
    let border = palette.high_contrast.then(|| palette.border());
    div()
        .id(button.id())
        .group(button.id())
        .flex()
        .items_center()
        .justify_center()
        .w(side)
        .h(px(m::BUTTON_HEIGHT))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_move(|_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, _| match button {
            WindowButton::Close => window.remove_window(),
            WindowButton::Minimize => window.minimize_window(),
            WindowButton::Maximize => window.zoom_window(),
        })
        .child(
            div()
                .id("circle")
                .flex()
                .items_center()
                .justify_center()
                .size(circle)
                .rounded_full()
                .bg(rest)
                .when_some(border, |this, border| this.border_1().border_color(border))
                .group_hover(button.id(), move |s| s.bg(hover))
                .group_active(button.id(), move |s| s.bg(active))
                .child(shape(glyph, px(m::ICON_SIZE), palette.headerbar_fg)),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gnome_puts_only_close_at_the_end_by_default() {
        let layout = WindowButtonLayout::parse(":close").unwrap();
        assert_eq!(layout.right[0], Some(WindowButton::Close));
        assert!(layout.left.iter().all(Option::is_none));
    }
}
