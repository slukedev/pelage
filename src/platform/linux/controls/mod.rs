//! The shared builders drawn with GPUI to the Adwaita spec, Breeze deltas on KDE.
//!
//! Each control keeps its interaction state in GPUI's keyed element state, so a press or drag
//! repaints in the same frame as its input; the app's value reconciles on the next render.

mod action;
mod banner;
pub(crate) mod button;
mod check;
pub(crate) mod color_well;
pub(crate) mod date_picker;
pub(crate) mod entry;
mod image;
mod label;
mod link;
pub(crate) mod menu;
mod path_control;
mod progress;
mod rule;
mod scroll_bars;
mod segmented;
pub(crate) mod slider;
mod split_button;
mod status_page;
mod stepper;
mod switch;

use std::cell::Cell;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, DispatchPhase, Div, Entity, FocusHandle, FontWeight, Hsla, IntoElement,
    MouseMoveEvent, MouseUpEvent, Pixels, Styled, Window, div, prelude::FluentBuilder, px,
};

use super::glyph::{self, Glyph};
use super::icons;
use super::style::Palette;
use super::tokens::adwaita::motion as adw_motion;
use crate::core::motion::{Animation, Curve, Easing, animate};
use crate::core::value::ControlSize;

/// A control's keyboard focus, and when its focus ring started to show.
pub(crate) struct Focus {
    pub handle: FocusHandle,
    shown: Cell<Option<Instant>>,
}

impl Focus {
    pub fn new(cx: &mut App) -> Self {
        Self {
            handle: cx.focus_handle(),
            shown: Cell::new(None),
        }
    }

    /// Focused and reached by keyboard: only then does the ring show.
    pub fn visible(&self, window: &Window) -> bool {
        let visible = self.handle.is_focused(window) && window.last_input_was_keyboard();
        match (visible, self.shown.get()) {
            (true, None) => self.shown.set(Some(Instant::now())),
            (false, Some(_)) => self.shown.set(None),
            _ => {}
        }
        visible
    }

    /// The 2 px ring, `offset` px outside the border box (negative is inside), easing in from
    /// 4 px further out as libadwaita's does.
    pub fn ring(
        &self,
        window: &Window,
        palette: &Palette,
        radius: Pixels,
        offset: f32,
    ) -> Option<Div> {
        if !self.visible(window) {
            return None;
        }
        let progress = match self.shown.get() {
            Some(started) => {
                let animation = Animation {
                    easing: Easing::Curve(ease_out_quad(), adw_motion::FOCUS.duration),
                    started,
                    reduced: palette.reduced_motion,
                    when_reduced: crate::core::motion::WhenReduced::Jump,
                };
                animate(window, &animation)
            }
            None => 1.,
        };
        let extra = adw_motion::FOCUS_START_EXTRA_OFFSET * (1. - progress);
        Some(ring(
            radius,
            offset + extra,
            palette.focus_ring.opacity(progress),
        ))
    }
}

pub(crate) fn ease_out_quad() -> Curve {
    let c = adw_motion::EASE_OUT_QUAD;
    Curve::new(c.0, c.1, c.2, c.3)
}

/// An outline `FOCUS_WIDTH` thick whose outer edge sits `offset + width` outside the box.
pub(crate) fn ring(radius: Pixels, offset: f32, color: Hsla) -> Div {
    let width = super::tokens::adwaita::metrics::FOCUS_WIDTH;
    let grow = px(offset + width);
    let radius = if radius > px(0.) {
        radius + grow
    } else {
        px(0.)
    };
    div()
        .absolute()
        .top(-grow)
        .left(-grow)
        .right(-grow)
        .bottom(-grow)
        .rounded(radius)
        .border(px(width))
        .border_color(color)
}

/// The per-control state GPUI keeps between frames while the control keeps being rendered.
pub(crate) fn keyed<S: 'static>(
    window: &mut Window,
    cx: &mut App,
    init: impl FnOnce(&mut App) -> S,
) -> Entity<S> {
    window.use_keyed_state("ng-state", cx, |_, cx| init(cx))
}

/// Text in the control's own font, so it reads right even outside `native_root`.
pub(crate) fn text_base(element: Div, palette: &Palette) -> Div {
    element
        .font_family(palette.font_family.clone())
        .text_size(palette.font_size)
        .line_height(palette.font_size * 1.2)
}

pub(crate) fn font_scale(size: ControlSize) -> f32 {
    match size {
        ControlSize::Mini => 0.75,
        ControlSize::Small => 0.82,
        ControlSize::Regular => 1.,
        ControlSize::Large => 1.1,
        ControlSize::ExtraLarge => 1.2,
    }
}

/// Heights scale with the control size around Adwaita's 34 px.
pub(crate) fn control_height(size: ControlSize) -> Pixels {
    px(match size {
        ControlSize::Mini => 24.,
        ControlSize::Small => 28.,
        ControlSize::Regular => 34.,
        ControlSize::Large => 40.,
        ControlSize::ExtraLarge => 44.,
    })
}

pub(crate) const BOLD: FontWeight = FontWeight::BOLD;

/// A symbol by API name: drawn here if it is one of the controls' own, else from the icon theme.
pub(crate) fn symbol(name: &str, side: Pixels, color: Hsla, cx: &mut App) -> AnyElement {
    if let Some(builtin) = icons::builtin(name) {
        return glyph::glyph(builtin, side, color).into_any_element();
    }
    match icons::lookup(name, cx) {
        icons::Icon::Found(path, data) => glyph::themed(path, data, side, color).into_any_element(),
        icons::Icon::Missing if let Some(fallback) = icons::fallback(name) => {
            glyph::glyph(fallback, side, color).into_any_element()
        }
        icons::Icon::Missing | icons::Icon::Loading => {
            div().size(side).flex_none().into_any_element()
        }
    }
}

pub(crate) fn shape(glyph: Glyph, side: Pixels, color: Hsla) -> AnyElement {
    glyph::glyph(glyph, side, color).into_any_element()
}

/// Follows the pointer anywhere in the window until the button is released, as a drag that
/// started on the control should; drawn only while the drag lasts.
pub(crate) fn pointer_capture(
    on_move: impl Fn(&MouseMoveEvent, &mut Window, &mut App) + 'static,
    on_up: impl Fn(&MouseUpEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    on_move(event, window, cx);
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    on_up(event, window, cx);
                }
            });
        },
    )
    .absolute()
    .size_0()
}

/// How long a held stepper or scroll arrow waits before repeating, and then how often.
pub(crate) const REPEAT_DELAY: Duration = Duration::from_millis(400);
pub(crate) const REPEAT_EVERY: Duration = Duration::from_millis(50);

pub(crate) trait FocusStop: gpui::InteractiveElement + Sized {
    /// Tracks `handle` and makes it a Tab stop while `stop`; disabled controls are skipped.
    fn focus_stop(self, handle: &FocusHandle, stop: bool) -> Self {
        self.track_focus(&handle.clone().tab_stop(stop))
    }
}

impl<T: gpui::InteractiveElement> FocusStop for T {}

pub(crate) trait Disabled: Styled + FluentBuilder + Sized {
    /// libadwaita's `filter: opacity(...)` over the whole disabled control.
    fn disabled_look(self, enabled: bool, palette: &Palette) -> Self {
        self.when(!enabled, |this| this.opacity(palette.alpha.disabled))
    }
}

impl<T: Styled + FluentBuilder> Disabled for T {}
