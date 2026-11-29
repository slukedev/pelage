//! GTK's overlay scroll bars: a thin indicator that appears while the content scrolls or the
//! pointer moves over it, widens under the pointer, and fades a second after the last activity.
//! The slider drags; a click beside it pages.

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Axis, Bounds, DispatchPhase, Entity, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, Point, ScrollHandle,
    StatefulInteractiveElement, Styled, Task, Window, canvas, div, prelude::FluentBuilder, px,
};

use super::{keyed, pointer_capture};
use crate::controls::NativeScrollBars;
use crate::core::element::{ComposedElement, composed_element};
use crate::platform::linux::chrome::undershoot::{self, Pane};
use crate::platform::linux::style::palette;

const LINGER: Duration = Duration::from_millis(1000);
const FADE: Duration = Duration::from_millis(200);
const THIN: f32 = 3.;
const WIDE: f32 = 8.;
const MARGIN: f32 = 3.;
const MIN_SLIDER: f32 = 24.;

/// The slider's offset along the track and its length, from the viewport and content lengths.
pub(crate) fn slider(viewport: f32, content: f32, scrolled: f32, track: f32) -> Option<(f32, f32)> {
    if content <= viewport + 0.5 || track <= 0. {
        return None;
    }
    let length = (track * viewport / content).clamp(MIN_SLIDER.min(track), track);
    let travel = track - length;
    let progress = (scrolled / (content - viewport)).clamp(0., 1.);
    Some((travel * progress, length))
}

struct Drag {
    axis: Axis,
    from: Point<Pixels>,
    offset: Point<Pixels>,
}

struct BarsState {
    seen: Point<Pixels>,
    active_until: Option<Instant>,
    hovered: Option<Axis>,
    drag: Option<Drag>,
    fade: Option<Task<()>>,
    bounds: Bounds<Pixels>,
}

fn wake(state: &Entity<BarsState>, window: &mut Window, cx: &mut App) {
    let until = Instant::now() + LINGER;
    let schedule = state.update(cx, |state, _| {
        let was_quiet = state.active_until.is_none_or(|t| t + FADE < Instant::now());
        state.active_until = Some(until);
        was_quiet || state.fade.is_none()
    });
    if !schedule {
        return;
    }
    window.refresh();
    let watched = state.clone();
    let task = window.spawn(cx, async move |cx| {
        loop {
            cx.background_executor().timer(LINGER).await;
            let done = cx
                .update(|window, cx| {
                    let until = watched.read(cx).active_until;
                    let done = until.is_none_or(|until| Instant::now() >= until);
                    if done {
                        window.refresh();
                    }
                    done
                })
                .unwrap_or(true);
            if done {
                break;
            }
        }
        cx.update(|_, cx| watched.update(cx, |state, _| state.fade = None))
            .ok();
    });
    state.update(cx, |state, _| state.fade = Some(task));
}

impl ComposedElement for NativeScrollBars {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let p = palette();
        let state = keyed(window, cx, |_| BarsState {
            seen: Point::default(),
            active_until: None,
            hovered: None,
            drag: None,
            fade: None,
            bounds: Bounds::default(),
        });
        let handle = self.vertical.clone().or_else(|| self.horizontal.clone());
        let Some(handle) = handle else {
            return div().into_any_element();
        };
        let offset = handle.offset();
        if state.read(cx).seen != offset {
            state.update(cx, |state, _| state.seen = offset);
            wake(&state, window, cx);
        }
        let read = state.read(cx);
        let now = Instant::now();
        let dragging = read.drag.is_some();
        let opacity = match read.active_until {
            _ if dragging || read.hovered.is_some() => 1.,
            Some(until) if now < until => 1.,
            Some(until) if now < until + FADE => {
                window.request_animation_frame();
                1. - (now - until).as_secs_f32() / FADE.as_secs_f32()
            }
            _ => 0.,
        };
        let hovered = read.hovered;
        let bounds = read.bounds;

