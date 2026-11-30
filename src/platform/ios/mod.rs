//! iOS: real UIKit controls hosted over GPUI's view, as macOS hosts AppKit's, from the same
//! shared builders. iPhone only: every control is sized for compact width, touch and Dynamic Type.

pub(crate) mod plan;

#[cfg(target_os = "ios")]
pub(crate) mod controls;
#[cfg(target_os = "ios")]
pub(crate) mod feedback;
#[cfg(target_os = "ios")]
pub(crate) mod haptics;
#[cfg(target_os = "ios")]
pub(crate) mod host;
#[cfg(target_os = "ios")]
pub(crate) mod menus;
#[cfg(target_os = "ios")]
pub(crate) mod root;
#[cfg(target_os = "ios")]
pub mod sidebar;
#[cfg(target_os = "ios")]
pub(crate) mod system;
#[cfg(target_os = "ios")]
pub(crate) mod uikit;
