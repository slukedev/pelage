//! Keeping work off the UI thread and dropping results that arrive too late.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui::{App, Task};

/// Latest wins: each [`Latest::begin`] makes every earlier [`Ticket`] stale.
#[derive(Clone, Default, Debug)]
pub struct Latest(Arc<AtomicU64>);

/// One generation of a [`Latest`]; it can be checked from any thread.
#[derive(Clone, Debug)]
pub struct Ticket {
    latest: Arc<AtomicU64>,
    generation: u64,
}

impl Latest {
    pub fn begin(&self) -> Ticket {
        Ticket {
            generation: self.0.fetch_add(1, Ordering::AcqRel) + 1,
            latest: self.0.clone(),
        }
    }

    /// Makes every ticket stale without starting new work.
    pub fn cancel(&self) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }
}

impl Ticket {
    pub fn is_current(&self) -> bool {
        self.latest.load(Ordering::Acquire) == self.generation
    }
}

/// Runs `work` on GPUI's background executor, then `apply` on the UI thread unless `latest` began
/// again meanwhile. Work that is already stale when its turn comes is skipped. Dropping the task
/// cancels it.
pub fn spawn_background<T: Send + 'static>(
    cx: &App,
    latest: &Latest,
    work: impl FnOnce() -> T + Send + 'static,
    apply: impl FnOnce(T, &mut App) + 'static,
) -> Task<()> {
    let ticket = latest.begin();
    let running = ticket.clone();
    let done = cx
        .background_executor()
        .spawn(async move { running.is_current().then(work) });
    cx.spawn(async move |cx| {
        if let Some(value) = done.await {
            if ticket.is_current() {
                cx.update(|cx| apply(value, cx));
            }
        }
    })
}

/// Runs only the last of a burst of calls, once `delay` has passed without another.
pub struct Debounce {
    delay: Duration,
    pending: RefCell<Option<Task<()>>>,
}

impl Debounce {
    pub fn new(delay: Duration) -> Self {
        Self {
            delay,
            pending: RefCell::new(None),
        }
    }

    pub fn call(&self, cx: &App, run: impl FnOnce(&mut App) + 'static) {
        debounce(&self.pending, self.delay, cx, run);
    }

    pub fn cancel(&self) {
        self.pending.borrow_mut().take();
    }
}

/// Schedules `run` after `delay`, replacing the call pending in `slot`. Dropping a pending task
/// cancels its timer, so a superseded call never wakes.
pub fn debounce(
    slot: &RefCell<Option<Task<()>>>,
    delay: Duration,
    cx: &App,
    run: impl FnOnce(&mut App) + 'static,
) {
    let timer = cx.background_executor().timer(delay);
    *slot.borrow_mut() = Some(cx.spawn(async move |cx| {
        timer.await;
        cx.update(run);
    }));
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    #[test]
    fn a_new_generation_makes_earlier_tickets_stale() {
        let latest = Latest::default();
        let first = latest.begin();
        assert!(first.is_current());
        let second = latest.begin();
        assert!(!first.is_current());
        assert!(second.is_current());
    }

    #[test]
    fn cancelling_stales_every_ticket() {
        let latest = Latest::default();
        let ticket = latest.begin();
        latest.cancel();
        assert!(!ticket.is_current());
    }

    #[test]
    fn a_ticket_can_be_checked_from_a_worker_thread() {
        let latest = Latest::default();
        let ticket = latest.begin();
        let worker = thread::spawn(move || ticket.is_current());
        assert!(worker.join().unwrap());
        let stale = latest.begin();
        latest.begin();
        assert!(!thread::spawn(move || stale.is_current()).join().unwrap());
    }

    #[test]
    fn clones_share_one_generation() {
        let latest = Latest::default();
        let other = latest.clone();
        let ticket = latest.begin();
        other.begin();
        assert!(!ticket.is_current());
    }
}
