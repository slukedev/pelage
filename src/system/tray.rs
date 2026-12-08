//! The status item and the progress on the app's icon.

use futures_channel::mpsc;
use futures_util::StreamExt;
use gpui::{App, Task, Window};

use super::imp;
use crate::core::system::{SystemError, TaskbarProgress, Tray, TrayEvent};

/// Where a platform sends what the user did with the tray item. Sending never blocks and never
/// calls into GPUI; the app's handler runs later on the UI thread.
pub(crate) type TrayEvents = mpsc::UnboundedSender<TrayEvent>;

/// A platform's live status item. Dropping it removes the item.
pub(crate) trait PlatformTray {
    /// Shows `tray`, already checked, in place of what the item showed.
    fn update(&self, tray: Tray, cx: &App) -> Task<Result<(), SystemError>>;
}

/// A status item in the menu bar (macOS), the notification area (Windows) or the system tray
/// (Linux, as a StatusNotifierItem). Made by [`show_tray`]; dropping it removes the item and
/// stops its events.
#[must_use = "the status item is removed as soon as it is dropped"]
pub struct TrayItem {
    platform: Box<dyn PlatformTray>,
    _events: Task<()>,
}

impl std::fmt::Debug for TrayItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TrayItem")
    }
}

impl TrayItem {
    /// Shows `tray` in place of what the item showed: a new icon, tooltip or menu.
    pub fn update(&self, tray: Tray, cx: &App) -> Task<Result<(), SystemError>> {
        match tray.prepare() {
            Ok(tray) => self.platform.update(tray, cx),
            Err(error) => Task::ready(Err(error)),
        }
    }
}

/// Adds a status item showing `tray`, and calls `on_event` on the UI thread each time the user
/// clicks it or chooses a menu command. The item stays while the answered [`TrayItem`] lives.
///
/// [`SystemError::Unsupported`] on iOS and Android, and [`SystemError::Unavailable`] on a Linux
/// desktop without a StatusNotifierItem host (GNOME without an AppIndicator extension).
pub fn show_tray(
    tray: Tray,
    cx: &mut App,
    mut on_event: impl FnMut(TrayEvent, &mut App) + 'static,
) -> Task<Result<TrayItem, SystemError>> {
    let tray = match tray.prepare() {
        Ok(tray) => tray,
        Err(error) => return Task::ready(Err(error)),
    };
    let (sender, mut receiver) = mpsc::unbounded();
    let shown = imp::show_tray(tray, sender, cx);
    cx.spawn(async move |cx| {
        let platform = shown.await?;
        let events = cx.spawn(async move |cx| {
            while let Some(event) = receiver.next().await {
                cx.update(|cx| on_event(event, cx));
            }
        });
        Ok(TrayItem {
            platform,
            _events: events,
        })
    })
}

/// Shows `progress` on the app's Dock tile (macOS), taskbar button (Windows) or launcher entry
/// (Linux, read by Ubuntu's dock, Dash to Dock and Plasma). A fraction is clamped to 0 to 1.
/// [`SystemError::Unsupported`] on iOS and Android.
pub fn set_taskbar_progress(
    progress: TaskbarProgress,
    window: &Window,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    match progress.prepare() {
        Ok(progress) => imp::set_taskbar_progress(progress, window, cx),
        Err(error) => Task::ready(Err(error)),
    }
}
