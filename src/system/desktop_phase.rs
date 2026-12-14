//! The app's phase on Windows and Linux, which have no app-wide notion of one: read from the
//! app's windows as GPUI reports their focus and visibility. Each window is watched once it is
//! seen: at the start, whenever a watched window's focus or visibility changes (which a new
//! window taking focus causes) and when a window closes.

use std::collections::HashMap;

use gpui::{App, AppContext, Context, Entity, Subscription, WindowId};

use super::StateWatch;
use super::phase::PhaseUpdates;
use crate::core::system::{AppPhase, SystemError, desktop_phase};

struct Tracker {
    updates: PhaseUpdates,
    windows: HashMap<WindowId, [Subscription; 2]>,
    last: Option<AppPhase>,
    _closed: Option<Subscription>,
}

/// Starts watching; the first phase is sent once the current update ends, after any windows
/// opened in it.
pub(crate) fn watch(updates: PhaseUpdates, cx: &mut App) -> Result<StateWatch, SystemError> {
    let tracker = cx.new(|_| Tracker {
        updates,
        windows: HashMap::new(),
        last: None,
        _closed: None,
    });
    let closed = cx.on_window_closed({
        let tracker = tracker.downgrade();
        move |cx, id| {
            if let Some(tracker) = tracker.upgrade() {
                tracker.update(cx, |tracker, _| {
                    tracker.windows.remove(&id);
                });
                refresh_later(tracker, cx);
            }
        }
    });
    tracker.update(cx, |tracker, _| tracker._closed = Some(closed));
    refresh_later(tracker.clone(), cx);
    Ok(Box::new(tracker))
}

/// Reads every window once no window is borrowed by the update that asked.
fn refresh_later(tracker: Entity<Tracker>, cx: &mut App) {
    cx.defer(move |cx| refresh(&tracker, cx));
}

fn refresh(tracker: &Entity<Tracker>, cx: &mut App) {
    let mut seen = Vec::new();
    for handle in cx.windows() {
        let id = handle.window_id();
        let watched = tracker.read(cx).windows.contains_key(&id);
        let read = handle.update(cx, |_, window, cx| {
            if !watched {
                let subscriptions = tracker.update(cx, |_, cx: &mut Context<Tracker>| {
                    [
                        cx.observe_window_activation(window, |_, _, cx| {
                            refresh_later(cx.entity(), cx)
                        }),
                        cx.observe_window_visibility(window, |_, _, _, cx| {
                            refresh_later(cx.entity(), cx)
                        }),
                    ]
                });
                tracker.update(cx, |tracker, _| {
                    tracker.windows.insert(id, subscriptions);
                });
            }
            (window.is_window_active(), window.visibility().is_visible())
        });
        if let Ok(state) = read {
            seen.push(state);
        }
    }
    let phase = desktop_phase(seen);
    tracker.update(cx, |tracker, _| {
        if tracker.last != Some(phase) {
            tracker.last = Some(phase);
            let _ = tracker.updates.unbounded_send(phase);
        }
    });
}
