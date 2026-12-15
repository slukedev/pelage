//! The system around the app: notifications, the app badge, sharing, the file manager, launch at
//! login, keeping the display awake, asking for attention, secure storage, the app's folders,
//! the clipboard and drag and drop, the status item and taskbar progress, the device's power,
//! network and thermal state, the user's clock and first weekday, and who the app is and what it
//! runs on. One set of calls on every
//! platform.
//!
//! Every input is checked before anything reaches the OS; a bad one is
//! [`SystemError::InvalidInput`] on every platform. Calls that can block return a [`Task`] that
//! settles off the UI thread. A call a platform cannot make is [`SystemError::Unsupported`], and
//! [`supports`] says so up front, so an app can hide what it cannot offer.
//!
//! - macOS: `UNUserNotificationCenter`; the badge on `NSDockTile`; `NSSharingServicePicker`;
//!   reveal through `NSWorkspace`; `SMAppService` for launch at login; an `IOPMAssertion` keeps
//!   the display awake; `NSApp.requestUserAttention`; the data protection Keychain, or the
//!   login keychain for a build without the entitlement.
//! - iOS: `UNUserNotificationCenter`, with its `setBadgeCount`; `UIActivityViewController`;
//!   `idleTimerDisabled` keeps the screen on; the Keychain. No file manager to reveal in, no
//!   login items, and asking for attention does nothing.
//! - Windows: `AppNotificationManager` from the Windows App SDK; a taskbar overlay badge;
//!   `DataTransferManager` sharing; `SHOpenFolderAndSelectItems`; the `Run` key under
//!   `HKEY_CURRENT_USER`, or the package's `StartupTask` under MSIX; `PowerSetRequest`;
//!   `FlashWindowEx`; Credential Manager.
//! - Linux: the Notification portal or a notification server; the Unity `LauncherEntry` badge;
//!   no share sheet; the file manager's `ShowItems`, else the OpenURI portal's folder; an XDG
//!   autostart entry, or the Background portal in a sandbox; the Inhibit portal, else the
//!   screen saver's `Inhibit`; the window's urgency hint; Secret Service.
//! - Android: `NotificationManagerCompat` with channels, asking for `POST_NOTIFICATIONS` on
//!   Android 13 and later; no badge; an `ACTION_SEND` chooser with files through a
//!   `FileProvider`; `FLAG_KEEP_SCREEN_ON`; Android Keystore AES-GCM. No file manager to reveal
//!   in, no login items, and asking for attention does nothing.
//!
//! The clipboard goes through GPUI's, with what GPUI leaves out added per platform: secrets kept
//! out of history and sync, files, and a change count. The status item is an `NSStatusItem` on
//! macOS, a notification area icon on Windows and a StatusNotifierItem on Linux; progress shows
//! on the Dock tile, the taskbar button or the Unity launcher entry. The system state comes from
//! each platform's own change notifications, never from polling.
//!
//! `docs/system.md` in the repository has each platform's caveats.
//!
//! Configure the app's identity once at launch, before anything else here:
//!
//! ```no_run
//! # fn launch() -> Result<(), pelage::system::SystemError> {
//! pelage::system::configure(pelage::app_info!())?;
//! # Ok(()) }
//! ```

use std::any::Any;
use std::fmt;
use std::path::Path;
use std::sync::Once;

use gpui::{App, Subscription, Task, Window};

pub use crate::app_info;
use crate::core::dialogs::OPENABLE_SCHEMES;
pub use crate::core::system::{Activation, NotificationAction, NotificationResponse};
pub use crate::core::system::{
    AppDirs, AppInfo, AppPhase, Attention, BackgroundRun, Capability, DeviceKind, LoginItemStatus,
    Notification, NotificationId, NotificationPermission, OPEN_URL_MAX_BYTES, Os,
    REFRESH_INTERVAL_MAX, REFRESH_INTERVAL_MIN, RefreshSchedule, Secret, ShareItem, ShareOutcome,
    SystemError, SystemInfo,
};
use crate::core::system::{
    AppInfoStore, RevealRequest, ShareRequest, clamp_badge, create_app_dirs, validate_account,
    validate_awake_reason, validate_secret, validate_service, variant_service,
};
pub use crate::core::system::{
    ClipboardContent, ClipboardOptions, NetworkState, PowerState, Reachability, SystemState,
    TaskbarProgress, ThermalState, Tray, TrayEvent, TrayIcon, TrayMenuItem,
};
use crate::core::system::{
    activations_for, check_open_url, deliver_activation, subscribe_activations, targets_from_urls,
    validate_app_schemes,
};
pub use background::{
    cancel_background_refresh, register_background_refresh, schedule_background_refresh,
};
pub use clipboard::{
    clipboard_change_count, dropped_files, file_drag_payload, read_clipboard, write_clipboard,
};
pub use phase::{app_phase, observe_app_phase};
pub use state::{observe_network, observe_system_state, system_state};
pub use time::{TimeConventions, observe_time_conventions, time_conventions};

