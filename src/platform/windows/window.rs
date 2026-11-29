use std::ffi::c_void;
use std::sync::OnceLock;

use ::windows::Wdk::System::SystemServices::RtlGetVersion;
use ::windows::Win32::Foundation::{FALSE, HWND, TRUE};
use ::windows::Win32::Graphics::Dwm::{
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
};
use ::windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use gpui::{TitlebarOptions, WindowBackgroundAppearance, WindowOptions, px, size};

use crate::core::theme::Appearance;

/// Mica behind the window where Windows has it (Windows 11 22H2, build 22621, and later), an opaque
/// background elsewhere; the system caption, rounded corners and a size controls still fit in.
pub fn window_options() -> WindowOptions {
    let background = if windows_build() >= 22621 {
        WindowBackgroundAppearance::MicaBackdrop
    } else {
        WindowBackgroundAppearance::Opaque
    };
    WindowOptions {
        window_background: background,
        titlebar: Some(TitlebarOptions::default()),
        window_min_size: Some(size(px(360.), px(240.))),
        ..Default::default()
    }
}

pub(crate) fn windows_build() -> u32 {
    static BUILD: OnceLock<u32> = OnceLock::new();
    *BUILD.get_or_init(|| {
        let mut info = OSVERSIONINFOW {
            dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        // SAFETY: `info` is a valid, sized OSVERSIONINFOW for the call to fill in.
        let status = unsafe { RtlGetVersion(&mut info) };
        if status.is_ok() {
            info.dwBuildNumber
        } else {
            0
        }
    })
}

fn set_attribute<T>(hwnd: HWND, attribute: DWMWINDOWATTRIBUTE, value: &T) {
    // SAFETY: `value` points to a live `T` of the size passed, as each attribute documents.
    let result = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            attribute,
            (value as *const T).cast::<c_void>(),
            size_of::<T>() as u32,
        )
    };
    // Windows 10 knows neither attribute; the window keeps its defaults there.
    if let Err(error) = result {
        log::debug!(
            "native-gpui: DwmSetWindowAttribute({}): {error}",
            attribute.0
        );
    }
}

/// The caption follows [`Theme`](crate::Theme), which also drives the hosted controls.
pub(crate) fn apply_caption(hwnd: HWND, appearance: Appearance) {
    if hwnd.is_invalid() {
        return;
    }
    let dark = if appearance == Appearance::Dark {
        TRUE
    } else {
        FALSE
    };
    set_attribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark);
}

pub(crate) fn apply_frame(hwnd: HWND, appearance: Appearance) {
    if hwnd.is_invalid() {
        return;
    }
    set_attribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND);
    apply_caption(hwnd, appearance);
}
