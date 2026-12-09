//! `GtkSpinButton`: the value in tabular figures, then linked − and + buttons. Holding a button
//! repeats; Up, Down, Page Up and Page Down step from the keyboard; Enter commits a typed value.

use gpui::{
    AnyElement, App, Entity, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, ParentElement, Role, StatefulInteractiveElement, Styled, Task, Window, div,
    prelude::FluentBuilder, px,
};

use super::label::TABULAR;
use super::{Disabled, REPEAT_DELAY, REPEAT_EVERY, control_height, keyed, shape, text_base};
use crate::controls::{NativeStepper, native_text_field};
use crate::core::a11y::accessible_name;
use crate::core::element::{ComposedElement, composed_element};
use crate::core::value::{ControlSize, NativeHandler, NativeValue};
use crate::platform::linux::glyph::Glyph;
use crate::platform::linux::style::palette;
use crate::platform::linux::tokens::adwaita::{high_contrast, metrics as m};

/// The app's range made safe to clamp to: a NaN end leaves that side open, and the ends order.
pub(crate) fn range(min: f64, max: f64) -> (f64, f64) {
    let min = if min.is_nan() { f64::NEG_INFINITY } else { min };
    let max = if max.is_nan() { f64::INFINITY } else { max };
    if max >= min { (min, max) } else { (max, min) }
}

/// `value` moved by `delta`: clamped to the range, or around to the far end when it wraps.
pub(crate) fn stepped(value: f64, delta: f64, min: f64, max: f64, wraps: bool) -> f64 {
    let (min, max) = range(min, max);
    let value = if value.is_finite() {
        value
    } else {
        min.max(0.).min(max)
    };
    let next = value + delta;
    let wraps = wraps && min.is_finite() && max.is_finite();
    let next = if wraps && next > max + 1e-9 {
        min
    } else if wraps && next < min - 1e-9 {
        max
    } else {
        next.clamp(min, max)
    };
    (next * 1e9).round() / 1e9
}

/// The value as GTK shows it: as many decimals as the increment has, at most six.
pub(crate) fn format(value: f64, increment: f64) -> String {
    let digits = (0..=6)
        .find(|&d| {
            let scaled = increment.abs() * 10f64.powi(d);
            (scaled - scaled.round()).abs() < 1e-6
        })
        .unwrap_or(6) as usize;
    format!("{value:.digits$}")
}

