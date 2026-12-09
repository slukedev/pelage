//! The clipboard, tray, taskbar progress and system state on Windows: the decisions that need no
//! Windows call, kept apart so their tests run on any host.

use crate::core::system::{NetworkState, PowerState, Reachability, TaskbarProgress};

/// `TBPF_NOPROGRESS`, `TBPF_INDETERMINATE`, `TBPF_NORMAL`, `TBPF_ERROR` and `TBPF_PAUSED`.
pub(crate) const TBPF_NOPROGRESS: i32 = 0;
pub(crate) const TBPF_INDETERMINATE: i32 = 0x1;
pub(crate) const TBPF_NORMAL: i32 = 0x2;
pub(crate) const TBPF_ERROR: i32 = 0x4;
pub(crate) const TBPF_PAUSED: i32 = 0x8;

/// The steps `SetProgressValue` divides the bar into.
pub(crate) const PROGRESS_STEPS: u64 = 10_000;

/// The taskbar state for `progress`, and how many of [`PROGRESS_STEPS`] are done when it has a
/// value.
pub(crate) fn taskbar_progress(progress: TaskbarProgress) -> (i32, Option<u64>) {
    let steps = |fraction: f64| (fraction.clamp(0.0, 1.0) * PROGRESS_STEPS as f64).round() as u64;
    match progress {
        TaskbarProgress::Indeterminate => (TBPF_INDETERMINATE, None),
        TaskbarProgress::Normal(fraction) => (TBPF_NORMAL, Some(steps(fraction))),
        TaskbarProgress::Paused(fraction) => (TBPF_PAUSED, Some(steps(fraction))),
        TaskbarProgress::Error(fraction) => (TBPF_ERROR, Some(steps(fraction))),
        _ => (TBPF_NOPROGRESS, None),
    }
}

