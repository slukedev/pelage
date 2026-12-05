//! `native_gpui::system` on Android: a stub until the Android implementation lands. Every call
//! answers [`SystemError::Unsupported`] and [`supports`] answers `false`.

use gpui::{App, Task, Window};

use crate::core::system::{
    AppDirs, AppInfo, Attention, Capability, LoginItemStatus, NotificationId,
    NotificationPermission, PreparedNotification, RevealRequest, Secret, ShareOutcome,
    ShareRequest, SystemError, SystemInfo,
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

pub(crate) fn app_dirs(_: &str) -> Result<AppDirs, SystemError> {
    Err(SystemError::Unsupported)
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
