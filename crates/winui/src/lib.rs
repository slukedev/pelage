//! WinUI 3 (Windows App SDK 2.7) XAML Islands for hosting native controls in a
//! foreign Win32 window such as a GPUI window.
//!
//! All WinRT objects created through this crate belong to the UI thread that
//! called [`WinUi::init`]. Wrapper types are `!Send` to keep it that way.
//!
//! ```no_run
//! # fn main() -> Result<(), winui::Error> {
//! # let parent: winui::HWND = std::ptr::null_mut();
//! use winui::bindings::{Button, ContentControl};
//! use windows_core::Interface;
//!
//! let _runtime = winui::WinUi::init(winui::Options::default())?;
//! let island = winui::Island::new(parent)?;
//! let button = Button::new()?;
//! button.cast::<ContentControl>()?.SetContent(&winui::boxed_str("Hello")?)?;
//! island.set_content(&button)?;
//! # Ok(()) }
//! ```
#![cfg(windows)]

#[allow(
    non_snake_case,
    non_camel_case_types,
    non_upper_case_globals,
    dead_code,
    unused_qualifications,
    missing_docs,
    clippy::all
)]
#[rustfmt::skip]
pub mod bindings;

mod app;
mod bootstrap;
mod error;
mod island;

pub use bindings::{HWND, MSG, RECT};
pub use bootstrap::{
    Deployment, Options, RUNTIME_INSTALLER_URL, WINDOWSAPPSDK_VERSION, WinUi, pre_translate,
    pre_translate_raw,
};
pub use error::{Error, Result};
pub use island::Island;
pub use windows_collections;
pub use windows_core;
pub use windows_reference;
pub use windows_time;

/// Boxes a string as an `IInspectable`, for `Content`, `Header` and similar
/// `object`-typed properties.
pub fn boxed_str(value: &str) -> windows_core::Result<windows_core::IInspectable> {
    bindings::PropertyValue::CreateString(value)
}

/// Boxes an `f64` as an `IInspectable`.
pub fn boxed_f64(value: f64) -> windows_core::Result<windows_core::IInspectable> {
    bindings::PropertyValue::CreateDouble(value)
}
