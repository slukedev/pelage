//! The status item as a notification area icon (`Shell_NotifyIconW`, version 4) owned by a
//! message-only window of its own, on the UI thread, so GPUI's message loop delivers its
//! messages. A left click or Enter sends [`TrayEvent::Activated`]; a right click or the context
//! menu key shows the menu with `TrackPopupMenuEx`, whose choice is sent as
//! [`TrayEvent::Action`]. When Explorer restarts it broadcasts `TaskbarCreated`, and the icon is
//! added again.
//!
//! The window procedure only sends events on a channel and never calls into GPUI; a panic in it
//! is caught at the boundary.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::OnceLock;

use ::windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use ::windows::Win32::System::LibraryLoader::GetModuleHandleW;
use ::windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
    NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    GWLP_USERDATA, GetCursorPos, GetWindowLongPtrW, HWND_MESSAGE, MF_CHECKED, MF_GRAYED,
    MF_SEPARATOR, MF_STRING, PostMessageW, RegisterClassW, RegisterWindowMessageW,
    SetForegroundWindow, SetWindowLongPtrW, TPM_BOTTOMALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TrackPopupMenuEx, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CONTEXTMENU, WM_NULL, WM_USER,
    WNDCLASSW,
};
use ::windows::core::{PCWSTR, w};
use gpui::{App, Task};

use super::badge::Icon;
use crate::core::system::{SystemError, Tray, TrayEvent, TrayMenuItem};
use crate::platform::windows::integration_rules::{fixed_wide, icon_words, menu_title};
use crate::system::{PlatformTray, TrayEvents};

/// The message the icon sends its window.
const CALLBACK: u32 = WM_APP + 0x4E47;
/// `NIN_SELECT` and `NIN_KEYSELECT`: a left click, or Enter or Space on the focused icon.
const NIN_SELECT: u32 = WM_USER;
const NIN_KEYSELECT: u32 = WM_USER + 1;
const CLASS: PCWSTR = w!("PelageTray");

/// What the window procedure reads; owned by [`WindowsTray`], which outlives the window.
struct State {
    hwnd: HWND,
    icon: Icon,
    tip: [u16; 128],
    menu: Vec<TrayMenuItem>,
    events: TrayEvents,
}

/// `TaskbarCreated`, registered once.
fn taskbar_created() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    // SAFETY: a static NUL-terminated name.
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

fn register_class() -> Result<(), SystemError> {
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    let registered = *REGISTERED.get_or_init(|| {
        // SAFETY: the module handle of this executable, never freed.
        let Ok(instance) = (unsafe { GetModuleHandleW(None) }) else {
            return false;
        };
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        // SAFETY: `class` names a static class name and a window procedure that lives forever.
        unsafe { RegisterClassW(&class) != 0 }
    });
    if registered {
        Ok(())
    } else {
        Err(SystemError::Failed(
            "the tray window class was not registered".into(),
        ))
    }
}

fn icon_of(tray: &Tray) -> Result<Icon, SystemError> {
    let decoded = tray.icon().decode()?;
    Icon::from_pixels(
        decoded.width as usize,
        decoded.height as usize,
        &icon_words(&decoded.rgba),
    )
}

/// The icon's data for `Shell_NotifyIconW`.
fn data(state: &State) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: state.hwnd,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
        uCallbackMessage: CALLBACK,
        hIcon: state.icon.0,
        szTip: state.tip,
        ..Default::default()
    };
    data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    data
}

/// Adds the icon and asks for version 4 behaviour.
fn add(state: &State) -> Result<(), SystemError> {
    let data = data(state);
    // SAFETY: `data` is a filled, sized NOTIFYICONDATAW for a live window and icon.
    if !unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.as_bool() {
        return Err(SystemError::Unavailable("the notification area".into()));
    }
    // SAFETY: as above.
    let _ = unsafe { Shell_NotifyIconW(NIM_SETVERSION, &data) };
    Ok(())
}

pub(super) struct WindowsTray {
    state: Box<RefCell<State>>,
}

pub(super) fn show(
    tray: Tray,
    events: TrayEvents,
    _: &App,
) -> Task<Result<Box<dyn PlatformTray>, SystemError>> {
    Task::ready(create(tray, events).map(|tray| Box::new(tray) as Box<dyn PlatformTray>))
}

fn create(tray: Tray, events: TrayEvents) -> Result<WindowsTray, SystemError> {
    register_class()?;
    taskbar_created();
    // SAFETY: a message-only window of the registered class, destroyed when the tray drops.
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            CLASS,
            PCWSTR::null(),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            GetModuleHandleW(None).ok().map(Into::into),
            None,
        )
    }
    .map_err(|error| super::os_error("CreateWindowExW", error.code().0))?;
    let state = Box::new(RefCell::new(State {
        hwnd,
        icon: icon_of(&tray)?,
        tip: fixed_wide(tray.tooltip_text()),
        menu: tray.menu_items().to_vec(),
        events,
    }));
    // SAFETY: the box's address is stable and outlives the window, which is destroyed (and the
    // pointer cleared) before the box drops.
    unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, &*state as *const _ as isize) };
    let tray = WindowsTray { state };
    add(&tray.state.borrow())?;
    Ok(tray)
}