/// `CF_HDROP` data: a `DROPFILES` header (offset 20, wide names) and the paths as UTF-16, each
/// ending in NUL, the list ending in a second NUL.
pub(crate) fn drop_files(paths: &[Vec<u16>]) -> Vec<u8> {
    const HEADER: u32 = 20;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&HEADER.to_le_bytes());
    bytes.extend_from_slice(&0i32.to_le_bytes());
    bytes.extend_from_slice(&0i32.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(&1u32.to_le_bytes());
    for path in paths {
        for unit in path.iter().chain(&[0]) {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
    }
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes
}

/// `text` as `CF_UNICODETEXT` wants it: UTF-16 ending in NUL.
pub(crate) fn unicode_text(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// `text` as UTF-16 in a NUL-terminated buffer of `N` units, such as `NOTIFYICONDATAW.szTip`:
/// cut to `N - 1` units without splitting a surrogate pair, then padded with NULs.
pub(crate) fn fixed_wide<const N: usize>(text: &str) -> [u16; N] {
    let mut out = [0u16; N];
    let mut used = 0;
    for ch in text.chars() {
        let mut buffer = [0u16; 2];
        let encoded = ch.encode_utf16(&mut buffer);
        if used + encoded.len() > N - 1 {
            break;
        }
        out[used..used + encoded.len()].copy_from_slice(encoded);
        used += encoded.len();
    }
    out
}

/// A menu title for `AppendMenuW`: `&` marks an access key there, so a literal one is doubled.
pub(crate) fn menu_title(title: &str) -> Vec<u16> {
    title.replace('&', "&&").encode_utf16().chain([0]).collect()
}

/// Straight RGBA bytes as the straight-alpha `0xAARRGGBB` words an icon's colour bitmap holds.
pub(crate) fn icon_words(rgba: &[u8]) -> Vec<u32> {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .map(|&[r, g, b, a]| u32::from_be_bytes([a, r, g, b]))
        .collect()
}

/// `EnergySaverStatus`, `PowerSupplyStatus` and `BatteryStatus` values.
pub(crate) const ENERGY_SAVER_ON: i32 = 2;
#[cfg(test)]
pub(crate) const ENERGY_SAVER_DISABLED: i32 = 0;
pub(crate) const POWER_SUPPLY_NOT_PRESENT: i32 = 0;
pub(crate) const BATTERY_NOT_PRESENT: i32 = 0;

/// The power state from `PowerManager`'s three statuses; `None` for each one Windows did not
/// answer. A PC without a battery reports Energy Saver as disabled, which is not low power.
pub(crate) fn power_state(
    energy_saver: Option<i32>,
    power_supply: Option<i32>,
    battery: Option<i32>,
) -> PowerState {
    let on_battery = match (power_supply, battery) {
        (_, Some(BATTERY_NOT_PRESENT)) => Some(false),
        (Some(supply), Some(_)) => Some(supply == POWER_SUPPLY_NOT_PRESENT),
        _ => None,
    };
    PowerState::new(
        energy_saver.map(|status| status == ENERGY_SAVER_ON),
        on_battery,
    )
}

/// `NetworkConnectivityLevel` and `NetworkCostType` values.
pub(crate) const CONNECTIVITY_LOCAL: i32 = 1;
pub(crate) const CONNECTIVITY_CONSTRAINED: i32 = 2;
pub(crate) const CONNECTIVITY_INTERNET: i32 = 3;
pub(crate) const COST_FIXED: i32 = 2;
pub(crate) const COST_VARIABLE: i32 = 3;

/// What the internet connection profile says; `None` for no profile, which means offline.
pub(crate) struct ProfileReading {
    pub(crate) connectivity: i32,
    pub(crate) cost_type: Option<i32>,
    pub(crate) roaming: bool,
    pub(crate) over_limit: bool,
    pub(crate) background_restricted: Option<bool>,
}

pub(crate) fn network_state(profile: Option<ProfileReading>) -> NetworkState {
    let Some(profile) = profile else {
        return NetworkState::new(Reachability::Offline, None, None);
    };
    let reachability = match profile.connectivity {
        CONNECTIVITY_INTERNET => Reachability::Online,
        CONNECTIVITY_LOCAL | CONNECTIVITY_CONSTRAINED => Reachability::Limited,
        _ => Reachability::Offline,
    };
    let expensive = profile.cost_type.map(|cost| {
        matches!(cost, COST_FIXED | COST_VARIABLE) || profile.roaming || profile.over_limit
    });
    NetworkState::new(reachability, expensive, profile.background_restricted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_maps_to_taskbar_states_and_steps() {
        assert_eq!(
            taskbar_progress(TaskbarProgress::Hidden),
            (TBPF_NOPROGRESS, None)
        );
        assert_eq!(
            taskbar_progress(TaskbarProgress::Indeterminate),
            (TBPF_INDETERMINATE, None)
        );
        assert_eq!(
            taskbar_progress(TaskbarProgress::Normal(0.5)),
            (TBPF_NORMAL, Some(5_000))
        );
        assert_eq!(
            taskbar_progress(TaskbarProgress::Paused(1.0)),
            (TBPF_PAUSED, Some(PROGRESS_STEPS))
        );
        assert_eq!(
            taskbar_progress(TaskbarProgress::Error(0.00004)),
            (TBPF_ERROR, Some(0))
        );
    }

    #[test]
    fn drop_files_is_a_header_then_double_nul_terminated_wide_paths() {
        let bytes = drop_files(&[
            vec![u16::from(b'C'), u16::from(b':')],
            vec![u16::from(b'D')],
        ]);
        assert_eq!(&bytes[..4], &20u32.to_le_bytes());
        assert_eq!(&bytes[16..20], &1u32.to_le_bytes());
        let units: Vec<u16> = bytes[20..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair))
            .collect();
        assert_eq!(units, [b'C' as u16, b':' as u16, 0, b'D' as u16, 0, 0]);
    }

    #[test]
    fn unicode_text_ends_in_nul() {
        assert_eq!(unicode_text("é"), [0xe9, 0]);
    }

    #[test]
    fn a_tooltip_is_cut_without_splitting_a_surrogate_pair() {
        let tip: [u16; 4] = fixed_wide("ab\u{1F600}");
        assert_eq!(tip, [b'a' as u16, b'b' as u16, 0, 0]);
        let fits: [u16; 5] = fixed_wide("ab\u{1F600}c");
        assert_eq!(&fits[..4], [b'a' as u16, b'b' as u16, 0xd83d, 0xde00]);
        assert_eq!(fits[4], 0);
    }

    #[test]
    fn ampersands_are_not_access_keys() {
        assert_eq!(
            String::from_utf16_lossy(&menu_title("Save & Quit")),
            "Save && Quit\0"
        );
    }

    #[test]
    fn icon_pixels_are_straight_argb_words() {
        assert_eq!(
            icon_words(&[255, 128, 0, 255, 1, 2, 3, 0]),
            [0xFFFF_8000, 0x0001_0203]
        );
    }

    #[test]
    fn a_pc_without_a_battery_is_never_on_battery() {
        assert_eq!(
            power_state(
                Some(ENERGY_SAVER_DISABLED),
                Some(2),
                Some(BATTERY_NOT_PRESENT)
            ),
            PowerState::new(Some(false), Some(false))
        );
    }

    #[test]
    fn no_power_supply_with_a_battery_is_on_battery() {
        assert_eq!(
            power_state(
                Some(ENERGY_SAVER_ON),
                Some(POWER_SUPPLY_NOT_PRESENT),
                Some(1)
            ),
            PowerState::new(Some(true), Some(true))
        );
        assert_eq!(
            power_state(None, Some(2), Some(3)),
            PowerState::new(None, Some(false))
        );
        assert_eq!(power_state(None, None, None), PowerState::default());
    }

    #[test]
    fn no_internet_profile_is_offline() {
        assert_eq!(
            network_state(None),
            NetworkState::new(Reachability::Offline, None, None)
        );
    }

    #[test]
    fn a_metered_or_roaming_profile_is_expensive() {
        let profile = |connectivity, cost_type, roaming| ProfileReading {
            connectivity,
            cost_type,
            roaming,
            over_limit: false,
            background_restricted: Some(false),
        };
        assert_eq!(
            network_state(Some(profile(CONNECTIVITY_INTERNET, Some(1), false))),
            NetworkState::new(Reachability::Online, Some(false), Some(false))
        );
        assert_eq!(
            network_state(Some(profile(
                CONNECTIVITY_INTERNET,
                Some(COST_VARIABLE),
                false
            ))),
            NetworkState::new(Reachability::Online, Some(true), Some(false))
        );
        assert_eq!(
            network_state(Some(profile(CONNECTIVITY_CONSTRAINED, Some(1), true))),
            NetworkState::new(Reachability::Limited, Some(true), Some(false))
        );
        assert_eq!(
            network_state(Some(profile(CONNECTIVITY_INTERNET, None, false))),
            NetworkState::new(Reachability::Online, None, Some(false))
        );
    }
}
