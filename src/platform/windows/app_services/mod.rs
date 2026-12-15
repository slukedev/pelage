//! `pelage::system` on Windows: Windows App SDK notifications, a taskbar overlay badge,
//! `DataTransferManager` sharing, the shell's folder view, the `Run` key or a package's
//! `StartupTask`, power requests, `FlashWindowEx`, Credential Manager, the clipboard, a
//! notification area icon, taskbar progress and WinRT's power and network state. The pure
//! decisions are in `app_services_rules` and `integration_rules`.

mod badge;
mod clipboard;
mod instance;
mod lifecycle;
mod links;
mod notify;
mod progress;
mod secure;
mod share;
mod state;
mod tray;

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::OnceLock;

use ::windows::ApplicationModel::Package;
use ::windows::Wdk::System::SystemServices::RtlGetVersion;
use ::windows::Win32::Foundation::{APPMODEL_ERROR_NO_PACKAGE, E_ACCESSDENIED, HWND};
use ::windows::Win32::Globalization::GetUserDefaultLocaleName;
use ::windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
use ::windows::Win32::System::Com::CoTaskMemFree;
use ::windows::Win32::System::SystemInformation::{
    ComputerNamePhysicalDnsHostname, GetComputerNameExW, OSVERSIONINFOW,
};
use ::windows::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};
use ::windows::core::PWSTR;
use gpui::{App, Task, Window};

use crate::core::system::{
    AppDirs, AppInfo, Attention, Capability, ClipboardWrite, LoginItemStatus, NotificationId,
    NotificationPermission, PreparedNotification, RefreshSchedule, RevealRequest, Secret,
    ShareOutcome, ShareRequest, SystemError, SystemInfo, TaskbarProgress, Tray, windows_dirs,
};
use crate::platform::windows::app_services_rules::{os_version, package_app_info};
use crate::platform::windows::surface::gpui_hwnd;
use crate::system::{
    AwakeToken, Instance, PhaseUpdates, PlatformTray, StateUpdates, StateWatch, TrayEvents,
};

/// `LOCALE_NAME_MAX_LENGTH`, in UTF-16 units with the terminating NUL.
const LOCALE_NAME_MAX_LENGTH: usize = 85;

pub(crate) fn supports(capability: Capability) -> bool {
    match capability {
        Capability::Notifications
        | Capability::Badge
        | Capability::Share
        | Capability::RevealInFileManager
        | Capability::LaunchAtLogin
        | Capability::KeepAwake
        | Capability::RequestAttention
        | Capability::SecureStorage
        | Capability::Clipboard
        | Capability::ClipboardImages
        | Capability::ClipboardFiles
        | Capability::ClipboardChanges
        | Capability::Tray
        | Capability::TaskbarProgress
        | Capability::Power
        | Capability::Network
        | Capability::NotificationActions
        | Capability::NotificationReplies
        | Capability::NotificationSettings
        | Capability::Lifecycle => true,
        // A desktop app keeps running while it is open; there is no system scheduler to hand
        // work to while it is not.
        Capability::Thermal | Capability::BackgroundRefresh => false,
    }
}

/// Whether the process has package identity (MSIX). Asked once.
pub(super) fn is_packaged() -> bool {
    static PACKAGED: OnceLock<bool> = OnceLock::new();
    *PACKAGED.get_or_init(|| {
        let mut length = 0u32;
        // SAFETY: with no buffer the call only writes the needed length to `length`.
        let result = unsafe { GetCurrentPackageFullName(&mut length, None) };
        result != APPMODEL_ERROR_NO_PACKAGE
    })
}

pub(crate) fn os_app_info() -> Option<AppInfo> {
    static INFO: OnceLock<Option<AppInfo>> = OnceLock::new();
    INFO.get_or_init(|| {
        if !is_packaged() {
            return None;
        }
        let package = Package::Current().ok()?;
        let id = package.Id().ok()?;
        let name = id.Name().ok()?.to_string_lossy();
        let display = package
            .DisplayName()
            .map(|name| name.to_string_lossy())
            .unwrap_or_default();
        let version = id.Version().ok()?;
        package_app_info(
            &name,
            &display,
            [
                version.Major,
                version.Minor,
                version.Build,
                version.Revision,
            ],
        )
    })
    .clone()
}

