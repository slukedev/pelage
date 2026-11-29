//! Platform-neutral: what every realizer shares. No `unsafe`, no platform types.

// Seams the Windows and Linux realizers plug into; until they land only macOS uses them.
#![cfg_attr(
    all(not(target_os = "macos"), not(target_os = "linux")),
    allow(dead_code, unused_macros)
)]
// Linux composes its controls, so the hosted-view macros go unused there.
#![cfg_attr(target_os = "linux", allow(unused_macros))]

pub mod dialogs;
pub mod element;
pub mod exec;
// Hosted views only; Linux composes its controls.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub mod host;
pub mod menu;
pub mod motion;
pub mod sidebar;
pub mod theme;
pub mod value;