pub use crate::core::locale::{ClockFormat, Weekday};
pub use tray::{TrayItem, set_taskbar_progress, show_tray};

mod background;
mod clipboard;
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(crate) mod desktop_phase;
mod phase;
mod state;
mod time;
mod tray;

#[cfg_attr(target_os = "android", allow(unused_imports))]
pub(crate) use clipboard::write_with_gpui;
pub(crate) use phase::PhaseUpdates;
pub(crate) use state::{StateUpdates, StateWatch};
pub(crate) use tray::{PlatformTray, TrayEvents};

#[cfg(target_os = "android")]
use crate::platform::android::app_services as imp;
#[cfg(target_os = "ios")]
use crate::platform::ios::app_services as imp;
#[cfg(target_os = "linux")]
use crate::platform::linux::app_services as imp;
#[cfg(target_os = "macos")]
use crate::platform::macos::app_services as imp;
#[cfg(target_os = "windows")]
use crate::platform::windows::app_services as imp;

/// The app's identity from its crate: `CARGO_PKG_NAME` and `CARGO_PKG_VERSION`, overridden by
/// `PELAGE_APP_ID`, `PELAGE_APP_NAME`, `PELAGE_APP_VERSION` and
/// `PELAGE_APP_BUILD` when they are set at build time (`pelage-app`'s build helper sets
/// them from `NativeApp.toml`, whose version can differ from the crate's). With no id
/// set, the id is `app.` and the package name, lowercased, with other characters as `-`:
/// package `my_notes` becomes `app.my-notes`. Set a real reverse-DNS id before shipping.
///
/// ```no_run
/// let info = pelage::app_info!();
/// pelage::system::configure(info).expect("a valid app id");
/// ```
#[macro_export]
macro_rules! app_info {
    () => {
        $crate::system::AppInfo::from_build(
            ::core::env!("CARGO_PKG_NAME"),
            ::core::env!("CARGO_PKG_VERSION"),
            ::core::option_env!("PELAGE_APP_ID"),
            ::core::option_env!("PELAGE_APP_NAME"),
            ::core::option_env!("PELAGE_APP_VERSION"),
            ::core::option_env!("PELAGE_APP_BUILD"),
        )
    };
}

static APP_INFO: AppInfoStore = AppInfoStore::new();

/// Whether this platform can do `capability` at all. Cheap and synchronous; it does not ask the
/// user, so a capability can be supported and still be [`SystemError::Denied`].
pub fn supports(capability: Capability) -> bool {
    imp::supports(capability)
}

/// Sets the app's identity for everything here: folder names, the secure store's default
/// service, notification grouping. Call it once at launch, before other calls. Calling it again
/// with the same info is fine; other info is [`SystemError::InvalidInput`], and so is info that
/// breaks [`AppInfo`]'s rules.
///
/// Configure a real reverse-DNS id, or use `pelage-app`'s build helper, which sets one
/// through [`app_info!`]. Without one, an app outside a bundle or package gets an id made from
/// its executable's name, and two unrelated apps with the same name then share folders, secure
/// store items and login items.
pub fn configure(info: AppInfo) -> Result<(), SystemError> {
    APP_INFO.configure(info)
}

/// The app's identity: what [`configure`] set; else the OS's (the bundle on Apple platforms,
/// the package on Android) when it is valid; else one made from the executable's name,
/// `app.<name>`, which is not unique to this app (see [`configure`]). The last case is logged
/// once at debug level.
pub fn app_info() -> AppInfo {
    APP_INFO.resolve(imp::os_app_info, || {
        static LOGGED: Once = Once::new();
        LOGGED.call_once(|| {
            log::debug!(
                "pelage::system: no app id configured and none from the OS; using one made \
                 from the executable's name. Call system::configure at launch."
            );
        });
        std::env::current_exe().ok()
    })
}

