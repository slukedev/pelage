//! The system state from WinRT: `PowerManager` for Energy Saver and the power source,
//! `NetworkInformation` for the internet connection profile. Their change events arrive on the
//! thread pool, where the handlers read the new state and send it on; nothing polls. Windows has
//! no thermal state for apps.

use ::windows::Foundation::EventHandler;
use ::windows::Networking::Connectivity::{NetworkInformation, NetworkStatusChangedEventHandler};
use ::windows::System::Power::PowerManager;
use ::windows::core::IInspectable;
use gpui::App;

use crate::core::system::{StateUpdate, SystemError};
use crate::platform::windows::integration_rules::{ProfileReading, network_state, power_state};
use crate::system::{StateUpdates, StateWatch};

fn read_power() -> StateUpdate {
    StateUpdate::Power(power_state(
        PowerManager::EnergySaverStatus()
            .ok()
            .map(|status| status.0),
        PowerManager::PowerSupplyStatus()
            .ok()
            .map(|status| status.0),
        PowerManager::BatteryStatus().ok().map(|status| status.0),
    ))
}

fn read_network() -> StateUpdate {
    let profile = NetworkInformation::GetInternetConnectionProfile()
        .ok()
        .and_then(|profile| {
            let connectivity = profile.GetNetworkConnectivityLevel().ok()?.0;
            let cost = profile.GetConnectionCost().ok();
            Some(ProfileReading {
                connectivity,
                cost_type: cost
                    .as_ref()
                    .and_then(|cost| cost.NetworkCostType().ok())
                    .map(|t| t.0),
                roaming: cost
                    .as_ref()
                    .is_some_and(|cost| cost.Roaming().unwrap_or(false)),
                over_limit: cost
                    .as_ref()
                    .is_some_and(|cost| cost.OverDataLimit().unwrap_or(false)),
                background_restricted: cost
                    .as_ref()
                    .and_then(|cost| cost.BackgroundDataUsageRestricted().ok()),
            })
        });
    StateUpdate::Network(network_state(profile))
}

/// The event registrations; dropping them removes each handler.
struct Registrations {
    energy_saver: Option<i64>,
    power_supply: Option<i64>,
    battery: Option<i64>,
    network: Option<i64>,
}

impl Drop for Registrations {
    fn drop(&mut self) {
        if let Some(token) = self.energy_saver {
            let _ = PowerManager::RemoveEnergySaverStatusChanged(token);
        }
        if let Some(token) = self.power_supply {
            let _ = PowerManager::RemovePowerSupplyStatusChanged(token);
        }
        if let Some(token) = self.battery {
            let _ = PowerManager::RemoveBatteryStatusChanged(token);
        }
        if let Some(token) = self.network {
            let _ = NetworkInformation::RemoveNetworkStatusChanged(token);
        }
    }
}

fn power_handler(updates: &StateUpdates) -> EventHandler<IInspectable> {
    let updates = updates.clone();
    EventHandler::new(move |_, _| {
        let _ = updates.unbounded_send(read_power());
        Ok(())
    })
}

pub(super) fn watch(updates: StateUpdates, cx: &App) -> Result<StateWatch, SystemError> {
    let network_updates = updates.clone();
    let registrations = Registrations {
        energy_saver: PowerManager::EnergySaverStatusChanged(&power_handler(&updates)).ok(),
        power_supply: PowerManager::PowerSupplyStatusChanged(&power_handler(&updates)).ok(),
        battery: PowerManager::BatteryStatusChanged(&power_handler(&updates)).ok(),
        network: NetworkInformation::NetworkStatusChanged(&NetworkStatusChangedEventHandler::new(
            move |_| {
                let _ = network_updates.unbounded_send(read_network());
                Ok(())
            },
        ))
        .ok(),
    };
    // The first reading can take a moment (the connection profile asks the network list
    // service), so it is made off the UI thread.
    cx.background_executor()
        .spawn(async move {
            let _ = updates.unbounded_send(read_power());
            let _ = updates.unbounded_send(read_network());
        })
        .detach();
    Ok(Box::new(registrations))
}
