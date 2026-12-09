//! Where activations wait for the app. A platform hands them in from any thread, at any time,
//! even before the app has started; the app's handler gets them on the UI thread, in order,
//! once it subscribes. A platform callback only queues and wakes: the handler runs in a later
//! turn of the UI thread's executor, never inside the callback.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};

use futures_channel::mpsc::{UnboundedSender, unbounded};
use futures_util::StreamExt;
use gpui::{App, Subscription};

use super::activation::Activation;

/// The most activations kept while no handler listens; older ones are dropped first.
pub(crate) const PENDING_MAX: usize = 64;

struct Pending {
    activation: Activation,
    /// Bring the app's front window forward first: the platform did not (a second launch, a
    /// notification server).
    raise: bool,
}

struct Hub {
    pending: VecDeque<Pending>,
    /// Wakes the current handler's task; `None` while nobody listens.
    wake: Option<UnboundedSender<()>>,
    /// Which subscription is current, so an earlier one neither takes nor clears.
    generation: u64,
}

static HUB: Mutex<Hub> = Mutex::new(Hub {
    pending: VecDeque::new(),
    wake: None,
    generation: 0,
});

fn hub() -> MutexGuard<'static, Hub> {
    HUB.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Queues `activation` for the app's handler, from any thread.
pub(crate) fn deliver(activation: Activation, raise: bool) {
    let mut hub = hub();
    if hub.pending.len() == PENDING_MAX {
        hub.pending.pop_front();
        log::debug!("pelage::system: an activation was dropped; none listens");
    }
    hub.pending.push_back(Pending { activation, raise });
    if let Some(wake) = &hub.wake {
        // An error means the task ended; the activation waits for the next handler.
        let _ = wake.unbounded_send(());
    }
}

fn take(generation: u64) -> Vec<Pending> {
    let mut hub = hub();
    if hub.generation != generation {
        return Vec::new();
    }
    hub.pending.drain(..).collect()
}

/// Calls `handler` on the UI thread with every activation, those queued before included,
/// until the returned subscription drops. A later call replaces this one.
pub(crate) fn subscribe(
    cx: &mut App,
    mut handler: impl FnMut(Activation, &mut App) + 'static,
) -> Subscription {
    let (wake, mut woken) = unbounded::<()>();
    let generation = {
        let mut hub = hub();
        hub.generation += 1;
        hub.wake = Some(wake);
        hub.generation
    };
    // The task ends when its wake sender goes: dropped by the subscription, or replaced by a
    // later one. It is detached rather than owned by the subscription, as `detach` drops what
    // the subscription owns.
    cx.spawn(async move |cx| {
        loop {
            for pending in take(generation) {
                cx.update(|cx| {
                    if pending.raise {
                        bring_forward(cx);
                    }
                    handler(pending.activation, cx);
                });
            }
            if woken.next().await.is_none() {
                break;
            }
        }
    })
    .detach();
    Subscription::new(move || {
        let mut hub = hub();
        if hub.generation == generation {
            // A wake already sent still runs the task once: it must take nothing then.
            hub.generation += 1;
            hub.wake = None;
        }
    })
}

/// Activates the app's front window: the active one, else the top of the stack, else any.
pub(crate) fn bring_forward(cx: &mut App) {
    let front = cx
        .active_window()
        .or_else(|| cx.window_stack().and_then(|stack| stack.first().copied()))
        .or_else(|| cx.windows().first().copied());
    if let Some(window) = front {
        let _ = window.update(cx, |_, window, _| window.activate_window());
    }
}

/// Everything queued, whoever listens. For tests that check what a platform delivered.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn take_all() -> Vec<Activation> {
    hub()
        .pending
        .drain(..)
        .map(|pending| pending.activation)
        .collect()
}

#[cfg(test)]
pub(crate) fn pending_len() -> usize {
    hub().pending.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hub is one static; its tests run under this lock so they do not see each other.
    static SERIAL: Mutex<()> = Mutex::new(());

    #[test]
    fn activations_queue_in_order_and_the_oldest_go_past_the_limit() {
        let _serial = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
        let generation = hub().generation;
        take(generation);
        for _ in 0..PENDING_MAX + 3 {
            deliver(Activation::Reopen, false);
        }
        assert_eq!(pending_len(), PENDING_MAX);
        assert_eq!(take(generation).len(), PENDING_MAX);
        assert_eq!(pending_len(), 0);
    }

    #[test]
    fn an_earlier_subscription_takes_nothing() {
        let _serial = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
        let stale = {
            let mut hub = hub();
            hub.generation += 1;
            hub.generation - 1
        };
        deliver(Activation::Reopen, true);
        assert!(take(stale).is_empty());
        let current = hub().generation;
        let taken = take(current);
        assert_eq!(taken.len(), 1);
        assert!(taken[0].raise);
    }
}
