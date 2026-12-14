//! The scene's phase from `gpui_ios`, links opened through `UIApplication`, and background
//! refresh as a `BGAppRefreshTask`.

use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use block2::RcBlock;
use gpui::{App, AppLifecyclePhase, Task};
use objc2::msg_send;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2_foundation::{NSDate, NSError, NSString, NSUserDefaults};

use crate::core::dialogs::DialogError;
use crate::core::system::{
    AppPhase, BackgroundRun, RefreshSchedule, SystemError, refresh_identifier, start_run,
};
use crate::platform::apple::app_services::background::on_main;
use crate::system::{PhaseUpdates, StateWatch};

fn phase(phase: Option<AppLifecyclePhase>) -> AppPhase {
    match phase {
        Some(AppLifecyclePhase::Active) => AppPhase::Active,
        // Entering the foreground is visible but not yet taking input.
        Some(AppLifecyclePhase::Inactive | AppLifecyclePhase::Foreground) => AppPhase::Inactive,
        // No scene yet is a launch in the background, for a refresh or a notification.
        Some(AppLifecyclePhase::Background) | None => AppPhase::Background,
    }
}

pub(super) fn watch_app_phase(updates: PhaseUpdates) -> Result<StateWatch, SystemError> {
    let _ = updates.unbounded_send(phase(gpui_ios::lifecycle_phase()));
    let subscription = gpui_ios::observe_lifecycle(move |reported| {
        let _ = updates.unbounded_send(phase(Some(reported)));
    });
    Ok(Box::new(subscription))
}

pub(super) fn open_url(url: String, cx: &App) -> Task<Result<(), SystemError>> {
    let opened = crate::platform::ios::dialogs::open_link(cx, &url);
    cx.background_executor().spawn(async move {
        opened.await.map_err(|error| match error {
            DialogError::Refused(_) => SystemError::InvalidInput("the link is not a URL"),
            DialogError::Unavailable(what) | DialogError::Failed(what) => SystemError::Failed(what),
        })
    })
}

#[link(name = "BackgroundTasks", kind = "framework")]
unsafe extern "C" {}

/// `BGTaskSchedulerErrorCode`s.
const ERROR_UNAVAILABLE: isize = 1;
const ERROR_NOT_PERMITTED: isize = 3;

fn scheduler() -> Result<Retained<AnyObject>, SystemError> {
    let class = AnyClass::get(c"BGTaskScheduler")
        .ok_or_else(|| SystemError::Unavailable("BackgroundTasks".into()))?;
    // SAFETY: `sharedScheduler` takes no arguments and returns the process's scheduler.
    let scheduler: Option<Retained<AnyObject>> = unsafe { msg_send![class, sharedScheduler] };
    scheduler.ok_or_else(|| SystemError::Unavailable("BackgroundTasks".into()))
}

/// The interval kept between launches, since iOS forgets a request once it has run.
fn interval_key(identifier: &str) -> Retained<NSString> {
    NSString::from_str(&format!("{identifier}.interval"))
}

fn submit(identifier: &str, seconds: f64) -> Result<(), SystemError> {
    let scheduler = scheduler()?;
    let class = AnyClass::get(c"BGAppRefreshTaskRequest")
        .ok_or_else(|| SystemError::Unavailable("BackgroundTasks".into()))?;
    let name = NSString::from_str(identifier);
    // SAFETY: a fresh BGAppRefreshTaskRequest for `name`, given an earliest begin date, then
    // submitted; each method takes and returns what is declared.
    let submitted: Result<(), Retained<NSError>> = unsafe {
        let allocated: Allocated<AnyObject> = msg_send![class, alloc];
        let request: Retained<AnyObject> = msg_send![allocated, initWithIdentifier: &*name];
        let date = NSDate::dateWithTimeIntervalSinceNow(seconds);
        let _: () = msg_send![&request, setEarliestBeginDate: &*date];
        msg_send![&scheduler, submitTaskRequest: &*request, error: _]
    };
    submitted.map_err(|error| match error.code() {
        ERROR_UNAVAILABLE => SystemError::Unavailable("Background App Refresh is off".into()),
        ERROR_NOT_PERMITTED => SystemError::Unavailable(
            "the refresh identifier is not in BGTaskSchedulerPermittedIdentifiers".into(),
        ),
        code => SystemError::Failed(format!("BGTaskScheduler error {code}")),
    })
}