/// What the app runs on. The OS version and locale come from the OS and are cleaned up before
/// they are returned; an unknown locale is `und`.
pub fn system_info() -> SystemInfo {
    imp::system_info().sanitized()
}

/// The app's folders, named by its id, created if missing; on Unix only the user can open them.
/// A folder that is a symbolic link or a file is an error, never followed.
///
/// - macOS: `~/Library/Application Support/<id>` for config and data, `~/Library/Caches/<id>`,
///   `~/Library/Logs/<id>`.
/// - iOS: the container's `Application Support`, `Caches` and `Library/Logs`.
/// - Windows: `%APPDATA%\<id>\config` and `\data`, `%LOCALAPPDATA%\<id>\cache` and `\logs`.
/// - Linux: `$XDG_CONFIG_HOME/<id>`, `$XDG_DATA_HOME/<id>`, `$XDG_CACHE_HOME/<id>` and
///   `$XDG_STATE_HOME/<id>`, each falling back to its default under `$HOME`.
/// - Android: `files/config` and `files/data`, the cache folder, and `no_backup/logs`.
///
/// It creates folders on the local disk, which is quick but still I/O: call it once at launch
/// and keep the result.
pub fn app_dirs() -> Result<AppDirs, SystemError> {
    let dirs = imp::app_dirs(&app_info().id)?;
    create_app_dirs(&dirs)?;
    Ok(dirs)
}

/// Whether the app may post notifications, without asking.
pub fn notification_permission(cx: &App) -> Task<Result<NotificationPermission, SystemError>> {
    imp::notification_permission(cx)
}

/// Asks the user to allow notifications if they have not decided, and answers what they chose.
/// Once they have decided, the system does not ask again and this answers at once.
pub fn request_notification_permission(
    window: &Window,
    cx: &App,
) -> Task<Result<NotificationPermission, SystemError>> {
    imp::request_notification_permission(window, cx)
}

/// Posts `notification` and answers its id, for [`withdraw_notification`]. Posting with an id
/// already showing replaces that notification. Without permission it is
/// [`SystemError::Denied`].
pub fn notify(notification: Notification, cx: &App) -> Task<Result<NotificationId, SystemError>> {
    let prepared = match notification.prepare() {
        Ok(prepared) => prepared,
        Err(error) => return Task::ready(Err(error)),
    };
    let id = prepared.id().clone();
    let posted = imp::notify(prepared, cx);
    cx.spawn(async move |_| posted.await.map(|()| id))
}

/// Removes a posted notification, delivered or pending. An id that is not showing is not an
/// error.
pub fn withdraw_notification(id: &NotificationId, cx: &App) -> Task<Result<(), SystemError>> {
    imp::withdraw_notification(id.clone(), cx)
}

/// Shows `count` on the app's icon; `None` or `Some(0)` clears it. Counts above 99,999 show
/// 99,999; Windows' overlay shows up to 99, then `99+`. On iOS it needs notification
/// permission.
pub fn set_badge(count: Option<u32>, window: &Window, cx: &App) -> Task<Result<(), SystemError>> {
    imp::set_badge(clamp_badge(count), window, cx)
}

/// Shows the share sheet for `items`. Links may be `http`, `https` or `mailto` and must parse as
/// URLs; files must be regular files, and the path shared is the one they resolve to when the
/// sheet opens.
pub fn share(
    items: Vec<ShareItem>,
    window: &Window,
    cx: &App,
) -> Task<Result<ShareOutcome, SystemError>> {
    share_allowing(items, &OPENABLE_SCHEMES, window, cx)
}

/// As [`share`], with the app's own list of link schemes it may share. `file`, `content`,
/// `intent`, `android-app`, `javascript`, `data` and `vbscript` links are refused whatever the
/// list says; share a file as [`ShareItem::File`].
pub fn share_allowing(
    items: Vec<ShareItem>,
    schemes: &[&str],
    window: &Window,
    cx: &App,
) -> Task<Result<ShareOutcome, SystemError>> {
    match ShareRequest::new(items, schemes) {
        Ok(request) => imp::share(request, window, cx),
        Err(error) => Task::ready(Err(error)),
    }
}

/// Opens the file manager at `path`, selecting it. `path` must be absolute and exist.
pub fn reveal_in_file_manager(
    path: &Path,
    window: &Window,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    match RevealRequest::new(path) {
        Ok(request) => imp::reveal_in_file_manager(request, window, cx),
        Err(error) => Task::ready(Err(error)),
    }
}

