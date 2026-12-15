//! `GtkButton` as libadwaita draws it: raised text buttons, flat symbol buttons, the accent-filled
//! suggested action for the default button, and pill and circular shapes.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Hsla, InteractiveElement, IntoElement, ParentElement, Role,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use super::{BOLD, Disabled, Focus, control_height, font_scale, keyed, symbol, text_base};
use crate::controls::{ButtonBezel, NativeButton};
use crate::core::a11y::titled_name;
use crate::core::element::{ComposedElement, composed_element};
use crate::core::value::{ControlSize, NativeHandler, NativeValue};
use crate::platform::linux::controls::FocusStop;
use crate::platform::linux::root;
use crate::platform::linux::style::{Palette, palette};
use crate::platform::linux::tokens::adwaita::metrics as m;

#[derive(Copy, Clone, PartialEq, Debug)]
pub(crate) enum Shape {
    Text,
    ImageText,
    Image,
    Pill,
    Circular,
}

#[derive(Copy, Clone, PartialEq, Debug)]
pub(crate) enum Look {
    Raised,
    Flat,
    Suggested,
}

/// The fills of one look: at rest, hovered, pressed.
pub(crate) struct Fills {
    pub rest: Hsla,
    pub hover: Hsla,
    pub active: Hsla,
    pub text: Hsla,
    pub border: Option<Hsla>,
    pub hover_border: Option<Hsla>,
}

pub(crate) fn fills(palette: &Palette, look: Look, on: bool) -> Fills {
    let a = &palette.alpha;
    let hc_border = palette.high_contrast.then(|| palette.border());
    if let Some(breeze) = &palette.breeze {
        let face = match (look, on) {
            (Look::Flat, false) => gpui::transparent_black(),
            (Look::Flat, true) => palette.fg(0.125),
            (Look::Suggested, _) => breeze.default_face,
            (Look::Raised, true) => breeze.checked,
            (Look::Raised, false) => breeze.face,
        };
        return Fills {
            rest: face,
            hover: face,
            active: if look == Look::Flat {
                palette.accent_bg.opacity(0.3)
            } else {
                breeze.pressed
            },
            text: palette.fg,
            border: (look != Look::Flat).then_some(breeze.outline),
            hover_border: Some(palette.accent_bg),
        };
    }
    match look {
        Look::Suggested => {
            let base = palette.accent_bg;
            Fills {
                rest: base,
                hover: blend(base, palette.accent_fg.opacity(0.1)),
                active: blend(base, gpui::black().opacity(0.2)),
                text: palette.accent_fg,
                border: None,
                hover_border: None,
            }
        }
        Look::Raised => {
            let (rest, hover, active) = if on {
                (
                    a.button_checked,
                    a.button_checked_hover,
                    a.button_checked_active,
                )
            } else {
                (a.button, a.button_hover, a.button_active)
            };
            Fills {
                rest: palette.fg(rest),
                hover: palette.fg(hover),
                active: palette.fg(active),
                text: palette.fg,
                border: hc_border,
                hover_border: hc_border,
            }
        }
        Look::Flat => {
            let (rest, hover, active) = if on {
                (a.selected, a.selected_hover, a.selected_active)
            } else {
                (0., a.hover, a.active)
            };
            Fills {
                rest: palette.fg(rest),
                hover: palette.fg(hover),
                active: palette.fg(active),
                text: palette.fg,
                border: hc_border.filter(|_| on),
                hover_border: hc_border,
            }
        }
    }
}

/// `top` composited over `bottom`, as libadwaita layers its hover image over an accent fill.
pub(crate) fn blend(bottom: Hsla, top: Hsla) -> Hsla {
    let (b, t) = (bottom.to_rgb(), top.to_rgb());
    let a = t.a + b.a * (1. - t.a);
    if a <= 0. {
        return gpui::transparent_black();
    }
    let mix = |t_c: f32, b_c: f32| (t_c * t.a + b_c * b.a * (1. - t.a)) / a;
    gpui::Rgba {
        r: mix(t.r, b.r),
        g: mix(t.g, b.g),
        b: mix(t.b, b.b),
        a,
    }
    .into()
}

impl NativeButton {
    fn shape(&self) -> Shape {
        let has_title = !self.title.is_empty();
        match (
            self.bezel,
            self.symbol.is_some(),
            self.symbol_only,
            has_title,
        ) {
            (ButtonBezel::Circular | ButtonBezel::HelpButton, ..) => Shape::Circular,
            (_, true, true, _) | (_, true, false, false) => Shape::Image,
            (_, true, false, true) => Shape::ImageText,
            _ if matches!(
                self.control_size,
                ControlSize::Large | ControlSize::ExtraLarge
            ) =>
            {
                Shape::Pill
            }
            _ => Shape::Text,
        }
    }

    fn look(&self, shape: Shape) -> Look {
        if self.default_button {
            Look::Suggested
        } else if shape == Shape::Image || self.bezel == ButtonBezel::Toolbar {
            Look::Flat
        } else {
            Look::Raised
        }
    }
}

