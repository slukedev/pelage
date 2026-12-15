//! What the macOS and iOS realizers share. The pure parts compile on every host under test.

pub(crate) mod app_services;
pub(crate) mod design;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) mod locale;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) mod sheet_frame;
