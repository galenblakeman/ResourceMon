//! Saves minute averages and what programs used. The app does this while it is open, and the background service always.

use std::{sync::Arc, time::Duration};

use resourcemon_core::{
    History, LowMeter, MinuteMeter, ProcessSample, SystemInfo, SystemSample, Trends, UsageMeter,
    milliseconds,
};
use resourcemon_storage::{Header, Kinds, Storage};

use crate::{Devices, measures, spikes::Spikes};

/// Seconds of samples and usage that a crash can lose.
const SAVE_EVERY: f64 = 60.0;

pub struct Recorder {
    pub storage: Storage,
    trends: Trends,
    /// Samples up to this moment are saved. Those of earlier runs are negative.
    saved: Option<f64>,
    /// What programs used and is not saved yet.
    usage: UsageMeter,
    /// The hour since 1970 that `usage` belongs to.
    hour: i64,
    lows: LowMeter,
    spikes: Spikes,
    /// The busiest programs of the present minute.
    minutes: MinuteMeter,
}

impl Recorder {
    pub fn new(storage: Storage) -> Self {
        Self {
            storage,
            trends: Trends::default(),
            saved: None,
            usage: UsageMeter::default(),
            hour: 0,
            lows: LowMeter::default(),
            spikes: Spikes::default(),
            minutes: MinuteMeter::default(),
        }
    }

    /// Saves the new samples if a minute has passed, or `now`.
    pub fn save(&mut self, history: &History, info: &SystemInfo, interval: Duration, now: bool) {
        let Some(latest) = history.latest().map(|sample| sample.elapsed) else {
            return;
        };
        let saved = self.saved.unwrap_or(-1e-6);
        if latest <= saved || (!now && latest - saved < SAVE_EVERY) {
            return;
        }
        let new = history.between(saved, latest);
        let new = new.filter(|sample| sample.elapsed > saved).cloned();
        let header = Header {
            interval_ms: interval.as_millis() as u32,
            info: info.clone(),
            ..Default::default()
        };
        self.storage.record(header, new.collect());
        self.saved = Some(latest);
    }

    /// Deletes all samples, because they are not to be kept any more.
    pub fn stop_samples(&mut self) {
        self.storage.clear(Kinds {
            recordings: true,
            ..Default::default()
        });
        self.saved = None;
    }

    /// Deletes all events of the log, because they are not to be kept any more.
    pub fn stop_events(&mut self) {
        self.storage.clear(Kinds {
            events: true,
            ..Default::default()
        });
    }

    /// Looks for a peak in the newest sample of the history, and keeps the seconds around it.
    pub fn watch(
        &mut self,
        history: &History,
        processes: Option<&[ProcessSample]>,
        info: &SystemInfo,
        devices: &Devices,
        interval: Duration,
    ) {
        self.spikes
            .observe(history, processes, info, devices, interval, &self.storage);
    }

    /// Saves a peak whose end is not known yet, because no more samples follow.
    pub fn finish_spikes(&mut self, history: &History) {
        self.spikes.finish(history, &self.storage);
    }

    /// Deletes all peaks, because they are not to be kept any more.
    pub fn stop_spikes(&mut self) {
        self.spikes = Spikes::default();
        self.storage.clear(Kinds {
            spikes: true,
            ..Default::default()
        });
    }

    /// Takes the busiest programs of one new sample into those of its minute.
    pub fn rank(&mut self, sample: &SystemSample, interval: Duration) {
        if let Some(minute) = self.minutes.push(sample, interval) {
            self.storage.save_minute(minute);
        }
    }

    /// Deletes the programs of all minutes, because they are not to be kept any more.
    pub fn stop_minutes(&mut self) {
        self.minutes = MinuteMeter::default();
        self.storage.clear(Kinds {
            minutes: true,
            ..Default::default()
        });
    }

    /// Takes one new sample into the averages of its minute.
    pub fn observe(&mut self, sample: &SystemSample, devices: &Devices, interval: Duration) {
        self.average(sample, interval, measures::readings(devices, sample));
    }

    /// As [`Self::observe`], and every volume too, for the service, which does not know the choices of the user.
    pub fn observe_all(&mut self, sample: &SystemSample, devices: &Devices, interval: Duration) {
        let readings = measures::readings(devices, sample).chain(measures::volumes(sample));
        self.average(sample, interval, readings);
    }

    fn average(
        &mut self,
        sample: &SystemSample,
        interval: Duration,
        readings: impl Iterator<Item = (&'static str, Arc<str>, Option<f64>)>,
    ) {
        let Some(time) = sample.time else { return };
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
        // Without a list nothing is known, not even that programs ended.
        let finished = processes.and_then(|processes| self.lows.observe(time, processes));
        let saved = finished.is_some();
        if let Some((hour, lows)) = finished {
            self.storage.save_lows(hour, lows);
        }
        let hour = time.div_euclid(3_600_000);
        if hour != self.hour || self.usage.totals.seconds >= SAVE_EVERY {
            self.save_usage();
            if hour != self.hour {
                self.usage.recount();
            }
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
        if let Some(minute) = self.minutes.finish() {
            self.storage.save_minute(minute);
        }
        self.stop_trends();
    }
}
