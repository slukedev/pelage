//! `pelage::system` on Linux, through the session bus: xdg-desktop-portal where it has the
//! service, the freedesktop service a desktop provides where it does not.
//!
//! Every D-Bus call runs on the background executor, and every task ends: method calls time out
//! after 5 s, and requests that may prompt the user after 2 minutes.

mod activation;
mod autostart;
mod awake;
mod badge;
mod bus;
mod links;
mod notify;
mod reveal;
mod secret;
#[cfg(test)]
mod smoke;
mod state;
mod tray;

use std::fs::File;
use std::io::Read;
use std::path::PathBuf;

use gpui::{App, Task, Window};

use crate::core::system::{
    AppDirs, AppInfo, Attention, Capability, ClipboardContent, ClipboardWrite, LoginItemStatus,
    NotificationId, NotificationPermission, PreparedNotification, RefreshSchedule, RevealRequest,
    Secret, ShareOutcome, ShareRequest, SystemError, SystemInfo, TaskbarProgress, Tray, XdgEnv,
    app_info_from_exe, normalize_os_app_id, xdg_dirs,
};
use crate::system::{
    AwakeToken, Instance, PhaseUpdates, PlatformTray, StateUpdates, StateWatch, TrayEvents,
};

pub(crate) fn supports(capability: Capability) -> bool {
    match capability {
        Capability::Notifications => true,
        Capability::Badge => true,
        Capability::Share => false,
        Capability::RevealInFileManager => true,
        Capability::LaunchAtLogin => true,
        Capability::KeepAwake => true,
        Capability::RequestAttention => true,
        Capability::SecureStorage => true,
        Capability::Clipboard => true,
        // GPUI offers only text on both X11 and Wayland.
        Capability::ClipboardImages | Capability::ClipboardFiles => false,
        Capability::ClipboardChanges => false,
        Capability::Tray => true,
        Capability::TaskbarProgress => true,
        Capability::Power => true,
        Capability::Network => true,
        Capability::Thermal => false,
        Capability::NotificationActions => true,
        // Neither the portal nor the notification specification has a reply field, and there
        // is no settings page to open.
        Capability::NotificationReplies | Capability::NotificationSettings => false,
        Capability::Lifecycle => true,
        // A desktop app keeps running while it is open; there is no system scheduler to hand
        // work to while it is not.
        Capability::BackgroundRefresh => false,
    }
}

/// The Flatpak id, read from `FLATPAK_ID`, which Flatpak sets in every sandbox.
fn flatpak_id() -> Option<String> {
    let raw = std::env::var("FLATPAK_ID").ok()?;
    let valid = !raw.is_empty()
        && raw.len() <= 255
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    valid.then_some(raw)
}

/// Inside Flatpak, the Flatpak id with the executable's name; outside, nothing.
pub(crate) fn os_app_info() -> Option<AppInfo> {
    use std::sync::OnceLock;
    static INFO: OnceLock<Option<AppInfo>> = OnceLock::new();
    INFO.get_or_init(|| {
        let id = normalize_os_app_id(&flatpak_id()?)?;
        let exe = app_info_from_exe(std::env::current_exe().ok().as_deref());
        Some(AppInfo { id, ..exe })
    })
    .clone()
}

/// The desktop entry's name without `.desktop`: the Flatpak id as Flatpak spells it, else the
/// app id.
fn desktop_id() -> String {
    flatpak_id().unwrap_or_else(|| crate::system::app_info().id)
}

pub(crate) fn system_info() -> SystemInfo {
    use std::sync::OnceLock;
    static VERSION: OnceLock<String> = OnceLock::new();
    let os_version = VERSION.get_or_init(os_version).clone();
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .unwrap_or_default();
    SystemInfo {
        os_version,
        locale,
        device_name: device_name(),
        ..SystemInfo::unknown()
    }
}

