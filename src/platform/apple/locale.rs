//! The user's clock and first weekday on macOS and iOS: the current locale with the user's own
//! overrides (24-Hour Time, First day of week), which `NSCurrentLocaleDidChangeNotification`
//! announces when they change.

use objc2_foundation::{NSCalendar, NSDateFormatter, NSLocale, ns_string};

use crate::core::locale::{ClockFormat, Weekday};

/// The notification to observe for changes to what [`read`] answers.
pub(crate) const CHANGED: &str = "NSCurrentLocaleDidChangeNotification";

/// The clock `j` resolves to for the current locale, the skeleton CLDR defines as the locale's
/// preferred hour, and the current calendar's first weekday.
pub(crate) fn read() -> (ClockFormat, Weekday) {
    let locale = NSLocale::currentLocale();
    let clock =
        NSDateFormatter::dateFormatFromTemplate_options_locale(ns_string!("j"), 0, Some(&locale))
            .and_then(|pattern| ClockFormat::from_pattern(&pattern.to_string()))
            .unwrap_or_default();
    let first = Weekday::from_sunday_one(NSCalendar::currentCalendar().firstWeekday() as u64)
        .unwrap_or_default();
    (clock, first)
}
