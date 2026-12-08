//! Launch at login (the `Run` key, or the package's `StartupTask`), power requests that keep
//! the display on, and flashing the taskbar button.

use std::os::windows::ffi::OsStrExt;

use ::windows::ApplicationModel::{StartupTask, StartupTaskState};
use ::windows::Win32::Foundation::{
    CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS, ERROR_UNSUPPORTED_TYPE,
    HANDLE, WIN32_ERROR,
};
use ::windows::Win32::System::Power::{
    POWER_REQUEST_TYPE, PowerClearRequest, PowerCreateRequest, PowerRequestDisplayRequired,
    PowerRequestSystemRequired, PowerSetRequest,
};
use ::windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_ROUTINE_FLAGS, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ,
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use ::windows::Win32::System::Threading::{
    GetCurrentProcessId, POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    FLASHWINFO, FLASHWINFO_FLAGS, FlashWindowEx, GetForegroundWindow, GetWindowThreadProcessId,
};
use ::windows::core::{HSTRING, PCWSTR, PWSTR, w};
use gpui::{App, Task, Window};

use super::{is_packaged, os_error, window_hwnd};
use crate::core::system::{Attention, LoginItemStatus, SystemError};
use crate::platform::windows::app_services_rules::{
    flash_plan, run_command, run_key_status, startup_task_held_by_policy, startup_task_status,
    strip_verbatim,
};
use crate::system::AwakeToken;

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const STARTUP_APPROVED: PCWSTR =
    w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");

/// `POWER_REQUEST_CONTEXT_VERSION`.
const POWER_REQUEST_CONTEXT_VERSION: u32 = 0;

/// The largest registry value read back, in bytes; the values read here are a path or a few
/// bytes.
const VALUE_MAX: u32 = 64 * 1024;

pub(super) fn launch_at_login(cx: &App) -> Task<Result<LoginItemStatus, SystemError>> {
    let id = crate::system::app_info().id;
    cx.background_executor().spawn(async move {
        if is_packaged() {
            Ok(startup_task_status(
                startup_task()?
                    .State()
                    .map_err(winrt("StartupTask.State"))?
                    .0,
            ))
        } else {
            run_entry_status(&id)
        }
    })
}

pub(super) fn set_launch_at_login(
    enabled: bool,
    cx: &App,
) -> Task<Result<LoginItemStatus, SystemError>> {
    let id = crate::system::app_info().id;
    cx.background_executor().spawn(async move {
        if is_packaged() {
            set_startup_task(enabled)
        } else {
            set_run_entry(&id, enabled)
        }
    })
}

fn winrt(context: &str) -> impl FnOnce(::windows::core::Error) -> SystemError + '_ {
    move |error| os_error(context, error.code().0)
}

fn registry(context: &str, status: WIN32_ERROR) -> SystemError {
    os_error(context, status.to_hresult().0)
}

/// The package's first startup task; the manifest must declare one.
fn startup_task() -> Result<StartupTask, SystemError> {
    let tasks = StartupTask::GetForCurrentPackageAsync()
        .and_then(|operation| operation.join())
        .map_err(winrt("StartupTask.GetForCurrentPackageAsync"))?;
    if tasks.Size().map_err(winrt("StartupTask list"))? == 0 {
        return Err(SystemError::Unavailable(
            "a windows.startupTask extension in the package manifest".to_owned(),
        ));
    }
    tasks.GetAt(0).map_err(winrt("StartupTask list"))
}

fn set_startup_task(enabled: bool) -> Result<LoginItemStatus, SystemError> {
    let task = startup_task()?;
    let state: StartupTaskState = if enabled {
        task.RequestEnableAsync()
            .and_then(|operation| operation.join())
            .map_err(winrt("StartupTask.RequestEnableAsync"))?
    } else {
        task.Disable().map_err(winrt("StartupTask.Disable"))?;
        task.State().map_err(winrt("StartupTask.State"))?
    };
    if startup_task_held_by_policy(state.0, enabled) {
        return Err(SystemError::Denied);
    }
    Ok(startup_task_status(state.0))
}

/// The quoted path of this executable, as the `Run` entry holds it.
fn expected_command() -> Result<String, SystemError> {
    let exe = std::env::current_exe()
        .map_err(|_| SystemError::Unavailable("the executable's path".to_owned()))?;
    let wide: Vec<u16> = exe.as_os_str().encode_wide().collect();
    let path = String::from_utf16(&strip_verbatim(&wide)).map_err(|_| {
        SystemError::Unavailable("an executable path that can be quoted for the Run key".to_owned())
    })?;
    run_command(&path)
}

fn run_entry_status(id: &str) -> Result<LoginItemStatus, SystemError> {
    let expected = expected_command()?;
    let name = HSTRING::from(id);
    let value = read_value(RUN, &name, RRF_RT_REG_SZ)?.map(|bytes| wide_string(&bytes));
    let approved = read_value(STARTUP_APPROVED, &name, RRF_RT_REG_BINARY)?;
    Ok(run_key_status(
        value.as_deref(),
        &expected,
        approved.as_deref(),
    ))
}

