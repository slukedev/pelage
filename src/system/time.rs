//! How the user reads times and weeks, as the theme follows it.

use gpui::{App, Subscription};

use crate::core::locale::{ClockFormat, Weekday};
use crate::core::theme::Theme;

/// The user's clock and the first day of their week.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub struct TimeConventions {
    pub clock: ClockFormat,
    pub first_weekday: Weekday,
}

/// The user's 12 or 24 hour clock and first weekday now; the same values as
/// [`Theme::clock`](crate::Theme::clock) and [`Theme::first_weekday`](crate::Theme::first_weekday).
///
/// - macOS and iOS: the locale with the user's own choice in Settings, Language and Region.
/// - Windows: the user locale's time format and first day, with their overrides.
/// - Linux: GNOME's `clock-format` through the Settings portal, else the `LC_TIME` locale; the
///   first day from the locale.
/// - Android: `DateFormat.is24HourFormat` and the regional preference for the first day
///   (Android 14), else the locale's.
pub fn time_conventions(cx: &App) -> TimeConventions {
    let theme = Theme::global(cx);
    TimeConventions {
        clock: theme.clock,
        first_weekday: theme.first_weekday,
    }
}

/// Calls `on_change` on the UI thread each time the clock or first weekday changes, until the
/// subscription is dropped. Each platform's own change notification drives it.
pub fn observe_time_conventions(
    cx: &mut App,
    mut on_change: impl FnMut(TimeConventions, &mut App) + 'static,
) -> Subscription {
    let mut last = time_conventions(cx);
    cx.observe_global::<Theme>(move |cx| {
        let now = time_conventions(cx);
        if now != last {
            last = now;
            on_change(now, cx);
        }
    })
}
