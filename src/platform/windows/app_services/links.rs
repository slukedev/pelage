//! Opening links in other apps, and claiming URL schemes without a package.

use ::windows::Win32::Foundation::ERROR_SUCCESS;
use ::windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use ::windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
use ::windows::Win32::UI::Shell::ShellExecuteW;
use ::windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use ::windows::core::{HSTRING, PCWSTR, w};

use super::{is_packaged, os_error};
use crate::core::system::SystemError;
use crate::platform::windows::app_services_rules::{protocol_values, strip_verbatim};

/// `url`, already checked, in its handler: the default browser for web links. Runs on a
/// background thread, initializing COM there as `ShellExecuteW` asks, since the handler may be
/// a shell extension.
pub(super) fn open_url(url: &str) -> Result<(), SystemError> {
    // SAFETY: initializes COM on this thread; balanced below when it succeeded.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    // SAFETY: NUL-terminated strings that live through the call; no parent window.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(url),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if com.is_ok() {
        // SAFETY: balances the successful CoInitializeEx above on the same thread.
        unsafe { CoUninitialize() };
    }
    // Per the documentation, anything above 32 is success.
    if result.0 as isize > 32 {
        Ok(())
    } else {
        Err(SystemError::Failed("no app opened the link".into()))
    }
}

/// Writes each scheme's `HKEY_CURRENT_USER\Software\Classes` key for this executable, unless the
/// app runs from an MSIX package, whose manifest declares them.
pub(super) fn register(app_name: &str, schemes: &[String]) -> Result<(), SystemError> {
    if is_packaged() {
        return Ok(());
    }
    let exe = std::env::current_exe()
        .map_err(|_| SystemError::Unavailable("the executable's path".to_owned()))?;
    let wide: Vec<u16> = std::os::windows::ffi::OsStrExt::encode_wide(exe.as_os_str()).collect();
    let exe = String::from_utf16(&strip_verbatim(&wide)).map_err(|_| {
        SystemError::Unavailable("an executable path the registry can hold".to_owned())
    })?;
    for scheme in schemes {
        for value in protocol_values(scheme, app_name, &exe)? {
            let data: Vec<u16> = value.data.encode_utf16().chain(Some(0)).collect();
            let bytes = u32::try_from(data.len() * 2)
                .map_err(|_| SystemError::Failed("a registry value is too long".to_owned()))?;
            let key = HSTRING::from(value.key.as_str());
            let name = value.name.map(HSTRING::from);
            let name = name
                .as_ref()
                .map_or(PCWSTR::null(), |name| PCWSTR(name.as_ptr()));
            // SAFETY: `key` and `name` are NUL-terminated (or null for the default value) and
            // `data` is a NUL-terminated UTF-16 string of `bytes` bytes; the key is created
            // when it is missing.
            let status = unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    &key,
                    name,
                    REG_SZ.0,
                    Some(data.as_ptr().cast()),
                    bytes,
                )
            };
            if status != ERROR_SUCCESS {
                return Err(os_error("RegSetKeyValueW", status.to_hresult().0));
            }
        }
    }
    Ok(())
}