fn set_run_entry(id: &str, enabled: bool) -> Result<LoginItemStatus, SystemError> {
    let name = HSTRING::from(id);
    if enabled {
        let data: Vec<u16> = expected_command()?
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let bytes = u32::try_from(data.len() * 2)
            .map_err(|_| SystemError::Failed("the Run entry is too long".to_owned()))?;
        // SAFETY: `data` is a NUL-terminated UTF-16 string of `bytes` bytes, as REG_SZ wants;
        // the call creates the key when it is missing.
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN,
                &name,
                REG_SZ.0,
                Some(data.as_ptr().cast()),
                bytes,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(registry("RegSetKeyValueW", status));
        }
    } else {
        // SAFETY: both names are NUL-terminated strings that live through the call.
        let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, &name) };
        if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
            return Err(registry("RegDeleteKeyValueW", status));
        }
    }
    run_entry_status(id)
}

/// A value under `HKEY_CURRENT_USER\<key>` of the type `flags` allows; `None` when it is
/// missing or of another type.
fn read_value(
    key: PCWSTR,
    name: &HSTRING,
    flags: REG_ROUTINE_FLAGS,
) -> Result<Option<Vec<u8>>, SystemError> {
    let mut size = 0u32;
    for _ in 0..3 {
        let mut buffer = vec![0u8; size as usize];
        let data = (!buffer.is_empty()).then(|| buffer.as_mut_ptr().cast());
        // SAFETY: `data` is either absent (asking for the size) or `buffer`, `size` bytes long.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                name,
                flags,
                None,
                data,
                Some(&mut size),
            )
        };
        match status {
            ERROR_FILE_NOT_FOUND | ERROR_UNSUPPORTED_TYPE => return Ok(None),
            ERROR_SUCCESS if data.is_some() || size == 0 => {
                buffer.truncate(size as usize);
                return Ok(Some(buffer));
            }
            ERROR_SUCCESS | ERROR_MORE_DATA if size <= VALUE_MAX => continue,
            ERROR_SUCCESS | ERROR_MORE_DATA => {
                return Err(SystemError::Failed(
                    "a registry value is too large".to_owned(),
                ));
            }
            status => return Err(registry("RegGetValueW", status)),
        }
    }
    Err(SystemError::Failed(
        "a registry value kept changing while it was read".to_owned(),
    ))
}

fn wide_string(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
        .collect();
    let end = units
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

/// A power request keeping the display and the system on; cleared and closed on drop.
struct PowerRequest(HANDLE);

const KINDS: [POWER_REQUEST_TYPE; 2] = [PowerRequestDisplayRequired, PowerRequestSystemRequired];

impl Drop for PowerRequest {
    fn drop(&mut self) {
        // SAFETY: the handle came from PowerCreateRequest and is closed once, here. Clearing a
        // kind that was never set fails harmlessly.
        unsafe {
            for kind in KINDS {
                let _ = PowerClearRequest(self.0, kind);
            }
            let _ = CloseHandle(self.0);
        }
    }
}

/// Each guard owns its own request, so overlapping guards need no count: Windows keeps the
/// display on while any request is set. `powercfg /requests` shows `reason`.
pub(super) fn keep_awake(reason: &str) -> Result<AwakeToken, SystemError> {
    let mut text: Vec<u16> = reason.encode_utf16().chain(std::iter::once(0)).collect();
    let context = REASON_CONTEXT {
        Version: POWER_REQUEST_CONTEXT_VERSION,
        Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
        Reason: REASON_CONTEXT_0 {
            SimpleReasonString: PWSTR(text.as_mut_ptr()),
        },
    };
    // SAFETY: `context` and the NUL-terminated `text` it points to live through the call, which
    // copies the string.
    let handle = unsafe { PowerCreateRequest(&context) }
        .map_err(|error| os_error("PowerCreateRequest", error.code().0))?;
    let request = PowerRequest(handle);
    for kind in KINDS {
        // SAFETY: `request.0` is the live request just created.
        unsafe { PowerSetRequest(request.0, kind) }
            .map_err(|error| os_error("PowerSetRequest", error.code().0))?;
    }
    Ok(Box::new(request))
}

/// Flashes the window's taskbar button, unless one of this app's windows is in front.
pub(super) fn request_attention(attention: Attention, window: &Window) {
    let Ok(hwnd) = window_hwnd(window) else {
        return;
    };
    // SAFETY: both only read which window is in front and the process that owns it.
    let ours = unsafe {
        let front = GetForegroundWindow();
        let mut process = 0u32;
        !front.is_invalid()
            && GetWindowThreadProcessId(front, Some(&mut process)) != 0
            && process == GetCurrentProcessId()
    };
    if ours {
        return;
    }
    let (flags, count) = flash_plan(attention);
    let info = FLASHWINFO {
        cbSize: size_of::<FLASHWINFO>() as u32,
        hwnd,
        dwFlags: FLASHWINFO_FLAGS(flags),
        uCount: count,
        dwTimeout: 0,
    };
    // SAFETY: `info` is a sized FLASHWINFO naming GPUI's live window. The answer is the
    // previous flash state, not an error.
    let _ = unsafe { FlashWindowEx(&info) };
}
