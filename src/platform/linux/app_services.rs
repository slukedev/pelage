//! `native_gpui::system` on Linux: a stub until the Linux implementation lands. Every call
//! answers [`SystemError::Unsupported`] and [`supports`] answers `false`, except that
//! [`app_dirs`] already derives the folders where that needs nothing but environment variables.

use std::path::PathBuf;

use gpui::{App, Task, Window};

use crate::core::system::{
    AppDirs, AppInfo, Attention, Capability, LoginItemStatus, NotificationId,
    NotificationPermission, PreparedNotification, RevealRequest, Secret, ShareOutcome,
    ShareRequest, SystemError, SystemInfo, XdgEnv, xdg_dirs,
};
use crate::system::AwakeToken;

pub(crate) fn supports(_: Capability) -> bool {
    false
}

pub(crate) fn os_app_info() -> Option<AppInfo> {
    None
}

pub(crate) fn system_info() -> SystemInfo {
    SystemInfo::unknown()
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

pub(crate) fn notification_permission(
    _: &App,
) -> Task<Result<NotificationPermission, SystemError>> {
    Task::ready(Err(SystemError::Unsupported))
}

pub(crate) fn request_notification_permission(
    _: &Window,
    _: &App,
) -> Task<Result<NotificationPermission, SystemError>> {
    Task::ready(Err(SystemError::Unsupported))
}

pub(crate) fn notify(_: PreparedNotification, _: &App) -> Task<Result<(), SystemError>> {
    Task::ready(Err(SystemError::Unsupported))
}

pub(crate) fn withdraw_notification(_: NotificationId, _: &App) -> Task<Result<(), SystemError>> {
    Task::ready(Err(SystemError::Unsupported))
}

pub(crate) fn set_badge(_: Option<u32>, _: &Window, _: &App) -> Task<Result<(), SystemError>> {
    Task::ready(Err(SystemError::Unsupported))
}

pub(crate) fn share(
    _: ShareRequest,
    _: &Window,
    _: &App,
) -> Task<Result<ShareOutcome, SystemError>> {
    Task::ready(Err(SystemError::Unsupported))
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

pub(crate) fn keep_awake(_: &str, _: &Window, _: &mut App) -> Result<AwakeToken, SystemError> {
    Err(SystemError::Unsupported)
}

pub(crate) fn request_attention(_: Attention, _: &Window, _: &App) {}

pub(crate) fn secure_save(
    _: String,
    _: String,
    _: Secret,
    _: &App,
) -> Task<Result<(), SystemError>> {
    Task::ready(Err(SystemError::Unsupported))
}

pub(crate) fn secure_load(
    _: String,
    _: String,
    _: &App,
) -> Task<Result<Option<Secret>, SystemError>> {
    Task::ready(Err(SystemError::Unsupported))
}

pub(crate) fn secure_delete(_: String, _: String, _: &App) -> Task<Result<bool, SystemError>> {
    Task::ready(Err(SystemError::Unsupported))
}
