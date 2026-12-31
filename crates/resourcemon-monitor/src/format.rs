//! Readings as text. Missing readings are a dash, never zero.

use std::{cell::Cell, time::SystemTime};

use crate::{
    lang::{self, tr},
    tf,
};
use jiff::{Timestamp, tz::TimeZone};
use resourcemon_core::SortKey;

pub const MISSING: &str = "–";

/// A reading of a process as text.
pub fn usage_text(key: SortKey, value: Option<f64>) -> String {
    match key {
        SortKey::Cpu | SortKey::Gpu => percent(value.map(|value| value as f32)),
        SortKey::Memory | SortKey::GpuMemory => bytes(value.map(|value| value as u64)),
        SortKey::Io | SortKey::Network => rate(value),
        _ => value.map_or(MISSING.into(), |value| count(value as u64)),
    }
}

/// The local time of day.
pub fn time(time: SystemTime) -> String {
    local(time, "%H:%M:%S")
}

fn local(time: SystemTime, pattern: &str) -> String {
    Timestamp::try_from(time).map_or_else(
        |_| MISSING.into(),
        |time| {
            let local = time.to_zoned_datetime(TimeZone::system());
            local.strftime(pattern).to_string()
        },
    )
}

/// The local time of day without seconds.
pub fn hour(time: SystemTime) -> String {
    local(time, "%H:%M")
}

/// The local day and month.
pub fn day(time: SystemTime) -> String {
    // The library only knows English names.
    let pattern = if lang::chosen() == "en" {
        "%a %d %b"
    } else {
        "%Y-%m-%d"
    };
    local(time, pattern)
}

/// For the name of a file.
pub fn stamp(time: SystemTime) -> String {
    local(time, "%Y%m%d-%H%M%S")
}

/// Universal time, for other programs.
pub fn utc(time: SystemTime) -> String {
    Timestamp::try_from(time).map_or_else(|_| String::new(), |time| format!("{time:.3}"))
}

/// The same moment in local time and with its offset, if this is a universal time.
pub fn with_offset(utc: &str) -> Option<String> {
    let time = utc.strip_suffix('Z').and_then(|_| from_utc(utc).ok())?;
    Some(local(time, "%Y-%m-%dT%H:%M:%S%.3f%:z"))
}

/// A time as other programs write it, such as `2026-01-31T08:30:00Z`.
pub fn from_utc(text: &str) -> Result<SystemTime, String> {
    let time = text.trim().parse::<Timestamp>();
    let time = time.map_err(|_| tr("Times look like 2026-01-31T08:30:00Z.").to_owned())?;
    Ok(crate::measures::time(time.as_millisecond()))
}