impl PlatformTray for WindowsTray {
    fn update(&self, tray: Tray, _: &App) -> Task<Result<(), SystemError>> {
        let icon = match icon_of(&tray) {
            Ok(icon) => icon,
            Err(error) => return Task::ready(Err(error)),
        };
        let Ok(mut state) = self.state.try_borrow_mut() else {
            return Task::ready(Err(SystemError::Failed("the tray menu is open".into())));
        };
        state.icon = icon;
        state.tip = fixed_wide(tray.tooltip_text());
        state.menu = tray.menu_items().to_vec();
        let data = data(&state);
        // SAFETY: `data` is a filled NOTIFYICONDATAW for the live window and its new icon.
        let changed = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool();
        Task::ready(if changed {
            Ok(())
        } else {
            Err(SystemError::Failed("Shell_NotifyIconW failed".into()))
        })
    }
}

impl Drop for WindowsTray {
    fn drop(&mut self) {
        let state = self.state.borrow();
        let data = data(&state);
        // SAFETY: removes this window's icon, then the window; the procedure's pointer to the
        // state is cleared first so no late message reads it.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            SetWindowLongPtrW(state.hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(state.hwnd);
        }
    }
}

/// Shows the menu at `at` and answers the chosen row's action id.
fn choose(hwnd: HWND, menu: &[TrayMenuItem], at: POINT) -> Option<String> {
    // SAFETY: a new popup menu, destroyed below.
    let popup = unsafe { CreatePopupMenu() }.ok()?;
    for (index, item) in menu.iter().enumerate() {
        let result = match item {
            TrayMenuItem::Separator => {
                // SAFETY: `popup` is live; a separator has no text.
                unsafe { AppendMenuW(popup, MF_SEPARATOR, 0, PCWSTR::null()) }
            }
            TrayMenuItem::Action {
                title,
                enabled,
                checked,
                ..
            } => {
                let mut flags = MF_STRING;
                if !enabled {
                    flags |= MF_GRAYED;
                }
                if *checked {
                    flags |= MF_CHECKED;
                }
                let title = menu_title(title);
                // SAFETY: `popup` is live and `title` a NUL-terminated string for the call;
                // command ids start at 1 so 0 means nothing was chosen.
                unsafe { AppendMenuW(popup, flags, index + 1, PCWSTR(title.as_ptr())) }
            }
        };
        if result.is_err() {
            // SAFETY: the menu is ours and destroyed once.
            let _ = unsafe { DestroyMenu(popup) };
            return None;
        }
    }
    // SAFETY: the window must be in front for the menu to close when the user clicks away;
    // the posted WM_NULL afterwards is the documented companion. `popup` is destroyed once.
    let chosen = unsafe {
        let _ = SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenuEx(
            popup,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN).0,
            at.x,
            at.y,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(popup);
        chosen.0
    };
    let index = usize::try_from(chosen).ok()?.checked_sub(1)?;
    match menu.get(index)? {
        TrayMenuItem::Action {
            id, enabled: true, ..
        } => Some(id.clone()),
        _ => None,
    }
}

/// The anchor version 4 sends with a notification: x and y in `wparam`'s low and high words.
fn anchor(wparam: WPARAM) -> POINT {
    let x = (wparam.0 & 0xFFFF) as u16 as i16;
    let y = ((wparam.0 >> 16) & 0xFFFF) as u16 as i16;
    POINT {
        x: i32::from(x),
        y: i32::from(y),
    }
}

fn handle(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    // SAFETY: the pointer is the live `RefCell<State>` set in `create`, or 0 once dropping.
    let state = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const RefCell<State>;
    if state.is_null() {
        return None;
    }
    // SAFETY: as above; the box outlives the window.
    let state = unsafe { &*state };
    if message == taskbar_created() {
        if let Ok(state) = state.try_borrow() {
            let _ = add(&state);
        }
        return Some(LRESULT(0));
    }
    if message != CALLBACK {
        return None;
    }
    match (lparam.0 & 0xFFFF) as u32 {
        NIN_SELECT | NIN_KEYSELECT => {
            let events = state.try_borrow().ok()?.events.clone();
            let _ = events.unbounded_send(TrayEvent::Activated);
        }
        WM_CONTEXTMENU => {
            let (menu, events) = {
                let state = state.try_borrow().ok()?;
                (state.menu.clone(), state.events.clone())
            };
            if menu.is_empty() {
                return Some(LRESULT(0));
            }
            let mut at = anchor(wparam);
            if at.x == 0 && at.y == 0 {
                // SAFETY: `at` is a valid out pointer.
                let _ = unsafe { GetCursorPos(&mut at) };
            }
            if let Some(id) = choose(hwnd, &menu, at) {
                let _ = events.unbounded_send(TrayEvent::Action(id));
            }
        }
        _ => {}
    }
    Some(LRESULT(0))
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let handled = catch_unwind(AssertUnwindSafe(|| handle(hwnd, message, wparam, lparam)))
        .unwrap_or(Some(LRESULT(0)));
    match handled {
        Some(result) => result,
        // SAFETY: the default procedure for a message this one does not handle.
        None => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_anchor_is_signed() {
        let at = anchor(WPARAM(0xFFF6_0014));
        assert_eq!((at.x, at.y), (20, -10));
    }
}
