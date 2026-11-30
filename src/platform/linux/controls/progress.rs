//! `GtkProgressBar`, `AdwSpinner` and `GtkLevelBar`.
//!
//! The pulsing bar and the spinner animate at the display's rate only while some part of them is
//! on screen; offscreen or in a hidden window they ask for no frames.

use std::f32::consts::PI;
use std::sync::LazyLock;
use std::time::Instant;

use gpui::{
    AnyElement, App, Bounds, Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, PathBuilder, Pixels, Role, StatefulInteractiveElement, Styled, Window, canvas,
    div, point, prelude::FluentBuilder, px, quad, relative,
};

use super::Disabled;
use crate::controls::{LevelStyle, NativeLevel, NativeProgress, NativeSpinner};
use crate::core::element::{ComposedElement, composed_element};
use crate::core::value::{ControlSize, NativeValue};
use crate::platform::linux::style::palette;
use crate::platform::linux::tokens::adwaita::{metrics as m, motion as adw};

/// One clock for every pulse and spinner, so they move in step.
static EPOCH: LazyLock<Instant> = LazyLock::new(Instant::now);

fn seconds() -> f32 {
    EPOCH.elapsed().as_secs_f32()
}

fn on_screen(bounds: Bounds<Pixels>, window: &Window) -> bool {
    bounds.size.width > px(0.) && bounds.intersects(&window.content_mask().bounds)
}

/// The pulse block's left edge and width, as fractions of the trough: it bounces end to end.
pub(crate) fn pulse(t: f32) -> (f32, f32) {
    const WIDTH: f32 = 0.2;
    const PERIOD: f32 = 2.4;
    let phase = (t / PERIOD).fract();
    let travel = if phase < 0.5 {
        phase * 2.
    } else {
        2. - phase * 2.
    };
    let eased = (1. - (travel * PI).cos()) / 2.;
    (eased * (1. - WIDTH), WIDTH)
}

fn bar_height(size: ControlSize) -> Pixels {
    px(match size {
        ControlSize::Mini => 4.,
        ControlSize::Small => 6.,
        _ => m::PROGRESS_HEIGHT,
    })
}

impl ComposedElement for NativeProgress {
    fn render(&mut self, _: &mut Window, _: &mut App) -> AnyElement {
        let p = palette();
        let height = bar_height(self.control_size);
        let fill = p.accent_bg;
        let fraction = if self.fraction.is_finite() {
            self.fraction.clamp(0., 1.) as f32
        } else {
            0.
        };
        let reduced = p.reduced_motion;
        let bar = div()
            .id(self.id.clone())
            .role(Role::ProgressIndicator)
            .when(!self.indeterminate, |this| {
                this.aria_numeric_value(f64::from(fraction))
            })
            .relative()
            .flex_none()
            .w(self.width)
            .h(height)
            .rounded(height / 2.)
            .bg(p.fg(p.alpha.trough))
            .overflow_hidden();
        if !self.indeterminate {
            return bar
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .w(relative(fraction))
                        .rounded(height / 2.)
                        .bg(fill),
                )
                .into_any_element();
        }
        bar.child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let (left, width) = if reduced {
                        (0.4, 0.2)
                    } else {
                        pulse(seconds())
                    };
                    if !reduced && on_screen(bounds, window) {
                        window.request_animation_frame();
                    }
                    let block = Bounds::new(
                        point(bounds.left() + bounds.size.width * left, bounds.top()),
                        gpui::size(bounds.size.width * width, bounds.size.height),
                    );
                    window.paint_quad(quad(
                        block,
                        bounds.size.height / 2.,
                        fill,
                        px(0.),
                        gpui::transparent_black(),
                        gpui::BorderStyle::Solid,
                    ));
                },
            )
            .absolute()
            .size_full(),
        )
        .into_any_element()
    }
}

composed_element!(NativeProgress);

