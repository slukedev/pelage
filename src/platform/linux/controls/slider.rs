//! `GtkScale`: a 4 px trough, the accent highlight up to a 20 px knob, optional marks.
//! A click on the trough moves the knob there and the drag follows the pointer anywhere until
//! release; arrows step, Page Up and Down move a tenth, Home and End go to the ends.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, Point, Role, StatefulInteractiveElement,
    Styled, Window, div, prelude::FluentBuilder, px, relative,
};

use super::{Disabled, Focus, keyed, pointer_capture};
use crate::controls::NativeSlider;
use crate::core::a11y::accessible_name;
use crate::core::element::{ComposedElement, composed_element};
use crate::core::value::{ControlSize, NativeValue};
use crate::platform::linux::controls::FocusStop;
use crate::platform::linux::popover;
use crate::platform::linux::style::palette;
use crate::platform::linux::tokens::adwaita::metrics as m;

/// A slider's range and how its values snap.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Scale {
    pub min: f64,
    pub max: f64,
    pub ticks: usize,
    pub snap: bool,
}

impl Scale {
    /// A usable range from whatever the app passed: ordered, finite, never empty.
    pub fn new(min: f64, max: f64, ticks: usize, snap: bool) -> Self {
        let min = if min.is_finite() { min } else { 0. };
        let max = if max.is_finite() { max } else { min + 1. };
        let (min, max) = if max > min {
            (min, max)
        } else {
            (min, min + 1.)
        };
        Self {
            min,
            max,
            ticks,
            snap: snap && ticks > 1,
        }
    }

    pub fn clamp(&self, value: f64) -> f64 {
        if value.is_finite() {
            value.clamp(self.min, self.max)
        } else {
            self.min
        }
    }

    /// The nearest tick when snapping, else `value` clamped.
    pub fn snapped(&self, value: f64) -> f64 {
        let value = self.clamp(value);
        if !self.snap {
            return value;
        }
        let step = (self.max - self.min) / (self.ticks - 1) as f64;
        self.clamp(self.min + ((value - self.min) / step).round() * step)
    }

    pub fn fraction(&self, value: f64) -> f32 {
        ((self.clamp(value) - self.min) / (self.max - self.min)) as f32
    }

    pub fn value_at(&self, fraction: f32) -> f64 {
        self.snapped(self.min + f64::from(fraction.clamp(0., 1.)) * (self.max - self.min))
    }

    /// One arrow press: to the next tick when snapping, else a hundredth of the range.
    pub fn step(&self) -> f64 {
        if self.snap {
            (self.max - self.min) / (self.ticks - 1) as f64
        } else {
            (self.max - self.min) / 100.
        }
    }

    /// What `key` does to `value`, or `None` for a key the slider leaves alone.
    pub fn key(&self, value: f64, key: &str) -> Option<f64> {
        let page = (self.max - self.min) / 10.;
        let page = if self.snap {
            page.max(self.step())
        } else {
            page
        };
        let next = match key {
            "right" | "up" => value + self.step(),
            "left" | "down" => value - self.step(),
            "pageup" => value + page,
            "pagedown" => value - page,
            "home" => self.min,
            "end" => self.max,
            _ => return None,
        };
        Some(self.snapped(next))
    }
}

struct SliderState {
    focus: Focus,
    bounds: Bounds<Pixels>,
    dragging: Option<f64>,
    /// Where keys have moved the knob since the last render, so repeats faster than frames
    /// each take a step.
    keyed: Option<f64>,
}

/// `key` from wherever the keys left the knob, else from the rendered value.
fn key_step(scale: &Scale, keyed: Option<f64>, rendered: f64, key: &str) -> Option<f64> {
    scale.key(keyed.unwrap_or(rendered), key)
}

const KNOB: f32 = m::SCALE_KNOB;

fn breadth(size: ControlSize) -> f32 {
    match size {
        ControlSize::Mini | ControlSize::Small => 24.,
        _ => 28.,
    }
}

/// The track runs from the padding's inner edge on one end to the other's.
fn fraction_at(position: Point<Pixels>, bounds: Bounds<Pixels>, vertical: bool) -> f32 {
    let pad = px(m::SCALE_PADDING);
    let (along, start, length) = if vertical {
        (
            position.y,
            bounds.top() + pad,
            bounds.size.height - pad * 2.,
        )
    } else {
        (
            position.x,
            bounds.left() + pad,
            bounds.size.width - pad * 2.,
        )
    };
    if length <= px(0.) {
        return 0.;
    }
    let f = ((along - start) / length).clamp(0., 1.);
    if vertical { 1. - f } else { f }
}

