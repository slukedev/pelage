//! The system state from the session and system buses: the NetworkMonitor portal for the
//! network, the PowerProfileMonitor portal for power saving and UPower's `OnBattery` for the
//! power source. Each is read once and again on its change signal; none is polled. A service
//! that is missing leaves its part unknown. Linux has no thermal state to report.

use ashpd::desktop::network_monitor::{Connectivity, NetworkMonitor, NetworkStatus};
use ashpd::desktop::power_profile_monitor::PowerProfileMonitor;
use ashpd::zbus::{self, fdo};
use std::pin::Pin;

use futures_util::future::ready;
use futures_util::{Stream, StreamExt, stream};
use gpui::{App, BackgroundExecutor, Task};

use super::bus;
use crate::core::system::{NetworkState, PowerState, Reachability, StateUpdate, SystemError};
use crate::system::{StateUpdates, StateWatch};

const POWER_PROFILE_INTERFACE: &str = "org.freedesktop.portal.PowerProfileMonitor";
const UPOWER: &str = "org.freedesktop.UPower";
const UPOWER_PATH: &str = "/org/freedesktop/UPower";

/// The tasks that listen; dropping them stops the reports.
struct Watching(#[allow(dead_code)] Vec<Task<()>>);

pub(super) fn watch(updates: StateUpdates, cx: &App) -> Result<StateWatch, SystemError> {
    if !bus::session_bus_configured() {
        return Err(SystemError::Unavailable("a D-Bus session bus".into()));
    }
    let executor = cx.background_executor();
    Ok(Box::new(Watching(vec![
        spawn(
            executor,
            "the NetworkMonitor portal",
            network(updates.clone()),
        ),
        spawn(
            executor,
            "the PowerProfileMonitor portal",
            power_saver(updates.clone()),
        ),
        spawn(executor, "UPower", on_battery(updates)),
    ])))
}

fn spawn(
    executor: &BackgroundExecutor,
    what: &'static str,
    watch: impl std::future::Future<Output = Result<(), SystemError>> + Send + 'static,
) -> Task<()> {
    executor.spawn(async move {
        if let Err(error) = watch.await {
            log::debug!("pelage::system: {what} is not watched: {error}");
        }
    })
}

/// How far a NetworkMonitor status reaches.
pub(super) fn reachability(available: bool, connectivity: Option<Connectivity>) -> Reachability {
    match (available, connectivity) {
        (false, _) => Reachability::Offline,
        (true, Some(Connectivity::FullNetwork)) => Reachability::Online,
        (true, Some(Connectivity::Local | Connectivity::Limited | Connectivity::CaptivePortal)) => {
            Reachability::Limited
        }
        (true, None) => Reachability::Online,
    }
}

fn network_state(status: &NetworkStatus) -> NetworkState {
    NetworkState::new(
        reachability(status.is_available(), Some(status.connectivity())),
        Some(status.is_metered()),
        None,
    )
}

async fn network(updates: StateUpdates) -> Result<(), SystemError> {
    let connection = bus::session().await?;
    let monitor = NetworkMonitor::with_connection(connection)
        .await
        .map_err(|_| SystemError::Unavailable("the NetworkMonitor portal".into()))?;
    let mut changed = monitor
        .receive_changed()
        .await
        .map_err(|_| SystemError::Unavailable("the NetworkMonitor portal".into()))?;
    loop {
        if let Ok(status) = monitor.status().await {
            let _ = updates.unbounded_send(StateUpdate::Network(network_state(&status)));
        }
        if changed.next().await.is_none() {
            return Ok(());
        }
    }
}

/// Yields once now, then each time `PropertiesChanged` names `interface` on the object
/// `properties` speaks for.
async fn changes_of<'a>(
    properties: &fdo::PropertiesProxy<'a>,
    interface: &'static str,
) -> Result<Pin<Box<dyn Stream<Item = ()> + Send + 'a>>, SystemError> {
    let changes = properties
        .receive_properties_changed()
        .await
        .map_err(|error| bus::bus_error(&error, interface))?;
    let matching = changes.filter_map(move |change| {
        let matches = change
            .args()
            .is_ok_and(|args| args.interface_name().as_str() == interface);
        ready(matches.then_some(()))
    });
    Ok(Box::pin(stream::once(ready(())).chain(matching)))
}

async fn power_saver(updates: StateUpdates) -> Result<(), SystemError> {
    let connection = bus::session().await?;
    let monitor = PowerProfileMonitor::with_connection(connection.clone())
        .await
        .map_err(|_| SystemError::Unavailable("the PowerProfileMonitor portal".into()))?;
    let properties = properties(&connection, bus::PORTAL_DESTINATION, bus::PORTAL_PATH).await?;
    let mut changes = changes_of(&properties, POWER_PROFILE_INTERFACE).await?;
    while changes.next().await.is_some() {
        if let Ok(enabled) = monitor.is_enabled().await {
            let power = PowerState::new(Some(enabled), None);
            let _ = updates.unbounded_send(StateUpdate::Power(power));
        }
    }
    Ok(())
}

async fn on_battery(updates: StateUpdates) -> Result<(), SystemError> {
    let connection = zbus::connection::Builder::system()
        .map_err(|error| bus::bus_error(&error, "the system bus"))?
        .method_timeout(bus::CALL_TIMEOUT)
        .build()
        .await
        .map_err(|_| SystemError::Unavailable("the system bus".into()))?;
    let upower = zbus::Proxy::new(&connection, UPOWER, UPOWER_PATH, UPOWER)
        .await
        .map_err(|error| bus::bus_error(&error, "UPower"))?;
    let properties = properties(&connection, UPOWER, UPOWER_PATH).await?;
    let mut changes = changes_of(&properties, UPOWER).await?;
    while changes.next().await.is_some() {
        if let Ok(on_battery) = upower.get_property::<bool>("OnBattery").await {
            let power = PowerState::new(None, Some(on_battery));
            let _ = updates.unbounded_send(StateUpdate::Power(power));
        }
    }
    Ok(())
}

async fn properties<'a>(
    connection: &zbus::Connection,
    destination: &'a str,
    path: &'a str,
) -> Result<fdo::PropertiesProxy<'a>, SystemError> {
    let failed = |error: zbus::Error| bus::bus_error(&error, destination);
    fdo::PropertiesProxy::builder(connection)
        .destination(destination)
        .map_err(failed)?
        .path(path)
        .map_err(failed)?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
        .map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_network_is_offline_whatever_the_connectivity() {
        assert_eq!(
            reachability(false, Some(Connectivity::FullNetwork)),
            Reachability::Offline
        );
    }

    #[test]
    fn only_a_full_network_is_online() {
        assert_eq!(
            reachability(true, Some(Connectivity::FullNetwork)),
            Reachability::Online
        );
        for connectivity in [
            Connectivity::Local,
            Connectivity::Limited,
            Connectivity::CaptivePortal,
        ] {
            assert_eq!(
                reachability(true, Some(connectivity)),
                Reachability::Limited
            );
        }
    }
}
