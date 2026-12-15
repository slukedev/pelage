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
pub mod locale;
// Hosted views only; Linux composes its controls.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub mod host;
pub mod menu;
pub mod motion;
// Placement math for a platform scroll view; only iOS hosts one.
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub(crate) mod scroll;
pub mod scroll_hide;
pub(crate) mod sheet_pages;
#[cfg(any(target_os = "linux", target_os = "windows", test))]
#[cfg_attr(not(any(target_os = "linux", target_os = "windows")), allow(dead_code))]
pub(crate) mod sheet_stack;
pub mod sidebar;
pub(crate) mod system;
pub mod theme;
pub mod toast;
pub mod value;
