//! What macOS and iOS report about power, the network and heat, as the shared state types:
//! decisions that need no Apple call, so their tests run on any host.

#![cfg_attr(not(any(target_os = "macos", target_os = "ios")), allow(dead_code))]

use crate::core::system::{NetworkState, Reachability, ThermalState};

/// `NSProcessInfoThermalState`'s values, from nominal to critical.
pub(crate) fn thermal_state(raw: isize) -> ThermalState {
    match raw {
        0 => ThermalState::Nominal,
        1 => ThermalState::Fair,
        2 => ThermalState::Serious,
        3 => ThermalState::Critical,
        _ => ThermalState::Unknown,
    }
}

/// `nw_path_status_t`: invalid, satisfied, unsatisfied, satisfiable.
pub(crate) const NW_PATH_SATISFIED: i32 = 1;
pub(crate) const NW_PATH_UNSATISFIED: i32 = 2;
pub(crate) const NW_PATH_SATISFIABLE: i32 = 3;

/// A path's status and flags as the shared network state. A satisfiable path (a VPN on demand)
/// needs a connection to come up, so it is not yet online.
pub(crate) fn network_state(status: i32, expensive: bool, constrained: bool) -> NetworkState {
    let reachability = match status {
        NW_PATH_SATISFIED => Reachability::Online,
        NW_PATH_UNSATISFIED => Reachability::Offline,
        NW_PATH_SATISFIABLE => Reachability::Limited,
        _ => Reachability::Unknown,
    };
    if reachability == Reachability::Unknown {
        return NetworkState::new(reachability, None, None);
    }
    NetworkState::new(reachability, Some(expensive), Some(constrained))
}

/// Whether `IOPSGetProvidingPowerSourceType`'s answer means the Mac runs on its battery.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn on_battery(source: &str) -> Option<bool> {
    match source {
        "Battery Power" => Some(true),
        "AC Power" | "UPS Power" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thermal_states_map_in_order() {
        assert_eq!(thermal_state(0), ThermalState::Nominal);
        assert_eq!(thermal_state(3), ThermalState::Critical);
        assert_eq!(thermal_state(4), ThermalState::Unknown);
        assert_eq!(thermal_state(-1), ThermalState::Unknown);
    }

    #[test]
    fn path_statuses_map_to_reachability() {
        assert_eq!(
            network_state(NW_PATH_SATISFIED, true, false),
            NetworkState::new(Reachability::Online, Some(true), Some(false))
        );
        assert_eq!(
            network_state(NW_PATH_UNSATISFIED, false, false).reachability,
            Reachability::Offline
        );
        assert_eq!(
            network_state(NW_PATH_SATISFIABLE, false, true).reachability,
            Reachability::Limited
        );
    }

    #[test]
    fn an_invalid_path_reports_nothing() {
        assert_eq!(network_state(0, true, true), NetworkState::default());
    }

    #[test]
    fn only_battery_power_is_on_battery() {
        assert_eq!(on_battery("Battery Power"), Some(true));
        assert_eq!(on_battery("AC Power"), Some(false));
        assert_eq!(on_battery("UPS Power"), Some(false));
        assert_eq!(on_battery(""), None);
    }
}