fn spinner_side(size: ControlSize) -> f32 {
    match size {
        ControlSize::Mini => 12.,
        ControlSize::Small => m::SPINNER_MIN_SIZE,
        ControlSize::Regular => 32.,
        ControlSize::Large => 48.,
        ControlSize::ExtraLarge => m::SPINNER_MAX_SIZE,
    }
}

/// The arc's start angle and length at `t` seconds: one turn per 1.2 s while the arc grows and
/// shrinks between 0.015 pi and 0.9 pi with ease-in-out-sine.
pub(crate) fn arc(t: f32) -> (f32, f32) {
    let turn = adw::SPINNER_REVOLUTION.as_secs_f32();
    let breath = (t / (turn * 1.5)).fract();
    let swing = if breath < 0.5 {
        breath * 2.
    } else {
        2. - breath * 2.
    };
    let eased = -((PI * swing).cos() - 1.) / 2.;
    let length = m::SPINNER_MIN_ARC + (m::SPINNER_MAX_ARC - m::SPINNER_MIN_ARC) * eased;
    let start = m::SPINNER_START_ANGLE + 2. * PI * (t / turn).fract() + PI * eased * 0.5;
    (start, length)
}

impl ComposedElement for NativeSpinner {
    fn render(&mut self, _: &mut Window, _: &mut App) -> AnyElement {
        let p = palette();
        let side = spinner_side(self.control_size);
        let done = self.done();
        // AdwSpinner has no determinate form; a fraction fills the ring as GtkProgressBar fills
        // its trough, in the accent.
        let ink: Hsla = if done.is_some() { p.accent_bg } else { p.fg };
        let track = p.fg.opacity(m::SPINNER_TRACK_OPACITY);
        div()
            .id(self.id.clone())
            .role(Role::ProgressIndicator)
            .when_some(done, |this, done| this.aria_numeric_value(f64::from(done)))
            .flex_none()
            .size(px(side))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let (radius, stroke) = m::spinner_stroke_width(
                            f32::from(bounds.size.width),
                            f32::from(bounds.size.height),
                        );
                        let r = radius - stroke / 2.;
                        let center = bounds.center();
                        let circle = |from: f32, length: f32| {
                            let mut path = PathBuilder::stroke(px(stroke));
                            let at = |angle: f32| {
                                point(
                                    center.x + px(r * angle.cos()),
                                    center.y + px(r * angle.sin()),
                                )
                            };
                            path.move_to(at(from));
                            let steps = (length / (PI / 16.)).ceil().max(1.) as usize;
                            for i in 1..=steps {
                                path.line_to(at(from + length * i as f32 / steps as f32));
                            }
                            path.build().ok()
                        };
                        if let Some(path) = circle(0., 2. * PI) {
                            window.paint_path(path, track);
                        }
                        let (start, length) = match done {
                            Some(done) => (-PI / 2., 2. * PI * done),
                            None => arc(seconds()),
                        };
                        if done.is_none() && on_screen(bounds, window) {
                            window.request_animation_frame();
                        }
                        if length <= 0. {
                            return;
                        }
                        if let Some(path) = circle(start, length) {
                            window.paint_path(path, ink);
                        }
                        for angle in [start, start + length] {
                            let cap = point(
                                center.x + px(r * angle.cos()),
                                center.y + px(r * angle.sin()),
                            );
                            let half = px(stroke / 2.);
                            window.paint_quad(quad(
                                Bounds::new(
                                    cap - point(half, half),
                                    gpui::size(half * 2., half * 2.),
                                ),
                                half,
                                ink,
                                px(0.),
                                gpui::transparent_black(),
                                gpui::BorderStyle::Solid,
                            ));
                        }
                    },
                )
                .size_full(),
            )
            .into_any_element()
    }
}

composed_element!(NativeSpinner);

