//! Unix seconds and the 100 ns ticks since 1601 that `DateTime` and `FILETIME` count.

pub(crate) const TICKS_PER_SECOND: i64 = 10_000_000;
pub(crate) const TICKS_PER_DAY: i64 = 86_400 * TICKS_PER_SECOND;
const UNIX_EPOCH_TICKS: i64 = 11_644_473_600 * TICKS_PER_SECOND;

/// Years 1601 through 30827, what `SYSTEMTIME` can hold.
const MAX_TICKS: i64 = 0x7FFF_35F4_F06C_7FFF;

pub(crate) fn ticks_from_unix(seconds: f64) -> i64 {
    if !seconds.is_finite() {
        return UNIX_EPOCH_TICKS;
    }
    let ticks = (seconds * TICKS_PER_SECOND as f64).round() + UNIX_EPOCH_TICKS as f64;
    (ticks.max(0.) as i64).min(MAX_TICKS)
}

pub(crate) fn unix_from_ticks(ticks: i64) -> f64 {
    (ticks.clamp(0, MAX_TICKS) - UNIX_EPOCH_TICKS) as f64 / TICKS_PER_SECOND as f64
}

/// Local midnight and the time since it.
pub(crate) fn split_day(local: i64) -> (i64, i64) {
    let time = local.rem_euclid(TICKS_PER_DAY);
    (local - time, time)
}

/// A day from one picker and a time of day from another, as one local instant.
pub(crate) fn join_day(day: i64, time: i64) -> i64 {
    split_day(day).0 + time.clamp(0, TICKS_PER_DAY - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unix_epoch_is_1970_in_filetime_ticks() {
        assert_eq!(ticks_from_unix(0.), 116_444_736_000_000_000);
        assert_eq!(unix_from_ticks(116_444_736_000_000_000), 0.);
        assert_eq!(
            unix_from_ticks(ticks_from_unix(1_700_000_000.5)),
            1_700_000_000.5
        );
    }

    #[test]
    fn out_of_range_input_is_clamped_not_wrapped() {
        assert_eq!(ticks_from_unix(f64::NAN), UNIX_EPOCH_TICKS);
        assert_eq!(ticks_from_unix(-1e20), 0);
        assert_eq!(ticks_from_unix(1e30), MAX_TICKS);
    }

    #[test]
    fn a_day_splits_at_midnight_and_joins_back() {
        let noon = ticks_from_unix(1_700_000_000.);
        let (day, time) = split_day(noon);
        assert_eq!(day % TICKS_PER_DAY, 0);
        assert!(time < TICKS_PER_DAY);
        assert_eq!(join_day(day + 5, time), noon);
        assert_eq!(join_day(day, TICKS_PER_DAY * 2), day + TICKS_PER_DAY - 1);
    }
}
