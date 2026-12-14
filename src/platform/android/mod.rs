//! Android: Material 3 Compose controls hosted over GPUI's surface, from the same shared
//! builders (ADR-003 in the Android design). Each control is a node in one Compose tree that
//! Kotlin's `ControlLayer` draws; [`host`] writes the frame's changes into the batch Kotlin
//! applies in the same Choreographer frame GPUI draws in.

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) mod a11y;
#[cfg(target_os = "android")]
pub(crate) mod app_services;
#[cfg(any(target_os = "android", test))]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod app_services_plan;
pub(crate) mod batch;
#[cfg(any(target_os = "android", test))]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) mod chrome;
#[cfg(target_os = "android")]
mod context_menu;
#[cfg(any(target_os = "android", test))]
mod controls;
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) mod design;
#[cfg(target_os = "android")]
pub(crate) mod dialogs;
#[cfg(target_os = "android")]
pub(crate) mod feedback;
pub(crate) mod haptics;
#[cfg(target_os = "android")]
pub(crate) mod kit;
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod measure_cache;
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) mod rules;
// Off Android only its tests use it.
#[cfg_attr(not(target_os = "android"), allow(dead_code, unused_imports))]
pub(crate) mod host;
#[cfg_attr(not(target_os = "android"), allow(dead_code, unused_imports))]
pub(crate) mod menus;
#[cfg(any(target_os = "android", test))]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) mod navigation;
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod picks;
#[cfg(target_os = "android")]
pub(crate) mod root;
#[cfg(target_os = "android")]
mod scroll;
#[cfg(target_os = "android")]
pub(crate) mod sheet;
#[cfg_attr(not(target_os = "android"), allow(dead_code, unused_imports))]
pub mod sidebar;
pub(crate) mod system;
