//! `pelage::system` on iOS: notifications and the badge through
//! `UNUserNotificationCenter`, the share sheet, keep awake through the idle timer, and the
//! Keychain. Revealing files and launching at login have no iOS counterpart; asking for
//! attention is a no-op, as on every phone.

mod awake;
mod integration;
mod lifecycle;
mod notifications;
mod share;

use std::sync::{Mutex, OnceLock, PoisonError};

use gpui::{App, Task, Window};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{
    MainThreadMarker, NSBundle, NSFileManager, NSLocale, NSProcessInfo, NSSearchPathDirectory,
    NSSearchPathDomainMask, NSString,
};
use objc2_ui_kit::UIDevice;

use crate::core::system::{
    AppDirs, AppInfo, Attention, Capability, DeviceKind, LoginItemStatus, NotificationId,
    NotificationPermission, PreparedNotification, RefreshSchedule, RevealRequest, Secret,
    ShareOutcome, ShareRequest, SystemError, SystemInfo, apple_dirs,
};
use crate::platform::apple::app_services::keychain;
use crate::platform::apple::app_services::rules::{
    BundleFields, Keychain, bundle_app_info, os_version,
};
use crate::platform::ios::app_services_rules::device_kind;
use crate::system::{AwakeToken, PhaseUpdates, StateWatch};

pub(crate) use integration::{
    clipboard_change_count, set_taskbar_progress, show_tray, watch_system_state, write_clipboard,
};

pub(crate) fn supports(capability: Capability) -> bool {
    match capability {
        Capability::Notifications
        | Capability::Badge
        | Capability::Share
        | Capability::KeepAwake
        | Capability::SecureStorage
        | Capability::Clipboard
        | Capability::ClipboardImages
        | Capability::ClipboardChanges
        | Capability::Power
        | Capability::Network
        | Capability::Thermal
        | Capability::NotificationActions
        | Capability::NotificationReplies
        | Capability::NotificationSettings
        | Capability::Lifecycle
        | Capability::BackgroundRefresh => true,
        Capability::RevealInFileManager
        | Capability::LaunchAtLogin
        | Capability::RequestAttention
        | Capability::ClipboardFiles
        | Capability::Tray
        | Capability::TaskbarProgress => false,
    }
}

pub(crate) fn os_app_info() -> Option<AppInfo> {
    static INFO: OnceLock<Option<AppInfo>> = OnceLock::new();
    INFO.get_or_init(|| {
        let bundle = NSBundle::mainBundle();
        let value = |key: &str| info_string(&bundle, key);
        bundle_app_info(BundleFields {
            id: bundle.bundleIdentifier().map(|id| id.to_string()),
            display_name: value("CFBundleDisplayName"),
            name: value("CFBundleName"),
            executable: value("CFBundleExecutable"),
            short_version: value("CFBundleShortVersionString"),
            version: value("CFBundleVersion"),
        })
    })
    .clone()
}

/// An Info.plist value, when it is a string.
fn info_string(bundle: &NSBundle, key: &str) -> Option<String> {
    let value: Retained<AnyObject> = bundle.objectForInfoDictionaryKey(&NSString::from_str(key))?;
    value
        .downcast::<NSString>()
        .ok()
        .map(|value| value.to_string())
}

/// The device kind, read from `UIDevice` the first time this runs on the main thread.
static DEVICE: OnceLock<DeviceKind> = OnceLock::new();
/// `UIDevice.name`: the user's name for the device with the user-assigned device name
/// entitlement, else the model ("iPhone") on iOS 16 and later.
static DEVICE_NAME: Mutex<Option<String>> = Mutex::new(None);

pub(crate) fn system_info() -> SystemInfo {
    let mut info = SystemInfo::unknown();
    let version = NSProcessInfo::processInfo().operatingSystemVersion();
    info.os_version = os_version(
        version.majorVersion,
        version.minorVersion,
        version.patchVersion,
    );
    // `UIDevice` is main-thread only; off the main thread the kind and name are what the main
    // thread last saw.
    let device = match MainThreadMarker::new() {
        Some(mtm) => {
            let current = UIDevice::currentDevice(mtm);
            *DEVICE_NAME.lock().unwrap_or_else(PoisonError::into_inner) =
                Some(current.name().to_string());
            Some(*DEVICE.get_or_init(|| device_kind(current.userInterfaceIdiom().0)))
        }
        None => DEVICE.get().copied(),
    };
    if let Some(device) = device {
        info.device = device;
    }
    info.device_name = DEVICE_NAME
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    info.locale = NSLocale::currentLocale().localeIdentifier().to_string();
    info
}

pub(crate) fn app_dirs(_: &str) -> Result<AppDirs, SystemError> {
    let urls = NSFileManager::defaultManager().URLsForDirectory_inDomains(
        NSSearchPathDirectory::LibraryDirectory,
        NSSearchPathDomainMask::UserDomainMask,
    );
    let library = urls
        .firstObject()
        .filter(|url| url.isFileURL())
        .and_then(|url| url.path())
        .map(|path| std::path::PathBuf::from(path.to_string()))
        .ok_or_else(|| SystemError::Unavailable("the app container's Library folder".into()))?;
    apple_dirs(&library, None)
}