pub(crate) fn system_info() -> SystemInfo {
    let mut info = SystemInfo::unknown();
    let mut version = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: `version` is a sized OSVERSIONINFOW for the call to fill in.
    if unsafe { RtlGetVersion(&mut version) }.is_ok() {
        info.os_version = os_version(
            version.dwMajorVersion,
            version.dwMinorVersion,
            version.dwBuildNumber,
        );
    }
    let mut locale = [0u16; LOCALE_NAME_MAX_LENGTH];
    // SAFETY: the call writes at most `locale.len()` units, NUL included, and answers how many.
    let written = unsafe { GetUserDefaultLocaleName(&mut locale) };
    match usize::try_from(written) {
        Ok(written) if written > 1 && written <= locale.len() => {
            info.locale = String::from_utf16_lossy(&locale[..written - 1]);
        }
        _ => {}
    }
    info.device_name = computer_name();
    info
}

/// The Device name from Settings ▸ System ▸ About: the computer's host name as the user typed
/// it, case kept.
fn computer_name() -> Option<String> {
    let mut name = [0u16; 256];
    let mut length = name.len() as u32;
    // SAFETY: `name` holds `length` units; the call writes at most that many, NUL included,
    // and sets `length` to the units written without the NUL.
    unsafe {
        GetComputerNameExW(
            ComputerNamePhysicalDnsHostname,
            Some(PWSTR(name.as_mut_ptr())),
            &mut length,
        )
    }
    .ok()?;
    let length = usize::try_from(length)
        .ok()
        .filter(|&length| length <= name.len())?;
    Some(String::from_utf16_lossy(&name[..length]))
}

pub(crate) fn app_dirs(id: &str) -> Result<AppDirs, SystemError> {
    windows_dirs(
        &known_folder(&FOLDERID_RoamingAppData, "RoamingAppData")?,
        &known_folder(&FOLDERID_LocalAppData, "LocalAppData")?,
        id,
    )
}

fn known_folder(id: &::windows::core::GUID, name: &str) -> Result<PathBuf, SystemError> {
    // SAFETY: `id` is a known folder id; a success answers a NUL-terminated string the caller
    // frees with CoTaskMemFree, as below.
    let path = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }
        .map_err(|_| SystemError::Unavailable(format!("the {name} known folder")))?;
    // SAFETY: `path` is the live, NUL-terminated string the call allocated.
    let folder = OsString::from_wide(unsafe { path.as_wide() });
    // SAFETY: `path` came from SHGetKnownFolderPath and is freed once.
    unsafe { CoTaskMemFree(Some(path.0.cast_const().cast())) };
    if folder.is_empty() {
        return Err(SystemError::Unavailable(format!("the {name} known folder")));
    }
    Ok(PathBuf::from(folder))
}

/// The window's HWND, or `Unavailable` when GPUI has none for it.
pub(super) fn window_hwnd(window: &Window) -> Result<HWND, SystemError> {
    match gpui_hwnd(window) {
        0 => Err(SystemError::Unavailable(
            "the window's native handle".to_owned(),
        )),
        hwnd => Ok(HWND(hwnd as *mut _)),
    }
}

/// A failed OS call as an error safe to show: what failed and its HRESULT, never the data.
pub(super) fn os_error(context: &str, code: i32) -> SystemError {
    if code == E_ACCESSDENIED.0 {
        SystemError::Denied
    } else {
        SystemError::Failed(format!("{context} failed ({code:#010X})"))
    }
}

pub(crate) fn notification_permission(
    cx: &App,
) -> Task<Result<NotificationPermission, SystemError>> {
    notify::permission(cx)
}

pub(crate) fn request_notification_permission(
    _: &Window,
    cx: &App,
) -> Task<Result<NotificationPermission, SystemError>> {
    notify::permission(cx)
}

pub(crate) fn notify(
    notification: PreparedNotification,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    notify::post(notification, cx)
}

pub(crate) fn withdraw_notification(id: NotificationId, cx: &App) -> Task<Result<(), SystemError>> {
    notify::withdraw(id, cx)
}

pub(crate) fn withdraw_all_notifications(cx: &App) -> Task<Result<(), SystemError>> {
    notify::withdraw_all(cx)
}

/// The Notifications page of Settings, which lists every app.
pub(crate) fn open_notification_settings(_: &Window, cx: &App) -> Task<Result<(), SystemError>> {
    cx.background_executor()
        .spawn(async { open_settings_page("ms-settings:notifications") })
}

fn open_settings_page(uri: &str) -> Result<(), SystemError> {
    use ::windows::Win32::UI::Shell::ShellExecuteW;
    use ::windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use ::windows::core::{HSTRING, w};

    // SAFETY: NUL-terminated strings that live through the call; no parent window.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(uri),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    // Per the documentation, anything above 32 is success.
    if result.0 as isize > 32 {
        Ok(())
    } else {
        Err(SystemError::Failed("ShellExecuteW failed".into()))
    }
}