        let mut root = div().id(self.id.clone()).relative().size_full();
        let axes = [
            (Axis::Vertical, self.vertical.clone()),
            (Axis::Horizontal, self.horizontal.clone()),
        ];
        if opacity > 0. {
            for (axis, handle) in axes {
                let Some(handle) = handle else {
                    continue;
                };
                root = root.child(bar(
                    &state,
                    axis,
                    &handle,
                    bounds,
                    hovered == Some(axis),
                    opacity,
                    &p,
                ));
            }
        }

        let watch = state.clone();
        let under = self.vertical.clone();
        let move_state = state.clone();
        let up_state = state.clone();
        let drag_handle = handle.clone();
        root.child(
            canvas(
                move |bounds, window, cx| {
                    watch.update(cx, |state, _| state.bounds = bounds);
                    if let Some(handle) = under.filter(|h| h.offset().y < px(-0.5)) {
                        undershoot::scrolled(window, handle.bounds(), Pane::Content);
                    }
                    bounds
                },
                {
                    let state = state.clone();
                    move |_, bounds: Bounds<Pixels>, window, _| {
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble || !bounds.contains(&event.position) {
                                if state.read(cx).hovered.is_some()
                                    && !bounds.contains(&event.position)
                                {
                                    state.update(cx, |state, _| state.hovered = None);
                                    window.refresh();
                                }
                                return;
                            }
                            let edge = px(WIDE + 2. * MARGIN + 4.);
                            let near = if event.position.x > bounds.right() - edge {
                                Some(Axis::Vertical)
                            } else if event.position.y > bounds.bottom() - edge {
                                Some(Axis::Horizontal)
                            } else {
                                None
                            };
                            if state.read(cx).hovered != near {
                                state.update(cx, |state, _| state.hovered = near);
                                window.refresh();
                            }
                            wake(&state, window, cx);
                        });
                    }
                },
            )
            .absolute()
            .size_full(),
        )
        .when(dragging, |this| {
            this.child(pointer_capture(
                move |event, window, cx| {
                    let Some((axis, from, start)) = move_state
                        .read(cx)
                        .drag
                        .as_ref()
                        .map(|d| (d.axis, d.from, d.offset))
                    else {
                        return;
                    };
                    let bounds = move_state.read(cx).bounds;
                    let view = drag_handle.bounds().size;
                    let max = drag_handle.max_offset();
                    let (delta, track, viewport, content, max_along) = match axis {
                        Axis::Vertical => (
                            event.position.y - from.y,
                            bounds.size.height,
                            view.height,
                            view.height + max.y,
                            max.y,
                        ),
                        Axis::Horizontal => (
                            event.position.x - from.x,
                            bounds.size.width,
                            view.width,
                            view.width + max.x,
                            max.x,
                        ),
                    };
                    let track = f32::from(track) - 2. * MARGIN;
                    let Some((_, length)) =
                        slider(f32::from(viewport), f32::from(content), 0., track)
                    else {
                        return;
                    };
                    let travel = (track - length).max(1.);
                    let scrolled = f32::from(delta) / travel * f32::from(max_along);
                    let mut next = start;
                    match axis {
                        Axis::Vertical => next.y = (start.y - px(scrolled)).clamp(-max.y, px(0.)),
                        Axis::Horizontal => next.x = (start.x - px(scrolled)).clamp(-max.x, px(0.)),
                    }
                    drag_handle.set_offset(next);
                    window.refresh();
                },
                move |_, window, cx| {
                    up_state.update(cx, |state, _| state.drag = None);
                    wake(&up_state, window, cx);
                },
            ))
        })
        .into_any_element()
    }
}

composed_element!(NativeScrollBars);

