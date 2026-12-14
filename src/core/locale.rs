//! The user's clock and calendar conventions: a 12 or 24 hour clock and the first day of the
//! week, read from each platform's own setting and parsed here so every platform agrees.

/// Whether the user reads times on a 12 hour clock with AM and PM, or a 24 hour clock.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
pub enum ClockFormat {
    TwelveHour,
    #[default]
    TwentyFourHour,
}

impl ClockFormat {
    pub fn is_24_hour(self) -> bool {
        self == Self::TwentyFourHour
    }

    /// The hour fields of a date pattern in Unicode's (CLDR's) letters, which Apple's
    /// `dateFormatFromTemplate` answers in and Windows' `LOCALE_STIMEFORMAT` shares: `h` and `K`
    /// are 12 hour, `H` and `k` 24 hour. Quoted text (`'h'`) is not a field. `None` when the
    /// pattern holds no hour.
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows", test))]
    pub(crate) fn from_pattern(pattern: &str) -> Option<Self> {
        let mut quoted = false;
        for c in pattern.chars() {
            match c {
                '\'' => quoted = !quoted,
                'h' | 'K' if !quoted => return Some(Self::TwelveHour),
                'H' | 'k' if !quoted => return Some(Self::TwentyFourHour),
                _ => {}
            }
        }
        None
    }

    /// The hour conversions of a POSIX `strftime` format, such as glibc's `T_FMT`: `%I`, `%l`
    /// and `%r` are 12 hour, `%H`, `%k`, `%R`, `%T` and `%X` 24 hour. `None` when it has none.
    #[cfg(any(target_os = "linux", test))]
    pub(crate) fn from_strftime(format: &str) -> Option<Self> {
        let mut chars = format.chars();
        while let Some(c) = chars.next() {
            if c != '%' {
                continue;
            }
            // Flags and widths (`%-I`, `%02H`) and the `E` and `O` modifiers come before the
            // conversion.
            let conversion = chars
                .by_ref()
                .find(|c| !matches!(c, '-' | '_' | '0'..='9' | '^' | '#' | 'E' | 'O'));
            match conversion {
                Some('I' | 'l' | 'r') => return Some(Self::TwelveHour),
                Some('H' | 'k' | 'R' | 'T') => return Some(Self::TwentyFourHour),
                _ => {}
            }
        }
        None
    }

    /// What the region's people usually use, from CLDR's time data, for when the system has no
    /// setting to read. Regions it does not list use the 24 hour clock.
    #[cfg(any(target_os = "linux", test))]
    pub(crate) fn for_region(region: &str) -> Self {
        const TWELVE_HOUR: &[&str] = &[
            "AS", "AU", "BD", "BN", "BT", "CA", "CO", "DO", "EG", "FJ", "FM", "GU", "HN", "IN",
            "JO", "KW", "LB", "LY", "MH", "MP", "MX", "MY", "NI", "NZ", "OM", "PA", "PH", "PK",
            "PR", "QA", "SA", "SV", "SY", "TW", "UM", "US", "VE", "VI", "WS", "YE",
        ];
        if TWELVE_HOUR.binary_search(&region).is_ok() {
            Self::TwelveHour
        } else {
            Self::TwentyFourHour
        }
    }
}

/// A day of the week.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
pub enum Weekday {
    #[default]
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

impl Weekday {
    /// Monday first, as ISO 8601 orders them.
    pub const ALL: [Weekday; 7] = [
        Self::Monday,
        Self::Tuesday,
        Self::Wednesday,
        Self::Thursday,
        Self::Friday,
        Self::Saturday,
        Self::Sunday,
    ];

    /// 0 for Monday to 6 for Sunday.
    pub fn days_from_monday(self) -> u8 {
        self as u8
    }

    /// 0 for Sunday to 6 for Saturday.
    pub fn days_from_sunday(self) -> u8 {
        (self as u8 + 1) % 7
    }

    /// The day `days` after this one, wrapping around the week.
    pub fn plus(self, days: u8) -> Self {
        Self::ALL[usize::from((self as u8 + days % 7) % 7)]
    }

    /// The seven days of a week that starts on this one.
    pub fn week(self) -> [Weekday; 7] {
        std::array::from_fn(|i| self.plus(i as u8))
    }

