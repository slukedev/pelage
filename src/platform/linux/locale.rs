//! The clock and first weekday of the user's `LC_TIME` locale, for desktops whose settings name
//! neither (GNOME's `clock-format` wins over the clock read here).
//!
//! glibc answers from the locale's own data, as GTK's calendar reads it. Without glibc, or when
//! the locale is not installed, the region in the locale's name picks from CLDR's tables; `C`,
//! `POSIX` and an unset locale use the 24 hour clock and ISO's Monday.

use std::sync::OnceLock;

use crate::core::locale::{ClockFormat, Weekday, region_of};

/// What the locale says, read once: the process's locale does not change while it runs.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(crate) struct LocaleTime {
    pub clock: ClockFormat,
    pub first_weekday: Weekday,
}

pub(crate) fn current() -> LocaleTime {
    static CURRENT: OnceLock<LocaleTime> = OnceLock::new();
    *CURRENT.get_or_init(|| {
        let name = locale_name(|key| std::env::var(key).ok());
        let from_libc = name.as_deref().and_then(glibc::read);
        resolve(name.as_deref(), from_libc)
    })
}

/// `LC_ALL`, then `LC_TIME`, then `LANG`, as setlocale reads them; the first that is set and
/// not empty.
fn locale_name(var: impl Fn(&str) -> Option<String>) -> Option<String> {
    ["LC_ALL", "LC_TIME", "LANG"]
        .into_iter()
        .find_map(|key| var(key).filter(|value| !value.is_empty()))
}

fn resolve(
    name: Option<&str>,
    from_libc: Option<(Option<ClockFormat>, Option<Weekday>)>,
) -> LocaleTime {
    let region = name.and_then(region_of);
    let (clock, first_weekday) = from_libc.unwrap_or((None, None));
    LocaleTime {
        clock: clock.unwrap_or_else(|| {
            region
                .as_deref()
                .map_or(ClockFormat::TwentyFourHour, ClockFormat::for_region)
        }),
        first_weekday: first_weekday.unwrap_or_else(|| {
            region
                .as_deref()
                .map_or(Weekday::Monday, Weekday::first_in_region)
        }),
    }
}

/// The first weekday from glibc's `week-1stday` (a date that fell on day 1 of its week) and
/// `first_weekday` (1 to 7, counted from that day).
#[cfg(any(target_env = "gnu", test))]
fn glibc_first_weekday(week_origin: u32, first_weekday: u8) -> Option<Weekday> {
    let origin = match week_origin {
        19971130 => Weekday::Sunday,
        19971201 => Weekday::Monday,
        _ => return None,
    };
    (1..=7)
        .contains(&first_weekday)
        .then(|| origin.plus(first_weekday - 1))
}

#[cfg(target_env = "gnu")]
mod glibc {
    use std::ffi::{CStr, CString};

    use super::glibc_first_weekday;
    use crate::core::locale::{ClockFormat, Weekday};

    // glibc's `langinfo.h` items, stable across its versions: `_NL_ITEM(LC_TIME, index)`.
    const T_FMT: libc::nl_item = 0x2002A;
    const WEEK_1STDAY: libc::nl_item = 0x20066;
    const FIRST_WEEKDAY: libc::nl_item = 0x20068;

    /// The locale's time format and first weekday, or `None` when it is `C`, `POSIX` or not
    /// installed.
    pub(super) fn read(name: &str) -> Option<(Option<ClockFormat>, Option<Weekday>)> {
        let base = name.split(['.', '@']).next().unwrap_or(name);
        if base.is_empty() || base == "C" || base == "POSIX" {
            return None;
        }
        let name = CString::new(name).ok()?;
        // SAFETY: `name` is a valid C string; a null result means the locale is not installed.
        // The handle is used only here and freed below, and each string `nl_langinfo_l` returns
        // is copied before then.
        unsafe {
            let locale = libc::newlocale(libc::LC_TIME_MASK, name.as_ptr(), std::ptr::null_mut());
            if locale.is_null() {
                return None;
            }
            let format = libc::nl_langinfo_l(T_FMT, locale);
            let clock = (!format.is_null())
                .then(|| CStr::from_ptr(format).to_string_lossy().into_owned())
                .and_then(|format| ClockFormat::from_strftime(&format));
            // `week-1stday` is a number stored in the pointer itself.
            let origin = libc::nl_langinfo_l(WEEK_1STDAY, locale) as usize as u32;
            let first = libc::nl_langinfo_l(FIRST_WEEKDAY, locale);
            let first = if first.is_null() { 0 } else { *first as u8 };
            libc::freelocale(locale);
            Some((clock, glibc_first_weekday(origin, first)))
        }
    }
}

#[cfg(not(target_env = "gnu"))]
mod glibc {
    use crate::core::locale::{ClockFormat, Weekday};

    pub(super) fn read(_: &str) -> Option<(Option<ClockFormat>, Option<Weekday>)> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lc_all_wins_then_lc_time_then_lang() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |key: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| (*v).to_owned())
            }
        };
        assert_eq!(
            locale_name(env(&[("LANG", "en_US.UTF-8"), ("LC_TIME", "de_DE.UTF-8")])).as_deref(),
            Some("de_DE.UTF-8")
        );
        assert_eq!(
            locale_name(env(&[("LC_ALL", "fr_FR"), ("LC_TIME", "de_DE")])).as_deref(),
            Some("fr_FR")
        );
        assert_eq!(
            locale_name(env(&[("LC_ALL", ""), ("LANG", "en_GB")])).as_deref(),
            Some("en_GB")
        );
        assert_eq!(locale_name(env(&[])), None);
    }

    #[test]
    fn glibc_counts_the_first_weekday_from_its_week_origin() {
        assert_eq!(glibc_first_weekday(19971130, 1), Some(Weekday::Sunday));
        assert_eq!(glibc_first_weekday(19971130, 2), Some(Weekday::Monday));
        assert_eq!(glibc_first_weekday(19971201, 1), Some(Weekday::Monday));
        assert_eq!(glibc_first_weekday(19971130, 7), Some(Weekday::Saturday));
        assert_eq!(glibc_first_weekday(19971130, 0), None);
        assert_eq!(glibc_first_weekday(20000101, 1), None);
    }

    #[test]
    fn what_libc_knows_wins_over_the_region() {
        let us = resolve(
            Some("en_US.UTF-8"),
            Some((Some(ClockFormat::TwentyFourHour), Some(Weekday::Monday))),
        );
        assert_eq!(us.clock, ClockFormat::TwentyFourHour);
        assert_eq!(us.first_weekday, Weekday::Monday);
    }

    #[test]
    fn a_locale_libc_lacks_falls_back_to_its_region() {
        let us = resolve(Some("en_US.UTF-8"), None);
        assert_eq!(us.clock, ClockFormat::TwelveHour);
        assert_eq!(us.first_weekday, Weekday::Sunday);
        let partly = resolve(Some("ar_EG.UTF-8"), Some((None, None)));
        assert_eq!(partly.first_weekday, Weekday::Saturday);
        let none = resolve(Some("C.UTF-8"), None);
        assert_eq!(none.clock, ClockFormat::TwentyFourHour);
        assert_eq!(none.first_weekday, Weekday::Monday);
        assert_eq!(resolve(None, None), none);
    }

    #[test]
    fn the_c_locale_reads_as_no_locale() {
        assert_eq!(glibc::read("C"), None);
        assert_eq!(glibc::read("POSIX"), None);
        assert_eq!(glibc::read("C.UTF-8"), None);
        assert_eq!(glibc::read(""), None);
    }
}
