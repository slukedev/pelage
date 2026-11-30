use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::OnceLock;

use ::windows::Wdk::System::SystemServices::RtlGetVersion;
use ::windows::Win32::Foundation::{FALSE, HWND, LPARAM, LRESULT, TRUE, WPARAM};
use ::windows::Win32::Graphics::Dwm::{
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
};
use ::windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use ::windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use ::windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, DefWindowProcW, GWLP_WNDPROC, IsChild, SetWindowLongPtrW, WM_DESTROY, WNDPROC,
};
use gpui::{TitlebarOptions, WindowBackgroundAppearance, WindowOptions, px, size};

use crate::core::theme::Appearance;
use crate::platform::windows::xaml::contain;

/// Mica behind the window where Windows has it (Windows 11 22H2, build 22621, and later), an opaque
/// background elsewhere; content that extends into the caption, where `native_root` draws the
/// title bar; rounded corners and a size controls still fit in.
pub fn window_options() -> WindowOptions {
    let background = if windows_build() >= 22621 {
        WindowBackgroundAppearance::MicaBackdrop
    } else {
        WindowBackgroundAppearance::Opaque
    };
    WindowOptions {
        window_background: background,
        // `native_root` draws the title bar, with the pane button and the caption buttons.
        titlebar: Some(TitlebarOptions {
            appears_transparent: true,
            ..Default::default()
        }),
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

type Teardown = Box<dyn FnOnce()>;

struct Hooked {
    previous: isize,
    teardown: Vec<Teardown>,
}

thread_local! {
    static HOOKED: RefCell<HashMap<isize, Hooked>> = RefCell::new(HashMap::new());
}

/// Runs `teardown` as GPUI's window `hwnd` is destroyed, before its child windows are: islands
/// must close while the window they sit in still exists, and GPUI reports a closed window only
/// after it is gone.
pub(crate) fn on_destroy(hwnd: isize, teardown: impl FnOnce() + 'static) {
    if hwnd == 0 {
        return;
    }
    let mut teardown: Option<Teardown> = Some(Box::new(teardown));
    HOOKED.with_borrow_mut(|hooked| {
        if let Some(entry) = hooked.get_mut(&hwnd) {
            entry.teardown.extend(teardown.take());
        }
    });
    let Some(teardown) = teardown else {
        return;
    };
    let procedure: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT = destroying;
    // SAFETY: `hwnd` is GPUI's live window on this, its owning, thread; the procedure replaced is
    // kept and called for every message, and restored on WM_DESTROY.
    let previous = unsafe {
        SetWindowLongPtrW(
            HWND(hwnd as *mut _),
            GWLP_WNDPROC,
            procedure as usize as isize,
        )
    };
    if previous == 0 {
        log::warn!("native-gpui: cannot watch the window for its teardown; islands close late");
        return;
    }
    HOOKED.with_borrow_mut(|hooked| {
        hooked.insert(
            hwnd,
            Hooked {
                previous,
                teardown: vec![teardown],
            },
        )
    });
}

unsafe extern "system" fn destroying(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let key = hwnd.0 as isize;
    let previous = HOOKED.with_borrow(|hooked| hooked.get(&key).map(|entry| entry.previous));
    let Some(previous) = previous else {
        // SAFETY: the default procedure takes any message for a live window.
        return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
    };
    if message == WM_DESTROY {
        let teardown = HOOKED
            .with_borrow_mut(|hooked| hooked.remove(&key))
            .map(|entry| entry.teardown)
            .unwrap_or_default();
        // An island with the keyboard hands it to its parent as it closes, and GPUI cannot take it
        // from inside the update that is removing this window.
        // SAFETY: focus queries and a release of focus on this thread's own windows.
        unsafe {
            let focus = GetFocus();
            if !focus.is_invalid() && IsChild(hwnd, focus).as_bool() {
                let _ = SetFocus(None);
            }
        }
        for run in teardown {
            contain("window teardown", run);
        }
        // SAFETY: puts GPUI's own procedure back on its window before it handles the message.
        unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, previous) };
    }
    // SAFETY: `previous` is the window's procedure as SetWindowLongPtrW returned it.
    let previous: WNDPROC = unsafe { std::mem::transmute::<isize, WNDPROC>(previous) };
    // SAFETY: forwards the message unchanged to the window's own procedure.
    unsafe { CallWindowProcW(previous, hwnd, message, wparam, lparam) }
}
