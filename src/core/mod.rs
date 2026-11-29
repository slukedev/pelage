//! Platform-neutral: what every realizer shares. No `unsafe`, no platform types.

// Seams the Windows and Linux realizers plug into; until they land only macOS uses them.
#![cfg_attr(not(target_os = "macos"), allow(dead_code, unused_macros))]

pub mod element;
pub mod exec;
pub mod host;
pub mod menu;
pub mod motion;
pub mod sidebar;
pub mod theme;
pub mod value;
