//! `AdwSplitButton`: a button and a menu button linked into one. Raised, the two faces overlap by
//! a pixel, so the doubled fill draws the line between them; suggested, they sit on one accent
//! fill and the arrow half has a 1 px inset line. Each half is its own Tab stop, as in GTK.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Pixels,
    Role, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
    px,
};

use super::button::{Look, fills};
use super::menu::{Hooks, OpenMenu, Pick, Row, panel, rows_of};
use super::{
    BOLD, Disabled, Focus, FocusStop, control_height, font_scale, keyed, shape, symbol, text_base,
};
use crate::controls::NativeSplitButton;
use crate::core::a11y::titled_name;
use crate::core::element::{ComposedElement, composed_element};
use crate::core::value::NativeValue;
use crate::platform::linux::glyph::Glyph;
use crate::platform::linux::popover::{self, Placement};
use crate::platform::linux::style::palette;
use crate::platform::linux::tokens::adwaita::{metrics as m, mix};

/// `splitbutton > menubutton > button { padding-left: 4px; padding-right: 4px }`.
const ARROW_PAD_X: f32 = 4.;
/// The arrow button's tooltip, which GTK also reads as its name.
const ARROW_NAME: &str = "More Options";

struct State {
    face: Focus,
    arrow: Focus,
    arrow_bounds: Bounds<Pixels>,
    open: Option<OpenMenu>,
}

fn open_menu(state: &mut State) -> &mut Option<OpenMenu> {
    &mut state.open
}

impl ComposedElement for NativeSplitButton {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let p = palette();
        let state = keyed(window, cx, |cx| State {
            face: Focus::new(cx),
            arrow: Focus::new(cx),
            arrow_bounds: Bounds::default(),
            open: None,
        });
        let enabled = self.enabled;
        let suggested = self.suggested;
        let is_open = state.read(cx).open.is_some();
        let height = control_height(self.control_size);
        let scale = font_scale(self.control_size);
        let radius = p.radius.button;
        let name = titled_name(self.accessible_label.as_ref(), &self.title)
            .unwrap_or_else(|| SharedString::from(self.title.clone()));

        // Suggested: one accent fill under both halves, each lit by `%opaque_button`'s overlays.
        let (face_fill, arrow_fill) = if suggested {
            let base = fills(&p, Look::Suggested, false);
            let overlay = |mut f: super::button::Fills| {
                f.rest = gpui::transparent_black();
                f.hover = base.text.opacity(0.1);
                f.active = gpui::black().opacity(0.2);
                f
            };
            (
                overlay(fills(&p, Look::Suggested, false)),
                overlay(fills(&p, Look::Suggested, false)),
            )
        } else {
            (
                fills(&p, Look::Raised, false),
                fills(&p, Look::Raised, is_open),
            )
        };
        let text = face_fill.text;
        let ring_offset = if suggested {
            m::FOCUS_OFFSET_OUTER
        } else {
            m::FOCUS_OFFSET_INSET
        };

        let read = state.read(cx);
        // Each ring follows its own half's corners: square where the halves meet.
        let face_ring = read
            .face
            .ring(window, &p, radius, ring_offset)
            .map(|ring| ring.rounded_r(px(0.)));
        let arrow_ring = read
            .arrow
            .ring(window, &p, radius, ring_offset)
            .map(|ring| ring.rounded_l(px(0.)));
        let face_focus = read.face.handle.clone();
        let arrow_focus = read.arrow.handle.clone();
        let menu = read.open.as_ref().map(|menu| {
            let on_select = self.on_select.clone();
            let pick: Pick = Rc::new(move |row: &Row, window, cx| {
                if let Some(on_select) = &on_select {
                    on_select(&row.id, window, cx);
                }
            });
            panel(
                &state,
                menu,
                &p,
                px(0.),
                open_menu,
                Hooks {
                    pick,
                    restore: Some(arrow_focus.clone()),
                    on_close: None,
                },
            )
        });

