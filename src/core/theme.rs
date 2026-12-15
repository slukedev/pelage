use std::sync::LazyLock;

use gpui::{App, Global, Hsla, Pixels, Rgba, SharedString, Subscription, px};

use crate::core::locale::{ClockFormat, Weekday};

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum Appearance {
    Light,
    Dark,
}

/// The system's look, accessibility and clock settings, kept current by the platform's feed.
#[derive(Clone, PartialEq, Debug)]
pub struct Theme {
    pub appearance: Appearance,
    pub accent: Hsla,
    pub high_contrast: bool,
    pub reduced_motion: bool,
    pub reduced_transparency: bool,
    pub font_family: SharedString,
    pub font_size: Pixels,
    /// The user's 12 or 24 hour clock: their own setting where the platform has one, else
    /// their locale's.
    pub clock: ClockFormat,
    /// The day the user's weeks start on: their own setting where the platform has one, else
    /// their locale's.
    pub first_weekday: Weekday,
}

impl Global for Theme {}

impl Default for Theme {
    fn default() -> Self {
        Self {
            appearance: Appearance::Light,
            accent: Rgba {
                r: 0.,
                g: 0.478,
                b: 1.,
                a: 1.,
            }
            .into(),
            high_contrast: false,
            reduced_motion: false,
            reduced_transparency: false,
            font_family: "system-ui".into(),
            font_size: px(13.),
            clock: ClockFormat::default(),
            first_weekday: Weekday::default(),
        }
    }
}

static FALLBACK: LazyLock<Theme> = LazyLock::new(Theme::default);

impl Theme {
    /// The last theme the platform fed, or the default before its first feed.
    pub fn global(cx: &App) -> &Theme {
        cx.try_global::<Theme>().unwrap_or(&FALLBACK)
    }

    pub fn observe(
        cx: &mut App,
        mut changed: impl FnMut(&Theme, &mut App) + 'static,
    ) -> Subscription {
        cx.observe_global::<Theme>(move |cx| {
            let theme = Theme::global(cx).clone();
            changed(&theme, cx);
        })
    }
}

/// How a platform publishes the system's settings. Windows refresh only when a field changed.
pub fn feed(cx: &mut App, update: impl FnOnce(&mut Theme)) -> bool {
    let Some((next, changed)) = settle(cx.try_global::<Theme>(), update) else {
        return false;
    };
    crate::core::motion::set_system_reduces_motion(next.reduced_motion);
    // GPUI's own `with_animation` and spinners read this.
    cx.set_reduce_motion(next.reduced_motion);
    cx.set_global(next);
    if changed {
        cx.refresh_windows();
    }
    changed
}

/// The theme to publish and whether it differs; nothing when it would change nothing.
fn settle(current: Option<&Theme>, update: impl FnOnce(&mut Theme)) -> Option<(Theme, bool)> {
    let base = current.unwrap_or(&FALLBACK);
    let mut next = base.clone();
    update(&mut next);
    let changed = next != *base;
    (current.is_none() || changed).then_some((next, changed))
}

/// The semantic colors every platform resolves, named after AppKit's, the most complete set.
/// `$then` receives `(Variant, objcGetter)` pairs, so a platform can build its own table from it.
macro_rules! system_color_table {
    ($then:ident) => {
        $then! {
            (Label, labelColor),
            (SecondaryLabel, secondaryLabelColor),
            (TertiaryLabel, tertiaryLabelColor),
            (QuaternaryLabel, quaternaryLabelColor),
            (QuinaryLabel, quinaryLabelColor),
            (Text, textColor),
            (PlaceholderText, placeholderTextColor),
            (HeaderText, headerTextColor),
            (TextBackground, textBackgroundColor),
            (SelectedText, selectedTextColor),
            (SelectedTextBackground, selectedTextBackgroundColor),
            (
                UnemphasizedSelectedTextBackground,
                unemphasizedSelectedTextBackgroundColor
            ),
            (TextInsertionPoint, textInsertionPointColor),
            (WindowBackground, windowBackgroundColor),
            (UnderPageBackground, underPageBackgroundColor),
            (ControlBackground, controlBackgroundColor),
            (Control, controlColor),
            (ControlText, controlTextColor),
            (DisabledControlText, disabledControlTextColor),
            (SelectedControl, selectedControlColor),
            (SelectedControlText, selectedControlTextColor),
            (
                AlternateSelectedControlText,
                alternateSelectedControlTextColor
            ),
            (SelectedContentBackground, selectedContentBackgroundColor),
            (
                UnemphasizedSelectedContentBackground,
                unemphasizedSelectedContentBackgroundColor
            ),
            (Separator, separatorColor),
            (Grid, gridColor),
            (Link, linkColor),
            (ControlAccent, controlAccentColor),
            (KeyboardFocusIndicator, keyboardFocusIndicatorColor),
            (FindHighlight, findHighlightColor),
            (Shadow, shadowColor),
            (SystemFill, systemFillColor),
            (SecondarySystemFill, secondarySystemFillColor),
            (TertiarySystemFill, tertiarySystemFillColor),
            (QuaternarySystemFill, quaternarySystemFillColor),
            (QuinarySystemFill, quinarySystemFillColor),
            (SystemRed, systemRedColor),
            (SystemOrange, systemOrangeColor),
            (SystemYellow, systemYellowColor),
            (SystemGreen, systemGreenColor),
            (SystemMint, systemMintColor),
            (SystemTeal, systemTealColor),
            (SystemCyan, systemCyanColor),
            (SystemBlue, systemBlueColor),
            (SystemIndigo, systemIndigoColor),
            (SystemPurple, systemPurpleColor),
            (SystemPink, systemPinkColor),
            (SystemBrown, systemBrownColor),
            (SystemGray, systemGrayColor),
        }
    };
}
#[allow(unused_imports)]
pub(crate) use system_color_table;

macro_rules! system_colors {
    ($(($variant:ident, $objc:ident)),* $(,)?) => {
        #[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
        #[non_exhaustive]
        pub enum SystemColor {
            $($variant),*
        }

        impl SystemColor {
            pub const ALL: &'static [SystemColor] = &[$(SystemColor::$variant),*];

            pub const fn objc_name(self) -> &'static str {
                match self {
                    $(SystemColor::$variant => stringify!($objc)),*
                }
            }
        }
    };
}

system_color_table!(system_colors);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_feed_publishes_even_when_it_matches_the_default() {
        let (theme, changed) = settle(None, |_| {}).unwrap();
        assert_eq!(theme, Theme::default());
        assert!(!changed);
    }

    #[test]
    fn a_feed_that_changes_nothing_publishes_nothing() {
        let current = Theme::default();
        assert!(settle(Some(&current), |theme| theme.reduced_motion = false).is_none());
    }

    #[test]
    fn a_changed_field_publishes_and_refreshes() {
        let current = Theme::default();
        let (theme, changed) =
            settle(Some(&current), |theme| theme.appearance = Appearance::Dark).unwrap();
        assert!(changed);
        assert_eq!(theme.appearance, Appearance::Dark);
        assert_eq!(theme.accent, current.accent);
    }

    #[test]
    fn every_system_color_is_listed_once_by_its_objc_name() {
        let mut names: Vec<_> = SystemColor::ALL.iter().map(|c| c.objc_name()).collect();
        assert_eq!(names[0], "labelColor");
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), SystemColor::ALL.len());
    }
}
