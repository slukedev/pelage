//! The iOS realizer's decisions that need no UIKit, kept apart so their tests run on any host.

#![cfg_attr(not(target_os = "ios"), allow(dead_code))]

use crate::controls::button::ButtonBezel;
use crate::core::haptics::Haptic;
use crate::core::theme::SystemColor;
use crate::core::value::{CheckState, ControlSize};

/// The `UIButton.Configuration` a button is drawn with.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum ButtonStyle {
    Plain,
    Tinted,
    Glass,
    ProminentGlass,
}

/// Glass is for buttons floating over content: a glass bezel stays glass, prominent when it is
/// the default. Inside a page a button is a tinted capsule; inside a form row it is plain tinted
/// text, as Settings draws a row's action, and so are bar and accessory bezels. A
/// push-on-push-off button that is on is tinted wherever it is.
pub fn button_style(
    bezel: ButtonBezel,
    default_button: bool,
    on: Option<bool>,
    in_form: bool,
) -> ButtonStyle {
    use ButtonBezel as B;
    match bezel {
        B::Glass if default_button => ButtonStyle::ProminentGlass,
        B::Glass => ButtonStyle::Glass,
        _ if on == Some(true) => ButtonStyle::Tinted,
        B::Toolbar | B::AccessoryBar | B::AccessoryBarAction | B::Disclosure | B::HelpButton => {
            ButtonStyle::Plain
        }
        _ if in_form => ButtonStyle::Plain,
        B::Badge
        | B::Automatic
        | B::Push
        | B::FlexiblePush
        | B::SmallSquare
        | B::Circular
        | B::PushDisclosure => ButtonStyle::Tinted,
    }
}

/// A plain button has no background to grow, so its frame takes the full touch height; a
/// bordered one keeps the height UIKit draws, as a taller capsule would read as a larger button.
pub fn touch_height(style: ButtonStyle, size: ControlSize) -> f32 {
    match style {
        ButtonStyle::Plain => min_touch_height(size),
        _ => 0.,
    }
}

/// `UIButton.Configuration.Size`: iOS has four, so the two largest share one.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum ButtonSize {
    Mini,
    Small,
    Medium,
    Large,
}

impl From<ControlSize> for ButtonSize {
    fn from(size: ControlSize) -> Self {
        match size {
            ControlSize::Mini => Self::Mini,
            ControlSize::Small => Self::Small,
            ControlSize::Regular => Self::Medium,
            ControlSize::Large | ControlSize::ExtraLarge => Self::Large,
        }
    }
}

/// The height a control's touch area is given at least: 44 pt, the HIG's default, and 28 pt,
/// its minimum, for the two compact sizes an app picks on purpose.
pub fn min_touch_height(size: ControlSize) -> f32 {
    match size {
        ControlSize::Mini | ControlSize::Small => 28.,
        ControlSize::Regular | ControlSize::Large | ControlSize::ExtraLarge => 44.,
    }
}

/// The Dynamic Type style a control's text follows, so it scales with the user's text size.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum TextStyle {
    Footnote,
    Subheadline,
    Body,
    Title3,
    Title2,
}

impl TextStyle {
    /// The point size at the default text size, Large, that Dynamic Type scales from.
    pub fn base_size(self) -> f32 {
        match self {
            Self::Footnote => 13.,
            Self::Subheadline => 15.,
            Self::Body => 17.,
            Self::Title3 => 20.,
            Self::Title2 => 22.,
        }
    }

    /// The style a fixed point size scales with: the nearest at the default text size.
    pub fn nearest(size: f32) -> Self {
        [
            Self::Footnote,
            Self::Subheadline,
            Self::Body,
            Self::Title3,
            Self::Title2,
        ]
        .into_iter()
        .min_by(|a, b| {
            (a.base_size() - size)
                .abs()
                .total_cmp(&(b.base_size() - size).abs())
        })
        .unwrap_or(Self::Body)
    }
}

impl From<ControlSize> for TextStyle {
    fn from(size: ControlSize) -> Self {
        match size {
            ControlSize::Mini => Self::Footnote,
            ControlSize::Small => Self::Subheadline,
            ControlSize::Regular => Self::Body,
            ControlSize::Large => Self::Title3,
            ControlSize::ExtraLarge => Self::Title2,
        }
    }
}

/// How a checkbox is drawn. iOS has none: a form row's on-off setting is a switch, as in
/// Settings; elsewhere, and for the mixed state a switch cannot show, a checkmark circle that
/// toggles, as Reminders draws a task.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum CheckFace {
    Switch,
    Checkmark,
}