/// The name Settings ▸ System ▸ About shows: the pretty hostname `hostnamectl` sets, read from
/// `/etc/machine-info` where `org.freedesktop.hostname1` keeps it, without a bus round trip on
/// the caller's thread; else the static hostname; else the kernel's, which a sandbox shares.
fn device_name() -> Option<String> {
    read_small("/etc/machine-info")
        .and_then(|text| env_value(&text, "PRETTY_HOSTNAME"))
        .or_else(|| read_small("/etc/hostname").and_then(|text| static_hostname(&text)))
        .or_else(kernel_hostname)
}

/// The first line of `/etc/hostname` that is not a comment, trimmed.
fn static_hostname(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
}

fn kernel_hostname() -> Option<String> {
    let mut name = [0u8; 256];
    // SAFETY: `name` is writable for its length; glibc and musl NUL-terminate when it fits.
    if unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len()) } != 0 {
        return None;
    }
    let end = name.iter().position(|&b| b == 0)?;
    let name = String::from_utf8_lossy(&name[..end]).trim().to_owned();
    (!name.is_empty() && name != "localhost").then_some(name)
}

/// `key`'s value in an environment-style file as systemd writes one: unquoted, or in single
/// quotes, or in double quotes with backslash escapes. `None` when absent or empty.
fn env_value(text: &str, key: &str) -> Option<String> {
    let raw = text.lines().find_map(|line| {
        line.trim()
            .strip_prefix(key)
            .and_then(|rest| rest.strip_prefix('='))
    })?;
    let value = if let Some(quoted) = raw.strip_prefix('"') {
        let mut value = String::new();
        let mut chars = quoted.chars();
        loop {
            match chars.next()? {
                '"' => break,
                '\\' => value.push(chars.next()?),
                c => value.push(c),
            }
        }
        value
    } else if let Some(quoted) = raw.strip_prefix('\'') {
        quoted.split_once('\'')?.0.to_owned()
    } else {
        raw.trim().to_owned()
    };
    (!value.trim().is_empty()).then_some(value)
}

/// `VERSION_ID` from os-release, else the kernel release.
fn os_version() -> String {
    ["/etc/os-release", "/usr/lib/os-release"]
        .into_iter()
        .find_map(|path| read_small(path).and_then(|text| os_release_version(&text)))
        .or_else(|| read_small("/proc/sys/kernel/osrelease").map(|text| text.trim().to_owned()))
        .unwrap_or_default()
}

fn read_small(path: &str) -> Option<String> {
    let mut text = String::new();
    File::open(path)
        .ok()?
        .take(16 * 1024)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

/// `VERSION_ID`'s value from os-release text, unquoted; `None` when absent or empty.
fn os_release_version(text: &str) -> Option<String> {
    let value = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("VERSION_ID="))?
        .trim();
    let value = value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
        .unwrap_or(value);
    (!value.is_empty()).then(|| value.to_owned())
}

pub(crate) fn app_dirs(id: &str) -> Result<AppDirs, SystemError> {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let env = XdgEnv {
        home: var("HOME"),
        config_home: var("XDG_CONFIG_HOME"),
        data_home: var("XDG_DATA_HOME"),
        cache_home: var("XDG_CACHE_HOME"),
        state_home: var("XDG_STATE_HOME"),
    };
    xdg_dirs(&env, id)
}

/// Neither backend can be asked whether the user muted the app, so a reachable one is
/// `Granted`.
pub(crate) fn notification_permission(
    cx: &App,
) -> Task<Result<NotificationPermission, SystemError>> {
    let executor = cx.background_executor().clone();
    cx.background_executor().spawn(async move {
        bus::within(
            &executor,
            bus::CALL_TIMEOUT * 2,
            "the notification service",
            async {
                let connection = bus::session().await?;
                notify::backend(&connection).await?;
                Ok(NotificationPermission::Granted)
            },
        )
        .await
    })
}

pub(crate) fn request_notification_permission(
    _: &Window,
    cx: &App,
) -> Task<Result<NotificationPermission, SystemError>> {
    notification_permission(cx)
}

pub(crate) fn notify(
    notification: PreparedNotification,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    let info = crate::system::app_info();
    let desktop_id = desktop_id();
    let executor = cx.background_executor().clone();
    cx.background_executor().spawn(async move {
        bus::within(
            &executor,
            bus::CALL_TIMEOUT * 3,
            "the notification service",
            async {
                let connection = bus::session().await?;
                let backend = notify::backend(&connection).await?;
                notify::post(&connection, backend, &notification, &desktop_id, &info.name).await
            },
        )
        .await
    })
}