fn bar(
    state: &Entity<BarsState>,
    axis: Axis,
    handle: &ScrollHandle,
    bounds: Bounds<Pixels>,
    hovered: bool,
    opacity: f32,
    p: &crate::platform::linux::style::Palette,
) -> AnyElement {
    let view = handle.bounds().size;
    let max = handle.max_offset();
    let offset = handle.offset();
    let (viewport, content, scrolled, track) = match axis {
        Axis::Vertical => (
            view.height,
            view.height + max.y,
            -offset.y,
            bounds.size.height,
        ),
        Axis::Horizontal => (view.width, view.width + max.x, -offset.x, bounds.size.width),
    };
    let track = f32::from(track) - 2. * MARGIN;
    let Some((at, length)) = slider(
        f32::from(viewport),
        f32::from(content),
        f32::from(scrolled),
        track,
    ) else {
        return div().into_any_element();
    };
    let width = if hovered { WIDE } else { THIN };
    let ink = p.fg(if hovered { 0.4 } else { 0.2 });
    let active = p.fg(0.6);
    let press = state.clone();
    let page_state = state.clone();
    let page_handle = handle.clone();
    let strip = px(width + 2. * MARGIN);
    div()
        .id(match axis {
            Axis::Vertical => "ng-scroll-v",
            Axis::Horizontal => "ng-scroll-h",
        })
        .absolute()
        .opacity(opacity)
        .map(|this| match axis {
            Axis::Vertical => this.top_0().bottom_0().right_0().w(strip),
            Axis::Horizontal => this.left_0().right_0().bottom_0().h(strip),
        })
        .when(hovered, |this| {
            this.on_mouse_down(
                MouseButton::Left,
                move |event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let mut next = page_handle.offset();
                    let page = match axis {
                        Axis::Vertical => page_handle.bounds().size.height,
                        Axis::Horizontal => page_handle.bounds().size.width,
                    };
                    let thumb_start = px(MARGIN + at);
                    let local = event.position - page_state.read(cx).bounds.origin;
                    let before = match axis {
                        Axis::Vertical => local.y < thumb_start,
                        Axis::Horizontal => local.x < thumb_start,
                    };
                    let max = page_handle.max_offset();
                    let step = if before { page } else { -page };
                    match axis {
                        Axis::Vertical => next.y = (next.y + step).clamp(-max.y, px(0.)),
                        Axis::Horizontal => next.x = (next.x + step).clamp(-max.x, px(0.)),
                    }
                    page_handle.set_offset(next);
                    window.refresh();
                },
            )
        })
        .child(
            div()
                .id("slider")
                .absolute()
                .rounded_full()
                .bg(ink)
                .when(hovered, |this| this.active(move |s| s.bg(active)))
                .map(|this| match axis {
                    Axis::Vertical => this
                        .top(px(MARGIN + at))
                        .h(px(length))
                        .right(px(MARGIN))
                        .w(px(width)),
                    Axis::Horizontal => this
                        .left(px(MARGIN + at))
                        .w(px(length))
                        .bottom(px(MARGIN))
                        .h(px(width)),
                })
                .on_mouse_down(
                    MouseButton::Left,
                    move |event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        let handle_offset = press.read(cx).seen;
                        press.update(cx, |state, _| {
                            state.drag = Some(Drag {
                                axis,
                                from: event.position,
                                offset: handle_offset,
                            })
                        });
                        window.refresh();
                    },
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slider_is_proportional_and_never_too_small() {
        assert_eq!(slider(100., 100., 0., 100.), None);
        assert_eq!(slider(100., 200., 0., 100.), Some((0., 50.)));
        assert_eq!(slider(100., 200., 100., 100.), Some((50., 50.)));
        let (at, length) = slider(100., 100_000., 99_900., 100.).unwrap();
        assert_eq!(length, MIN_SLIDER);
        assert!((at + length - 100.).abs() < 1e-3);
        assert_eq!(slider(100., 200., 500., 100.), Some((50., 50.)));
    }
}
