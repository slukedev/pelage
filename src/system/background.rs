//! Background refresh: work the system runs now and then while the app is in the background or
//! not running.

use std::sync::{Arc, Once};

use super::{app_info, imp};
use crate::core::system::{BackgroundRun, RefreshSchedule, SystemError, set_handler};

/// Sets the function the system calls for each background refresh, with a [`BackgroundRun`] to
/// finish. A later call replaces it.
///
/// Call it in `main`, before GPUI runs: iOS takes the handler only while the app launches,
/// and may launch the app in the background with no window to run it. The handler is called on
/// the main thread, whether or not the app has a window or GPUI is running; do the work on the
/// app's own threads or executor and call [`BackgroundRun::finish`] when done. It is
/// `Send + Sync` so it can hand the run to them.
///
/// - iOS: a `BGAppRefreshTask` under `<app id>.refresh`, which `NativeApp.toml`'s
///   `[background] refresh = true` lists in `BGTaskSchedulerPermittedIdentifiers` along with
///   the `fetch` background mode. iOS gives about 30 seconds; [`BackgroundRun::is_expired`]
///   turns true when it takes them back.
/// - macOS: an `NSBackgroundActivityScheduler` while the app runs, which picks a moment when
///   the Mac is idle and on power where it can.
/// - Android: periodic work through WorkManager. It reaches the handler while the app's
///   process runs Pelage; when Android starts the process for the work alone, the run is
///   reported done with nothing done, and the next one comes at the next interval.
/// - Windows and Linux: [`SystemError::Unsupported`]. A desktop app keeps running while it is
///   open (a tray item can keep it open with no window), so it refreshes on a timer of its own,
///   with [`observe_app_phase`](super::observe_app_phase) and
///   [`observe_network`](super::observe_network) to decide when.
pub fn register_background_refresh(
    handler: impl Fn(BackgroundRun) + Send + Sync + 'static,
) -> Result<(), SystemError> {
    if !imp::supports(crate::system::Capability::BackgroundRefresh) {
        return Err(SystemError::Unsupported);
    }
    set_handler(Arc::new(handler));
    static REGISTERED: Once = Once::new();
    let mut registered = Ok(());
    REGISTERED.call_once(|| registered = imp::register_background_refresh(&app_info().id));
    registered
}

/// Asks the system to run the refresh about every `schedule`'s interval, replacing an earlier
/// schedule. It persists across launches on iOS and Android; on macOS it lasts while the app
/// runs, so call it at every launch. Without a handler from [`register_background_refresh`],
/// runs finish as failed.
pub fn schedule_background_refresh(schedule: RefreshSchedule) -> Result<(), SystemError> {
    if !imp::supports(crate::system::Capability::BackgroundRefresh) {
        return Err(SystemError::Unsupported);
    }
    schedule.validate()?;
    imp::schedule_background_refresh(&app_info().id, schedule)
}

/// Stops scheduling the refresh. A run already started still reaches the handler.
pub fn cancel_background_refresh() -> Result<(), SystemError> {
    if !imp::supports(crate::system::Capability::BackgroundRefresh) {
        return Err(SystemError::Unsupported);
    }
    imp::cancel_background_refresh(&app_info().id)
}
