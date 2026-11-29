//! WinUI 3 controls in XAML islands over a GPUI window.
//!
//! The submodules without platform types compile everywhere, so their logic is unit-tested on
//! any host; the rest needs Windows.

#![cfg_attr(not(target_os = "windows"), allow(dead_code))]

pub(crate) mod accel;
pub(crate) mod dates;
pub(crate) mod fallback;
pub(crate) mod focus;
pub(crate) mod geometry;
pub(crate) mod glyphs;
pub(crate) mod palette;
pub(crate) mod pathbar;
