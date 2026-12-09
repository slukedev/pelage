//! The text buttons banners and status pages carry: a raised or suggested `GtkButton`, or a
//! suggested `.pill`. They are not the window's default button, so Return does not reach them.

use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use super::button::{Look, fills};
use super::{BOLD, Focus, FocusStop, control_height, text_base};
use crate::core::value::{NativeHandler, NativeValue};
use crate::platform::linux::style::Palette;
use crate::platform::linux::tokens::adwaita::metrics as m;

#[derive(Copy, Clone, PartialEq, Debug)]
pub(crate) enum Face {
    /// `button.text-button`: 34 px tall, 17 px either side.
    Text,
    /// `button.pill`: 44 px tall, 32 px either side, fully round.
    Pill,
}

/// The button's own keyed focus, under `id`, so a parent's state stays its own.
fn focus(id: &ElementId, window: &mut Window, cx: &mut App) -> std::rc::Rc<Focus> {
    window
        .use_keyed_state((id.clone(), "focus"), cx, |_, cx| {
            std::rc::Rc::new(Focus::new(cx))
        })
        .read(cx)
        .clone()
}

/// A `button.text-button` or `.pill` with a bold label, its own Tab stop.
pub(crate) struct TextButton {
    pub id: ElementId,
    pub label: SharedString,
    pub face: Face,
    pub look: Look,
    pub handler: Option<NativeHandler>,
}

pub(crate) fn text_button(
    button: TextButton,
    p: &Palette,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let TextButton {
        id,
        label,
        face,
        look,
        handler,
    } = button;
    let focus = focus(&id, window, cx);
    let fill = fills(p, look, false);
    let (height, pad, radius) = match face {
        Face::Text => (
            control_height(crate::core::value::ControlSize::Regular),
            m::TEXT_BUTTON_PAD_X,
            p.radius.button,
        ),
        Face::Pill => (px(m::PILL_HEIGHT), m::PILL_PAD_X, px(m::PILL_HEIGHT / 2.)),
    };
    let ring_offset = if look == Look::Suggested {
        m::FOCUS_OFFSET_OUTER
    } else {
        m::FOCUS_OFFSET_INSET
    };
    let ring = focus.ring(window, p, radius, ring_offset);
    let weight = if p.kde {
        gpui::FontWeight::NORMAL
    } else {
        BOLD
    };
    text_base(div(), p)
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .focus_stop(&focus.handle, true)
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(height)
        .min_w(height)
        .px(px(pad))
        .rounded(radius)
        .bg(fill.rest)
        .when_some(fill.border, |this, border| {
            this.border_1().border_color(border)
        })
        .text_color(fill.text)
        .font_weight(weight)
        .hover(move |style| style.bg(fill.hover))
        .active(move |style| style.bg(fill.active))
        .when_some(handler, |this, handler| {
            this.on_click(move |_, window, cx| {
                cx.stop_propagation();
                handler(NativeValue::None, window, cx)
            })
        })
        .child(div().min_w_0().truncate().child(label))
        .children(ring)
        .into_any_element()
}