pub(crate) fn withdraw_notification(id: NotificationId, cx: &App) -> Task<Result<(), SystemError>> {
    let executor = cx.background_executor().clone();
    cx.background_executor().spawn(async move {
        bus::within(
            &executor,
            bus::CALL_TIMEOUT * 3,
            "the notification service",
            async {
                let connection = bus::session().await?;
                let backend = notify::backend(&connection).await?;
                notify::withdraw(&connection, backend, &id).await
            },
        )
        .await
    })
}

pub(crate) fn withdraw_all_notifications(cx: &App) -> Task<Result<(), SystemError>> {
    let executor = cx.background_executor().clone();
    cx.background_executor().spawn(async move {
        bus::within(
            &executor,
            bus::CALL_TIMEOUT * 6,
            "the notification service",
            async {
                let connection = bus::session().await?;
                let backend = notify::backend(&connection).await?;
                notify::withdraw_all(&connection, backend).await
            },
        )
        .await
    })
}

pub(crate) fn open_notification_settings(_: &Window, _: &App) -> Task<Result<(), SystemError>> {
    Task::ready(Err(SystemError::Unsupported))
}

pub(crate) fn listen_for_activations(cx: &App) {
    activation::listen(cx);
}

pub(crate) fn single_instance(app_id: &str) -> Result<Instance, SystemError> {
    activation::single_instance(app_id)
}

/// Fire and forget: the signal is sent, and the dock shows it or not.
pub(crate) fn set_badge(count: Option<u32>, _: &Window, cx: &App) -> Task<Result<(), SystemError>> {
    let desktop_id = desktop_id();
    let executor = cx.background_executor().clone();
    cx.background_executor().spawn(async move {
        bus::within(&executor, bus::CALL_TIMEOUT, "the session bus", async {
            let connection = bus::session().await?;
            badge::update(&connection, &desktop_id, count).await
        })
        .await
    })
}

/// Linux has no system share sheet.
pub(crate) fn share(
    _: ShareRequest,
    _: &Window,
    _: &App,
) -> Task<Result<ShareOutcome, SystemError>> {
    Task::ready(Err(SystemError::Unsupported))
}

pub(crate) fn reveal_in_file_manager(
    request: RevealRequest,
    window: &Window,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    let xid = bus::xid(window);
    let executor = cx.background_executor().clone();
    cx.background_executor().spawn(async move {
        let path = request.resolve()?;
        bus::within(
            &executor,
            bus::CALL_TIMEOUT * 3,
            "the file manager",
            async {
                let connection = bus::session().await?;
                reveal::reveal(connection, &path, bus::identifier(xid)).await
            },
        )
        .await
    })
}

/// The app's config folder, where a sandboxed app keeps the Background portal's last answer.
fn config_dir() -> Result<PathBuf, SystemError> {
    crate::system::app_dirs().map(|dirs| dirs.config)
}

pub(crate) fn launch_at_login(cx: &App) -> Task<Result<LoginItemStatus, SystemError>> {
    let id = crate::system::app_info().id;
    cx.background_executor().spawn(async move {
        if ashpd::is_sandboxed() {
            autostart::portal_status(&config_dir()?)
        } else {
            autostart::file_status(&id)
        }
    })
}

pub(crate) fn set_launch_at_login(
    enabled: bool,
    window: &Window,
    cx: &App,
) -> Task<Result<LoginItemStatus, SystemError>> {
    let info = crate::system::app_info();
    let xid = bus::xid(window);
    let executor = cx.background_executor().clone();
    cx.background_executor().spawn(async move {
        if !ashpd::is_sandboxed() {
            return autostart::set_file(&info.id, &info.name, enabled);
        }
        let config = config_dir()?;
        bus::within(
            &executor,
            bus::PROMPT_TIMEOUT,
            "the Background portal",
            async {
                let connection = bus::session().await?;
                autostart::set_portal(connection, config, info.name, enabled, bus::identifier(xid))
                    .await
            },
        )
        .await
    })
}

