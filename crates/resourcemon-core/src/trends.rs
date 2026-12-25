//! One-minute averages, which are small enough to keep for days.

use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, SystemTime},
};

/// Devices that one minute keeps apart for one measure. More would only come from devices that keep changing.
const MAX_DEVICES: usize = 8;

/// What one measure did in one minute.
#[derive(Debug, Clone, PartialEq)]
pub struct Trend {
    /// Whole minutes since 1970, in universal time.
    pub minute: i64,
    /// What was measured, such as a volume or an adapter. Empty if there can be only one.
    pub device: Arc<str>,
    pub average: f64,
    pub least: f64,
    pub most: f64,
    /// When `most` was read, in milliseconds since 1970.
    pub peak: i64,
    /// How much of the minute was observed.
    pub seconds: f64,
}

/// The minute that is being collected.
#[derive(Debug, Default)]
pub struct Trends {
    minute: i64,
    open: HashMap<&'static str, Vec<Trend>>,
    last: Option<f64>,
}

/// Milliseconds since 1970, or negative before.
pub fn milliseconds(time: SystemTime) -> i64 {
    let whole = |time: Duration| i64::try_from(time.as_millis()).unwrap_or(i64::MAX);
    match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(after) => whole(after),
        Err(before) => -whole(before.duration()),
    }
}

impl Trends {
    /// Adds one sample's readings, each with the name of its measure and its device. Returns the minute before, if
    /// this sample begins another.
    pub fn push(
        &mut self,
        time: SystemTime,
        elapsed: f64,
        interval: Duration,
        readings: impl IntoIterator<Item = (&'static str, Arc<str>, Option<f64>)>,
    ) -> Vec<(&'static str, Trend)> {
        let time = milliseconds(time);
        let minute = time.div_euclid(60_000);
        let finished = if minute == self.minute {
            Vec::new()
        } else {
            self.finish()
        };
        self.minute = minute;
        // A sample stands for the time since the one before, unless readings are missing in between.
        let interval = interval.as_secs_f64();
        let since = self.last.map(|last| elapsed - last);
        let seconds = since
            .filter(|since| *since > 0.0 && *since <= interval * 2.5)
            .unwrap_or(interval);
        self.last = Some(elapsed);
        for (measure, device, value) in readings {
            let Some(value) = value.filter(|value| value.is_finite()) else {
                continue;
            };
            let open = self.open.entry(measure).or_default();
            let Some(trend) = open.iter_mut().find(|trend| trend.device == device) else {
                if open.len() < MAX_DEVICES {
                    open.push(Trend {
                        minute,
                        device,
                        average: value,
                        least: value,
                        most: value,
                        peak: time,
                        seconds,
                    });
                }
                continue;
            };
            let whole = trend.seconds + seconds;
            trend.average += (value - trend.average) * seconds / whole;
            trend.seconds = whole;
            trend.least = trend.least.min(value);
            if value > trend.most {
                trend.most = value;
                trend.peak = time;
            }
        }
        finished
    }

    /// Ends the minute early, such as when the application closes.
    pub fn finish(&mut self) -> Vec<(&'static str, Trend)> {
        let open = std::mem::take(&mut self.open).into_iter();
        open.flat_map(|(measure, trends)| trends.into_iter().map(move |trend| (measure, trend)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn at(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
    }

    fn push(trends: &mut Trends, seconds: u64, device: &str, value: Option<f64>) -> Vec<Trend> {
        let readings = [("cpu", device.into(), value)];
        let done = trends.push(at(seconds), seconds as f64, SECOND, readings);
        done.into_iter().map(|(_, trend)| trend).collect()
    }

    #[test]
    fn a_minute_has_its_average_and_peak() {
        let mut trends = Trends::default();
        for (second, value) in [
            (120, Some(10.0)),
            (121, None),
            (122, Some(40.0)),
            (123, Some(f64::NAN)),
        ] {
            assert!(push(&mut trends, second, "", value).is_empty());
        }
        let done = push(&mut trends, 180, "", Some(99.0));
        assert_eq!(done.len(), 1);
        assert_eq!((done[0].minute, done[0].average), (2, 25.0));
        assert_eq!((done[0].least, done[0].most), (10.0, 40.0));
        assert_eq!((done[0].peak, done[0].seconds), (122_000, 2.0));
        assert_eq!(trends.finish().len(), 1);
        assert!(trends.finish().is_empty());
    }

    #[test]
    fn averages_follow_the_time_that_each_sample_covers() {
        let mut trends = Trends::default();
        push(&mut trends, 60, "", Some(0.0));
        push(&mut trends, 62, "", Some(30.0));
        // Asleep for 20 seconds, which nobody observed.
        push(&mut trends, 82, "", Some(0.0));
        let done = trends.finish();
        assert_eq!((done[0].1.average, done[0].1.seconds), (15.0, 4.0));
    }

    #[test]
    fn devices_stay_apart_and_their_number_is_limited() {
        let mut trends = Trends::default();
        for (index, device) in ["a", "b", "a"].into_iter().enumerate() {
            push(&mut trends, 60 + index as u64, device, Some(index as f64));
        }
        assert_eq!(trends.finish().len(), 2);
        for device in 0..50 {
            push(&mut trends, 60, &device.to_string(), Some(1.0));
        }
        assert_eq!(trends.finish().len(), MAX_DEVICES);
    }

    #[test]
    fn times_before_1970_are_negative() {
        let early = SystemTime::UNIX_EPOCH - Duration::from_millis(1_500);
        assert_eq!(milliseconds(early), -1_500);
    }
}