/// A typed value, if it parses as a finite number.
pub(crate) fn parse(text: &str) -> Option<f64> {
    text.trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

struct SpinState {
    value: f64,
    /// The app's value as last rendered; a different one replaces whatever is being typed.
    applied: f64,
    /// What is typed but not yet committed with Enter.
    draft: Option<String>,
    repeat: Option<Task<()>>,
}

impl SpinState {
    /// Takes the app's `value` unless a held button is mid-repeat; a new one drops the draft.
    fn sync(&mut self, value: f64) {
        if self.applied.to_bits() != value.to_bits() {
            self.applied = value;
            self.draft = None;
        }
        if self.repeat.is_none() {
            self.value = value;
        }
    }

    fn text(&self, increment: f64) -> String {
        self.draft
            .clone()
            .unwrap_or_else(|| format(self.value, increment))
    }
}

fn step(state: &Entity<SpinState>, spec: Spec, sign: f64, window: &mut Window, cx: &mut App) {
    let value = state.read(cx).value;
    let next = stepped(value, sign * spec.increment, spec.min, spec.max, spec.wraps);
    if next == value {
        return;
    }
    state.update(cx, |state, cx| {
        state.value = next;
        state.draft = None;
        cx.notify();
    });
    if let Some(handler) = &spec.handler {
        handler(NativeValue::Number(next), window, cx);
    }
}

#[derive(Clone)]
struct Spec {
    min: f64,
    max: f64,
    increment: f64,
    wraps: bool,
    handler: Option<NativeHandler>,
}

fn press(
    state: &Entity<SpinState>,
    spec: &Spec,
    sign: f64,
    repeat: bool,
    window: &mut Window,
    cx: &mut App,
) {
    step(state, spec.clone(), sign, window, cx);
    if !repeat {
        return;
    }
    let held = state.clone();
    let spec = spec.clone();
    let task = window.spawn(cx, async move |cx| {
        cx.background_executor().timer(REPEAT_DELAY).await;
        loop {
            // A release the window never sees (focus moved away mid-press) must not leave the
            // value running.
            let held_down = cx
                .update(|window, cx| {
                    let active = window.is_window_active();
                    if active {
                        step(&held, spec.clone(), sign, window, cx);
                    }
                    active
                })
                .unwrap_or(false);
            if !held_down {
                break;
            }
            cx.background_executor().timer(REPEAT_EVERY).await;
        }
        // No mouse up will come to clear it, and `sync` ignores the app's value while it is set.
        cx.update(|_, cx| held.update(cx, |state, _| state.repeat = None))
            .ok();
    });
    state.update(cx, |state, _| state.repeat = Some(task));
}

impl ComposedElement for NativeStepper {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let name = accessible_name(self.accessible_label.as_ref());
        let p = palette();
        let value = self.value;
        let state = keyed(window, cx, |_| SpinState {
            value,
            applied: value,
            draft: None,
            repeat: None,
        });
        state.update(cx, |state, _| state.sync(value));
        let increment = if self.increment.is_finite() && self.increment != 0. {
            self.increment.abs()
        } else {
            1.
        };
        let spec = Spec {
            min: self.min,
            max: self.max,
            increment,
            wraps: self.wraps,
            handler: self.on_change.clone().filter(|_| self.enabled),
        };
        let enabled = self.enabled;
        let autorepeat = self.autorepeat;
        let shown = state.read(cx).value;
        let text = state.read(cx).text(increment);
        let divider = p.fg(if p.high_contrast {
            high_contrast::SPIN_BUTTON_DIVIDER
        } else {
            m::SPIN_BUTTON_DIVIDER_ALPHA
        });
        let a = &p.alpha;
        let (hover, active) = (p.fg(a.hover), p.fg(a.active));
        let height = control_height(ControlSize::Regular);

        let button = |id: &'static str, glyph: Glyph, sign: f64, can: bool| {
            let down_state = state.clone();
            let up_state = state.clone();
            let spec = spec.clone();
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(if sign > 0. { "Increase" } else { "Decrease" })
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .w(px(m::SPIN_BUTTON_MIN_WIDTH + 2. * m::IMAGE_BUTTON_PAD_X))
                .h_full()
                .border_l_1()
                .border_color(divider)
                .when(!can, |this| this.opacity(a.disabled))
                .when(enabled && can, |this| {
                    this.hover(move |s| s.bg(hover))
                        .active(move |s| s.bg(active))
                        .on_mouse_down(MouseButton::Left, move |_: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            press(&down_state, &spec, sign, autorepeat, window, cx);
                        })
                        .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                            up_state.update(cx, |state, _| state.repeat = None);
                        })
                        .on_mouse_up_out(MouseButton::Left, {
                            let up_state = state.clone();
                            move |_, _, cx| up_state.update(cx, |state, _| state.repeat = None)
                        })
                })
                .child(shape(glyph, px(m::ICON_SIZE), p.fg))
        };
        let (min, max) = range(self.min, self.max);
        let can_down = self.wraps || shown > min;
        let can_up = self.wraps || shown < max;

        let commit_state = state.clone();
        let commit_spec = spec.clone();
        let draft_state = state.clone();
        let cancel_state = state.clone();
        let field = native_text_field(("ng-spin-text", 0usize), &text)
            .borderless()
            .enabled(enabled)
            .on_change(move |typed, _, cx| {
                draft_state.update(cx, |state, cx| {
                    state.draft = Some(typed.clone());
                    cx.notify();
                });
            })
            .on_cancel(move |_, _, cx| {
                cancel_state.update(cx, |state, cx| {
                    state.draft = None;
                    cx.notify();
                });
            })
            .on_submit(move |typed, window, cx| {
                let Some(typed) = parse(typed) else {
                    commit_state.update(cx, |state, cx| {
                        state.draft = None;
                        cx.notify();
                    });
                    return;
                };
                let next = stepped(typed, 0., commit_spec.min, commit_spec.max, false);
                commit_state.update(cx, |state, cx| {
                    state.value = next;
                    state.draft = None;
                    cx.notify();
                });
                if let Some(handler) = &commit_spec.handler {
                    handler(NativeValue::Number(next), window, cx);
                }
            })
            .stretch();
        let key_state = state.clone();
        let key_spec = spec.clone();

        text_base(div(), &p)
            .id(self.id.clone())
            .role(Role::SpinButton)
            .when_some(name, |this, name| this.aria_label(name))
            .aria_numeric_value(shown)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .h(height)
            .rounded(p.radius.button)
            .overflow_hidden()
            .bg(p.fg(a.button))
            .when(p.high_contrast, |this| {
                this.border_1().border_color(p.border())
            })
            .font_features(TABULAR.clone())
            .text_color(p.fg)
            .disabled_look(enabled, &p)
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                let sign = match event.keystroke.key.as_str() {
                    "up" => 1.,
                    "down" => -1.,
                    "pageup" => 10.,
                    "pagedown" => -10.,
                    _ => return,
                };
                cx.stop_propagation();
                step(&key_state, key_spec.clone(), sign, window, cx);
            })
            .child(
                div()
                    .flex_1()
                    .pl(px(m::ENTRY_PAD_X - 2.))
                    .min_w(px(m::SPIN_TEXT_MIN_WIDTH + 2. * m::SPIN_TEXT_PAD + 24.))
                    .child(field),
            )
            .child(button("ng-spin-down", Glyph::Remove, -1., can_down))
            .child(button("ng-spin-up", Glyph::Add, 1., can_up))
            .into_any_element()
    }
}

