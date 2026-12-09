//! `GtkLinkButton` as libadwaita draws it (`button.link`): a transparent 34 px button whose
//! underlined label is the link colour, brighter while hovered. Breeze uses its own link colour.

use gpui::{
    AnyElement, App, Hsla, InteractiveElement, IntoElement, ParentElement, Role,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use super::{Disabled, Focus, control_height, font_scale, keyed, text_base};
use crate::controls::NativeLink;
use crate::core::a11y::titled_name;
use crate::core::element::{ComposedElement, composed_element};
use crate::core::value::NativeValue;
use crate::platform::linux::controls::FocusStop;
use crate::platform::linux::style::{hsla, palette};
use crate::platform::linux::tokens::adwaita::metrics as m;
use crate::platform::linux::tokens::breeze;

/// `HSL(from $link_color h calc(s * 1.1) calc(l * 1.1))`, libadwaita's hovered link.
pub(crate) fn hovered(link: Hsla) -> Hsla {
    Hsla {
        s: (link.s * 1.1).min(1.),
        l: (link.l * 1.1).min(1.),
        ..link
    }
}

impl ComposedElement for NativeLink {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let name = titled_name(self.accessible_label.as_ref(), &self.title);
        let p = palette();
        let focus = keyed(window, cx, Focus::new);
        let enabled = self.enabled;
        let handler = self.activation().filter(|_| enabled);
        let link = if p.kde {
            let scheme = if p.dark {
                breeze::dark::SCHEME
            } else {
                breeze::light::SCHEME
            };
            hsla(scheme.window.foreground_link)
        } else {
            p.accent
        };
        let hover = hovered(link);
        let radius = p.radius.button;
        let focus = focus.read(cx);
        let ring = focus.ring(window, &p, radius, m::FOCUS_OFFSET_INSET);

        text_base(div(), &p)
            .id(self.id.clone())
            .role(Role::Link)
            .aria_label(name.unwrap_or_else(|| self.title.clone().into()))
            .focus_stop(&focus.handle, enabled)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(control_height(self.control_size))
            .px(px(m::TEXT_BUTTON_PAD_X))
            .rounded(radius)
            .text_size(p.font_size * font_scale(self.control_size))
            .text_color(link)
            .when(enabled, |this| {
                this.cursor_pointer()
                    .hover(move |style| style.text_color(hover))
                    .active(move |style| style.text_color(link))
            })
            .when_some(handler, |this, handler| {
                this.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    handler(NativeValue::None, window, cx)
                })
            })
            .disabled_look(enabled, &p)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .underline()
                    .child(self.title.clone()),
            )
            .children(ring)
            .into_any_element()
    }
}

composed_element!(NativeLink);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hovered_link_is_brighter_and_more_saturated_but_never_past_full() {
        let link = Hsla {
            h: 0.6,
            s: 0.95,
            l: 0.5,
            a: 1.,
        };
        let hover = hovered(link);
        assert_eq!(hover.h, link.h);
        assert_eq!(hover.s, 1.);
        assert!((hover.l - 0.55).abs() < 1e-6);
    }
}