/// Whether the app opens when the user logs in.
pub fn launch_at_login(cx: &App) -> Task<Result<LoginItemStatus, SystemError>> {
    imp::launch_at_login(cx)
}

/// Turns launch at login on or off, and answers the new status. On macOS turning it on can
/// answer [`LoginItemStatus::RequiresApproval`] until the user allows it in System Settings.
pub fn set_launch_at_login(
    enabled: bool,
    window: &Window,
    cx: &App,
) -> Task<Result<LoginItemStatus, SystemError>> {
    imp::set_launch_at_login(enabled, window, cx)
}

/// Removes every notification the app posted that is still showing or pending.
pub fn withdraw_all_notifications(cx: &App) -> Task<Result<(), SystemError>> {
    imp::withdraw_all_notifications(cx)
}

/// Opens the system's notification settings for this app, where the user turns its
/// notifications on or off. [`Capability::NotificationSettings`] says whether the platform has
/// such a page; Linux has none to open.
pub fn open_notification_settings(window: &Window, cx: &App) -> Task<Result<(), SystemError>> {
    imp::open_notification_settings(window, cx)
}

/// Calls `handler` on the UI thread whenever something outside the app asks it to act: the user
/// clicked one of its notifications or a notification's action, the system opens one of its
/// links or files, or the app was launched again. Call it in the launch callback: what arrives
/// before, such as the click that launched the app, waits for it, up to 64 activations.
/// Dropping the subscription stops delivery, and activations wait again; a later call replaces
/// this one.
///
/// ```no_run
/// # fn launch(cx: &mut gpui::App) {
/// use pelage::system::{self, Activation};
///
/// system::on_activation(cx, |activation, cx| match activation {
///     Activation::Notification(response) => { /* show response.id's conversation */ }
///     Activation::OpenUrls(urls) => { /* route each url */ }
///     Activation::OpenFiles(paths) => { /* open each document */ }
///     _ => { /* bring a window forward */ }
/// })
/// .detach();
/// # }
/// ```
///
/// Everything an activation carries came from another process and was checked: ids follow
/// [`NotificationId`]'s rules, links parse and are never `javascript`, `data`, `vbscript`,
/// `intent`, `android-app` or `content` links (`file` links arrive as paths), and paths are
/// absolute with no `..`. Check a link's scheme is one of the app's before acting on it.
///
/// - macOS and iOS: `UNUserNotificationCenterDelegate` for notifications, set when this is
///   first called unless the app set its own delegate; links and files through
///   [`open_urls`], which the app passes to GPUI's `Application::on_open_urls`.
/// - Windows: `AppNotificationManager.NotificationInvoked`, the launch arguments of a process
///   a notification started, and the command line through [`single_instance`].
/// - Linux: the Notification portal's or the notification server's `ActionInvoked`, and the
///   command line and `org.freedesktop.Application` through [`single_instance`].
/// - Android: the intents the activity is started or resumed with: notification taps and
///   `VIEW` intents for the app's schemes.
pub fn on_activation(
    cx: &mut App,
    handler: impl FnMut(Activation, &mut App) + 'static,
) -> Subscription {
    let subscription = subscribe_activations(cx, handler);
    imp::listen_for_activations(cx);
    subscription
}

/// Hands links the OS asked the app to open to [`on_activation`]: pass it to GPUI's
/// `Application::on_open_urls` before `run`, which macOS (`application:openURLs:`) and iOS
/// (`scene:openURLContexts:`) call. Each link is checked as [`on_activation`] says; a bad one is
/// dropped, and `file` links arrive as [`Activation::OpenFiles`].
///
/// ```no_run
/// let app = gpui_platform::application();
/// app.on_open_urls(pelage::system::open_urls);
/// # let launch = |_: &mut gpui::App| {};
/// app.run(launch);
/// ```
pub fn open_urls(urls: Vec<String>) {
    let targets = targets_from_urls(&urls);
    if targets.is_empty() {
        return;
    }
    for activation in activations_for(targets) {
        deliver_activation(activation, false);
    }
}

