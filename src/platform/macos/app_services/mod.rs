//! `pelage::system` on macOS: `UNUserNotificationCenter`, the Dock tile's badge,
//! `NSSharingServicePicker`, `NSWorkspace`, `SMAppService`, an `IOPMAssertion`,
//! `NSApp.requestUserAttention`, the Keychain, the pasteboard, an `NSStatusItem`, Dock tile
//! progress, and `NSProcessInfo`, `NWPathMonitor` and IOKit for the system state.
//!
//! AppKit runs on the main thread, where GPUI calls in. What can block (the Keychain, the
//! login items daemon, the file system) runs on the background executor, and the
//! notification center's completion handlers, which arrive on any queue, only send on a
//! channel.

mod integration;
mod keychain;
mod lifecycle;
mod login;
mod notifications;
pub(crate) mod rules;
mod share;

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::OnceLock;

use gpui::{App, Task, Window};
use objc2_app_kit::{NSApplication, NSRequestUserAttentionType};
use objc2_core_foundation::{CFRetained, CFString};
use objc2_foundation::{
    MainThreadMarker, NSBundle, NSFileManager, NSLocale, NSProcessInfo, NSSearchPathDirectory,
    NSSearchPathDomainMask, NSString,
};
use objc2_io_kit::{
    IOPMAssertionCreateWithName, IOPMAssertionID, IOPMAssertionRelease, kIOPMAssertionLevelOn,
    kIOReturnSuccess,
};

use crate::core::system::{
    AppDirs, AppInfo, Attention, Capability, RefreshSchedule, SystemError, SystemInfo, apple_dirs,
};
use crate::platform::apple::app_services::rules::{BundleFields, bundle_app_info, os_version};
use crate::system::{AwakeToken, PhaseUpdates, StateWatch};

pub(crate) use integration::{
    clipboard_change_count, set_taskbar_progress, show_tray, watch_system_state, write_clipboard,
};
pub(crate) use keychain::{
    secure_delete, secure_delete_blocking, secure_load, secure_load_blocking, secure_save,
    secure_save_blocking,
};
pub(crate) use login::{launch_at_login, set_launch_at_login};
pub(crate) use notifications::{
    listen_for_activations, notification_permission, notify, open_notification_settings,
    request_notification_permission, withdraw_all_notifications, withdraw_notification,
};
pub(crate) use share::{reveal_in_file_manager, share};

/// Every capability exists on macOS. Notifications and launch at login also need the app to
/// run from its `.app` bundle; without one those calls answer
/// [`SystemError::Unavailable`].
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
        | Capability::Thermal
        | Capability::NotificationActions
        | Capability::NotificationReplies
        | Capability::NotificationSettings
        | Capability::Lifecycle
        | Capability::BackgroundRefresh => true,
    }
}

/// macOS keeps one instance of an app bundle and sends it later launches' documents and
/// links, through [`crate::system::open_urls`].
pub(crate) fn single_instance(_: &str) -> Result<crate::system::Instance, SystemError> {
    Ok(crate::system::Instance::Primary)
}

fn info_string(bundle: &NSBundle, key: &str) -> Option<String> {
    let value = bundle.objectForInfoDictionaryKey(&NSString::from_str(key))?;
    let text = value.downcast::<NSString>().ok()?;
    Some(text.to_string())
}

/// Whether the process runs from an `.app` bundle with an identifier. Constant for the
/// process, so asked once.
fn in_app_bundle() -> bool {
    static BUNDLED: OnceLock<bool> = OnceLock::new();
    *BUNDLED.get_or_init(|| {
        let bundle = NSBundle::mainBundle();
        let identifier = bundle.bundleIdentifier().map(|id| id.to_string());
        rules::is_app_bundle(identifier.as_deref(), &bundle.bundlePath().to_string())
    })
}

