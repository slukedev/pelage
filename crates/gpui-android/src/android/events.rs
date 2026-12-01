//! Pointer streams and hardware keys from Kotlin, delivered to GPUI. Fingers and styluses are
//! GPUI touches, so GPUI's gesture arena recognizes taps, pans, flings and pinches; mice are
//! mouse events with hover and wheel scrolling.

use super::window::WindowState;
use crate::{
    keys,
    touch::{self, Batch, Phase, Sample, Tool},
};
use collections::HashMap;
use gpui::{
    Capslock, KeyDownEvent, KeyUpEvent, Modifiers, ModifiersChangedEvent, MouseButton,
    MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point,
    ScrollDelta, ScrollWheelEvent, TouchEvent, TouchId, TouchPhase, point, px,
};
use std::{
    cell::{Cell, RefCell},
    time::{Duration, Instant},
};

/// Two clicks this close in time and space count as one double click.
const CLICK_SLOP: f32 = 4.0;

#[derive(Default)]
pub(crate) struct InputState {
    /// Android pointer id to GPUI touch id, for the pointers that are down.
    touches: RefCell<HashMap<i64, u64>>,
    next_touch_id: Cell<u64>,
    modifiers: Cell<Modifiers>,
    capslock: Cell<Capslock>,
    mouse_position: Cell<Point<Pixels>>,
    pressed_button: Cell<Option<MouseButton>>,
    last_click: Cell<Option<(Instant, Point<Pixels>, usize)>>,
}

impl InputState {
    pub(crate) fn is_touching(&self) -> bool {
        !self.touches.borrow().is_empty() || self.pressed_button.get().is_some()
    }

    pub(crate) fn modifiers(&self) -> Modifiers {
        self.modifiers.get()
    }

    pub(crate) fn capslock(&self) -> Capslock {
        self.capslock.get()
    }

    pub(crate) fn mouse_position(&self) -> Point<Pixels> {
        self.mouse_position.get()
    }

    /// Forgets pointers and modifiers, as when the activity loses focus mid-gesture.
    pub(crate) fn reset(&self) {
        self.touches.borrow_mut().clear();
        self.pressed_button.set(None);
        self.modifiers.set(Modifiers::default());
    }

    /// A fresh id on every down, forgotten on up or cancel: Android reuses pointer ids.
    fn touch_id(&self, pointer: i64, phase: Phase) -> TouchId {
        let mut touches = self.touches.borrow_mut();
        let id = match (phase, touches.get(&pointer)) {
            (Phase::Down, _) | (_, None) => {
                let id = self.next_touch_id.get().wrapping_add(1);
                self.next_touch_id.set(id);
                touches.insert(pointer, id);
                id
            }
            (_, Some(id)) => *id,
        };
        if matches!(phase, Phase::Up | Phase::Cancel) {
            touches.remove(&pointer);
        }
        TouchId(id)
    }

    fn click_count(&self, position: Point<Pixels>, interval: Duration) -> usize {
        let now = Instant::now();
        let count = match self.last_click.get() {
            Some((at, last, count))
                if now.duration_since(at) <= interval
                    && (position.x - last.x).abs() <= px(CLICK_SLOP)
                    && (position.y - last.y).abs() <= px(CLICK_SLOP) =>
            {
                count + 1
            }
            _ => 1,
        };
        self.last_click.set(Some((now, position, count)));
        count
    }
}

fn button(buttons: i64) -> MouseButton {
    if buttons & touch::BUTTON_SECONDARY != 0 {
        MouseButton::Right
    } else if buttons & touch::BUTTON_TERTIARY != 0 {
        MouseButton::Middle
    } else {
        MouseButton::Left
    }
}

/// Delivers one `nativeTouch` call's samples to GPUI. Returns whether GPUI saw any of them.
pub(crate) fn handle_pointer(
    window: &WindowState,
    samples: &[f32],
    meta: &[i64],
    count: usize,
) -> bool {
    let Some(batch) = touch::decode(samples, meta, count) else {
        log::warn!("dropped a malformed pointer batch");
        return false;
    };
    let scale = window.scale().max(f32::EPSILON);
    let position = |sample: &Sample| point(px(sample.x / scale), px(sample.y / scale));
    let mut seen = false;
    for sample in &batch.samples {
        let at = position(sample);
        window.input.mouse_position.set(at);
        let input = match batch.tool {
            Tool::Finger | Tool::Stylus => touch_input(window, &batch, sample, at),
            Tool::Mouse => mouse_input(window, &batch, sample, at),
        };
        if let Some(input) = input {
            let result = window.dispatch_input(input);
            if trace_touch() {
                log::info!(
                    "touch {:?} at {:.0},{:.0}: {}",
                    sample.phase,
                    f32::from(at.x),
                    f32::from(at.y),
                    match &result {
                        None => "not delivered",
                        Some(result) if result.propagate => "unhandled",
                        Some(_) => "handled",
                    }
                );
            }
            seen |= result.is_some();
        }
    }
    window.request_frame();
    seen
}