/// Opens `url` in the user's handler for it, without a window: an `http` or `https` link in the
/// default browser, a `mailto` link in the mail app. To open another scheme, such as a sign-in
/// page's custom callback, use [`open_url_allowing`]. The link is checked first (at most
/// 8 KiB, one line, a valid URL) and opened in its standard form.
///
/// - macOS: `NSWorkspace.openURL`.
/// - iOS: `UIApplication.open(_:options:completionHandler:)`.
/// - Windows: `ShellExecuteW` with `open`, off the UI thread.
/// - Linux: the OpenURI portal, else `xdg-open`.
/// - Android: a Custom Tab for web links, else an `ACTION_VIEW` intent.
///
/// It answers `Ok` once the system took the link: macOS, iOS, Windows and Linux report a link
/// no app would open as [`SystemError::Failed`]; Android reports it as soon as it starts the
/// activity.
pub fn open_url(url: &str, cx: &App) -> Task<Result<(), SystemError>> {
    open_url_allowing(url, &OPENABLE_SCHEMES, cx)
}

/// As [`open_url`], with the app's own list of schemes it may open. `file`, `content`,
/// `intent`, `android-app`, `javascript`, `data` and `vbscript` links are refused whatever the
/// list says.
pub fn open_url_allowing(url: &str, schemes: &[&str], cx: &App) -> Task<Result<(), SystemError>> {
    match check_open_url(url, schemes) {
        Ok(url) => imp::open_url(url, cx),
        Err(error) => Task::ready(Err(error)),
    }
}

/// Makes the system open the app for links of `schemes` (`bureau` for `bureau://...`), where an
/// install does not already. Links then arrive through [`on_activation`] as
/// [`Activation::OpenUrls`]. Declare the same schemes in `NativeApp.toml`'s `[urls]`, which
/// `pelage-app` writes into every package.
///
/// - macOS, iOS and Android, and Windows and Linux when installed from a package (MSIX,
///   Flatpak, Snap, a system package's desktop entry): the package declares them. This checks
///   the schemes and does nothing else.
/// - Windows without a package: each scheme's `HKEY_CURRENT_USER\Software\Classes` key, which
///   starts this executable with the link as its argument.
/// - Linux without a package: a hidden desktop entry, `$XDG_DATA_HOME/applications/<id>.desktop`,
///   that starts this executable (or its AppImage) with the link, listed for each
///   `x-scheme-handler/<scheme>` in `$XDG_CONFIG_HOME/mimeapps.list`'s `[Added Associations]`.
///   A default the user chose for the scheme stays theirs.
///
/// Pair it with [`single_instance`], so a link opened while the app runs reaches the running
/// instance. Each scheme is 2 to 39 lowercase letters, digits, `+`, `-` and `.`, starting with
/// a letter, and not a web, file, script or system scheme.
pub fn register_url_schemes(schemes: &[&str], cx: &App) -> Task<Result<(), SystemError>> {
    if let Err(error) = validate_app_schemes(schemes) {
        return Task::ready(Err(error));
    }
    let schemes = schemes.iter().map(|scheme| (*scheme).to_owned()).collect();
    imp::register_url_schemes(schemes, cx)
}

/// What [`single_instance`] made of this process.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum Instance {
    /// The app's only instance: run as usual.
    Primary,
    /// Another instance was already running and has this launch's links and files: exit now,
    /// without opening a window.
    Forwarded,
}

/// Keeps one instance of the app per user session. Call it first thing in `main`, after
/// [`configure`] and before GPUI runs. The first instance answers [`Instance::Primary`] and
/// hands its own command line's links and files to [`on_activation`]. A later launch sends its
/// command line to the first, which gets it through [`on_activation`] with its window brought
/// forward, and answers [`Instance::Forwarded`]: return from `main` then.
///
/// ```no_run
/// use pelage::system::{self, Instance};
///
/// fn main() {
///     system::configure(pelage::app_info!()).expect("a valid app id");
///     if system::single_instance() == Ok(Instance::Forwarded) {
///         return;
///     }
///     # let launch = |_: &mut gpui::App| {};
///     gpui_platform::application().run(launch);
/// }
/// ```
///
/// - Windows: a named pipe only this user can open, named by the app id and the session.
/// - Linux: owning the app id's name on the session bus and serving
///   `org.freedesktop.Application`, which desktop entries with `DBusActivatable` also use.
///   Without a session bus every launch is its own instance and this is `Unavailable`.
/// - macOS, iOS and Android keep one instance themselves and hand later launches to the
///   running one; this answers [`Instance::Primary`] and does nothing else.
///
/// Command line arguments that start with `-` are options and skipped (until `--`). One with a
/// URL scheme is a link; anything else a path, made absolute against the launch's working
/// folder.
pub fn single_instance() -> Result<Instance, SystemError> {
    imp::single_instance(&app_info().id)
}

