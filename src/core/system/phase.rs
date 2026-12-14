//! Whether the app is in front, visible behind another app, or out of sight.

/// Where the app stands with the user, reported as it changes through
/// [`observe_app_phase`](crate::system::observe_app_phase).
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
#[non_exhaustive]
pub enum AppPhase {
    /// In front and taking input: one of its windows is the active one.
    #[default]
    Active,
    /// Visible but not taking input: another app is in front, or a system sheet covers it.
    Inactive,
    /// Out of sight: hidden, minimized or covered on a desktop, in the background on a phone.
    /// A phone may suspend or end the app soon after; save what matters.
    Background,
}

impl AppPhase {
    /// Whether the app can be seen: active or inactive.
    pub fn is_visible(self) -> bool {
        self != Self::Background
    }
}

/// The phase of a desktop app from its windows, each `(active, visible)`: active when one is
/// active, inactive when one can be seen, else in the background (no windows at all included).
#[cfg_attr(not(any(target_os = "linux", target_os = "windows")), allow(dead_code))]
pub(crate) fn desktop_phase(windows: impl IntoIterator<Item = (bool, bool)>) -> AppPhase {
    let mut phase = AppPhase::Background;
    for (active, visible) in windows {
        if active {
            return AppPhase::Active;
        }
        if visible {
            phase = AppPhase::Inactive;
        }
    }
    phase
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_active_window_makes_the_app_active() {
        assert_eq!(
            desktop_phase([(false, true), (true, true)]),
            AppPhase::Active
        );
    }

    #[test]
    fn a_visible_window_without_focus_is_inactive() {
        assert_eq!(
            desktop_phase([(false, false), (false, true)]),
            AppPhase::Inactive
        );
    }

    #[test]
    fn hidden_windows_or_none_are_the_background() {
        assert_eq!(desktop_phase([(false, false)]), AppPhase::Background);
        assert_eq!(desktop_phase([]), AppPhase::Background);
    }

    #[test]
    fn only_the_background_is_out_of_sight() {
        assert!(AppPhase::Active.is_visible());
        assert!(AppPhase::Inactive.is_visible());
        assert!(!AppPhase::Background.is_visible());
    }
}
