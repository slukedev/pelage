//! Real AppKit controls, window chrome, sidebars, menus and macOS 26 liquid glass hosted inside a GPUI window.
//! GPUI owns layout; macOS owns the pixels Apple redraws between releases.

#![deny(unsafe_op_in_unsafe_fn)]

#[deny(unsafe_code)]
pub mod core;
mod platform;

pub use crate::core::exec::{Debounce, Latest, Ticket, debounce, spawn_background};
pub use crate::core::motion::{Animation, Curve, Easing, Motion, Spring, animate};
pub use crate::core::theme::Theme;

pub mod controls;

#[cfg(target_os = "macos")]
pub use controls::*;
#[cfg(target_os = "macos")]
pub use platform::macos::appkit::{fitting_size, fitting_size_keyed, focus_gpui};
#[cfg(target_os = "macos")]
pub use platform::macos::chrome::sidebar::*;
#[cfg(target_os = "macos")]
pub use platform::macos::chrome::tabs::{add_tab, set_trailing_inset, tab_bar_height, window_tabs};
#[cfg(target_os = "macos")]
pub use platform::macos::chrome::window_chrome::*;
#[cfg(target_os = "macos")]
pub use platform::macos::chrome::{sidebar, window_chrome};
#[cfg(target_os = "macos")]
pub use platform::macos::host::{
    ControlSize, Layer, NativeDispatch, NativeHandler, NativeHost, NativeRead, NativeValue, Slot,
    Target, ValueKind, element_key, wire,
};
#[cfg(target_os = "macos")]
pub use platform::macos::materials::{self, *};
#[cfg(target_os = "macos")]
pub use platform::macos::menus::{
    MenuCommand, MenuSection, TextCommand, add_menu, extend_menu, install_menus, on_menu_enabled,
    on_menu_state, on_menu_title, prepend_menu, replace_about_row, replace_edit_rows, set_menu,
};
#[cfg(target_os = "macos")]
pub use platform::macos::quicklook::{self, *};
#[cfg(target_os = "macos")]
pub use platform::macos::root::{
    NativeCached, NativeOpacity, NativeRoot, native_cached, native_opacity, native_root,
    window_options,
};
#[cfg(target_os = "macos")]
pub use platform::macos::services::services_selection;
#[cfg(target_os = "macos")]
pub use platform::macos::surfaces::{self, *};
#[cfg(target_os = "macos")]
pub use platform::macos::system::wording::set_wording;
#[cfg(target_os = "macos")]
pub use platform::macos::system::{thumbnails, tokens};