/// What a platform hands back to keep the display awake; dropping it lets the display sleep.
pub(crate) type AwakeToken = Box<dyn Any>;

/// Keeps the display awake while it lives; dropping it lets the display sleep again. Made by
/// [`keep_awake`]. It stays on the UI thread.
#[must_use = "the display may sleep as soon as the guard is dropped"]
pub struct AwakeGuard {
    _token: AwakeToken,
}

impl fmt::Debug for AwakeGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AwakeGuard")
    }
}

/// Keeps the display from sleeping until the returned guard is dropped, for something the user
/// watches without touching, such as a video or a presentation. `reason` is one line, at most
/// 128 bytes, shown by the system's power tools. Guards can overlap; the display may sleep once
/// all are dropped.
pub fn keep_awake(reason: &str, window: &Window, cx: &App) -> Result<AwakeGuard, SystemError> {
    validate_awake_reason(reason)?;
    imp::keep_awake(reason, window, cx).map(|token| AwakeGuard { _token: token })
}

/// Asks for the user's attention while the app is in the background: the Dock icon bounces,
/// the taskbar button flashes or the window is marked urgent. Does nothing while the app is
/// active, and on iOS and Android, where there is no such thing.
pub fn request_attention(attention: Attention, window: &Window, cx: &App) {
    imp::request_attention(attention, window, cx);
}

/// Secrets kept by the system's own store, encrypted and tied to this device: the Keychain on
/// Apple platforms, Credential Manager on Windows, Secret Service on Linux, a Keystore key on
/// Android. Each secret is named by the store's service and an account; a missing secret loads
/// as `None`, and a store that is locked answers [`SystemError::Locked`] (the device not yet
/// unlocked since it started, a keyring the user did not unlock), never `None`.
///
/// Items are this device's only and readable once the user has unlocked it after a restart (on
/// iOS, and on macOS in the data protection keychain,
/// `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`). A macOS build without a signed
/// application identifier or keychain access group uses the login keychain instead, which stays
/// on the Mac but sets no accessibility class: its items are readable while that keychain is
/// unlocked, and saving replaces an item (delete, then add) rather than updating it.
///
/// A store is a plain `Send + Sync` value made without an `App`, so it can move to a thread of
/// the app's own, such as a sync engine's: there, [`save_blocking`](Self::save_blocking),
/// [`load_blocking`](Self::load_blocking) and [`delete_blocking`](Self::delete_blocking) answer
/// in place. On the UI thread use [`save`](Self::save), [`load`](Self::load) and
/// [`delete`](Self::delete), which run on the background executor.
///
/// ```no_run
/// use pelage::system::SecureStore;
///
/// let store = SecureStore::for_app();
/// std::thread::spawn(move || match store.load_blocking("session") {
///     Ok(Some(token)) => { /* sign requests with token.expose() */ }
///     Ok(None) => { /* signed out */ }
///     Err(error) => eprintln!("the secure store failed: {error}"),
/// });
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SecureStore {
    service: String,
}

impl SecureStore {
    /// A store named `service`, a reverse-DNS name like an app id
    /// (`com.example.notes.sync`).
    pub fn new(service: impl Into<String>) -> Result<Self, SystemError> {
        let service = service.into();
        validate_service(&service)?;
        Ok(Self { service })
    }

    /// The store named by the app's id.
    pub fn for_app() -> Self {
        Self {
            service: app_info().id,
        }
    }

    /// The app's store for one environment or purpose, `<app id>.<variant>`: say
    /// `for_app_variant("development")` beside the production [`for_app`](Self::for_app), so a
    /// development build never reads or overwrites production's secrets. Stores never see each
    /// other's items on any platform. `variant` is 1 to 32 ASCII letters, digits and `-`,
    /// starting with a letter.
    pub fn for_app_variant(variant: &str) -> Result<Self, SystemError> {
        Ok(Self {
            service: variant_service(&app_info().id, variant)?,
        })
    }

    pub fn service(&self) -> &str {
        &self.service
    }

