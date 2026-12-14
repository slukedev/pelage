//! Whether the app is active, inactive or in the background, as GPUI observes a global.

use futures_channel::mpsc;
use futures_util::StreamExt;
use gpui::{App, Global, Subscription, Task};

use super::{StateWatch, imp};
use crate::core::system::AppPhase;

/// Where a platform reports the app's phase. Sending never blocks and never calls into GPUI.
pub(crate) type PhaseUpdates = mpsc::UnboundedSender<AppPhase>;

struct Watched {
    phase: AppPhase,
    _watch: Option<StateWatch>,
    _updates: Task<()>,
}

impl Global for Watched {}

/// The app's phase as last reported. The first call starts watching; until the platform has
/// reported, the app counts as [`AppPhase::Active`], which it is when it has just launched.
pub fn app_phase(cx: &mut App) -> AppPhase {
    start(cx);
    cx.global::<Watched>().phase
}

/// Calls `on_change` on the UI thread with the new phase each time it changes, until the
/// subscription is dropped: sync when the app comes back to the front, pause work once it is in
/// the background. Nothing polls.
///
/// - macOS: `NSApplication`'s active, hidden and occlusion notifications.
/// - iOS: the scene's `sceneDidBecomeActive`, `sceneWillResignActive` and
///   `sceneDidEnterBackground`.
/// - Android: the activity's `onResume`, `onPause` and `onStop`.
/// - Windows and Linux: the app's windows as GPUI sees them: active when one has focus,
///   inactive when one can be seen, else in the background (every window minimized, hidden or,
///   where the system says so, covered).
pub fn observe_app_phase(
    cx: &mut App,
    mut on_change: impl FnMut(AppPhase, &mut App) + 'static,
) -> Subscription {
    start(cx);
    cx.observe_global::<Watched>(move |cx| {
        let phase = cx.global::<Watched>().phase;
        on_change(phase, cx);
    })
}

fn start(cx: &mut App) {
    if cx.has_global::<Watched>() {
        return;
    }
    let (sender, mut receiver) = mpsc::unbounded();
    let updates = cx.spawn(async move |cx| {
        while let Some(phase) = receiver.next().await {
            cx.update(|cx| {
                if cx.global::<Watched>().phase != phase {
                    cx.global_mut::<Watched>().phase = phase;
                }
            });
        }
    });
    cx.set_global(Watched {
        phase: AppPhase::Active,
        _watch: None,
        _updates: updates,
    });
    match imp::watch_app_phase(sender, cx) {
        Ok(watch) => cx.global_mut::<Watched>()._watch = Some(watch),
        Err(error) => log::debug!("pelage::system: the app's phase is not watched: {error}"),
    }
}
