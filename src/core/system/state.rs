//! What the device is doing around the app: power, the network and heat. Platforms report
//! changes as they happen; nothing here polls.

/// The power source and the system's power saving.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
#[non_exhaustive]
pub struct PowerState {
    /// Whether the user or the system turned on power saving (Low Power Mode, Battery Saver,
    /// Energy Saver, the power-saver profile). `None` when the platform cannot say.
    pub low_power_mode: Option<bool>,
    /// Whether the device runs on battery rather than mains power. `None` when the platform
    /// cannot say.
    pub on_battery: Option<bool>,
}

/// Whether and how the app can reach the network.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
#[non_exhaustive]
pub struct NetworkState {
    pub reachability: Reachability,
    /// Whether data costs the user money or counts against a limit: a metered or cellular
    /// connection, a personal hotspot. `None` when the platform cannot say.
    pub expensive: Option<bool>,
    /// Whether the user asked apps to use less data (Low Data Mode, Data Saver). `None` when
    /// the platform cannot say.
    pub constrained: Option<bool>,
}

/// How far the network reaches.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
#[non_exhaustive]
pub enum Reachability {
    /// Not reported yet, or the platform cannot say.
    #[default]
    Unknown,
    /// No network.
    Offline,
    /// A network without a working route to the internet: a local network only, or a captive
    /// portal that wants a sign-in.
    Limited,
    /// The internet is reachable.
    Online,
}

/// How hot the device runs, which the system answers by slowing it down.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default, PartialOrd, Ord)]
#[non_exhaustive]
pub enum ThermalState {
    /// Not reported yet, or the platform cannot say.
    #[default]
    Unknown,
    Nominal,
    /// Slightly warm: defer background work.
    Fair,
    /// The system slows the app down: cut down on animation, effects and I/O.
    Serious,
    /// The system acts to cool down: do as little as possible.
    Critical,
}

/// The device's power, network and thermal state as last reported. A field the platform has
/// not reported yet holds its unknown value.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
#[non_exhaustive]
pub struct SystemState {
    pub power: PowerState,
    pub network: NetworkState,
    pub thermal: ThermalState,
}

/// A change a platform reports. Power and network changes may hold only what changed: a
/// `None` field leaves the last value as it was.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(crate) enum StateUpdate {
    Power(PowerState),
    Network(NetworkState),
    #[cfg_attr(any(target_os = "linux", target_os = "windows"), allow(dead_code))]
    Thermal(ThermalState),
}

impl SystemState {
    /// The state with `update` applied; `true` when anything changed.
    pub(crate) fn apply(&mut self, update: StateUpdate) -> bool {
        let before = *self;
        match update {
            StateUpdate::Power(power) => {
                merge(&mut self.power.low_power_mode, power.low_power_mode);
                merge(&mut self.power.on_battery, power.on_battery);
            }
            StateUpdate::Network(network) => {
                if network.reachability != Reachability::Unknown {
                    self.network.reachability = network.reachability;
                }
                merge(&mut self.network.expensive, network.expensive);
                merge(&mut self.network.constrained, network.constrained);
            }
            StateUpdate::Thermal(thermal) => {
                if thermal != ThermalState::Unknown {
                    self.thermal = thermal;
                }
            }
        }
        *self != before
    }
}

fn merge(field: &mut Option<bool>, update: Option<bool>) {
    if update.is_some() {
        *field = update;
    }
}

impl PowerState {
    pub(crate) fn new(low_power_mode: Option<bool>, on_battery: Option<bool>) -> Self {
        Self {
            low_power_mode,
            on_battery,
        }
    }
}

impl NetworkState {
    pub(crate) fn new(
        reachability: Reachability,
        expensive: Option<bool>,
        constrained: Option<bool>,
    ) -> Self {
        Self {
            reachability,
            expensive,
            constrained,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_starts_unknown() {
        let state = SystemState::default();
        assert_eq!(state.power.low_power_mode, None);
        assert_eq!(state.power.on_battery, None);
        assert_eq!(state.network.reachability, Reachability::Unknown);
        assert_eq!(state.thermal, ThermalState::Unknown);
    }

    #[test]
    fn a_partial_power_update_keeps_the_other_field() {
        let mut state = SystemState::default();
        assert!(state.apply(StateUpdate::Power(PowerState::new(Some(true), None))));
        assert!(state.apply(StateUpdate::Power(PowerState::new(None, Some(false)))));
        assert_eq!(state.power, PowerState::new(Some(true), Some(false)));
    }

    #[test]
    fn an_update_that_changes_nothing_says_so() {
        let mut state = SystemState::default();
        let online =
            StateUpdate::Network(NetworkState::new(Reachability::Online, Some(false), None));
        assert!(state.apply(online));
        assert!(!state.apply(online));
        assert!(!state.apply(StateUpdate::Thermal(ThermalState::Unknown)));
    }

    #[test]
    fn an_unknown_reachability_keeps_the_last_one() {
        let mut state = SystemState::default();
        state.apply(StateUpdate::Network(NetworkState::new(
            Reachability::Offline,
            None,
            None,
        )));
        assert!(state.apply(StateUpdate::Network(NetworkState::new(
            Reachability::Unknown,
            Some(true),
            None
        ))));
        assert_eq!(
            state.network,
            NetworkState::new(Reachability::Offline, Some(true), None)
        );
    }

    #[test]
    fn thermal_states_order_from_cool_to_hot() {
        assert!(ThermalState::Nominal < ThermalState::Fair);
        assert!(ThermalState::Serious < ThermalState::Critical);
    }
}