pub(crate) fn keep_awake(
    reason: &str,
    window: &Window,
    cx: &App,
) -> Result<AwakeToken, SystemError> {
    if !bus::session_bus_configured() {
        return Err(SystemError::Unavailable("a D-Bus session bus".into()));
    }
    let inhibition = awake::Inhibition::start(
        cx.background_executor().clone(),
        bus::parent_window(bus::xid(window)),
        crate::system::app_info().name,
        reason.to_owned(),
    );
    Ok(Box::new(inhibition))
}

/// GPUI sets the X11 urgency hint, which the window manager shows until the window is focused,
/// and does nothing when the window is active. Wayland's xdg-activation has no such request
/// GPUI makes, so there it does nothing. Both levels ask the same way.
pub(crate) fn request_attention(_: Attention, window: &Window, _: &App) {
    window.request_attention();
}

pub(crate) fn secure_save(
    service: String,
    account: String,
    secret: Secret,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    let info = crate::system::app_info();
    let executor = cx.background_executor().clone();
    cx.background_executor().spawn(async move {
        bus::within(
            &executor,
            bus::PROMPT_TIMEOUT,
            "the Secret Service",
            secret::save(&service, &account, &secret, &info.id, &info.name),
        )
        .await
    })
}

pub(crate) fn secure_load(
    service: String,
    account: String,
    cx: &App,
) -> Task<Result<Option<Secret>, SystemError>> {
    let executor = cx.background_executor().clone();
    cx.background_executor().spawn(async move {
        bus::within(
            &executor,
            bus::PROMPT_TIMEOUT,
            "the Secret Service",
            secret::load(&service, &account),
        )
        .await
    })
}

pub(crate) fn secure_delete(
    service: String,
    account: String,
    cx: &App,
) -> Task<Result<bool, SystemError>> {
    let executor = cx.background_executor().clone();
    cx.background_executor().spawn(async move {
        bus::within(
            &executor,
            bus::PROMPT_TIMEOUT,
            "the Secret Service",
            secret::delete(&service, &account),
        )
        .await
    })
}

pub(crate) fn secure_save_blocking(
    service: &str,
    account: &str,
    secret: &Secret,
) -> Result<(), SystemError> {
    let info = crate::system::app_info();
    bus::block_within(
        bus::PROMPT_TIMEOUT,
        "the Secret Service",
        secret::save(service, account, secret, &info.id, &info.name),
    )
}

pub(crate) fn secure_load_blocking(
    service: &str,
    account: &str,
) -> Result<Option<Secret>, SystemError> {
    bus::block_within(
        bus::PROMPT_TIMEOUT,
        "the Secret Service",
        secret::load(service, account),
    )
}

pub(crate) fn secure_delete_blocking(service: &str, account: &str) -> Result<bool, SystemError> {
    bus::block_within(
        bus::PROMPT_TIMEOUT,
        "the Secret Service",
        secret::delete(service, account),
    )
}

/// Text and links through GPUI's clipboard. X11 and Wayland have no common way to mark a copy
/// sensitive, so `sensitive` changes nothing here.
pub(crate) fn write_clipboard(write: ClipboardWrite, cx: &App) -> Result<(), SystemError> {
    match write.into_content() {
        content @ (ClipboardContent::Text(_) | ClipboardContent::Url(_)) => {
            crate::system::write_with_gpui(content, cx)
        }
        _ => Err(SystemError::Unsupported),
    }
}

pub(crate) fn clipboard_change_count() -> Result<u64, SystemError> {
    Err(SystemError::Unsupported)
}

pub(crate) fn show_tray(
    tray: Tray,
    events: TrayEvents,
    cx: &App,
) -> Task<Result<Box<dyn PlatformTray>, SystemError>> {
    tray::show(tray, events, cx)
}

