//! The device's power, network and thermal state, as GPUI observes a global.

use std::any::Any;

use futures_channel::mpsc;
use futures_util::StreamExt;
use gpui::{App, Global, Subscription, Task};

use super::imp;
use crate::core::system::{NetworkState, StateUpdate, SystemState};

/// Where a platform reports changes. Sending never blocks and never calls into GPUI.
pub(crate) type StateUpdates = mpsc::UnboundedSender<StateUpdate>;

/// What a platform hands back to keep reporting; dropping it stops the reports.
pub(crate) type StateWatch = Box<dyn Any>;

struct Watched {
    state: SystemState,
    _watch: Option<StateWatch>,
    _updates: Task<()>,
}

impl Global for Watched {}

/// The device's power, network and thermal state as last reported. The first call starts
/// watching, and the platform reports the current state shortly after, so the first answer can
/// still be unknown; [`observe_system_state`] hears when it arrives. A platform that cannot
/// watch something leaves it unknown, and [`supports`](crate::system::supports) says which
/// with [`Capability::Power`](crate::system::Capability::Power),
/// [`Capability::Network`](crate::system::Capability::Network) and
/// [`Capability::Thermal`](crate::system::Capability::Thermal).
pub fn system_state(cx: &mut App) -> SystemState {
    start(cx);
    cx.global::<Watched>().state
}

/// Calls `on_change` on the UI thread with the new state each time the platform reports a
/// change, until the subscription is dropped. Nothing polls: each platform's own notifications
/// drive it (`NSProcessInfo` and `NWPathMonitor` on Apple platforms, `PowerManager` and
/// `NetworkInformation` on Windows, UPower and the NetworkMonitor and PowerProfileMonitor
/// portals on Linux, `ConnectivityManager` on Android).
pub fn observe_system_state(
    cx: &mut App,
    mut on_change: impl FnMut(SystemState, &mut App) + 'static,
) -> Subscription {
    start(cx);
    cx.observe_global::<Watched>(move |cx| {
        let state = cx.global::<Watched>().state;
        on_change(state, cx);
    })
}

/// Calls `on_change` on the UI thread with the network state each time it changes: when the
/// device comes online or goes offline, or the connection becomes metered or constrained. Power
/// and thermal changes do not call it. A sync client resumes on [`Reachability::Online`] here.
/// Every platform reports it ([`Capability::Network`](crate::system::Capability::Network)).
///
/// [`Reachability::Online`]: crate::system::Reachability::Online
pub fn observe_network(
    cx: &mut App,
    mut on_change: impl FnMut(NetworkState, &mut App) + 'static,
) -> Subscription {
    start(cx);
    let mut last = cx.global::<Watched>().state.network;
    cx.observe_global::<Watched>(move |cx| {
        let network = cx.global::<Watched>().state.network;
        if network != last {
            last = network;
            on_change(network, cx);
        }
    })
}

fn start(cx: &mut App) {
    if cx.has_global::<Watched>() {
        return;
    }
    let (sender, mut receiver) = mpsc::unbounded();
    let watch = match imp::watch_system_state(sender, cx) {
        Ok(watch) => Some(watch),
        Err(error) => {
            log::debug!("pelage::system: the system state is not watched: {error}");
            None
        }
    };
    let updates = cx.spawn(async move |cx| {
        while let Some(update) = receiver.next().await {
            cx.update(|cx| {
                let mut state = cx.global::<Watched>().state;
                if state.apply(update) {
                    cx.global_mut::<Watched>().state = state;
                }
            });
        }
    });
    cx.set_global(Watched {
        state: SystemState::default(),
        _watch: watch,
        _updates: updates,
    });
}
