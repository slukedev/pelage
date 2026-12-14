//! `GtkSwitch`: 46 x 26, the knob sliding in 100 ms with ease-out-cubic. Click or Space toggles;
//! dragging the knob past the middle and letting go toggles too.

use std::time::Instant;

use gpui::{
    AnyElement, App, ClickEvent, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, Pixels, Role, StatefulInteractiveElement, Styled, Toggled, Window, div,
    prelude::FluentBuilder, px,
};

use super::{Disabled, Focus, keyed, pointer_capture};
use crate::controls::NativeSwitch;
use crate::core::a11y::accessible_name;
use crate::core::element::{ComposedElement, composed_element};
use crate::core::motion::{Animation, Curve, Easing, animate};
use crate::core::value::{ControlSize, NativeValue};
use crate::platform::linux::controls::FocusStop;
use crate::platform::linux::controls::button::blend;
use crate::platform::linux::style::palette;
use crate::platform::linux::tokens::adwaita::{metrics as m, motion as adw};

pub(crate) struct Drag {
    from_x: Pixels,
    from: f32,
    at: f32,
    moved: bool,
}

struct SwitchState {
    focus: Focus,
    shown_on: Option<bool>,
    slide: Option<(Instant, f32)>,
    drag: Option<Drag>,
}

/// ADW_EASE_OUT_CUBIC, `1 - (1 - t)^3`, as a Bézier.
const EASE_OUT_CUBIC: Curve = Curve::new(0.33, 1., 0.68, 1.);

/// Where a drag leaves the knob: 0 off, 1 on.
pub(crate) fn drag_position(from: f32, dx: f32, travel: f32) -> f32 {
    if travel <= 0. {
        return from;
    }
    (from + dx / travel).clamp(0., 1.)
}

/// A drag ends on whichever side the knob is nearer; a press that never moved is a click.
pub(crate) fn released(on: bool, drag: &Drag) -> bool {
    if drag.moved { drag.at > 0.5 } else { !on }
}

fn scale(size: ControlSize) -> f32 {
    match size {
        ControlSize::Mini => 0.7,
        ControlSize::Small => 0.85,
        _ => 1.,
    }
}

impl ComposedElement for NativeSwitch {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let name = accessible_name(self.accessible_label.as_ref());
        let p = palette();
        let state = keyed(window, cx, |cx| SwitchState {
            focus: Focus::new(cx),
            shown_on: None,
            slide: None,
            drag: None,
        });
        let on = self.on;
        state.update(cx, |state, _| match state.shown_on.replace(on) {
            Some(was) if was != on && state.drag.is_none() => {
                let from = if on { 0. } else { 1. };
                state.slide = Some((Instant::now(), from));
            }
            _ => {}
        });

        let k = scale(self.control_size);
        let pad = m::SWITCH_PADDING * k;
        let thumb = m::SWITCH_THUMB * k;
        let width = m::SWITCH_WIDTH * k;
        let travel = width - 2. * pad - thumb;
        let read = state.read(cx);
        let target = if on { 1. } else { 0. };
        let position = match (&read.drag, read.slide) {
            (Some(drag), _) if drag.moved => drag.at,
            (_, Some((started, from))) => {
                let animation = Animation {
                    easing: Easing::Curve(EASE_OUT_CUBIC, adw::SWITCH_SLIDE),
                    started,
                    reduced: p.reduced_motion,
                    when_reduced: crate::core::motion::WhenReduced::Jump,
                };
                let t = animate(window, &animation);
                from + (target - from) * t
            }
            _ => target,
        };
        let ring = read
            .focus
            .ring(window, &p, px(m::SWITCH_RADIUS * k), m::FOCUS_OFFSET_OUTER);
        let focus = read.focus.handle.clone();
        let dragging = read.drag.is_some();

        let a = &p.alpha;
        let (track, hover, active) = if on {
            (
                p.accent_bg,
                blend(p.accent_bg, p.accent_fg.opacity(0.1)),
                blend(p.accent_bg, gpui::black().opacity(0.2)),
            )
        } else {
            (p.fg(a.trough), p.fg(a.trough_hover), p.fg(a.trough_active))
        };
        let lit = on || dragging;
        let knob = if lit { p.knob_lit } else { p.knob };
        let knob_lit = p.knob_lit;
        let enabled = self.enabled;
        let handler = self.on_change.clone().filter(|_| enabled);