/// `NG_TRACE_TOUCH=1` (a debug launch extra) logs every pointer sample and what GPUI did with it.
fn trace_touch() -> bool {
    static TRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TRACE.get_or_init(|| std::env::var("NG_TRACE_TOUCH").is_ok_and(|value| value == "1"))
}

fn touch_input(
    window: &WindowState,
    batch: &Batch,
    sample: &Sample,
    position: Point<Pixels>,
) -> Option<PlatformInput> {
    let phase = match sample.phase {
        Phase::Down => TouchPhase::Started,
        Phase::Move => TouchPhase::Moved,
        Phase::Up => TouchPhase::Ended,
        Phase::Cancel => TouchPhase::Cancelled,
        Phase::Hover | Phase::HoverExit | Phase::Scroll => return None,
    };
    let force = (batch.tool == Tool::Stylus || sample.a > 0.0).then(|| sample.a.clamp(0.0, 1.0));
    Some(PlatformInput::Touch(TouchEvent {
        id: window.input.touch_id(sample.pointer, sample.phase),
        phase,
        position,
        predicted_position: None,
        force,
    }))
}

fn mouse_input(
    window: &WindowState,
    batch: &Batch,
    sample: &Sample,
    position: Point<Pixels>,
) -> Option<PlatformInput> {
    let input = &window.input;
    let modifiers = input.modifiers();
    Some(match sample.phase {
        Phase::Down => {
            let button = button(batch.buttons);
            input.pressed_button.set(Some(button));
            let interval = window
                .host()
                .map(|host| host.config.get().double_tap_ms)
                .unwrap_or(300);
            PlatformInput::MouseDown(MouseDownEvent {
                button,
                position,
                modifiers,
                click_count: input
                    .click_count(position, Duration::from_millis(u64::from(interval))),
                first_mouse: false,
            })
        }
        Phase::Move | Phase::Hover => PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: input.pressed_button.get(),
            modifiers,
        }),
        Phase::Up | Phase::Cancel => {
            let button = input.pressed_button.take().unwrap_or(MouseButton::Left);
            PlatformInput::MouseUp(MouseUpEvent {
                button,
                position,
                modifiers,
                click_count: input.last_click.get().map_or(1, |(_, _, count)| count),
            })
        }
        Phase::HoverExit => PlatformInput::MouseExited(MouseExitEvent {
            position,
            pressed_button: None,
            modifiers,
        }),
        Phase::Scroll => PlatformInput::ScrollWheel(ScrollWheelEvent {
            position,
            delta: ScrollDelta::Lines(point(sample.b, sample.a)),
            modifiers,
            touch_phase: TouchPhase::Moved,
        }),
    })
}

/// Delivers a hardware key. Returns whether GPUI handled it, so Kotlin lets the system have the
/// rest (volume, back, and keys GPUI left alone).
pub(crate) fn handle_key(
    window: &WindowState,
    down: bool,
    key_code: i32,
    meta: i32,
    unicode: u32,
    repeat: i32,
) -> bool {
    let input = &window.input;
    input.capslock.set(Capslock {
        on: meta & keys::META_CAPS_LOCK_ON != 0,
    });
    let modifiers = keys::modifiers(meta);
    if keys::is_modifier(key_code) {
        if input.modifiers.replace(modifiers) != modifiers {
            window.dispatch_input(PlatformInput::ModifiersChanged(ModifiersChangedEvent {
                modifiers,
                capslock: input.capslock(),
            }));
            window.request_frame();
        }
        return false;
    }
    input.modifiers.set(modifiers);
    let Some(keystroke) = keys::keystroke(key_code, meta, unicode) else {
        return false;
    };
    let event = if down {
        PlatformInput::KeyDown(KeyDownEvent {
            keystroke,
            is_held: repeat > 0,
            prefer_character_input: false,
        })
    } else {
        PlatformInput::KeyUp(KeyUpEvent { keystroke })
    };
    let handled = window
        .dispatch_input(event)
        .is_some_and(|result| !result.propagate);
    window.request_frame();
    handled
}
