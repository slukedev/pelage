//! Work the system runs now and then while the app is in the background: one refresh per app,
//! handled by the function the app registers.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use super::SystemError;

/// The shortest interval between refreshes: Android's floor for periodic work.
pub const REFRESH_INTERVAL_MIN: Duration = Duration::from_secs(15 * 60);
/// The longest interval between refreshes.
pub const REFRESH_INTERVAL_MAX: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// How often the app asks to refresh in the background. The system decides when: it runs the
/// refresh no sooner than `interval` after the last, and later or not at all when the device is
/// busy, low on battery, or the app is rarely used.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub struct RefreshSchedule {
    interval: Duration,
    needs_network: bool,
}

impl RefreshSchedule {
    /// About every `interval`, 15 minutes to 7 days, only when a network is connected.
    pub fn every(interval: Duration) -> Self {
        Self {
            interval,
            needs_network: true,
        }
    }

    /// Whether to wait for a connected network. Android holds the work until then; iOS and
    /// macOS have no such condition, so the app checks there.
    pub fn needs_network(mut self, needs_network: bool) -> Self {
        self.needs_network = needs_network;
        self
    }

    pub fn interval(&self) -> Duration {
        self.interval
    }

    pub fn network_required(&self) -> bool {
        self.needs_network
    }

    pub(crate) fn validate(&self) -> Result<(), SystemError> {
        if (REFRESH_INTERVAL_MIN..=REFRESH_INTERVAL_MAX).contains(&self.interval) {
            Ok(())
        } else {
            Err(SystemError::InvalidInput(
                "the refresh interval must be 15 minutes to 7 days",
            ))
        }
    }
}

/// What the platform does once a run finishes: `true` when the work succeeded.
pub(crate) type FinishRun = Box<dyn FnOnce(bool) + Send>;

/// One background refresh the system started. Do the work off the UI thread, then call
/// [`finish`](Self::finish). Dropping it unfinished reports failure. When the system ends the
/// time it gave, [`is_expired`](Self::is_expired) turns true and the run already counts as
/// failed: stop soon, saving what is done.
pub struct BackgroundRun {
    expired: Arc<AtomicBool>,
    finish: Option<FinishRun>,
}

impl BackgroundRun {
    #[cfg_attr(
        not(any(target_vendor = "apple", target_os = "android")),
        allow(dead_code)
    )]
    pub(crate) fn new(expired: Arc<AtomicBool>, finish: FinishRun) -> Self {
        Self {
            expired,
            finish: Some(finish),
        }
    }

    /// Whether the system took back the time it gave this run.
    pub fn is_expired(&self) -> bool {
        self.expired.load(Ordering::Acquire)
    }

    /// Reports the run done: `success` tells the system whether it fetched what it set out to,
    /// which iOS weighs when it next schedules the app.
    pub fn finish(mut self, success: bool) {
        if let Some(finish) = self.finish.take() {
            finish(success);
        }
    }
}

impl Drop for BackgroundRun {
    fn drop(&mut self) {
        if let Some(finish) = self.finish.take() {
            finish(false);
        }
    }
}

impl fmt::Debug for BackgroundRun {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BackgroundRun")
            .field("expired", &self.is_expired())
            .finish()
    }
}

type Handler = Arc<dyn Fn(BackgroundRun) + Send + Sync>;

static HANDLER: Mutex<Option<Handler>> = Mutex::new(None);

/// Sets the app's refresh handler; a later call replaces it.
pub(crate) fn set_handler(handler: Handler) {
    *HANDLER.lock().unwrap_or_else(PoisonError::into_inner) = Some(handler);
}

/// Hands `run` to the app's handler, or finishes it as failed when there is none.
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "android")),
    allow(dead_code)
)]
pub(crate) fn start_run(run: BackgroundRun) {
    let handler = HANDLER
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    match handler {
        Some(handler) => handler(run),
        None => {
            log::debug!("pelage::system: a background refresh started with no handler");
            run.finish(false);
        }
    }
}

/// The identifier of the app's refresh: `<app id>.refresh`. `pelage-app` lists the same one in
/// iOS's `BGTaskSchedulerPermittedIdentifiers`.
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "android")),
    allow(dead_code)
)]
pub(crate) fn refresh_identifier(app_id: &str) -> String {
    format!("{app_id}.refresh")
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    fn run() -> (BackgroundRun, Arc<AtomicBool>, mpsc::Receiver<bool>) {
        let (sender, receiver) = mpsc::channel();
        let expired = Arc::new(AtomicBool::new(false));
        let run = BackgroundRun::new(
            expired.clone(),
            Box::new(move |success| {
                let _ = sender.send(success);
            }),
        );
        (run, expired, receiver)
    }

    #[test]
    fn intervals_run_from_fifteen_minutes_to_a_week() {
        assert!(
            RefreshSchedule::every(REFRESH_INTERVAL_MIN)
                .validate()
                .is_ok()
        );
        assert!(
            RefreshSchedule::every(REFRESH_INTERVAL_MAX)
                .validate()
                .is_ok()
        );
        assert!(
            RefreshSchedule::every(Duration::from_secs(14 * 60))
                .validate()
                .is_err()
        );
        assert!(
            RefreshSchedule::every(REFRESH_INTERVAL_MAX + Duration::from_secs(1))
                .validate()
                .is_err()
        );
    }

    #[test]
    fn a_schedule_needs_a_network_unless_told_otherwise() {
        let schedule = RefreshSchedule::every(Duration::from_secs(3600));
        assert!(schedule.network_required());
        assert!(!schedule.needs_network(false).network_required());
    }

    #[test]
    fn finishing_reports_once_and_dropping_reports_failure() {
        let (first, _, finished) = run();
        first.finish(true);
        assert_eq!(finished.try_recv(), Ok(true));
        assert!(finished.try_recv().is_err());

        let (second, _, finished) = run();
        drop(second);
        assert_eq!(finished.try_recv(), Ok(false));
    }

    #[test]
    fn a_run_reads_its_expiry() {
        let (run, expired, _finished) = run();
        assert!(!run.is_expired());
        expired.store(true, Ordering::Release);
        assert!(run.is_expired());
        assert_eq!(format!("{run:?}"), "BackgroundRun { expired: true }");
    }

    #[test]
    fn the_refresh_is_named_by_the_app() {
        assert_eq!(
            refresh_identifier("com.example.notes"),
            "com.example.notes.refresh"
        );
    }
}
