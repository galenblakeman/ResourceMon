//! The times that questions about usage cover, as whole hours since 1970. The last one is never included.

use std::time::{Duration, SystemTime};

pub use jiff::civil::Date;
use jiff::{Timestamp, ToSpan, tz::TimeZone};
use resourcemon_core::milliseconds;
use resourcemon_storage::USAGE_DAYS;

const HOUR: i64 = 3_600_000;
pub const DAY: Duration = Duration::from_secs(86_400);

/// A day in the calendar of this computer, such as `2026-01-31`.
pub fn date(text: &str) -> Result<Date, String> {
    let date = text.trim().parse();
    date.map_err(|_| "Dates look like 2026-01-31.".into())
}

pub fn today() -> Date {
    Timestamp::now()
        .to_zoned_datetime(TimeZone::system())
        .date()
}

/// The local day of a time.
pub fn day(time: SystemTime) -> Option<Date> {
    let time = Timestamp::try_from(time).ok()?;
    Some(time.to_zoned_datetime(TimeZone::system()).date())
}

pub fn is_today(time: SystemTime) -> bool {
    day(time) == Some(today())
}

pub fn days_before(date: Date, days: u32) -> Date {
    date.saturating_sub(i64::from(days).days())
}

/// The last hours, with the present one.
pub fn last_hours(hours: u32) -> (i64, i64) {
    hours_until(SystemTime::now(), hours)
}

/// Whole hours up to and with the one of a time.
pub fn hours_until(time: SystemTime, hours: u32) -> (i64, i64) {
    let end = milliseconds(time).div_euclid(HOUR) + 1;
    (end - i64::from(hours), end)
}

/// Whole days, both included.
pub fn days(first: Date, last: Date) -> Result<(i64, i64), String> {
    if first > last || days_before(last, USAGE_DAYS - 1) > first {
        return Err(format!("Use 1 to {USAGE_DAYS} days, the first one first."));
    }
    let start = |date: Date| {
        let start = date.to_zoned_datetime(TimeZone::system());
        let start = start.map_err(|error| error.to_string())?;
        // shortcut: days begin up to 45 minutes off where zones are not whole hours; save quarters if that matters.
        Ok::<_, String>(start.timestamp().as_millisecond().div_euclid(HOUR))
    };
    Ok((start(first)?, start(last.saturating_add(1.day()))?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_cover_the_local_calendar() {
        let day = |text| date(text).unwrap();
        let (from, to) = days(day("2026-01-10"), day("2026-01-10")).unwrap();
        assert_eq!(to - from, 24);
        let (_, end) = days(day("2026-01-01"), day("2026-01-11")).unwrap();
        assert_eq!(end - to, 24);
        assert!(days(day("2026-01-02"), day("2026-01-01")).is_err());
        assert!(days(day("2026-01-01"), day("2026-02-04")).is_ok());
        assert!(days(day("2026-01-01"), day("2026-02-05")).is_err());
        // The ends of the calendar must not panic.
        let _ = days(Date::MAX, Date::MAX);
        let _ = days(Date::MIN, Date::MIN);
        for wrong in ["", "2026-02-30", "yesterday"] {
            assert!(date(wrong).is_err(), "{wrong}");
        }
        let (from, to) = last_hours(12);
        assert_eq!(to - from, 12);
        let (first, after) = days(today(), today()).unwrap();
        assert!(first < to && to <= after + 1);
    }
}