/// A whole number with separators.
pub fn count(value: u64) -> String {
    let digits = value.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// The local date and time.
pub fn date_and_time(time: SystemTime) -> String {
    local(time, "%Y-%m-%d %H:%M:%S")
}

/// A text for an axis, without a decimal place that says nothing.
pub fn short(text: String) -> String {
    text.replace(".0%", "%").replace(".0 ", " ")
}

pub fn percent(value: Option<f32>) -> String {
    value.map_or_else(|| MISSING.into(), |value| format!("{value:.1}%"))
}

/// A difference with its sign. One that the text rounds to nothing is not negative. That of percentages is in points: from
/// 48% to 92% is not 44% more.
pub fn change(value: f64, minus: char, text: impl Fn(f64) -> String) -> String {
    let size = text(value.abs());
    let less = value < 0.0 && size != text(0.0);
    let size = match size.strip_suffix('%') {
        Some(number) => crate::tf!("{number} points", number),
        None => size,
    };
    format!("{}{size}", if less { minus } else { '+' })
}

/// Memory and capacity, in binary units.
pub fn bytes(value: Option<u64>) -> String {
    let units = ["B", "KiB", "MiB", "GiB", "TiB"];
    value.map_or_else(
        || MISSING.into(),
        |value| scaled(value as f64, 1024.0, &units),
    )
}

/// Throughput, in decimal units.
pub fn rate(value: Option<f64>) -> String {
    let units = ["B/s", "KB/s", "MB/s", "GB/s", "TB/s"];
    value.map_or_else(|| MISSING.into(), |value| scaled(value, 1000.0, &units))
}

pub fn link_speed(bits_per_second: Option<u64>) -> String {
    let units = ["bps", "Kbps", "Mbps", "Gbps", "Tbps"];
    bits_per_second.map_or_else(
        || MISSING.into(),
        |bits| scaled(bits as f64, 1000.0, &units),
    )
}

fn scaled(mut value: f64, base: f64, units: &[&str]) -> String {
    let mut unit = 0;
    // Compare what will be shown, so that 1023.96 KiB reads as 1.0 MiB rather than 1024.0 KiB.
    let shown = |value: f64, unit| match unit {
        0 => value.round(),
        _ => (value * 10.0).round() / 10.0,
    };
    while unit + 1 < units.len() && shown(value, unit) >= base {
        value /= base;
        unit += 1;
    }
    if unit == 0 {
        format!("{value:.0} {}", units[unit])
    } else {
        format!("{value:.1} {}", units[unit])
    }
}

pub fn uptime(seconds: Option<u64>) -> String {
    let Some(seconds) = seconds else {
        return MISSING.into();
    };
    let (days, hours, minutes) = (seconds / 86_400, seconds / 3_600 % 24, seconds / 60 % 60);
    if days > 0 {
        tf!("{days} d {hours} h {minutes} min", days, hours, minutes)
    } else if hours > 0 {
        tf!("{hours} h {minutes} min", hours, minutes)
    } else {
        tf!("{minutes} min", minutes)
    }
}

/// Processor time, which can be a moment or days.
pub fn spent(seconds: Option<f64>) -> String {
    let Some(seconds) = seconds.filter(|seconds| seconds.is_finite()) else {
        return MISSING.into();
    };
    if seconds < 59.95 {
        return format!("{seconds:.1} s");
    }
    let whole = seconds.round() as u64;
    let (hours, minutes) = (whole / 3_600, whole / 60 % 60);
    if hours > 0 {
        tf!(
            "{count} h {minutes} min",
            count = count(hours),
            minutes = format!("{:02}", minutes)
        )
    } else {
        tf!(
            "{minutes} min {seconds} s",
            minutes,
            seconds = format!("{:02}", whole % 60)
        )
    }
}

/// A length of time on the axis of a chart.
pub fn length(seconds: f64) -> String {
    if seconds < 120.0 {
        format!("{seconds:.0} s")
    } else {
        tf!("{minutes} min", minutes = (seconds / 6.0).round() / 10.0)
    }
}

/// The used part of a whole, in the unit of the whole.
pub fn part(used: Option<u64>, total: Option<u64>) -> String {
    let (Some(used), Some(total)) = (used, total) else {
        return bytes(used);
    };
    let whole = bytes(Some(total));
    // The same factor that `bytes` divided by.
    let shown: f64 = whole
        .split(' ')
        .next()
        .and_then(|number| number.parse().ok())
        .unwrap_or(0.0);
    let used = shown * used as f64 / total.max(1) as f64;
    format!("{used:.1} / {whole}")
}

thread_local! {
    static FAHRENHEIT: Cell<bool> = const { Cell::new(false) };
}

/// Chooses the unit of [`temperature`] on this thread. Files, answers and limits stay in Celsius.
pub fn use_fahrenheit(on: bool) {
    FAHRENHEIT.set(on);
}

pub fn temperature(celsius: Option<f32>) -> String {
    let Some(celsius) = celsius else {
        return MISSING.into();
    };
    if FAHRENHEIT.get() {
        format!("{:.0} °F", celsius * 1.8 + 32.0)
    } else {
        format!("{celsius:.0} °C")
    }
}

pub fn watts(watts: Option<f32>) -> String {
    watts.map_or(MISSING.into(), |watts| match watts {
        ..10.0 => format!("{watts:.1} W"),
        _ => format!("{watts:.0} W"),
    })
}

pub fn clock(mhz: Option<f64>) -> String {
    mhz.map_or_else(|| MISSING.into(), |mhz| format!("{:.2} GHz", mhz / 1_000.0))
}

/// The clock of a GPU, which is known more exactly than a processor's.
pub fn gpu_clock(mhz: f64) -> String {
    format!("{mhz:.0} MHz")
}

/// A time before now on a chart, given as negative seconds.
pub fn ago(seconds: f64) -> String {
    let seconds = seconds.abs().round() as u64;
    match seconds {
        0 => tr("now").into(),
        1..120 => tf!("{seconds} s ago", seconds),
        _ if seconds.is_multiple_of(60) => tf!("{minutes} min ago", minutes = seconds / 60),
        _ => tf!(
            "{minutes} min {seconds} s ago",
            minutes = seconds / 60,
            seconds = seconds % 60
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processor_time_fits_its_size() {
        let texts = [0.04, 59.94, 59.99, 3_599.0, 3_600.0, 4_000_000.0];
        let texts = texts.map(|seconds| spent(Some(seconds)));
        let expected = [
            "0.0 s",
            "59.9 s",
            "1 min 00 s",
            "59 min 59 s",
            "1 h 00 min",
            "1,111 h 06 min",
        ];
        assert_eq!(texts, expected);
        assert_eq!(spent(None), MISSING);
    }

    #[test]
    fn temperatures_and_power_have_units() {
        assert_eq!(temperature(Some(64.4)), "64 °C");
        use_fahrenheit(true);
        assert_eq!(temperature(Some(64.4)), "148 °F");
        assert_eq!(temperature(None), MISSING);
        use_fahrenheit(false);
        assert_eq!([watts(Some(8.79)), watts(Some(120.4))], ["8.8 W", "120 W"]);
    }

    #[test]
    fn counts_have_separators() {
        let texts = [0, 999, 1_000, 1_234_567].map(count);
        assert_eq!(texts, ["0", "999", "1,000", "1,234,567"]);
    }

    #[test]
    fn axis_texts_drop_empty_decimals() {
        assert_eq!(short("25.0%".into()), "25%");
        assert_eq!(short("2.5 MB/s".into()), "2.5 MB/s");
        assert_eq!(short("20.0 KB/s".into()), "20 KB/s");
    }

    #[test]
    fn times_of_day_are_local() {
        let now = SystemTime::now();
        // Seconds are the same in every time zone.
        let seconds = now
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            % 60;
        assert!(time(now).ends_with(&format!(":{seconds:02}")));
        assert_eq!(time(now).len(), 8);
    }

    #[test]
    fn missing_is_not_zero() {
        assert_eq!(percent(None), MISSING);
        assert_eq!(percent(Some(0.0)), "0.0%");
        assert_eq!(rate(None), MISSING);
        assert_eq!(rate(Some(0.0)), "0 B/s");
        assert_eq!(bytes(None), MISSING);
    }

    #[test]
    fn a_part_has_the_unit_of_its_whole() {
        assert_eq!(part(Some(1 << 29), Some(2 << 30)), "0.5 / 2.0 GiB");
        assert_eq!(part(Some(0), Some(0)), "0.0 / 0 B");
        assert_eq!(part(None, Some(1)), MISSING);
        assert_eq!(part(Some(1024), None), "1.0 KiB");
    }

    #[test]
    fn units_step_up_after_rounding() {
        assert_eq!(bytes(Some(1023)), "1023 B");
        assert_eq!(bytes(Some(1024)), "1.0 KiB");
        assert_eq!(bytes(Some(1024 * 1024 - 1)), "1.0 MiB");
        assert_eq!(bytes(Some(u64::MAX)), "16777216.0 TiB");
        assert_eq!(rate(Some(999.96)), "1.0 KB/s");
        assert_eq!(rate(Some(999.6)), "1.0 KB/s");
        assert_eq!(rate(Some(999.4)), "999 B/s");
        assert_eq!(link_speed(Some(2_500_000_000)), "2.5 Gbps");
    }

    #[test]
    fn durations_drop_empty_leading_units() {
        assert_eq!(uptime(Some(59)), "0 min");
        assert_eq!(uptime(Some(3_660)), "1 h 1 min");
        assert_eq!(uptime(Some(180_000)), "2 d 2 h 0 min");
        assert_eq!(length(90.0), "90 s");
        assert_eq!(length(450.0), "7.5 min");
        assert_eq!(ago(-0.2), "now");
        assert_eq!(ago(-45.0), "45 s ago");
        assert_eq!(ago(-150.0), "2 min 30 s ago");
        assert_eq!(ago(-300.0), "5 min ago");
    }
}