pub fn check_face(in_form: bool, state: CheckState) -> CheckFace {
    if in_form && state != CheckState::Mixed {
        CheckFace::Switch
    } else {
        CheckFace::Checkmark
    }
}

pub fn check_symbol(state: CheckState) -> &'static str {
    match state {
        CheckState::On => "checkmark.circle.fill",
        CheckState::Off => "circle",
        CheckState::Mixed => "minus.circle.fill",
    }
}

/// Which prepared `UIFeedbackGenerator` plays a haptic.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum Generator {
    Selection,
    /// `UIImpactFeedbackStyle`: light, medium, heavy.
    Impact(u8),
    /// `UINotificationFeedbackType`: success, warning, error.
    Notification(u8),
}

impl From<Haptic> for Generator {
    fn from(haptic: Haptic) -> Self {
        match haptic {
            Haptic::Selection => Self::Selection,
            Haptic::Light => Self::Impact(0),
            Haptic::Medium => Self::Impact(1),
            Haptic::Heavy => Self::Impact(2),
            Haptic::Success => Self::Notification(0),
            Haptic::Warning => Self::Notification(1),
            Haptic::Error => Self::Notification(2),
        }
    }
}

/// A level's bar colour: green, then yellow past the warning value and red past the critical
/// one. A critical value below the warning one marks low values as the bad ones, as a battery's.
pub fn level_tint(value: f64, warning: Option<f64>, critical: Option<f64>) -> SystemColor {
    if let (Some(warning), Some(critical)) = (warning, critical) {
        if critical < warning {
            return if value <= critical {
                SystemColor::SystemRed
            } else if value <= warning {
                SystemColor::SystemYellow
            } else {
                SystemColor::SystemGreen
            };
        }
    }
    if critical.is_some_and(|critical| value >= critical) {
        SystemColor::SystemRed
    } else if warning.is_some_and(|warning| value >= warning) {
        SystemColor::SystemYellow
    } else {
        SystemColor::SystemGreen
    }
}

/// Where a slider at `value` comes to rest with `ticks` stops between `min` and `max`.
pub fn snap(value: f64, min: f64, max: f64, ticks: usize) -> f64 {
    if ticks < 2 || max <= min {
        return value.clamp(min.min(max), max.max(min));
    }
    let step = (max - min) / (ticks - 1) as f64;
    (min + ((value - min) / step).round() * step).clamp(min, max)
}

/// The UIKit colour a system colour resolves through, for names AppKit has and UIKit lacks.
#[derive(Copy, Clone, PartialEq, Debug)]
pub enum UiColor {
    Label,
    SecondaryLabel,
    TertiaryLabel,
    QuaternaryLabel,
    Placeholder,
    Background,
    GroupedBackground,
    SecondaryGroupedBackground,
    SecondaryBackground,
    Separator,
    OpaqueSeparator,
    Link,
    /// The app's tint, at this opacity.
    Tint(f32),
    White,
    Black,
    Fill,
    SecondaryFill,
    TertiaryFill,
    QuaternaryFill,
    Red,
    Orange,
    Yellow,
    Green,
    Mint,
    Teal,
    Cyan,
    Blue,
    Indigo,
    Purple,
    Pink,
    Brown,
    Gray,
}

/// The window is a grouped background, as Settings' is: the shared builders are form-first.
pub fn ui_color(color: SystemColor) -> UiColor {
    use SystemColor as S;
    match color {
        S::Label | S::Text | S::ControlText | S::SelectedText | S::SelectedControlText => {
            UiColor::Label
        }
        S::SecondaryLabel | S::HeaderText => UiColor::SecondaryLabel,
        S::TertiaryLabel | S::DisabledControlText => UiColor::TertiaryLabel,
        S::QuaternaryLabel | S::QuinaryLabel => UiColor::QuaternaryLabel,
        S::PlaceholderText => UiColor::Placeholder,
        S::TextBackground => UiColor::Background,
        S::WindowBackground | S::UnderPageBackground => UiColor::GroupedBackground,
        S::ControlBackground => UiColor::SecondaryGroupedBackground,
        S::Control => UiColor::SecondaryBackground,
        S::Separator => UiColor::Separator,
        S::Grid => UiColor::OpaqueSeparator,
        S::Link => UiColor::Link,
        S::ControlAccent
        | S::KeyboardFocusIndicator
        | S::TextInsertionPoint
        | S::SelectedContentBackground => UiColor::Tint(1.),
        S::SelectedTextBackground | S::SelectedControl => UiColor::Tint(0.2),
        S::UnemphasizedSelectedTextBackground | S::UnemphasizedSelectedContentBackground => {
            UiColor::TertiaryFill
        }
        S::AlternateSelectedControlText => UiColor::White,
        S::Shadow => UiColor::Black,
        S::FindHighlight | S::SystemYellow => UiColor::Yellow,
        S::SystemFill => UiColor::Fill,
        S::SecondarySystemFill => UiColor::SecondaryFill,
        S::TertiarySystemFill => UiColor::TertiaryFill,
        S::QuaternarySystemFill | S::QuinarySystemFill => UiColor::QuaternaryFill,
        S::SystemRed => UiColor::Red,
        S::SystemOrange => UiColor::Orange,
        S::SystemGreen => UiColor::Green,
        S::SystemMint => UiColor::Mint,
        S::SystemTeal => UiColor::Teal,
        S::SystemCyan => UiColor::Cyan,
        S::SystemBlue => UiColor::Blue,
        S::SystemIndigo => UiColor::Indigo,
        S::SystemPurple => UiColor::Purple,
        S::SystemPink => UiColor::Pink,
        S::SystemBrown => UiColor::Brown,
        S::SystemGray => UiColor::Gray,
    }
}