pub(crate) fn listen_for_activations(cx: &App) {
    notify::listen(cx);
}

pub(crate) fn single_instance(app_id: &str) -> Result<Instance, SystemError> {
    instance::single_instance(app_id)
}

pub(crate) fn set_badge(
    count: Option<u32>,
    window: &Window,
    _: &App,
) -> Task<Result<(), SystemError>> {
    Task::ready(badge::set(count, window))
}

pub(crate) fn share(
    request: ShareRequest,
    window: &Window,
    cx: &App,
) -> Task<Result<ShareOutcome, SystemError>> {
    share::share(request, window, cx)
}

pub(crate) fn reveal_in_file_manager(
    request: RevealRequest,
    _: &Window,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    share::reveal(request, cx)
}

pub(crate) fn launch_at_login(cx: &App) -> Task<Result<LoginItemStatus, SystemError>> {
    lifecycle::launch_at_login(cx)
}

pub(crate) fn set_launch_at_login(
    enabled: bool,
    _: &Window,
    cx: &App,
) -> Task<Result<LoginItemStatus, SystemError>> {
    lifecycle::set_launch_at_login(enabled, cx)
}

pub(crate) fn keep_awake(reason: &str, _: &Window, _: &App) -> Result<AwakeToken, SystemError> {
    lifecycle::keep_awake(reason)
}

pub(crate) fn request_attention(attention: Attention, window: &Window, _: &App) {
    lifecycle::request_attention(attention, window);
}

pub(crate) fn secure_save(
    service: String,
    account: String,
    secret: Secret,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    cx.background_executor()
        .spawn(async move { secure::save(&service, &account, &secret) })
}

pub(crate) fn secure_load(
    service: String,
    account: String,
    cx: &App,
) -> Task<Result<Option<Secret>, SystemError>> {
    cx.background_executor()
        .spawn(async move { secure::load(&service, &account) })
}

pub(crate) fn secure_delete(
    service: String,
    account: String,
    cx: &App,
) -> Task<Result<bool, SystemError>> {
    cx.background_executor()
        .spawn(async move { secure::delete_secret(&service, &account) })
}

/// Credential Manager calls are thread-safe and need no COM, so any thread may block on them.
pub(crate) fn secure_save_blocking(
    service: &str,
    account: &str,
    secret: &Secret,
) -> Result<(), SystemError> {
    secure::save(service, account, secret)
}

pub(crate) fn secure_load_blocking(
    service: &str,
    account: &str,
) -> Result<Option<Secret>, SystemError> {
    secure::load(service, account)
}

pub(crate) fn secure_delete_blocking(service: &str, account: &str) -> Result<bool, SystemError> {
    secure::delete_secret(service, account)
}

pub(crate) fn write_clipboard(write: ClipboardWrite, cx: &App) -> Result<(), SystemError> {
    clipboard::write(write, cx)
}

pub(crate) fn clipboard_change_count() -> Result<u64, SystemError> {
    clipboard::change_count()
}

pub(crate) fn show_tray(
    tray: Tray,
    events: TrayEvents,
    cx: &App,
) -> Task<Result<Box<dyn PlatformTray>, SystemError>> {
    tray::show(tray, events, cx)
}

pub(crate) fn set_taskbar_progress(
    progress: TaskbarProgress,
    window: &Window,
    _: &App,
) -> Task<Result<(), SystemError>> {
    Task::ready(progress::set(progress, window))
}

pub(crate) fn watch_system_state(
    updates: StateUpdates,
    cx: &App,
) -> Result<StateWatch, SystemError> {
    state::watch(updates, cx)
}

pub(crate) fn watch_app_phase(
    updates: PhaseUpdates,
    cx: &mut App,
) -> Result<StateWatch, SystemError> {
    crate::system::desktop_phase::watch(updates, cx)
}

pub(crate) fn open_url(url: String, cx: &App) -> Task<Result<(), SystemError>> {
    cx.background_executor()
        .spawn(async move { links::open_url(&url) })
}

pub(crate) fn register_url_schemes(
    schemes: Vec<String>,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    let name = crate::system::app_info().name;
    cx.background_executor()
        .spawn(async move { links::register(&name, &schemes) })
}

/// Never reached: [`supports`] says Windows has no background refresh.
pub(crate) fn register_background_refresh(_: &str) -> Result<(), SystemError> {
    Err(SystemError::Unsupported)
}

pub(crate) fn schedule_background_refresh(_: &str, _: RefreshSchedule) -> Result<(), SystemError> {
    Err(SystemError::Unsupported)
}

pub(crate) fn cancel_background_refresh(_: &str) -> Result<(), SystemError> {
    Err(SystemError::Unsupported)
}
