//! Platform-neutral: what every realizer shares. No `unsafe`, no platform types.

// Seams the realizers plug into; a target without one leaves them unused.
#![cfg_attr(
    not(any(target_os = "macos", target_os = "windows", target_os = "linux")),
    allow(dead_code, unused_macros)
)]

pub mod a11y;
pub mod alert;
pub mod dialogs;
pub mod element;
pub mod exec;
pub mod haptics;
// Hosted views only; Linux composes its controls.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub mod host;
pub mod menu;
pub mod motion;
pub mod sidebar;
pub mod theme;
pub mod toast;
pub mod value;