/// Fire and forget, as the badge is.
pub(crate) fn set_taskbar_progress(
    progress: TaskbarProgress,
    _: &Window,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    let desktop_id = desktop_id();
    let executor = cx.background_executor().clone();
    cx.background_executor().spawn(async move {
        bus::within(&executor, bus::CALL_TIMEOUT, "the session bus", async {
            let connection = bus::session().await?;
            badge::update_progress(&connection, &desktop_id, progress).await
        })
        .await
    })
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

/// `url` is checked; the portal, else `xdg-open`, opens it.
pub(crate) fn open_url(url: String, cx: &App) -> Task<Result<(), SystemError>> {
    let executor = cx.background_executor().clone();
    cx.background_executor()
        .spawn(async move { links::open_url(url, executor).await })
}

pub(crate) fn register_url_schemes(
    schemes: Vec<String>,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    let info = crate::system::app_info();
    cx.background_executor()
        .spawn(async move { links::register(&info.id, &info.name, &schemes) })
}

/// Never reached: [`supports`] says Linux has no background refresh.
pub(crate) fn register_background_refresh(_: &str) -> Result<(), SystemError> {
    Err(SystemError::Unsupported)
}

pub(crate) fn schedule_background_refresh(_: &str, _: RefreshSchedule) -> Result<(), SystemError> {
    Err(SystemError::Unsupported)
}

pub(crate) fn cancel_background_refresh(_: &str) -> Result<(), SystemError> {
    Err(SystemError::Unsupported)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supports_matches_the_platform_table() {
        assert!(supports(Capability::Notifications));
        assert!(supports(Capability::Badge));
        assert!(!supports(Capability::Share));
        assert!(supports(Capability::RevealInFileManager));
        assert!(supports(Capability::LaunchAtLogin));
        assert!(supports(Capability::KeepAwake));
        assert!(supports(Capability::RequestAttention));
        assert!(supports(Capability::SecureStorage));
        assert!(supports(Capability::Clipboard));
        assert!(!supports(Capability::ClipboardImages));
        assert!(supports(Capability::Tray));
        assert!(supports(Capability::Network));
        assert!(!supports(Capability::Thermal));
        assert!(supports(Capability::NotificationActions));
        assert!(!supports(Capability::NotificationReplies));
        assert!(!supports(Capability::NotificationSettings));
        assert!(supports(Capability::Lifecycle));
        assert!(!supports(Capability::BackgroundRefresh));
    }

    #[test]
    fn version_id_is_read_quoted_or_bare() {
        assert_eq!(
            os_release_version("NAME=\"Ubuntu\"\nVERSION_ID=\"24.04\"\n").as_deref(),
            Some("24.04")
        );
        assert_eq!(
            os_release_version("ID=fedora\nVERSION_ID=41\n").as_deref(),
            Some("41")
        );
        assert_eq!(os_release_version("VERSION_ID='12'").as_deref(), Some("12"));
        assert_eq!(os_release_version("ID=arch\n"), None);
        assert_eq!(os_release_version("VERSION_ID=\"\"\n"), None);
    }

    #[test]
    fn the_pretty_hostname_is_read_as_systemd_writes_it() {
        let pretty = |text: &str| env_value(text, "PRETTY_HOSTNAME");
        assert_eq!(
            pretty("PRETTY_HOSTNAME=\"Luke\\\"s \\\\ Laptop\"\nCHASSIS=laptop\n").as_deref(),
            Some("Luke\"s \\ Laptop")
        );
        assert_eq!(
            pretty("PRETTY_HOSTNAME='Luke\u{2019}s Laptop'").as_deref(),
            Some("Luke\u{2019}s Laptop")
        );
        assert_eq!(
            pretty("PRETTY_HOSTNAME=workstation\n").as_deref(),
            Some("workstation")
        );
        assert_eq!(pretty("CHASSIS=laptop\nPRETTY_HOSTNAME_X=no\n"), None);
        assert_eq!(pretty("PRETTY_HOSTNAME=\"\"\n"), None);
        assert_eq!(pretty("PRETTY_HOSTNAME=\"unterminated\n"), None);
    }

    #[test]
    fn the_static_hostname_skips_comments() {
        assert_eq!(
            static_hostname("# set by the installer\n\n  fedora-box \n").as_deref(),
            Some("fedora-box")
        );
        assert_eq!(static_hostname("# only a comment\n"), None);
    }
}