impl ComposedElement for NativeSlider {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let name = accessible_name(self.accessible_label.as_ref());
        let p = palette();
        let scale = Scale::new(self.min, self.max, self.ticks, self.snap_to_ticks);
        let state = keyed(window, cx, |cx| SliderState {
            focus: Focus::new(cx),
            bounds: Bounds::default(),
            dragging: None,
            keyed: None,
        });
        state.update(cx, |state, _| state.keyed = None);
        let read = state.read(cx);
        let value = read.dragging.unwrap_or_else(|| scale.clamp(self.value));
        let fraction = scale.fraction(value);
        let ring_on = read.focus.visible(window);
        let focus = read.focus.handle.clone();
        let dragging = read.dragging.is_some();
        let vertical = self.vertical;
        let enabled = self.enabled;
        let handler = self.on_change.clone().filter(|_| enabled);
        let thickness = px(m::SCALE_TROUGH_THICKNESS);
        let a = &p.alpha;
        let trough = p.fg(a.trough);
        let trough_hover = p.fg(a.trough_hover);
        let lit = dragging;
        let knob_color = if lit { p.knob_lit } else { p.knob };
        let knob_lit = p.knob_lit;
        let pad = px(m::SCALE_PADDING);
        let cross = px(breadth(self.control_size));
        let marks = self.ticks.clamp(0, 256);

        let along = relative(fraction);

        let press_state = state.clone();
        let press_handler = handler.clone();
        let move_state = state.clone();
        let move_handler = handler.clone();
        let drag = Rc::new(
            move |position: Point<Pixels>, window: &mut Window, cx: &mut App| {
                if move_state.read(cx).dragging.is_none() {
                    return;
                }
                let bounds = move_state.read(cx).bounds;
                let value = scale.value_at(fraction_at(position, bounds, vertical));
                let changed = move_state.update(cx, |state, cx| {
                    let changed = state.dragging != Some(value);
                    state.dragging = Some(value);
                    cx.notify();
                    changed
                });
                if changed {
                    if let Some(handler) = &move_handler {
                        handler(NativeValue::Number(value), window, cx);
                    }
                }
            },
        );
        let up_state = state.clone();
        let release = Rc::new(move |cx: &mut App| {
            if up_state.read(cx).dragging.is_some() {
                up_state.update(cx, |state, cx| {
                    state.dragging = None;
                    cx.notify();
                });
            }
        });
        let key_handler = handler.clone();
        let key_state = state.clone();
        let store = state.clone();

        let mut root = div()
            .id(self.id.clone())
            .group("ng-scale")
            .role(Role::Slider)
            .when_some(name, |this, name| this.aria_label(name))
            .aria_numeric_value(value)
            .aria_min_numeric_value(scale.min)
            .aria_max_numeric_value(scale.max)
            .aria_orientation(if vertical {
                gpui::Orientation::Vertical
            } else {
                gpui::Orientation::Horizontal
            })
            .focus_stop(&focus, enabled)
            .relative()
            .flex_none()
            .map(|this| {
                if vertical {
                    this.w(cross).h_full()
                } else {
                    this.h(cross).w_full()
                }
            })
            .disabled_look(enabled, &p);

        let trough_box = div()
            .absolute()
            .rounded(thickness / 2.)
            .bg(trough)
            .when(enabled, |this| {
                this.group_hover("ng-scale", move |s| s.bg(trough_hover))
            })
            .map(|this| {
                if vertical {
                    this.top(pad)
                        .bottom(pad)
                        .left((cross - thickness) / 2.)
                        .w(thickness)
                } else {
                    this.left(pad)
                        .right(pad)
                        .top((cross - thickness) / 2.)
                        .h(thickness)
                }
            })
            .child(
                div()
                    .absolute()
                    .rounded(thickness / 2.)
                    .bg(p.accent_bg)
                    .map(|this| {
                        if vertical {
                            this.bottom_0().left_0().right_0().h(along)
                        } else {
                            this.top_0().bottom_0().left_0().w(along)
                        }
                    }),
            );
        root = root.child(trough_box);

        let mut rail = div().absolute().map(|this| {
            if vertical {
                this.top(pad).bottom(pad).left_0().right_0()
            } else {
                this.left(pad).right(pad).top_0().bottom_0()
            }
        });
        if marks > 1 {
            let mark_at = (cross + thickness) / 2. + px(m::SCALE_MARK_DISTANCE - 4.);
            for i in 0..marks {
                let at = relative(i as f32 / (marks - 1) as f32);
                rail = rail.child(div().absolute().bg(p.dim()).map(|this| {
                    if vertical {
                        this.bottom(at)
                            .left(mark_at)
                            .w(px(m::SCALE_MARK_LENGTH))
                            .h(px(m::SCALE_MARK_WIDTH))
                    } else {
                        this.left(at)
                            .top(mark_at)
                            .h(px(m::SCALE_MARK_LENGTH))
                            .w(px(m::SCALE_MARK_WIDTH))
                    }
                }));
            }
        }

