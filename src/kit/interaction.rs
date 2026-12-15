//! Hover, press and keyboard focus for a component drawn with GPUI, kept in keyed element state
//! as the composed controls keep theirs, so feedback lands in the same frame as the input.

use std::cell::Cell;
use std::time::Instant;

use gpui::{
    App, DispatchPhase, Div, ElementId, Entity, FocusHandle, InteractiveElement, MouseButton,
    MouseUpEvent, ParentElement, Pixels, Stateful, StatefulInteractiveElement, Styled, Window, div,
    px,
};

use super::design::{Design, FocusRing};
use crate::core::motion::{Animation, animate};

/// A component's interaction state this frame.
#[derive(Copy, Clone, Default, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub struct Interaction {
    /// The pointer is over it.
    pub hovered: bool,
    /// Held down with the pointer still over it: dragging off shows it released, as every
    /// platform's buttons do, and dragging back shows it pressed again.
    pub pressed: bool,
    /// It has keyboard focus and the last input came from the keyboard: draw the focus ring.
    pub focus_visible: bool,
    pub disabled: bool,
}

struct ControlState {
    focus: FocusHandle,
    hovered: bool,
    held: bool,
    ring_shown: Cell<Option<Instant>>,
}

/// The interaction state of one custom component, kept by GPUI between frames while the
/// component keeps being rendered under the same id.
///
/// Make one at the top of the component's render and [`attach`](Self::attach) it to the
/// element that takes input. A disabled control gets no hover or press and is skipped by Tab.
#[derive(Clone)]
pub struct Control {
    state: Entity<ControlState>,
    enabled: bool,
}

impl Control {
    pub fn new(id: impl Into<ElementId>, enabled: bool, window: &mut Window, cx: &mut App) -> Self {
        let state = window.use_keyed_state(id, cx, |_, cx| ControlState {
            focus: cx.focus_handle(),
            hovered: false,
            held: false,
            ring_shown: Cell::new(None),
        });
        if !enabled {
            state.update(cx, |state, _| {
                state.hovered = false;
                state.held = false;
            });
        }
        Self { state, enabled }
    }

    pub fn interaction(&self, window: &Window, cx: &App) -> Interaction {
        let state = self.state.read(cx);
        Interaction {
            hovered: self.enabled && state.hovered,
            pressed: self.enabled && state.held && state.hovered,
            focus_visible: self.enabled && ring_visible(state, window),
            disabled: !self.enabled,
        }
    }

    /// The handle to move focus to, or to ask whether it has it.
    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.read(cx).focus.clone()
    }

    /// Tracks hover, press and focus on `element` and makes it a Tab stop while enabled.
    /// Pressing it focuses it, so its keys work after a click.
    pub fn attach(&self, element: Stateful<Div>, cx: &App) -> Stateful<Div> {
        let focus = self.state.read(cx).focus.clone();
        let element = element.track_focus(&focus.clone().tab_stop(self.enabled));
        if !self.enabled {
            return element;
        }
        let hover = self.state.clone();
        let press = self.state.clone();
        let release = self.state.clone();
        let held = self.state.read(cx).held;
        element
            .on_hover(move |hovered, window, cx| {
                let hovered = *hovered;
                hover.update(cx, |state, cx| {
                    if state.hovered != hovered {
                        state.hovered = hovered;
                        cx.notify();
                    }
                });
                window.refresh();
            })
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                press.update(cx, |state, cx| {
                    state.held = true;
                    state.hovered = true;
                    cx.notify();
                });
                window.focus(&focus, cx);
                window.refresh();
            })
            .when_held(held, move |window, cx| {
                release.update(cx, |state, cx| {
                    state.held = false;
                    cx.notify();
                });
                window.refresh();
            })
    }

    /// The platform's focus ring around a control whose corners have `radius`, while it has
    /// keyboard focus; absolutely placed, so add it as the control's last child.
    pub fn focus_ring(
        &self,
        design: &Design,
        radius: Pixels,
        window: &Window,
        cx: &App,
    ) -> Option<Div> {
        let state = self.state.read(cx);
        if !self.enabled || !ring_visible(state, window) {
            return None;
        }
        let ring = design.focus_ring;
        let extra = match (ring.settle, state.ring_shown.get()) {
            (Some((easing, extra)), Some(started)) => {
                let animation = Animation {
                    easing,
                    started,
                    reduced: design.reduced_motion,
                    when_reduced: crate::core::motion::WhenReduced::Jump,
                };
                extra * (1. - animate(window, &animation))
            }
            _ => 0.,
        };
        Some(focus_ring(&ring, radius, extra))
    }
}

fn ring_visible(state: &ControlState, window: &Window) -> bool {
    let visible = state.focus.is_focused(window) && window.last_input_was_keyboard();
    match (visible, state.ring_shown.get()) {
        (true, None) => state.ring_shown.set(Some(Instant::now())),
        (false, Some(_)) => state.ring_shown.set(None),
        _ => {}
    }
    visible
}

/// The ring's outer edge sits `offset + width` outside the box, `extra` further while it eases in.
fn focus_ring(ring: &FocusRing, radius: Pixels, extra: f32) -> Div {
    let grow = ring.offset + ring.width + px(extra);
    let rounded = |grow: Pixels| {
        if radius > px(0.) {
            (radius + grow).max(px(0.))
        } else {
            px(0.)
        }
    };
    let outer = div()
        .absolute()
        .top(-grow)
        .left(-grow)
        .right(-grow)
        .bottom(-grow)
        .rounded(rounded(grow))
        .border(ring.width)
        .border_color(ring.color);
    match ring.inner {
        Some(inner) => outer.child(
            div()
                .size_full()
                .rounded(rounded(grow - ring.width))
                .border_1()
                .border_color(inner),
        ),
        None => outer,
    }
}

trait WhenHeld: ParentElement + Sized {
    /// While held, listens for the button's release anywhere in the window, so a press that
    /// ends outside the control still ends.
    fn when_held(self, held: bool, release: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        if !held {
            return self;
        }
        self.child(
            gpui::canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                            release(window, cx);
                        }
                    });
                },
            )
            .absolute()
            .size_0(),
        )
    }
}

impl<T: ParentElement> WhenHeld for T {}