composed_element!(NativeStepper);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_clamp_or_wrap_and_never_drift() {
        assert_eq!(stepped(9., 1., 0., 10., false), 10.);
        assert_eq!(stepped(10., 1., 0., 10., false), 10.);
        assert_eq!(stepped(10., 1., 0., 10., true), 0.);
        assert_eq!(stepped(0., -1., 0., 10., true), 10.);
        assert_eq!(stepped(0.1, 0.2, 0., 1., false), 0.3);
        assert_eq!(stepped(f64::NAN, 1., 0., 10., false), 1.);
        assert_eq!(stepped(5., 1., 10., 0., false), 6.);
    }

    #[test]
    fn a_nan_end_leaves_that_side_open_instead_of_panicking() {
        assert_eq!(stepped(5., 1., f64::NAN, 10., false), 6.);
        assert_eq!(stepped(10., 1., f64::NAN, 10., false), 10.);
        assert_eq!(stepped(5., -100., 0., f64::NAN, false), 0.);
        assert_eq!(stepped(5., 1., f64::NAN, f64::NAN, true), 6.);
        assert_eq!(
            range(f64::NAN, f64::NAN),
            (f64::NEG_INFINITY, f64::INFINITY)
        );
        assert_eq!(range(3., 1.), (1., 3.));
    }

    fn spin(value: f64) -> SpinState {
        SpinState {
            value,
            applied: value,
            draft: None,
            repeat: None,
        }
    }

    #[test]
    fn a_typed_draft_survives_rerenders_until_the_value_changes() {
        let mut state = spin(1.);
        state.draft = Some("12".into());
        state.sync(1.);
        assert_eq!(
            state.text(1.),
            "12",
            "a rerender with the same value keeps typing"
        );
        state.sync(5.);
        assert_eq!(
            state.text(1.),
            "5",
            "a new value from the app replaces the draft"
        );
        state.draft = Some("".into());
        assert_eq!(
            state.text(1.),
            "",
            "an emptied field stays empty while typing"
        );
    }

    #[test]
    fn the_value_shows_the_increments_decimals() {
        assert_eq!(format(3., 1.), "3");
        assert_eq!(format(0.30000000000000004, 0.1), "0.3");
        assert_eq!(format(2.5, 0.25), "2.50");
        assert_eq!(parse(" 4,5 "), Some(4.5));
        assert_eq!(parse("inf"), None);
        assert_eq!(parse("abc"), None);
    }
}