pub(crate) fn notification_permission(
    cx: &App,
) -> Task<Result<NotificationPermission, SystemError>> {
    notifications::permission(cx)
}

pub(crate) fn request_notification_permission(
    _: &Window,
    cx: &App,
) -> Task<Result<NotificationPermission, SystemError>> {
    notifications::request_permission(cx)
}

pub(crate) fn notify(
    notification: PreparedNotification,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    notifications::notify(notification, cx)
}

pub(crate) fn withdraw_notification(id: NotificationId, _: &App) -> Task<Result<(), SystemError>> {
    Task::ready(notifications::withdraw(&id))
}

pub(crate) fn withdraw_all_notifications(_: &App) -> Task<Result<(), SystemError>> {
    Task::ready(notifications::withdraw_all())
}

pub(crate) fn open_notification_settings(_: &Window, cx: &App) -> Task<Result<(), SystemError>> {
    notifications::open_settings(cx)
}

pub(crate) fn listen_for_activations(_: &App) {
    notifications::listen();
}

/// iOS runs one instance and hands it links through [`crate::system::open_urls`].
pub(crate) fn single_instance(_: &str) -> Result<crate::system::Instance, SystemError> {
    Ok(crate::system::Instance::Primary)
}

pub(crate) fn set_badge(count: Option<u32>, _: &Window, cx: &App) -> Task<Result<(), SystemError>> {
    notifications::set_badge(count, cx)
}

pub(crate) fn share(
    request: ShareRequest,
    window: &Window,
    cx: &App,
) -> Task<Result<ShareOutcome, SystemError>> {
    share::share(request, window, cx)
}

pub(crate) fn reveal_in_file_manager(
    _: RevealRequest,
    _: &Window,
    _: &App,
) -> Task<Result<(), SystemError>> {
    Task::ready(Err(SystemError::Unsupported))
}

pub(crate) fn launch_at_login(_: &App) -> Task<Result<LoginItemStatus, SystemError>> {
    Task::ready(Err(SystemError::Unsupported))
}

pub(crate) fn set_launch_at_login(
    _: bool,
    _: &Window,
    _: &App,
) -> Task<Result<LoginItemStatus, SystemError>> {
    Task::ready(Err(SystemError::Unsupported))
}

pub(crate) fn keep_awake(_: &str, _: &Window, _: &App) -> Result<AwakeToken, SystemError> {
    awake::keep_awake()
}

/// A phone has no attention request: the app is in front whenever its window can be seen.
pub(crate) fn request_attention(_: Attention, _: &Window, _: &App) {}

pub(crate) fn secure_save(
    service: String,
    account: String,
    secret: Secret,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    cx.background_executor()
        .spawn(async move { secure_save_blocking(&service, &account, &secret) })
}

pub(crate) fn secure_load(
    service: String,
    account: String,
    cx: &App,
) -> Task<Result<Option<Secret>, SystemError>> {
    cx.background_executor()
        .spawn(async move { secure_load_blocking(&service, &account) })
}

pub(crate) fn secure_delete(
    service: String,
    account: String,
    cx: &App,
) -> Task<Result<bool, SystemError>> {
    cx.background_executor()
        .spawn(async move { secure_delete_blocking(&service, &account) })
}

pub(crate) fn secure_save_blocking(
    service: &str,
    account: &str,
    secret: &Secret,
) -> Result<(), SystemError> {
    keychain::save(Keychain::DataProtection, service, account, secret)?.entitled()
}

pub(crate) fn secure_load_blocking(
    service: &str,
    account: &str,
) -> Result<Option<Secret>, SystemError> {
    keychain::load(Keychain::DataProtection, service, account)?.entitled()
}

pub(crate) fn secure_delete_blocking(service: &str, account: &str) -> Result<bool, SystemError> {
    keychain::delete(Keychain::DataProtection, service, account)?.entitled()
}

pub(crate) fn watch_app_phase(
    updates: PhaseUpdates,
    _: &mut App,
) -> Result<StateWatch, SystemError> {
    lifecycle::watch_app_phase(updates)
}

/// `url` is checked; `UIApplication` opens it in the app that handles its scheme.
pub(crate) fn open_url(url: String, cx: &App) -> Task<Result<(), SystemError>> {
    lifecycle::open_url(url, cx)
}

/// The app's `CFBundleURLTypes`, which `pelage-app` writes, claim the schemes at install; iOS
/// has no run-time registration.
pub(crate) fn register_url_schemes(_: Vec<String>, _: &App) -> Task<Result<(), SystemError>> {
    Task::ready(Ok(()))
}

pub(crate) fn register_background_refresh(app_id: &str) -> Result<(), SystemError> {
    lifecycle::register_background_refresh(app_id)
}

pub(crate) fn schedule_background_refresh(
    app_id: &str,
    schedule: RefreshSchedule,
) -> Result<(), SystemError> {
    lifecycle::schedule_background_refresh(app_id, schedule)
}

pub(crate) fn cancel_background_refresh(app_id: &str) -> Result<(), SystemError> {
    lifecycle::cancel_background_refresh(app_id)
}