    /// Saves `secret` under `account`, replacing what was there. `account` is 1 to 256 bytes
    /// with no control characters; `secret` at most 64 KiB.
    pub fn save(&self, account: &str, secret: Secret, cx: &App) -> Task<Result<(), SystemError>> {
        if let Err(error) = validate_account(account).and_then(|()| validate_secret(&secret)) {
            return Task::ready(Err(error));
        }
        imp::secure_save(self.service.clone(), account.to_owned(), secret, cx)
    }

    /// The secret saved under `account`, or `None` when there is none.
    pub fn load(&self, account: &str, cx: &App) -> Task<Result<Option<Secret>, SystemError>> {
        if let Err(error) = validate_account(account) {
            return Task::ready(Err(error));
        }
        imp::secure_load(self.service.clone(), account.to_owned(), cx)
    }

    /// Deletes the secret under `account`; `true` when there was one.
    pub fn delete(&self, account: &str, cx: &App) -> Task<Result<bool, SystemError>> {
        if let Err(error) = validate_account(account) {
            return Task::ready(Err(error));
        }
        imp::secure_delete(self.service.clone(), account.to_owned(), cx)
    }

    /// As [`save`](Self::save), on the calling thread. Never call it on the UI thread: it can
    /// wait for a keyring the user must unlock (up to 2 minutes on Linux), and Android refuses
    /// it there with [`SystemError::Failed`].
    pub fn save_blocking(&self, account: &str, secret: &Secret) -> Result<(), SystemError> {
        validate_account(account).and_then(|()| validate_secret(secret))?;
        imp::secure_save_blocking(&self.service, account, secret)
    }

    /// As [`load`](Self::load), on the calling thread; never the UI thread, as
    /// [`save_blocking`](Self::save_blocking) says.
    pub fn load_blocking(&self, account: &str) -> Result<Option<Secret>, SystemError> {
        validate_account(account)?;
        imp::secure_load_blocking(&self.service, account)
    }

    /// As [`delete`](Self::delete), on the calling thread; never the UI thread, as
    /// [`save_blocking`](Self::save_blocking) says.
    pub fn delete_blocking(&self, account: &str) -> Result<bool, SystemError> {
        validate_account(account)?;
        imp::secure_delete_blocking(&self.service, account)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_info_macro_reads_this_crates_package() {
        let info = crate::app_info!();
        let version = option_env!("PELAGE_APP_VERSION")
            .filter(|version| !version.trim().is_empty())
            .unwrap_or(env!("CARGO_PKG_VERSION"));
        assert_eq!(info.version, version);
        assert_eq!(info.validate(), Ok(()));
        if option_env!("PELAGE_APP_ID").is_none() {
            assert_eq!(info.id, "app.pelage");
        }
    }

    #[test]
    fn a_secure_store_needs_a_reverse_dns_service() {
        assert_eq!(
            SecureStore::new("com.example.notes").map(|store| store.service().to_owned()),
            Ok("com.example.notes".to_owned())
        );
        assert!(SecureStore::new("notes").is_err());
    }

    #[test]
    fn the_apps_store_is_named_by_a_valid_id() {
        assert_eq!(validate_service(SecureStore::for_app().service()), Ok(()));
    }

    #[test]
    fn a_variant_store_sits_beside_the_apps() {
        let store = SecureStore::for_app_variant("development").expect("a valid variant");
        assert_eq!(
            store.service(),
            format!("{}.development", SecureStore::for_app().service())
        );
        assert_ne!(store, SecureStore::for_app());
        assert!(SecureStore::for_app_variant("dev.x").is_err());
    }

    #[test]
    fn a_secure_store_moves_to_other_threads() {
        fn send_sync<T: Send + Sync + 'static>() {}
        send_sync::<SecureStore>();
    }

    #[test]
    fn blocking_calls_check_their_input_first() {
        let store = SecureStore::new("com.example.notes").expect("a valid service");
        let invalid = |result: Result<(), SystemError>| {
            assert!(
                matches!(result, Err(SystemError::InvalidInput(_))),
                "{result:?}"
            );
        };
        invalid(store.save_blocking("", &Secret::from(b"token".to_vec())));
        invalid(store.save_blocking("me", &Secret::from(vec![0; 64 * 1024 + 1])));
        invalid(store.load_blocking("a\nb").map(drop));
        invalid(store.delete_blocking(&"a".repeat(257)).map(drop));
    }

    #[test]
    fn awake_guard_debug_shows_nothing_inside() {
        let guard = AwakeGuard {
            _token: Box::new(()),
        };
        assert_eq!(format!("{guard:?}"), "AwakeGuard");
    }
}