        let icon_side = px(m::ICON_SIZE * scale);
        let face_content = match &self.symbol {
            Some(name) => symbol(name, icon_side, text, cx),
            None => div()
                .min_w_0()
                .truncate()
                .child(self.title.clone())
                .into_any_element(),
        };
        let face_pad = if self.symbol.is_some() {
            m::IMAGE_BUTTON_PAD_X
        } else {
            m::BUTTON_PAD_X
        };
        let on_click = self.on_click.clone().filter(|_| enabled);
        let face = div()
            .id((self.id.clone(), "face"))
            .role(Role::Button)
            .aria_label(name)
            .focus_stop(&face_focus, enabled)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(height)
            .min_w(px(m::IMAGE_BUTTON_MIN_WIDTH + 2. * m::IMAGE_BUTTON_PAD_X))
            .px(px(face_pad))
            .rounded_l(radius)
            .bg(face_fill.rest)
            .when_some(face_fill.border, |this, border| {
                this.border_1().border_color(border)
            })
            .when(enabled, |this| {
                this.hover(move |s| s.bg(face_fill.hover))
                    .active(move |s| s.bg(face_fill.active))
            })
            .when_some(on_click, |this, handler| {
                this.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    handler(NativeValue::None, window, cx)
                })
            })
            .child(face_content)
            .children(face_ring);

        let entries = self.entries.clone();
        let opener = {
            let state = state.clone();
            Rc::new(move |window: &mut Window, cx: &mut App| {
                if entries.is_empty() {
                    return;
                }
                let bounds = state.read(cx).arrow_bounds;
                let mut menu =
                    OpenMenu::new(rows_of(&entries), Placement::Below(bounds), window, cx);
                menu.highlight = menu.step(None, 1);
                state.update(cx, |state, cx| {
                    state.open = Some(menu);
                    cx.notify();
                });
            })
        };
        let click_opener = opener.clone();
        let store = state.clone();
        let arrow = div()
            .id((self.id.clone(), "arrow"))
            .role(Role::Button)
            .aria_label(ARROW_NAME)
            .aria_expanded(is_open)
            .focus_stop(&arrow_focus, enabled)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(height)
            // Drawn over the face's last pixel, so the doubled fill draws the line between them. A
            // negative margin would do it in CSS, but taffy then leaves the arrow out of the
            // group's width, so the shift is paint-only and the group stays a pixel wider.
            .when(!suggested, |this| this.left(px(m::LINKED_OVERLAP)))
            .px(px(ARROW_PAD_X))
            .rounded_r(radius)
            .bg(if is_open && suggested {
                arrow_fill.active
            } else {
                arrow_fill.rest
            })
            .when(suggested, |this| {
                this.border_l_1()
                    .border_color(text.opacity(mix::DIMMER))
            })
            .when_some(
                arrow_fill.border.filter(|_| !suggested),
                |this, border| this.border_1().border_color(border),
            )
            .when(enabled, |this| {
                this.hover(move |s| s.bg(arrow_fill.hover))
                    .active(move |s| s.bg(arrow_fill.active))
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        click_opener(window, cx)
                    })
                    .on_key_down(move |event: &KeyDownEvent, window, cx| {
                        if matches!(event.keystroke.key.as_str(), "down" | "up") {
                            cx.stop_propagation();
                            opener(window, cx);
                        }
                    })
            })
            .child(shape(Glyph::PanDown, px(m::DROPDOWN_ARROW), text))
            .child(popover::track_bounds(move |bounds, _, cx| {
                if store.read(cx).arrow_bounds != bounds {
                    store.update(cx, |state, _| state.arrow_bounds = bounds);
                }
            }))
            .children(arrow_ring);

        let weight = if p.kde {
            gpui::FontWeight::NORMAL
        } else {
            BOLD
        };
        text_base(div(), &p)
            .id(self.id.clone())
            .role(Role::Group)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .rounded(radius)
            .when(suggested, |this| this.bg(p.accent_bg))
            .text_color(text)
            .text_size(p.font_size * scale)
            .font_weight(weight)
            .disabled_look(enabled, &p)
            .child(face)
            .child(arrow)
            .children(menu)
            .into_any_element()
    }
}

composed_element!(NativeSplitButton);