    /// Sunday as 1 to Saturday as 7, as `NSCalendar.firstWeekday` and `java.util.Calendar`
    /// count them.
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "android", test))]
    pub(crate) fn from_sunday_one(day: u64) -> Option<Self> {
        (1..=7)
            .contains(&day)
            .then(|| Self::Sunday.plus((day - 1) as u8))
    }

    /// Monday as 0 to Sunday as 6, as Windows' `LOCALE_IFIRSTDAYOFWEEK` counts them.
    #[cfg(any(target_os = "windows", test))]
    pub(crate) fn from_monday_zero(day: u32) -> Option<Self> {
        Self::ALL.get(day as usize).copied()
    }

    /// The first day of the week in the region, from CLDR's week data. Regions it does not list
    /// start on Monday.
    #[cfg(any(target_os = "linux", test))]
    pub(crate) fn first_in_region(region: &str) -> Self {
        const SUNDAY: &[&str] = &[
            "AG", "AS", "BD", "BR", "BS", "BT", "BW", "BZ", "CA", "CO", "DM", "DO", "ET", "GT",
            "GU", "HK", "HN", "ID", "IL", "IN", "JM", "JP", "KE", "KH", "KR", "LA", "MH", "MM",
            "MO", "MT", "MX", "MZ", "NI", "NP", "PA", "PE", "PH", "PK", "PR", "PT", "PY", "SA",
            "SG", "SV", "TH", "TT", "TW", "UM", "US", "VE", "VI", "WS", "YE", "ZA", "ZW",
        ];
        const SATURDAY: &[&str] = &[
            "AE", "AF", "BH", "DJ", "DZ", "EG", "IQ", "IR", "JO", "KW", "LY", "OM", "QA", "SD",
            "SY",
        ];
        if SUNDAY.binary_search(&region).is_ok() {
            Self::Sunday
        } else if SATURDAY.binary_search(&region).is_ok() {
            Self::Saturday
        } else if region == "MV" {
            Self::Friday
        } else {
            Self::Monday
        }
    }
}

