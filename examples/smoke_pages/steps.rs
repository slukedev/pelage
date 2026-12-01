//! The smoke's scripted steps: each page logs `smoke: step <n> tap <x> <y> expect <line>` (a
//! point in pixels) or `smoke: step <n> text <label> expect <line>` (whatever on screen shows
//! that text, found by `scripts/android/smoke.sh` through UI Automator), and the smoke runs them
//! in order, failing unless each logs its line. `-` expects nothing.

use std::cell::RefCell;
use std::collections::HashMap;

use gpui::{Bounds, Pixels};

thread_local! {
    static LOGGED: RefCell<HashMap<u32, String>> = RefCell::new(HashMap::new());
}

fn log_once(step: u32, line: String) {
    LOGGED.with_borrow_mut(|logged| {
        if logged.get(&step) != Some(&line) {
            log::info!("{line}");
            logged.insert(step, line);
        }
    });
}

/// Step `step` taps the centre of `bounds` and expects `expect`.
pub fn tap(step: u32, bounds: Bounds<Pixels>, scale: f32, expect: &str) {
    let center = bounds.center();
    let x = (f32::from(center.x) * scale).round() as i32;
    let y = (f32::from(center.y) * scale).round() as i32;
    log_once(
        step,
        format!("smoke: step {step} tap {x} {y} expect {expect}"),
    );
}

/// Step `step` taps what shows `label` and expects `expect`.
pub fn text(step: u32, label: &str, expect: &str) {
    log_once(
        step,
        format!("smoke: step {step} text {label} expect {expect}"),
    );
}