impl ComposedElement for NativeButton {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let name = titled_name(self.accessible_label.as_ref(), &self.title);
        let p = palette();
        let focus = keyed(window, cx, Focus::new);
        let shape = self.shape();
        let look = self.look(shape);
        let on = self.on.unwrap_or(false);
        let fill = fills(&p, look, on);
        let height = match shape {
            Shape::Pill => px(m::PILL_HEIGHT),
            _ => control_height(self.control_size),
        };
        let scale = font_scale(self.control_size);
        let radius = match shape {
            Shape::Pill | Shape::Circular => height / 2.,
            _ => p.radius.button,
        };
        let pad_x = px(match shape {
            Shape::Text => m::TEXT_BUTTON_PAD_X,
            Shape::ImageText => m::IMAGE_TEXT_BUTTON_PAD_X,
            Shape::Pill => m::PILL_PAD_X,
            Shape::Image | Shape::Circular => 0.,
        });
        let enabled = self.enabled;
        let handler = self.on_click.clone().filter(|_| enabled);
        if self.default_button && enabled {
            if let Some(handler) = &handler {
                root::set_default_action(window, handler.clone());
            }
        }

        let icon_side = px(m::ICON_SIZE * scale);
        let face = match shape {
            Shape::Image | Shape::Circular => self
                .symbol
                .as_deref()
                .map(|name| symbol(name, icon_side, fill.text, cx)),
            _ => None,
        };
        let title_size = self.font_size.unwrap_or(p.font_size * scale);
        let weight = self.weight.unwrap_or(if p.kde {
            gpui::FontWeight::NORMAL
        } else {
            BOLD
        });
        let title = (shape != Shape::Image && shape != Shape::Circular)
            .then(|| self.title.clone())
            .filter(|t| !t.is_empty());
        // `AdwButtonContent` leads with its icon; a trailing symbol follows the label.
        let beside = (shape == Shape::ImageText)
            .then_some(self.symbol.as_deref())
            .flatten()
            .map(|name| symbol(name, icon_side, fill.text, cx));
        let (leading, trailing) = if self.symbol_leads {
            (beside, None)
        } else {
            (None, beside)
        };

        let focus = focus.read(cx);
        let ring_offset = if look == Look::Suggested {
            m::FOCUS_OFFSET_OUTER
        } else {
            m::FOCUS_OFFSET_INSET
        };
        let ring = focus.ring(window, &p, radius, ring_offset);
        let square = self.square.map(px);

        text_base(div(), &p)
            .id(self.id.clone())
            .role(Role::Button)
            .aria_label(name.unwrap_or_else(|| self.title.clone().into()))
            .focus_stop(&focus.handle, enabled)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(m::IMAGE_TEXT_SPACING))
            .h(square.unwrap_or(height))
            .min_w(square.unwrap_or(height))
            .when_some(square, |this, side| this.w(side))
            .when_some(self.width, |this, width| this.w(width))
            .px(pad_x)
            .rounded(radius)
            .bg(fill.rest)
            .when_some(fill.border, |this, border| {
                this.border_1().border_color(border)
            })
            .text_color(fill.text)
            .text_size(title_size)
            .font_weight(weight)
            .when_some(self.on, |this, on| {
                this.aria_toggled(if on {
                    gpui::Toggled::True
                } else {
                    gpui::Toggled::False
                })
            })
            .when(enabled, |this| {
                let hover_border = fill.hover_border;
                this.hover(move |style| {
                    let style = style.bg(fill.hover);
                    match hover_border {
                        Some(border) => style.border_1().border_color(border),
                        None => style,
                    }
                })
                .active(move |style| style.bg(fill.active))
            })
            .when_some(handler, |this, handler: NativeHandler| {
                this.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    handler(NativeValue::None, window, cx)
                })
            })
            .disabled_look(enabled, &p)
            .when(!enabled && look == Look::Flat, |this| {
                this.opacity(p.alpha.strong_disabled)
            })
            .children(face)
            .children(leading)
            .when_some(title, |this, title| {
                this.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .when(shape == Shape::ImageText, |label| {
                            label.px(px(m::IMAGE_TEXT_LABEL_PAD_X))
                        })
                        .child(title),
                )
            })
            .children(trailing)
            .children(ring)
            .into_any_element()
    }
}

composed_element!(NativeButton);

/// A flat 34 px symbol button, as header bars and entries use them.
pub(crate) fn flat_symbol_button(
    id: impl Into<gpui::ElementId>,
    face: AnyElement,
    palette: &Rc<Palette>,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let fill = fills(palette, Look::Flat, false);
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(m::BUTTON_HEIGHT))
        .rounded(palette.radius.button)
        .text_color(fill.text)
        .hover(move |style| style.bg(fill.hover))
        .active(move |style| style.bg(fill.active))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx)
        })
        .child(face)
}