/// The region of a locale name, upper case: `en_US.UTF-8@euro` and `en-Latn-US` give `US`.
/// `None` for `C`, `POSIX` and names without a region.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn region_of(locale: &str) -> Option<String> {
    let name = locale.split(['.', '@']).next()?;
    name.split(['_', '-'])
        .skip(1)
        .find(|part| {
            (part.len() == 2 && part.chars().all(|c| c.is_ascii_alphabetic()))
                || (part.len() == 3 && part.chars().all(|c| c.is_ascii_digit()))
        })
        .map(str::to_ascii_uppercase)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_patterns_name_the_clock_by_their_hour_letter() {
        assert_eq!(
            ClockFormat::from_pattern("h a"),
            Some(ClockFormat::TwelveHour)
        );
        assert_eq!(
            ClockFormat::from_pattern("HH"),
            Some(ClockFormat::TwentyFourHour)
        );
        assert_eq!(
            ClockFormat::from_pattern("K:mm a"),
            Some(ClockFormat::TwelveHour)
        );
        assert_eq!(
            ClockFormat::from_pattern("k:mm"),
            Some(ClockFormat::TwentyFourHour)
        );
        // Windows' LOCALE_STIMEFORMAT.
        assert_eq!(
            ClockFormat::from_pattern("h:mm:ss tt"),
            Some(ClockFormat::TwelveHour)
        );
        assert_eq!(
            ClockFormat::from_pattern("HH:mm:ss"),
            Some(ClockFormat::TwentyFourHour)
        );
        // Quoted letters are literal text, not fields.
        assert_eq!(
            ClockFormat::from_pattern("H 'h'"),
            Some(ClockFormat::TwentyFourHour)
        );
        assert_eq!(
            ClockFormat::from_pattern("'heure' HH"),
            Some(ClockFormat::TwentyFourHour)
        );
        assert_eq!(ClockFormat::from_pattern("mm:ss"), None);
        assert_eq!(ClockFormat::from_pattern(""), None);
    }

    #[test]
    fn strftime_formats_name_the_clock_by_their_hour_conversion() {
        assert_eq!(
            ClockFormat::from_strftime("%r"),
            Some(ClockFormat::TwelveHour)
        );
        assert_eq!(
            ClockFormat::from_strftime("%I:%M:%S %p"),
            Some(ClockFormat::TwelveHour)
        );
        assert_eq!(
            ClockFormat::from_strftime("%-l:%M"),
            Some(ClockFormat::TwelveHour)
        );
        assert_eq!(
            ClockFormat::from_strftime("%H:%M:%S"),
            Some(ClockFormat::TwentyFourHour)
        );
        assert_eq!(
            ClockFormat::from_strftime("%T"),
            Some(ClockFormat::TwentyFourHour)
        );
        assert_eq!(
            ClockFormat::from_strftime("%OH:%M"),
            Some(ClockFormat::TwentyFourHour)
        );
        assert_eq!(ClockFormat::from_strftime("%%H %M"), None);
        assert_eq!(ClockFormat::from_strftime("%M:%S"), None);
        assert_eq!(ClockFormat::from_strftime("%"), None);
    }

    #[test]
    fn regions_fall_back_to_their_usual_clock_and_first_day() {
        assert_eq!(ClockFormat::for_region("US"), ClockFormat::TwelveHour);
        assert_eq!(ClockFormat::for_region("GB"), ClockFormat::TwentyFourHour);
        assert_eq!(ClockFormat::for_region("ZZ"), ClockFormat::TwentyFourHour);
        assert_eq!(Weekday::first_in_region("US"), Weekday::Sunday);
        assert_eq!(Weekday::first_in_region("DE"), Weekday::Monday);
        assert_eq!(Weekday::first_in_region("EG"), Weekday::Saturday);
        assert_eq!(Weekday::first_in_region("MV"), Weekday::Friday);
        assert_eq!(Weekday::first_in_region("001"), Weekday::Monday);
    }

    #[test]
    fn region_tables_stay_sorted_for_their_binary_search() {
        for region in ["AS", "YE", "WS", "AG", "ZW", "AE", "SY"] {
            let clock = ClockFormat::for_region(region);
            let day = Weekday::first_in_region(region);
            assert!(
                clock == ClockFormat::TwelveHour || day != Weekday::Monday,
                "{region}"
            );
        }
    }

    #[test]
    fn locale_names_give_their_region() {
        assert_eq!(region_of("en_US.UTF-8").as_deref(), Some("US"));
        assert_eq!(region_of("de_DE@euro").as_deref(), Some("DE"));
        assert_eq!(region_of("sr_RS.UTF-8@latin").as_deref(), Some("RS"));
        assert_eq!(region_of("en-Latn-us").as_deref(), Some("US"));
        assert_eq!(region_of("es-419").as_deref(), Some("419"));
        assert_eq!(region_of("C.UTF-8"), None);
        assert_eq!(region_of("POSIX"), None);
        assert_eq!(region_of("fr"), None);
        assert_eq!(region_of(""), None);
    }

    #[test]
    fn days_count_from_each_platforms_first() {
        assert_eq!(Weekday::from_sunday_one(1), Some(Weekday::Sunday));
        assert_eq!(Weekday::from_sunday_one(2), Some(Weekday::Monday));
        assert_eq!(Weekday::from_sunday_one(7), Some(Weekday::Saturday));
        assert_eq!(Weekday::from_sunday_one(0), None);
        assert_eq!(Weekday::from_sunday_one(8), None);
        assert_eq!(Weekday::from_monday_zero(0), Some(Weekday::Monday));
        assert_eq!(Weekday::from_monday_zero(6), Some(Weekday::Sunday));
        assert_eq!(Weekday::from_monday_zero(7), None);
        assert_eq!(Weekday::Sunday.days_from_sunday(), 0);
        assert_eq!(Weekday::Saturday.days_from_sunday(), 6);
        assert_eq!(Weekday::Sunday.days_from_monday(), 6);
    }

    #[test]
    fn a_week_starts_on_its_first_day_and_wraps() {
        assert_eq!(Weekday::Sunday.week()[0], Weekday::Sunday);
        assert_eq!(Weekday::Sunday.week()[1], Weekday::Monday);
        assert_eq!(Weekday::Saturday.week()[6], Weekday::Friday);
        assert_eq!(Weekday::Monday.week(), Weekday::ALL);
        assert_eq!(Weekday::Friday.plus(9), Weekday::Sunday);
    }
}
