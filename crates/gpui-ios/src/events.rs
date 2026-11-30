use crate::{
    keyboard::{self, KeyRepeat, ModifierKey},
    window::WindowState,
};
use gpui::{
    KeyDownEvent, KeyUpEvent, ModifiersChangedEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, PlatformInput, Point, TouchEvent, TouchId, TouchPhase, point, px,
};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_foundation::NSSet;
use objc2_ui_kit::{UIEvent, UIPress, UITouch, UITouchType, UIView};
use std::rc::Rc;

fn location(touch: &UITouch, view: &UIView) -> Point<Pixels> {
    let location = touch.locationInView(Some(view));
    point(px(location.x as f32), px(location.y as f32))
}

fn force(touch: &UITouch) -> Option<f32> {
    let maximum = touch.maximumPossibleForce();
    (maximum > 0.0).then(|| (touch.force() / maximum).clamp(0.0, 1.0) as f32)
}

/// Every touch becomes a GPUI [`TouchEvent`]; GPUI recognizes taps, pans and pinches from
/// them. Indirect pointer touches (a trackpad or mouse click on iPad) are a mouse instead,
/// so they are never also delivered as touches.
pub(crate) fn handle_touches(
    window: &Rc<WindowState>,
    view: &UIView,
    touches: &NSSet<UITouch>,
    event: Option<&UIEvent>,
    phase: TouchPhase,
) {
    for touch in touches.iter() {
        if touch.r#type() == UITouchType::IndirectPointer {
            pointer_touch(window, view, &touch, phase);
            continue;
        }
        let key = Retained::as_ptr(&touch) as usize;
        let id = touch_id(window, key, phase);
        let position = location(&touch, view);
        window.mouse_position.set(position);

        if phase == TouchPhase::Moved
            && let Some(event) = event
        {
            let samples = event.coalescedTouchesForTouch(&touch);
            let samples: Vec<Retained<UITouch>> =
                samples.map(|samples| samples.to_vec()).unwrap_or_default();
            let predicted = event
                .predictedTouchesForTouch(&touch)
                .and_then(|predicted| predicted.lastObject())
                .map(|predicted| location(&predicted, view));
            let count = samples.len();
            for (index, sample) in samples.iter().enumerate() {
                let last = index + 1 == count;
                window.dispatch_input(PlatformInput::Touch(TouchEvent {
                    id,
                    phase,
                    position: location(sample, view),
                    predicted_position: if last { predicted } else { None },
                    force: force(sample),
                }));
            }
            if count > 0 {
                continue;
            }
        }

        window.dispatch_input(PlatformInput::Touch(TouchEvent {
            id,
            phase,
            position,
            predicted_position: None,
            force: force(&touch),
        }));
    }
    window.input_frame();
}

/// A stable id per UITouch for its lifetime. UIKit reuses one UITouch object for a finger
/// from began to ended, and may reuse the address for a later touch, so ids are issued fresh
/// on every began and forgotten on ended or cancelled.
fn touch_id(window: &WindowState, key: usize, phase: TouchPhase) -> TouchId {
    let mut touches = window.touches.borrow_mut();
    let id = match (phase, touches.get(&key)) {
        (TouchPhase::Started, _) | (_, None) => {
            let id = window.next_touch_id.get();
            window.next_touch_id.set(id + 1);
            touches.insert(key, id);
            id
        }
        (_, Some(id)) => *id,
    };
    if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
        touches.remove(&key);
    }
    TouchId(id)
}

fn pointer_touch(window: &WindowState, view: &UIView, touch: &UITouch, phase: TouchPhase) {
    let position = location(touch, view);
    window.mouse_position.set(position);
    let modifiers = window.held_modifiers.get().modifiers();
    let input = match phase {
        TouchPhase::Started => PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: touch.tapCount().max(1),
            first_mouse: false,
        }),
        TouchPhase::Moved => PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            modifiers,
        }),
        TouchPhase::Ended | TouchPhase::Cancelled => PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: touch.tapCount().max(1),
        }),
    };
    window.dispatch_input(input);
}

/// Sends `keystroke` again as held after `delay`, then every repeat interval, until the key is
/// released, another key goes down or the scene resigns.
fn repeat_key(
    window: &Rc<WindowState>,
    generation: u64,
    keystroke: gpui::Keystroke,
    delay: std::time::Duration,
) {
    let weak = Rc::downgrade(window);
    crate::platform::defer_on_main_after(Some(delay), move |_| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        if !window.key_repeat.is_current(generation) {
            return;
        }
        window.dispatch_input(PlatformInput::KeyDown(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: true,
            prefer_character_input: false,
        }));
        window.input_frame();
        repeat_key(&window, generation, keystroke, KeyRepeat::INTERVAL);
    });
}

/// Delivers hardware key presses. Returns whether GPUI handled every press, in which case the
/// caller must not pass them on to UIKit's text system.
pub(crate) fn handle_presses(
    window: &Rc<WindowState>,
    presses: &NSSet<UIPress>,
    down: bool,
    mtm: MainThreadMarker,
) -> bool {
    let mut handled = true;
    for press in presses.iter() {
        let Some(key) = press.key(mtm) else {
            handled = false;
            continue;
        };
        let flags = key.modifierFlags();
        window.capslock.set(keyboard::capslock_from_flags(flags));
        if let Some(modifier) = ModifierKey::from_hid_usage(key.keyCode().0) {
            let mut held = window.held_modifiers.get();
            if down {
                held.press(modifier);
            } else {
                held.release(modifier);
            }
            window.held_modifiers.set(held);
            window.dispatch_input(PlatformInput::ModifiersChanged(ModifiersChangedEvent {
                modifiers: held.modifiers(),
                capslock: window.capslock.get(),
            }));
            handled = false;
            continue;
        }
        let usage = key.keyCode().0;
        let keystroke = keyboard::keystroke(&key);
        if !down {
            window.key_repeat.release(usage);
            if window
                .dispatch_input(PlatformInput::KeyUp(KeyUpEvent { keystroke }))
                .propagate
            {
                handled = false;
            }
            continue;
        }
        window.key_repeat.stop();
        let propagate = window
            .dispatch_input(PlatformInput::KeyDown(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            }))
            .propagate;
        if propagate {
            handled = false;
        } else {
            let generation = window.key_repeat.begin(usage);
            repeat_key(window, generation, keystroke, KeyRepeat::DELAY);
        }
    }
    window.input_frame();
    handled
}

/// Escape for GPUI, from VoiceOver's scrub gesture. Returns whether GPUI handled it.
pub(crate) fn escape(window: &Rc<WindowState>) -> bool {
    let keystroke = gpui::Keystroke {
        modifiers: Default::default(),
        key: "escape".into(),
        key_char: None,
    };
    let handled = !window
        .dispatch_input(PlatformInput::KeyDown(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        }))
        .propagate;
    window.dispatch_input(PlatformInput::KeyUp(KeyUpEvent { keystroke }));
    window.input_frame();
    handled
}
