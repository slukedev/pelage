//! One GPUI app that looks and behaves native on macOS, Windows, Linux, iOS and Android. GPUI
//! owns layout and state. On macOS real AppKit views, chrome and liquid glass sit over the window; Windows hosts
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
pub mod icons;
pub mod kit;
pub mod system;
pub mod window_state;

pub use crate::core::exec::{Debounce, Latest, Ticket, debounce, spawn_background};
pub use crate::core::locale::{ClockFormat, Weekday};
pub use crate::core::menu::{MenuCommand, MenuSection, TextCommand};
pub use crate::core::motion::{
    Animation, CROSSFADE, Curve, Easing, Frame, Motion, Spring, WhenReduced, animate,
    animate_frame, system_reduces_motion,
};
pub use crate::core::sidebar::{
    SidebarDiff, SidebarDrop, SidebarExpand, SidebarIcon, SidebarItem, SidebarMove, sidebar_group,
    sidebar_item,
};
pub use crate::core::theme::Theme;
pub use crate::core::value::{
    ControlSize, Layer, NativeDispatch, NativeHandler, NativeValue, ValueKind, element_key,
};
pub use controls::*;

/// Makes this library an Android app's entry point: writes the `JNI_OnLoad` that
/// `PelageActivity` reaches when it loads the library, which runs `launch` once the
/// activity's surface exists. Elsewhere it expands to nothing, so the same file keeps its `main`
/// for desktop:
///
/// ```ignore
/// fn launch(cx: &mut gpui::App) { /* open windows */ }
///
/// pelage::android_main!(launch);
///
/// fn main() {
///     gpui_platform::application().run(launch);
/// }
/// ```
///
/// On Android the app is built as a `cdylib` and packaged by the Gradle project in `android/`
/// (`scripts/android/build.sh`).
#[macro_export]
macro_rules! android_main {
    ($launch:path) => {
        #[cfg(target_os = "android")]
        #[unsafe(no_mangle)]
        pub extern "system" fn JNI_OnLoad(
            vm: *mut ::core::ffi::c_void,
            _reserved: *mut ::core::ffi::c_void,
        ) -> i32 {
            // Named apart from any app function: `$launch` must not resolve to this one.
            fn __pelage_launch(cx: &mut $crate::__gpui::App) {
                $crate::__android::launch(cx, $launch);
            }
            // SAFETY: Android calls JNI_OnLoad once per load with the process's JavaVM.
            unsafe { $crate::__android::on_load(vm.cast(), __pelage_launch) }
        }

        #[cfg(not(target_os = "android"))]
        const _: fn(&mut $crate::__gpui::App) = $launch;
    };
}

#[doc(hidden)]
pub use gpui as __gpui;

#[doc(hidden)]
#[cfg(target_os = "android")]
pub mod __android {
    pub use gpui_android::on_load;

    /// Follows the system's look before the app's launch function opens a window, so the first
    /// frame already has the right colours.
    pub fn launch(cx: &mut gpui::App, launch: fn(&mut gpui::App)) {
        crate::tokens::init(cx);
        launch(cx);
    }
}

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

#[cfg(target_os = "android")]
pub use platform::android::host::{NativeHost, NativeRead, Slot};
#[cfg(target_os = "android")]
pub use platform::android::menus::{
    add_menu, extend_menu, install_menus, on_menu_enabled, on_menu_state, on_menu_title,
    prepend_menu, replace_about_row, replace_edit_rows, set_menu,
};
#[cfg(target_os = "android")]
pub use platform::android::navigation::NativeNavigation;
#[cfg(target_os = "android")]
pub use platform::android::root::{
    NativeCached, NativeOpacity, NativeRoot, native_cached, native_opacity, native_root,
    window_options,
};
#[cfg(target_os = "android")]
pub use platform::android::sidebar::{self, *};
#[cfg(target_os = "android")]
pub use platform::android::system::tokens;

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
pub use platform::ios::tabs::NativeNavigation;
#[cfg(target_os = "ios")]
pub use platform::ios::uikit::{fitting_size, fitting_size_keyed, focus_gpui};
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub use platform::pages::NativeNavigation;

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