        let press_state = state.clone();
        let move_state = state.clone();
        let up_state = state.clone();
        let up_handler = handler.clone();
        let release = std::rc::Rc::new(move |window: &mut Window, cx: &mut App| {
            let mut toggled = None;
            up_state.update(cx, |state, cx| {
                let Some(drag) = state.drag.take() else {
                    return;
                };
                let next = released(on, &drag);
                if drag.moved {
                    state.slide = Some((Instant::now(), drag.at));
                }
                if next != on {
                    toggled = Some(next);
                }
                cx.notify();
            });
            if let (Some(next), Some(handler)) = (toggled, &up_handler) {
                handler(NativeValue::Bool(next), window, cx);
            }
        });

        div()
            .id(self.id.clone())
            .group("ng-switch")
            .role(Role::Switch)
            .when_some(name, |this, name| this.aria_label(name))
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .focus_stop(&focus, enabled && self.focusable)
            .relative()
            .flex_none()
            .w(px(width))
            .h(px(m::SWITCH_HEIGHT * k))
            .rounded(px(m::SWITCH_RADIUS * k))
            .bg(track)
            .when(p.high_contrast, |this| {
                this.border_1().border_color(p.border())
            })
            .when(enabled, |this| {
                this.hover(move |s| s.bg(hover))
                    .active(move |s| s.bg(active))
                    .on_mouse_down(
                        MouseButton::Left,
                        move |event: &MouseDownEvent, window, cx| {
                            let from_x = event.position.x;
                            press_state.update(cx, |state, cx| {
                                state.drag = Some(Drag {
                                    from_x,
                                    from: target,
                                    at: target,
                                    moved: false,
                                });
                                cx.notify();
                            });
                            window.focus(&focus, cx);
                        },
                    )
            })
            .when_some(handler.clone(), |this, handler| {
                this.on_click(move |event: &ClickEvent, window, cx| {
                    if event.is_keyboard() {
                        handler(NativeValue::Bool(!on), window, cx);
                    }
                })
            })
            .disabled_look(enabled, &p)
            .child(
                div()
                    .absolute()
                    .top(px(pad))
                    .left(px(pad + travel * position))
                    .size(px(thumb))
                    .rounded_full()
                    .bg(knob)
                    .when(enabled, |this| {
                        this.shadow(vec![crate::platform::linux::style::shadow(
                            0.,
                            m::SWITCH_THUMB_SHADOW_Y,
                            m::SWITCH_THUMB_SHADOW_BLUR,
                            0.,
                            crate::platform::linux::style::hsla(
                                crate::platform::linux::tokens::adwaita::fixed::SLIDER_SHADOW,
                            ),
                        )])
                        .group_hover("ng-switch", move |s| s.bg(knob_lit))
                    }),
            )
            .on_mouse_up(MouseButton::Left, {
                let release = release.clone();
                move |_, window, cx| release(window, cx)
            })
            .when(dragging, |this| {
                this.child(pointer_capture(
                    move |event, window, cx| {
                        move_state.update(cx, |state, cx| {
                            let Some(drag) = state.drag.as_mut() else {
                                return;
                            };
                            let dx = f32::from(event.position.x - drag.from_x);
                            drag.moved |= dx.abs() > 2.;
                            drag.at = drag_position(drag.from, dx, travel);
                            cx.notify();
                        });
                        window.refresh();
                    },
                    move |_, window, cx| release(window, cx),
                ))
            })
            .children(ring)
            .into_any_element()
    }
}

composed_element!(NativeSwitch);

#[cfg(test)]
mod tests {
    use super::*;

    fn drag(at: f32, moved: bool) -> Drag {
        Drag {
            from_x: px(0.),
            from: 0.,
            at,
            moved,
        }
    }

    #[test]
    fn a_drag_follows_the_pointer_within_the_track() {
        assert_eq!(drag_position(0., 10., 20.), 0.5);
        assert_eq!(drag_position(0., 50., 20.), 1.);
        assert_eq!(drag_position(1., -50., 20.), 0.);
        assert_eq!(drag_position(0.3, 5., 0.), 0.3);
    }

    #[test]
    fn release_lands_on_the_nearer_side_and_a_still_press_toggles() {
        assert!(released(false, &drag(0.6, true)));
        assert!(!released(false, &drag(0.4, true)));
        assert!(!released(true, &drag(0.4, true)));
        assert!(released(false, &drag(0., false)));
        assert!(!released(true, &drag(1., false)));
    }

    #[test]
    fn the_cubic_curve_is_ease_out() {
        let early = EASE_OUT_CUBIC.sample(0.25);
        let exact = 1. - (1. - 0.25f32).powi(3);
        assert!((early - exact).abs() < 0.03, "{early} vs {exact}");
    }
}
