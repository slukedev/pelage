//! One GPUI app that looks and behaves native on macOS, Windows and Linux. GPUI owns layout and
//! state. On macOS real AppKit views, chrome and liquid glass sit over the window; Windows hosts
//! WinUI 3 controls the same way; Linux draws libadwaita-spec controls with GPUI.
//!
//! `core` and `controls` are shared; `platform` holds one realizer per OS. macOS-only modules
//! (materials, Quick Look, Services, window tabs, share sheets) exist only on macOS.

#![deny(unsafe_op_in_unsafe_fn)]

#[deny(unsafe_code)]
pub mod core;
mod platform;

pub mod controls;
pub mod dialogs;

pub use crate::core::exec::{Debounce, Latest, Ticket, debounce, spawn_background};
pub use crate::core::menu::{MenuCommand, MenuSection, TextCommand};
pub use crate::core::motion::{Animation, Curve, Easing, Motion, Spring, animate};
pub use crate::core::sidebar::{
    SidebarDiff, SidebarDrop, SidebarExpand, SidebarIcon, SidebarItem, SidebarMove, sidebar_group,
    sidebar_item,
};
pub use crate::core::theme::Theme;
pub use crate::core::value::{
    ControlSize, Layer, NativeDispatch, NativeHandler, NativeValue, ValueKind, element_key,
};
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
pub use platform::macos::host::{NativeHost, NativeRead, Slot, Target, wire};
#[cfg(target_os = "macos")]
pub use platform::macos::materials::{self, *};
#[cfg(target_os = "macos")]
pub use platform::macos::menus::{
    add_menu, extend_menu, install_menus, on_menu_enabled, on_menu_state, on_menu_title,
    prepend_menu, replace_about_row, replace_edit_rows, set_menu,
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

#[cfg(target_os = "ios")]
pub use platform::ios::host::{NativeHost, NativeRead, Slot, Target, wire};
#[cfg(target_os = "ios")]
pub use platform::ios::menus::{
    add_menu, extend_menu, install_menus, on_menu_enabled, on_menu_state, on_menu_title,
    prepend_menu, replace_about_row, replace_edit_rows, set_menu,
};
#[cfg(target_os = "ios")]
pub use platform::ios::root::{
    NativeCached, NativeOpacity, NativeRoot, native_cached, native_opacity, native_root,
    window_options,
};
#[cfg(target_os = "ios")]
pub use platform::ios::sidebar::{self, *};
#[cfg(target_os = "ios")]
pub use platform::ios::system::tokens;
#[cfg(target_os = "ios")]
pub use platform::ios::uikit::{fitting_size, fitting_size_keyed, focus_gpui};

#[cfg(target_os = "linux")]
pub use platform::linux::chrome::frame::window_options;
#[cfg(target_os = "linux")]
pub use platform::linux::chrome::sidebar::{self, *};
#[cfg(target_os = "linux")]
pub use platform::linux::menus::{
    add_menu, extend_menu, install_menus, on_menu_enabled, on_menu_state, on_menu_title,
    prepend_menu, replace_about_row, replace_edit_rows, set_menu,
};
#[cfg(target_os = "linux")]
pub use platform::linux::root::{
    NativeCached, NativeOpacity, NativeRoot, native_cached, native_opacity, native_root,
};
#[cfg(target_os = "linux")]
pub use platform::linux::tokens;
#[cfg(target_os = "windows")]
pub use platform::windows::menus::{
    add_menu, extend_menu, install_menus, on_menu_enabled, on_menu_state, on_menu_title,
    prepend_menu, replace_about_row, replace_edit_rows, set_menu,
};
#[cfg(target_os = "windows")]
pub use platform::windows::root::{
    NativeCached, NativeOpacity, NativeRoot, native_cached, native_opacity, native_root,
};
#[cfg(target_os = "windows")]
pub use platform::windows::sidebar::{self, *};
#[cfg(target_os = "windows")]
pub use platform::windows::tokens;
#[cfg(target_os = "windows")]
pub use platform::windows::window::window_options;