/// A `BGTask`, finished once from whichever thread gets there first.
struct Finish {
    task: Retained<AnyObject>,
    done: AtomicBool,
}

// SAFETY: BGTask's completion and expiration may be used from any thread; the task is only
// retained, released and told it completed, once, through `done`.
unsafe impl Send for Finish {}
unsafe impl Sync for Finish {}

impl Finish {
    fn complete(&self, success: bool) {
        if self.done.swap(true, Ordering::AcqRel) {
            return;
        }
        // SAFETY: `setTaskCompletedWithSuccess:` takes a BOOL.
        unsafe {
            let _: () = msg_send![&self.task, setTaskCompletedWithSuccess: Bool::new(success)];
        }
    }
}

/// Registers the launch handler. Each launch asks for the next run first, then reaches the
/// app's handler through the main queue; when iOS takes the time back, the run is expired and
/// the task completed as failed.
pub(super) fn register_background_refresh(app_id: &str) -> Result<(), SystemError> {
    let scheduler = scheduler()?;
    let identifier = refresh_identifier(app_id);
    let name = NSString::from_str(&identifier);
    let handler = RcBlock::new(move |task: NonNull<AnyObject>| {
        // SAFETY: iOS passes a live BGTask for the call; retaining keeps it past it.
        let Some(task) = (unsafe { Retained::retain(task.as_ptr()) }) else {
            return;
        };
        let seconds =
            NSUserDefaults::standardUserDefaults().doubleForKey(&interval_key(&identifier));
        if seconds > 0.0 {
            if let Err(error) = submit(&identifier, seconds) {
                log::debug!("pelage::system: the next refresh is not scheduled: {error}");
            }
        }
        let finish = Arc::new(Finish {
            task,
            done: AtomicBool::new(false),
        });
        let expired = Arc::new(AtomicBool::new(false));
        let expire = {
            let finish = finish.clone();
            let expired = expired.clone();
            RcBlock::new(move || {
                expired.store(true, Ordering::Release);
                finish.complete(false);
            })
        };
        // SAFETY: `setExpirationHandler:` copies the block, which only flags and completes.
        unsafe {
            let _: () = msg_send![&finish.task, setExpirationHandler: &*expire];
        }
        let run = BackgroundRun::new(expired, Box::new(move |success| finish.complete(success)));
        on_main(move || start_run(run));
    });
    // SAFETY: a nil queue lets iOS pick a background one; the handler only reads defaults,
    // submits and sends the run to the main queue.
    let registered: Bool = unsafe {
        msg_send![
            &scheduler,
            registerForTaskWithIdentifier: &*name,
            usingQueue: std::ptr::null_mut::<AnyObject>(),
            launchHandler: &*handler
        ]
    };
    if registered.as_bool() {
        Ok(())
    } else {
        Err(SystemError::Unavailable(
            "the refresh identifier is not in BGTaskSchedulerPermittedIdentifiers".into(),
        ))
    }
}

pub(super) fn schedule_background_refresh(
    app_id: &str,
    schedule: RefreshSchedule,
) -> Result<(), SystemError> {
    let identifier = refresh_identifier(app_id);
    let seconds = schedule.interval().as_secs_f64();
    submit(&identifier, seconds)?;
    NSUserDefaults::standardUserDefaults().setDouble_forKey(seconds, &interval_key(&identifier));
    Ok(())
}

pub(super) fn cancel_background_refresh(app_id: &str) -> Result<(), SystemError> {
    let identifier = refresh_identifier(app_id);
    NSUserDefaults::standardUserDefaults().removeObjectForKey(&interval_key(&identifier));
    let scheduler = scheduler()?;
    let name = NSString::from_str(&identifier);
    // SAFETY: `cancelTaskRequestWithIdentifier:` takes an NSString.
    unsafe {
        let _: () = msg_send![&scheduler, cancelTaskRequestWithIdentifier: &*name];
    }
    Ok(())
}
