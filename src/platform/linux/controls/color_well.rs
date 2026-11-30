//! `GtkColorDialogButton`: a raised button showing the colour, opening GNOME's palette (nine hues
//! by five shades) in a popover, with a screen colour picker where the portal offers one.

use gpui::{
    AnyElement, App, Bounds, Hsla, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    Pixels, Role, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use super::button::{Look, fills};
use super::{Disabled, Focus, control_height, keyed, shape, text_base};
use crate::controls::NativeColorWell;
use crate::core::a11y::accessible_name;
use crate::core::element::{ComposedElement, composed_element};
use crate::dialogs;
use crate::platform::linux::controls::FocusStop;
use crate::platform::linux::glyph::Glyph;
use crate::platform::linux::popover::{self, Anchor};
use crate::platform::linux::style::{hsla, palette};
use crate::platform::linux::tokens::{Rgba, adwaita::palette as gnome};

/// GTK's default palette: a column per hue, light to dark.
pub(crate) const PALETTE: [[Rgba; 5]; 9] = [
    gnome::BLUE,
    gnome::GREEN,
    gnome::YELLOW,
    gnome::ORANGE,
    gnome::RED,
    gnome::PURPLE,
    gnome::BROWN,
    gnome::LIGHT,
    gnome::DARK,
];

const SWATCH: f32 = 32.;
const GAP: f32 = 4.;

struct WellState {
    focus: Focus,
    anchor: Anchor,
    cursor: (usize, usize),
    picking: Option<gpui::Task<()>>,
}

fn anchor(state: &mut WellState) -> &mut Anchor {
    &mut state.anchor
}

/// The palette cell `(hue, shade)` that `key` moves to, staying inside the grid.
pub(crate) fn move_cursor((hue, shade): (usize, usize), key: &str) -> Option<(usize, usize)> {
    Some(match key {
        "left" => (hue.checked_sub(1)?, shade),
        "right" if hue + 1 < PALETTE.len() => (hue + 1, shade),
        "up" => (hue, shade.checked_sub(1)?),
        "down" if shade + 1 < 5 => (hue, shade + 1),
        _ => return None,
    })
}

fn same(a: Hsla, b: Rgba) -> bool {
    let (a, b) = (a.to_rgb(), hsla(b).to_rgb());
    (a.r - b.r).abs() < 0.004 && (a.g - b.g).abs() < 0.004 && (a.b - b.b).abs() < 0.004
}

impl ComposedElement for NativeColorWell {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let name = accessible_name(self.accessible_label.as_ref());
        let p = palette();
        let color = self.color;
        let state = keyed(window, cx, |cx| WellState {
            focus: Focus::new(cx),
            anchor: Anchor::new(cx),
            cursor: (0, 2),
            picking: None,
        });
        let read = state.read(cx);
        let ring = read.focus.ring(window, &p, p.radius.button, -2.);
        let focus = read.focus.handle.clone();
        let open = read.anchor.open;
        let trigger = read.anchor.trigger;
        let panel_focus = read.anchor.focus.clone();
        let cursor = read.cursor;
        let keyboard = window.last_input_was_keyboard();
        let enabled = self.enabled;
        let fill = fills(&p, Look::Raised, false);
        let handler = self.on_change.clone();

        let popover = open.then(|| {
            let mut grid = div().flex().gap(px(GAP));
            for (hue, shades) in PALETTE.iter().enumerate() {
                let mut column = div().flex().flex_col().gap(px(GAP));
                for (shade, &swatch) in shades.iter().enumerate() {
                    let chosen = same(color, swatch);
                    let pick_state = state.clone();
                    let handler = handler.clone();
                    let restore = focus.clone();
                    let value = hsla(swatch);
                    let mark = if hsla(swatch).l > 0.6 {
                        gpui::black().opacity(0.8)
                    } else {
                        gpui::white()
                    };
                    let focused = keyboard && cursor == (hue, shade);
                    column = column.child(
                        div()
                            .id(("ng-swatch", hue * 5 + shade))
                            .role(Role::RadioButton)
                            .aria_selected(chosen)
                            .relative()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(SWATCH))
                            .rounded(px(9.))
                            .bg(value)
                            .border_1()
                            .border_color(p.fg(0.1))
                            .hover(|s| s.border_color(p.fg(0.4)))
                            .on_click(move |_, window, cx| {
                                pick_state.update(cx, |state, cx| {
                                    state.anchor.open = false;
                                    state.cursor = (hue, shade);
                                    cx.notify();
                                });
                                window.focus(&restore, cx);
                                if let Some(handler) = &handler {
                                    handler(&value, window, cx);
                                }
                            })
                            .when(chosen, |this| {
                                this.child(shape(Glyph::Check, px(16.), mark))
                            })
                            .when(focused, |this| {
                                this.child(super::ring(px(9.), 1., p.focus_ring))
                            }),
                    );
                }
                grid = grid.child(column);
            }
            let custom_state = state.clone();
            let custom_handler = handler.clone();
            let custom = div()
                .id("ng-color-custom")
                .flex()
                .items_center()
                .justify_center()
                .h(px(34.))
                .mt(px(8.))
                .rounded(p.radius.button)
                .bg(fill.rest)
                .hover(move |s| s.bg(fill.hover))
                .active(move |s| s.bg(fill.active))
                .font_weight(super::BOLD)
                .on_click(move |_, window, cx| {
                    let task = dialogs::pick_color(window, cx);
                    let handler = custom_handler.clone();
                    let wait = window.spawn(cx, async move |cx| {
                        let picked = task.await;
                        cx.update(|window, cx| match picked {
                            Ok(Some(color)) => {
                                if let Some(handler) = &handler {
                                    handler(&color, window, cx);
                                }
                            }
                            Ok(None) => {}
                            Err(error) => log::info!("no colour picker: {error}"),
                        })
                        .ok();
                    });
                    custom_state.update(cx, |state, cx| {
                        state.anchor.open = false;
                        state.picking = Some(wait);
                        cx.notify();
                    });
                })
                .child("Pick From Screen");
            let key_state = state.clone();
            let key_handler = handler.clone();
            let key_restore = focus.clone();
            let content = div()
                .flex()
                .flex_col()
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    let key = event.keystroke.key.as_str();
                    let at = key_state.read(cx).cursor;
                    if matches!(key, "enter" | "space") {
                        cx.stop_propagation();
                        let value = hsla(PALETTE[at.0][at.1]);
                        key_state.update(cx, |state, cx| {
                            state.anchor.open = false;
                            cx.notify();
                        });
                        window.focus(&key_restore, cx);
                        if let Some(handler) = &key_handler {
                            handler(&value, window, cx);
                        }
                        return;
                    }
                    if let Some(next) = move_cursor(at, key) {
                        cx.stop_propagation();
                        key_state.update(cx, |state, cx| {
                            state.cursor = next;
                            cx.notify();
                        });
                    }
                })
                .child(grid)
                .child(custom);
            popover::attached(
                &state,
                anchor,
                trigger,
                &panel_focus,
                focus.clone(),
                &p,
                content,
            )
        });

        let open_state = state.clone();
        let store = state.clone();
        text_base(div(), &p)
            .id(self.id.clone())
            .role(Role::ColorWell)
            .when_some(name, |this, name| this.aria_label(name))
            .aria_expanded(open)
            .focus_stop(&focus, enabled)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(control_height(crate::core::value::ControlSize::Regular))
            .px(px(8.))
            .rounded(p.radius.button)
            .bg(if open { fill.active } else { fill.rest })
            .when(enabled, |this| {
                this.hover(move |s| s.bg(fill.hover))
                    .active(move |s| s.bg(fill.active))
                    .on_click(move |_, window, cx| {
                        open_state.update(cx, |state, cx| {
                            let cursor = PALETTE
                                .iter()
                                .enumerate()
                                .find_map(|(h, shades)| {
                                    shades.iter().position(|&s| same(color, s)).map(|s| (h, s))
                                })
                                .unwrap_or(state.cursor);
                            state.cursor = cursor;
                            state.anchor.show(window, cx);
                            cx.notify();
                        });
                    })
            })
            .disabled_look(enabled, &p)
            .child(
                div()
                    .w(px(32.))
                    .h(px(20.))
                    .rounded(px(5.))
                    .bg(color.opacity(1.))
                    .border_1()
                    .border_color(p.fg(0.1)),
            )
            .child(popover::track_bounds(
                move |bounds: Bounds<Pixels>, _, cx| {
                    store.update(cx, |state, _| state.anchor.trigger = bounds);
                },
            ))
            .children(ring)
            .children(popover)
            .into_any_element()
    }
}

composed_element!(NativeColorWell);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_palette_is_gnomes_nine_by_five() {
        assert_eq!(PALETTE.len(), 9);
        assert_eq!(PALETTE[0][2], crate::platform::linux::tokens::rgb(0x3584e4));
    }

    #[test]
    fn the_keyboard_cursor_stays_on_the_grid() {
        assert_eq!(move_cursor((0, 0), "left"), None);
        assert_eq!(move_cursor((0, 0), "right"), Some((1, 0)));
        assert_eq!(move_cursor((8, 4), "right"), None);
        assert_eq!(move_cursor((8, 4), "down"), None);
        assert_eq!(move_cursor((3, 2), "up"), Some((3, 1)));
    }
}
