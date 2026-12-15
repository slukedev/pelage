//! WinUI 3 controls in XAML islands over a GPUI window.
//!
//! The submodules without platform types compile everywhere, so their logic is unit-tested on
//! any host; the rest needs Windows.

#![cfg_attr(not(target_os = "windows"), allow(dead_code))]

pub(crate) mod accel;
pub(crate) mod activation_rules;
pub(crate) mod alert_slots;
pub(crate) mod app_services_rules;
pub(crate) mod dates;
pub(crate) mod design;
pub(crate) mod fallback;
pub(crate) mod focus;
pub(crate) mod geometry;
pub(crate) mod glyphs;
pub(crate) mod held;
pub(crate) mod integration_rules;
pub(crate) mod palette;
pub(crate) mod pathbar;

#[cfg(target_os = "windows")]
pub(crate) mod app_services;
#[cfg(target_os = "windows")]
pub(crate) mod controls;
#[cfg(target_os = "windows")]
pub(crate) mod feedback;
#[cfg(target_os = "windows")]
pub(crate) mod kit;
#[cfg(target_os = "windows")]
pub(crate) mod menus;
#[cfg(target_os = "windows")]
pub(crate) mod root;
#[cfg(target_os = "windows")]
pub(crate) mod runtime;
#[cfg(target_os = "windows")]
pub(crate) mod sheet;
#[cfg(target_os = "windows")]
pub mod sidebar;
#[cfg(target_os = "windows")]
pub(crate) mod surface;
#[cfg(target_os = "windows")]
pub(crate) mod theme;
#[cfg(target_os = "windows")]
pub(crate) mod titlebar;
#[cfg(target_os = "windows")]
pub mod tokens;
#[cfg(target_os = "windows")]
pub(crate) mod window;
#[cfg(target_os = "windows")]
pub(crate) mod xaml;