fn require_app_bundle() -> Result<(), SystemError> {
    if in_app_bundle() {
        Ok(())
    } else {
        Err(SystemError::Unavailable(rules::NEEDS_BUNDLE.into()))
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

pub(crate) fn system_info() -> SystemInfo {
    let version = NSProcessInfo::processInfo().operatingSystemVersion();
    SystemInfo {
        os_version: os_version(
            version.majorVersion,
            version.minorVersion,
            version.patchVersion,
        ),
        locale: NSLocale::currentLocale().localeIdentifier().to_string(),
        device_name: computer_name(),
        ..SystemInfo::unknown()
    }
}

#[link(name = "SystemConfiguration", kind = "framework")]
unsafe extern "C" {
    fn SCDynamicStoreCopyComputerName(store: *const c_void, encoding: *mut u32) -> *mut CFString;
}

/// The Computer Name from System Settings ▸ General ▸ Sharing, which configd answers from
/// memory. Asked each time, as the user can rename the Mac while the app runs.
fn computer_name() -> Option<String> {
    // SAFETY: a null store asks configd for a session of its own; a null encoding pointer is
    // allowed. The answer is a +1 CFStringRef or null, released by `CFRetained`.
    unsafe {
        let name = SCDynamicStoreCopyComputerName(std::ptr::null(), std::ptr::null_mut());
        NonNull::new(name).map(|name| CFRetained::from_raw(name).to_string())
    }
}

/// `~/Library`, or the container's Library in the sandbox.
pub(crate) fn app_dirs(id: &str) -> Result<AppDirs, SystemError> {
    let urls = NSFileManager::defaultManager().URLsForDirectory_inDomains(
        NSSearchPathDirectory::LibraryDirectory,
        NSSearchPathDomainMask::UserDomainMask,
    );
    let library = urls
        .firstObject()
        .and_then(|url| url.to_file_path())
        .ok_or_else(|| SystemError::Unavailable("the user's Library folder".into()))?;
    apple_dirs(&library, Some(id))
}

fn main_thread() -> Result<MainThreadMarker, SystemError> {
    MainThreadMarker::new().ok_or_else(|| SystemError::Failed("called off the main thread".into()))
}

/// The Dock tile's badge, which needs no notification permission on macOS.
pub(crate) fn set_badge(count: Option<u32>, _: &Window, _: &App) -> Task<Result<(), SystemError>> {
    Task::ready(main_thread().map(|mtm| {
        let label = rules::badge_label(count).map(|label| NSString::from_str(&label));
        NSApplication::sharedApplication(mtm)
            .dockTile()
            .setBadgeLabel(label.as_deref());
    }))
}

/// An `IOPMAssertion` that keeps the display from idling to sleep. Each guard holds its own;
/// the system keeps the display on while any is held.
struct DisplayAssertion(IOPMAssertionID);

impl Drop for DisplayAssertion {
    fn drop(&mut self) {
        // Nothing to do if powerd no longer knows the id; the assertion is gone either way.
        let _ = IOPMAssertionRelease(self.0);
    }
}

pub(crate) fn keep_awake(reason: &str, _: &Window, _: &App) -> Result<AwakeToken, SystemError> {
    // kIOPMAssertPreventUserIdleDisplaySleep is a CFSTR macro, so not in the bindings.
    let kind = CFString::from_static_str("PreventUserIdleDisplaySleep");
    let name = CFString::from_str(reason);
    let mut id: IOPMAssertionID = 0;
    // SAFETY: both strings are live CFStrings for the call and `id` is a valid out pointer.
    let status = unsafe {
        IOPMAssertionCreateWithName(Some(&kind), kIOPMAssertionLevelOn, Some(&name), &mut id)
    };
    if status != kIOReturnSuccess {
        return Err(SystemError::Failed(format!(
            "the power assertion was refused ({status:#x})"
        )));
    }
    Ok(Box::new(DisplayAssertion(id)))
}

/// Bounces the Dock icon: once for [`Attention::Informational`], until the app is active for
/// [`Attention::Critical`]. AppKit ignores the request while the app is active, and ends a
/// critical one when the user switches to the app.
pub(crate) fn request_attention(attention: Attention, _: &Window, _: &App) {
    let Ok(mtm) = main_thread() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    if app.isActive() {
        return;
    }
    app.requestUserAttention(NSRequestUserAttentionType(rules::attention_request(
        attention,
    )));
}

pub(crate) fn watch_app_phase(
    updates: PhaseUpdates,
    _: &mut App,
) -> Result<StateWatch, SystemError> {
    lifecycle::watch_app_phase(updates)
}

/// `url` is checked; `NSWorkspace` opens it in the app the user chose for its scheme.
pub(crate) fn open_url(url: String, cx: &App) -> Task<Result<(), SystemError>> {
    lifecycle::open_url(url, cx)
}

/// The app bundle's `CFBundleURLTypes`, which `pelage-app` writes, claim the schemes when the
/// app is installed; LaunchServices reads them, so there is nothing to register at run time.
pub(crate) fn register_url_schemes(_: Vec<String>, _: &App) -> Task<Result<(), SystemError>> {
    Task::ready(Ok(()))
}

/// The scheduler is made when the refresh is scheduled; nothing to register before then.
pub(crate) fn register_background_refresh(_: &str) -> Result<(), SystemError> {
    Ok(())
}

pub(crate) fn schedule_background_refresh(
    app_id: &str,
    schedule: RefreshSchedule,
) -> Result<(), SystemError> {
    lifecycle::schedule_background_refresh(app_id, schedule)
}

pub(crate) fn cancel_background_refresh(_: &str) -> Result<(), SystemError> {
    lifecycle::cancel_background_refresh()
}