        let ring = ring_on.then(|| super::ring(px(KNOB / 2.), m::FOCUS_OFFSET_FLUSH, p.focus_ring));
        let knob = div()
            .absolute()
            .size(px(KNOB))
            .rounded_full()
            .bg(knob_color)
            .shadow(p.knob_shadow(true))
            .when(enabled, |this| {
                this.group_hover("ng-scale", move |s| s.bg(knob_lit))
            })
            .map(|this| {
                if vertical {
                    this.bottom(along)
                        .mb(px(-KNOB / 2.))
                        .left((cross - px(KNOB)) / 2.)
                } else {
                    this.left(along)
                        .ml(px(-KNOB / 2.))
                        .top((cross - px(KNOB)) / 2.)
                }
            })
            .children(ring);
        root = root.child(rail.child(knob));

        root.when(enabled, |this| {
            this.on_mouse_down(
                MouseButton::Left,
                move |event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    window.focus(&focus, cx);
                    let bounds = press_state.read(cx).bounds;
                    let value = scale.value_at(fraction_at(event.position, bounds, vertical));
                    press_state.update(cx, |state, cx| {
                        state.dragging = Some(value);
                        cx.notify();
                    });
                    if let Some(handler) = &press_handler {
                        handler(NativeValue::Number(value), window, cx);
                    }
                },
            )
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                let keyed = key_state.read(cx).keyed;
                let from = keyed.unwrap_or(value);
                let Some(next) = key_step(&scale, keyed, value, &event.keystroke.key) else {
                    return;
                };
                cx.stop_propagation();
                key_state.update(cx, |state, cx| {
                    state.keyed = Some(next);
                    cx.notify();
                });
                if next != from {
                    if let Some(handler) = &key_handler {
                        handler(NativeValue::Number(next), window, cx);
                    }
                }
            })
        })
        .on_mouse_move({
            let drag = drag.clone();
            move |event: &MouseMoveEvent, window, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    drag(event.position, window, cx);
                }
            }
        })
        .on_mouse_up(MouseButton::Left, {
            let release = release.clone();
            move |_, _, cx| release(cx)
        })
        .when(dragging, |this| {
            this.child(pointer_capture(
                move |event, window, cx| drag(event.position, window, cx),
                move |_, _, cx| release(cx),
            ))
        })
        .child(popover::track_bounds(move |bounds, _, cx| {
            store.update(cx, |state, _| state.bounds = bounds);
        }))
        .into_any_element()
    }
}

composed_element!(NativeSlider);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_range_becomes_a_usable_one() {
        let scale = Scale::new(5., 1., 0, false);
        assert_eq!((scale.min, scale.max), (5., 6.));
        let scale = Scale::new(f64::NAN, f64::INFINITY, 0, false);
        assert_eq!((scale.min, scale.max), (0., 1.));
        assert_eq!(scale.clamp(f64::NAN), 0.);
    }

    #[test]
    fn values_snap_to_the_nearest_tick_only_when_asked() {
        let snapping = Scale::new(0., 10., 5, true);
        assert_eq!(snapping.snapped(3.6), 2.5);
        assert_eq!(snapping.snapped(3.8), 5.);
        assert_eq!(snapping.snapped(42.), 10.);
        let free = Scale::new(0., 10., 5, false);
        assert_eq!(free.snapped(3.6), 3.6);
        let one_tick = Scale::new(0., 10., 1, true);
        assert!(!one_tick.snap);
    }

    #[test]
    fn keys_step_page_and_jump_to_the_ends() {
        let scale = Scale::new(0., 1., 0, false);
        assert!((scale.key(0.5, "right").unwrap() - 0.51).abs() < 1e-9);
        assert!((scale.key(0.5, "pagedown").unwrap() - 0.4).abs() < 1e-9);
        assert_eq!(scale.key(0.999, "right"), Some(1.));
        assert_eq!(scale.key(0.3, "home"), Some(0.));
        assert_eq!(scale.key(0.3, "end"), Some(1.));
        assert_eq!(scale.key(0.3, "a"), None);
        let ticks = Scale::new(0., 100., 11, true);
        assert_eq!(ticks.key(50., "up"), Some(60.));
        assert_eq!(ticks.key(50., "pageup"), Some(60.));
    }

    #[test]
    fn key_repeats_between_frames_each_take_a_step() {
        let scale = Scale::new(0., 100., 11, true);
        let first = key_step(&scale, None, 50., "up");
        assert_eq!(first, Some(60.));
        assert_eq!(key_step(&scale, first, 50., "up"), Some(70.));
        assert_eq!(key_step(&scale, None, 50., "x"), None);
    }

    #[test]
    fn the_pointer_maps_onto_the_track_inside_its_padding() {
        let bounds = Bounds::new(gpui::point(px(0.), px(0.)), gpui::size(px(124.), px(28.)));
        let at = |x: f32| fraction_at(gpui::point(px(x), px(14.)), bounds, false);
        assert_eq!(at(12.), 0.);
        assert_eq!(at(62.), 0.5);
        assert_eq!(at(500.), 1.);
        let tall = Bounds::new(gpui::point(px(0.), px(0.)), gpui::size(px(28.), px(124.)));
        assert_eq!(fraction_at(gpui::point(px(14.), px(12.)), tall, true), 1.);
    }
}