/// The level's value clamped into its range and snapped to whole steps where the style is discrete.
pub(crate) fn level_value(style: LevelStyle, value: f64, min: f64, max: f64) -> f64 {
    let (min, max) = if max > min {
        (min, max)
    } else {
        (min, min + 1.)
    };
    let value = if value.is_finite() {
        value.clamp(min, max)
    } else {
        min
    };
    match style {
        LevelStyle::Rating | LevelStyle::DiscreteCapacity => value.round(),
        _ => value,
    }
}

impl ComposedElement for NativeLevel {
    fn render(&mut self, _: &mut Window, _: &mut App) -> AnyElement {
        let p = palette();
        let (min, max) = if self.max > self.min {
            (self.min, self.max)
        } else {
            (self.min, self.min + 1.)
        };
        let value = level_value(self.style, self.value, min, max);
        let fill = match (self.critical, self.warning) {
            (Some(critical), _) if value >= critical => p.error,
            (_, Some(warning)) if value >= warning => p.warning,
            _ => p.accent_bg,
        };
        let steps = (max - min).round().clamp(1., 64.) as usize;
        let enabled = self.enabled;
        let handler = self.on_change.clone().filter(|_| self.editable && enabled);
        let style = self.style;

        let base = div()
            .id(self.id.clone())
            .role(Role::Meter)
            .aria_numeric_value(value)
            .flex()
            .flex_none()
            .gap(px(2.))
            .h(px(m::PROGRESS_HEIGHT))
            .when_some(self.width, |this, width| this.w(width))
            .when(self.width.is_none(), |this| {
                this.w(px(m::PROGRESS_MIN_WIDTH))
            })
            .disabled_look(enabled, &p);
        let filled = ((value - min) / (max - min)) as f32;
        let segments = match style {
            LevelStyle::ContinuousCapacity | LevelStyle::Relevancy => 1,
            _ => steps,
        };
        let mut bar = base;
        for i in 0..segments {
            let lit = if segments == 1 {
                filled
            } else {
                (filled * segments as f32 - i as f32).clamp(0., 1.).round()
            };
            let handler = handler.clone();
            let picked = min + (i + 1) as f64;
            bar = bar.child(
                div()
                    .id(("ng-level", i))
                    .relative()
                    .flex_1()
                    .h_full()
                    .rounded(px(m::PROGRESS_HEIGHT / 2.))
                    .bg(p.fg(p.alpha.trough))
                    .overflow_hidden()
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left_0()
                            .w(relative(lit))
                            .bg(fill),
                    )
                    .when_some(handler, |this, handler| {
                        this.on_mouse_down(
                            MouseButton::Left,
                            move |_: &MouseDownEvent, window, cx| {
                                handler(NativeValue::Number(picked), window, cx)
                            },
                        )
                    }),
            );
        }
        bar.into_any_element()
    }
}

composed_element!(NativeLevel);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pulse_stays_inside_the_trough_and_returns() {
        for i in 0..200 {
            let (left, width) = pulse(i as f32 * 0.037);
            assert!(left >= 0. && left + width <= 1. + 1e-6);
        }
        assert!(pulse(0.).0 < 1e-6);
        assert!((pulse(1.2).0 - 0.8).abs() < 1e-4);
    }

    #[test]
    fn the_spinner_arc_stays_within_adwaitas_bounds() {
        for i in 0..400 {
            let (_, length) = arc(i as f32 * 0.013);
            assert!((m::SPINNER_MIN_ARC - 1e-5..=m::SPINNER_MAX_ARC + 1e-5).contains(&length));
        }
    }

    #[test]
    fn a_level_clamps_and_rates_in_whole_steps() {
        assert_eq!(level_value(LevelStyle::Rating, 3.4, 0., 5.), 3.);
        assert_eq!(level_value(LevelStyle::Rating, 9., 0., 5.), 5.);
        assert_eq!(
            level_value(LevelStyle::ContinuousCapacity, 0.25, 0., 1.),
            0.25
        );
        assert_eq!(level_value(LevelStyle::Relevancy, f64::NAN, 0., 1.), 0.);
    }
}
