//! The app's phase from `NSApplication`'s notifications, links opened through `NSWorkspace`,
//! and background refresh through `NSBackgroundActivityScheduler`.

use std::cell::RefCell;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use block2::RcBlock;
use gpui::{App, Task};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{
    NSApplication, NSApplicationDidBecomeActiveNotification,
    NSApplicationDidChangeOcclusionStateNotification, NSApplicationDidHideNotification,
    NSApplicationDidResignActiveNotification, NSApplicationDidUnhideNotification,
    NSApplicationOcclusionState, NSWorkspace,
};
use objc2_foundation::{
    NSBackgroundActivityCompletionHandler, NSBackgroundActivityResult,
    NSBackgroundActivityScheduler, NSNotification, NSNotificationCenter, NSOperationQueue,
    NSQualityOfService, NSString, NSURL,
};

use crate::core::system::{
    AppPhase, BackgroundRun, RefreshSchedule, SystemError, refresh_identifier, start_run,
};
use crate::platform::apple::app_services::background::on_main;
use crate::system::{PhaseUpdates, StateWatch};

fn current_phase(mtm: MainThreadMarker) -> AppPhase {
    let app = NSApplication::sharedApplication(mtm);
    if app.isActive() {
        AppPhase::Active
    } else if app.isHidden()
        || !app
            .occlusionState()
            .contains(NSApplicationOcclusionState::Visible)
    {
        AppPhase::Background
    } else {
        AppPhase::Inactive
    }
}

struct Observers(Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>);

impl Drop for Observers {
    fn drop(&mut self) {
        let center = NSNotificationCenter::defaultCenter();
        for observer in &self.0 {
            // SAFETY: each observer came from this center's addObserverForName.
            unsafe { center.removeObserver(AsRef::<AnyObject>::as_ref(&**observer)) };
        }
    }
}

pub(super) fn watch_app_phase(updates: PhaseUpdates) -> Result<StateWatch, SystemError> {
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| SystemError::Unavailable("the main thread".into()))?;
    let _ = updates.unbounded_send(current_phase(mtm));
    // SAFETY: the extern statics are constant notification names set by AppKit.
    let names = unsafe {
        [
            NSApplicationDidBecomeActiveNotification,
            NSApplicationDidResignActiveNotification,
            NSApplicationDidHideNotification,
            NSApplicationDidUnhideNotification,
            NSApplicationDidChangeOcclusionStateNotification,
        ]
    };
    let queue = NSOperationQueue::mainQueue();
    let observers = names
        .into_iter()
        .map(|name| {
            let updates = updates.clone();
            let block = RcBlock::new(move |_: NonNull<NSNotification>| {
                if let Some(mtm) = MainThreadMarker::new() {
                    let _ = updates.unbounded_send(current_phase(mtm));
                }
            });
            // SAFETY: no object filter; the main queue runs the block, which reads
            // NSApplication there and sends.
            unsafe {
                NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                    Some(name),
                    None,
                    Some(&queue),
                    &block,
                )
            }
        })
        .collect();
    Ok(Box::new(Observers(observers)))
}

pub(super) fn open_url(url: String, cx: &App) -> Task<Result<(), SystemError>> {
    cx.background_executor().spawn(async move {
        let url = NSURL::URLWithString(&NSString::from_str(&url))
            .ok_or(SystemError::InvalidInput("the link is not a URL"))?;
        // NSWorkspace is thread-safe, and LaunchServices can take a moment to answer.
        if NSWorkspace::sharedWorkspace().openURL(&url) {
            Ok(())
        } else {
            Err(SystemError::Failed("no app opened the link".into()))
        }
    })
}

/// The completion block AppKit handed a run, copied so it outlives the call it came with.
struct Completion(RcBlock<dyn Fn(NSBackgroundActivityResult)>);

// SAFETY: AppKit's completion block may be called from any thread, and this one is called once,
// by whichever thread finishes the run.
unsafe impl Send for Completion {}

impl Completion {
    fn finished(&self) {
        self.0.call((NSBackgroundActivityResult::Finished,));
    }
}

thread_local! {
    static SCHEDULER: RefCell<Option<Retained<NSBackgroundActivityScheduler>>> =
        const { RefCell::new(None) };
}

/// Each run reaches the handler through the main queue and finishes the activity, done or not:
/// AppKit's other answer, deferred, asks to run again soon, which a failed fetch should not.
pub(super) fn schedule_background_refresh(
    app_id: &str,
    schedule: RefreshSchedule,
) -> Result<(), SystemError> {
    MainThreadMarker::new().ok_or(SystemError::InvalidInput(
        "schedule the refresh on the main thread",
    ))?;
    let scheduler = NSBackgroundActivityScheduler::initWithIdentifier(
        NSBackgroundActivityScheduler::alloc(),
        &NSString::from_str(&refresh_identifier(app_id)),
    );
    let interval = schedule.interval().as_secs_f64();
    scheduler.setRepeats(true);
    scheduler.setInterval(interval);
    scheduler.setTolerance(interval / 4.0);
    scheduler.setQualityOfService(NSQualityOfService::Utility);
    let block = RcBlock::new(|completion: NSBackgroundActivityCompletionHandler| {
        // SAFETY: AppKit passes a live completion block for the call, or null.
        let Some(completion) = (unsafe { RcBlock::copy(completion) }).map(Completion) else {
            return;
        };
        let run = BackgroundRun::new(
            Arc::new(AtomicBool::new(false)),
            Box::new(move |_| completion.finished()),
        );
        on_main(move || start_run(run));
    });
    // SAFETY: the block captures nothing and only sends the run to the main queue, so it may
    // run on the scheduler's queue.
    unsafe { scheduler.scheduleWithBlock(&block) };
    SCHEDULER.with_borrow_mut(|current| {
        if let Some(earlier) = current.replace(scheduler) {
            earlier.invalidate();
        }
    });
    Ok(())
}

pub(super) fn cancel_background_refresh() -> Result<(), SystemError> {
    MainThreadMarker::new().ok_or(SystemError::InvalidInput(
        "cancel the refresh on the main thread",
    ))?;
    if let Some(scheduler) = SCHEDULER.with_borrow_mut(Option::take) {
        scheduler.invalidate();
    }
    Ok(())
}