/// Where a pull to refresh stands between UIKit's spinner and the app's `refreshing` flag.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum Pull {
    /// The app's flag alone decides.
    #[default]
    Idle,
    /// A person pulled; the app's handler has not run yet, so its flag still reads false.
    Pulled,
    /// The handler ran: from the next frame on, the flag is the app's answer.
    Answered,
}

/// Whether the refresh spinner shows this frame, and where the pull stands after it. A pull keeps
/// the spinner going until the app has had its turn, so the frame between the pull and the
/// handler does not stop it; after that the app's flag decides, so a handler that never sets
/// `refreshing` stops it on the next frame rather than leaving it spinning.
pub fn refresh_spins(pull: Pull, refreshing: bool) -> (bool, Pull) {
    match (pull, refreshing) {
        (_, true) => (true, Pull::Idle),
        (Pull::Pulled, false) => (true, Pull::Pulled),
        (Pull::Idle | Pull::Answered, false) => (false, Pull::Idle),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glass_stays_glass_and_is_prominent_only_as_the_default() {
        assert_eq!(
            button_style(ButtonBezel::Glass, true, None, false),
            ButtonStyle::ProminentGlass
        );
        assert_eq!(
            button_style(ButtonBezel::Glass, false, Some(true), false),
            ButtonStyle::Glass
        );
    }

    #[test]
    fn an_in_page_button_is_a_tinted_capsule_never_gray_or_glass() {
        for bezel in [
            ButtonBezel::Automatic,
            ButtonBezel::Push,
            ButtonBezel::Circular,
        ] {
            for default_button in [false, true] {
                assert_eq!(
                    button_style(bezel, default_button, None, false),
                    ButtonStyle::Tinted,
                    "{bezel:?} default {default_button}"
                );
            }
        }
    }

    #[test]
    fn a_toggled_button_is_tinted_only_while_on() {
        assert_eq!(
            button_style(ButtonBezel::Toolbar, false, Some(true), false),
            ButtonStyle::Tinted
        );
        assert_eq!(
            button_style(ButtonBezel::Toolbar, false, Some(false), false),
            ButtonStyle::Plain
        );
        assert_eq!(
            button_style(ButtonBezel::Automatic, false, Some(true), true),
            ButtonStyle::Tinted
        );
    }

    #[test]
    fn a_form_rows_button_is_plain_text_even_as_the_default() {
        assert_eq!(
            button_style(ButtonBezel::Automatic, false, None, true),
            ButtonStyle::Plain
        );
        assert_eq!(
            button_style(ButtonBezel::Automatic, true, None, true),
            ButtonStyle::Plain
        );
    }

    #[test]
    fn only_a_plain_button_is_grown_to_the_touch_height() {
        assert_eq!(touch_height(ButtonStyle::Plain, ControlSize::Regular), 44.);
        assert_eq!(touch_height(ButtonStyle::Tinted, ControlSize::Regular), 0.);
    }

    #[test]
    fn regular_controls_get_the_full_touch_height() {
        assert_eq!(min_touch_height(ControlSize::Regular), 44.);
        assert_eq!(min_touch_height(ControlSize::ExtraLarge), 44.);
        assert_eq!(min_touch_height(ControlSize::Mini), 28.);
    }

    #[test]
    fn a_fixed_size_scales_with_the_nearest_text_style() {
        assert_eq!(TextStyle::nearest(17.), TextStyle::Body);
        assert_eq!(TextStyle::nearest(12.), TextStyle::Footnote);
        assert_eq!(TextStyle::nearest(48.), TextStyle::Title2);
    }

    #[test]
    fn a_checkbox_is_a_switch_only_in_a_form_and_never_when_mixed() {
        assert_eq!(check_face(true, CheckState::On), CheckFace::Switch);
        assert_eq!(check_face(true, CheckState::Mixed), CheckFace::Checkmark);
        assert_eq!(check_face(false, CheckState::Off), CheckFace::Checkmark);
    }

    #[test]
    fn each_haptic_has_its_own_generator() {
        let all = [
            Haptic::Selection,
            Haptic::Light,
            Haptic::Medium,
            Haptic::Heavy,
            Haptic::Success,
            Haptic::Warning,
            Haptic::Error,
        ];
        let generators: std::collections::HashSet<Generator> =
            all.into_iter().map(Generator::from).collect();
        assert_eq!(generators.len(), all.len());
        assert_eq!(Generator::from(Haptic::Error), Generator::Notification(2));
    }

    #[test]
    fn a_level_turns_yellow_then_red_as_it_fills() {
        let (warning, critical) = (Some(96.), Some(120.));
        assert_eq!(level_tint(74., warning, critical), SystemColor::SystemGreen);
        assert_eq!(
            level_tint(96., warning, critical),
            SystemColor::SystemYellow
        );
        assert_eq!(level_tint(121., warning, critical), SystemColor::SystemRed);
        assert_eq!(level_tint(121., None, None), SystemColor::SystemGreen);
    }

    #[test]
    fn a_critical_below_the_warning_marks_low_values() {
        let (warning, critical) = (Some(20.), Some(10.));
        assert_eq!(level_tint(5., warning, critical), SystemColor::SystemRed);
        assert_eq!(
            level_tint(15., warning, critical),
            SystemColor::SystemYellow
        );
        assert_eq!(level_tint(80., warning, critical), SystemColor::SystemGreen);
    }

    #[test]
    fn a_ticked_slider_snaps_to_the_nearest_stop_within_range() {
        assert_eq!(snap(0.62, 0., 1., 5), 0.5);
        assert_eq!(snap(0.63, 0., 1., 5), 0.75);
        assert_eq!(snap(7., 0., 1., 5), 1.);
        assert_eq!(snap(0.37, 0., 1., 0), 0.37);
    }

    #[test]
    fn appkit_only_colours_fall_back_to_their_uikit_neighbours() {
        assert_eq!(
            ui_color(SystemColor::QuinaryLabel),
            UiColor::QuaternaryLabel
        );
        assert_eq!(
            ui_color(SystemColor::QuinarySystemFill),
            UiColor::QuaternaryFill
        );
        assert_eq!(ui_color(SystemColor::FindHighlight), UiColor::Yellow);
    }

    #[test]
    fn selection_backgrounds_are_a_translucent_tint() {
        let UiColor::Tint(alpha) = ui_color(SystemColor::SelectedTextBackground) else {
            panic!("selection follows the tint");
        };
        assert!(alpha > 0. && alpha < 1.);
        assert_eq!(ui_color(SystemColor::ControlAccent), UiColor::Tint(1.));
    }
    /// Runs frames through [`refresh_spins`]: each step is what happened before the frame and the
    /// app's flag in it; answers whether the spinner showed in each.
    fn refresh_frames(steps: &[(Option<Pull>, bool)]) -> Vec<bool> {
        let mut pull = Pull::Idle;
        steps
            .iter()
            .map(|&(event, refreshing)| {
                if let Some(event) = event {
                    pull = event;
                }
                let (spins, next) = refresh_spins(pull, refreshing);
                pull = next;
                spins
            })
            .collect()
    }

    #[test]
    fn a_pull_spins_until_the_app_finishes_its_refresh() {
        let spins = refresh_frames(&[
            (Some(Pull::Pulled), false),
            (None, false),
            (Some(Pull::Answered), true),
            (None, true),
            (None, false),
        ]);
        assert_eq!(spins, [true, true, true, true, false]);
    }

    #[test]
    fn a_handler_that_never_sets_refreshing_stops_the_spinner_next_frame() {
        let spins = refresh_frames(&[
            (Some(Pull::Pulled), false),
            (Some(Pull::Answered), false),
            (None, false),
        ]);
        assert_eq!(spins, [true, false, false]);
    }

    #[test]
    fn the_app_can_refresh_without_a_pull_and_a_later_pull_still_waits_for_it() {
        let spins = refresh_frames(&[
            (None, true),
            (None, false),
            (Some(Pull::Pulled), false),
            (None, false),
        ]);
        assert_eq!(spins, [true, false, true, true]);
    }
}
