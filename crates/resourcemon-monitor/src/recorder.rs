//! Saves minute averages and what programs used. The app does this while it is open, and the background service always.

use std::time::Duration;

use resourcemon_core::{
    LowMeter, ProcessSample, SystemInfo, SystemSample, Trends, UsageMeter, milliseconds,
};
use resourcemon_storage::Storage;

use crate::{Devices, measures};

/// Seconds of usage that a crash can lose.
const SAVE_EVERY: f64 = 60.0;

pub struct Recorder {
    pub storage: Storage,
    trends: Trends,
    /// What programs used and is not saved yet.
    usage: UsageMeter,
    /// The hour since 1970 that `usage` belongs to.
    hour: i64,
    lows: LowMeter,
}

impl Recorder {
    pub fn new(storage: Storage) -> Self {
        Self {
            storage,
            trends: Trends::default(),
            usage: UsageMeter::default(),
            hour: 0,
            lows: LowMeter::default(),
        }
    }

    /// Takes one new sample into the averages of its minute.
    pub fn observe(&mut self, sample: &SystemSample, devices: &Devices, interval: Duration) {
        let Some(time) = sample.time else { return };
        let readings = measures::readings(devices, sample);
        let finished = self.trends.push(time, sample.elapsed, interval, readings);
        self.storage.save_trends(finished);
    }

    /// Adds what programs used to the present hour. Returns whether the least memory of one more hour is saved.
    pub fn count(
        &mut self,
        sample: &SystemSample,
        processes: Option<&[ProcessSample]>,
        info: &SystemInfo,
        interval: Duration,
    ) -> bool {
        let Some(time) = sample.time.map(milliseconds) else {
            return false;
        };
        let finished = self.lows.observe(time, processes.unwrap_or_default());
        let finished = processes.and(finished);
        let saved = finished.is_some();
        if let Some((hour, lows)) = finished {
            self.storage.save_lows(hour, lows);
        }
        let hour = time.div_euclid(3_600_000);
        if hour != self.hour || self.usage.totals.seconds >= SAVE_EVERY {
            self.save_usage();
            self.hour = hour;
        }
        self.usage
            .observe(sample, processes, info.logical_processors, interval);
        saved
    }

    fn save_usage(&mut self) {
        let totals = self.usage.take();
        self.storage.save_usage(self.hour, totals);
    }

    /// Ends the averages, because no more samples follow for now.
    pub fn stop_trends(&mut self) {
        self.storage.save_trends(self.trends.finish());
    }

    /// Ends counting what programs use.
    pub fn stop_usage(&mut self) {
        self.save_usage();
        self.lows = LowMeter::default();
    }

    /// Saves what is left, and waits until it is on the disk.
    pub fn close(mut self) {
        self.save_usage();
        if let Some((hour, lows)) = self.lows.take() {
            self.storage.save_lows(hour, lows);
        }
        self.stop_trends();
    }
}
