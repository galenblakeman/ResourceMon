//! Hands readings to storage: once a minute the new samples and the finished averages.

use std::{
    sync::mpsc::Receiver,
    time::{Duration, SystemTime},
};

use eframe::egui::Context;
use resourcemon_core::{
    History, LowMeter, ProcessSample, SystemInfo, SystemSample, Trends, UsageMeter, milliseconds,
};
use resourcemon_monitor::measures;
use resourcemon_storage::{Growing, Header, Kinds, Recording, Storage};

use crate::{
    probe::Prober,
    resources::Devices,
    settings::{Monitoring, Store},
};

/// Seconds of samples that a crash can lose.
const SAVE_EVERY: f64 = 60.0;

#[derive(Default)]
pub struct Keeper {
    /// `None` when there is no folder for settings either.
    pub storage: Option<Storage>,
    trends: Trends,
    /// What programs used and is not saved yet.
    usage: UsageMeter,
    /// The hour since 1970 that `usage` belongs to.
    hour: i64,
    /// Samples up to this moment are saved. Those of earlier runs are negative.
    saved: Option<f64>,
    lows: LowMeter,
    /// Processes whose memory kept growing until the last whole hour. Some may have ended since.
    pub growing: Growing,
    finding: Option<Receiver<Growing>>,
    prober: Option<Prober>,
    restored: Option<Receiver<Recording>>,
}

impl Keeper {
    pub fn new(ctx: &Context, store: &Store) -> Self {
        let folder = store.path().and_then(|path| path.parent());
        let ctx = ctx.clone();
        let storage = folder.map(|folder| Storage::open(folder, move || ctx.request_repaint()));
        let settings = &store.settings.monitoring;
        let restored = storage
            .as_ref()
            .filter(|_| settings.keep_history)
            .and_then(|storage| {
                let now = SystemTime::now();
                Some(storage.restore(now.checked_sub(settings.history())?, now))
            });
        Self {
            restored,
            prober: Prober::new(settings.probed().to_vec()),
            finding: storage
                .as_ref()
                .filter(|_| settings.keep_usage)
                .map(Storage::growing),
            storage,
            ..Default::default()
        }
    }

    /// Adds the samples of earlier runs once they are read.
    pub fn restore(&mut self, history: &mut History, interval: Duration) {
        let Some(restored) = &self.restored else {
            return;
        };
        match restored.try_recv() {
            Ok(recording) => {
                let then = Duration::from_millis(recording.header.interval_ms.into());
                history.restore(recording.samples, interval.max(then));
                self.restored = None;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.restored = None,
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }

    #[cfg(all(test, windows))]
    pub fn asks(&self) -> bool {
        self.prober.is_some()
    }

    /// Takes one new sample into the averages of its minute.
    pub fn observe(&mut self, sample: &SystemSample, devices: &Devices, settings: &Monitoring) {
        let (Some(storage), Some(time)) = (&self.storage, sample.time) else {
            return;
        };
        if let Some(prober) = &mut self.prober {
            storage.save_probes(prober.take(time));
        }
        if settings.keep_trends {
            let readings = measures::readings(devices, sample);
            let interval = settings.interval();
            let finished = self.trends.push(time, sample.elapsed, interval, readings);
            storage.save_trends(finished);
        }
    }

    /// Adds what programs used to the present hour.
    pub fn count(
        &mut self,
        sample: &SystemSample,
        processes: Option<&[ProcessSample]>,
        info: &SystemInfo,
        settings: &Monitoring,
    ) {
        let (Some(storage), Some(time), true) = (&self.storage, sample.time, settings.keep_usage)
        else {
            return;
        };
        if let Some(growing) = self
            .finding
            .as_ref()
            .and_then(|found| found.try_recv().ok())
        {
            self.growing = growing;
            self.finding = None;
        }
        let finished = self
            .lows
            .observe(milliseconds(time), processes.unwrap_or_default());
        if let Some((hour, lows)) = processes.and(finished) {
            storage.save_lows(hour, lows);
            self.finding = Some(storage.growing());
        }
        let hour = milliseconds(time).div_euclid(3_600_000);
        if hour != self.hour || self.usage.totals.seconds >= SAVE_EVERY {
            self.save_usage();
            self.hour = hour;
        }
        let interval = settings.interval();
        self.usage
            .observe(sample, processes, info.logical_processors, interval);
    }

    fn save_usage(&mut self) {
        let totals = self.usage.take();
        if let Some(storage) = &self.storage {
            storage.save_usage(self.hour, totals);
        }
    }

    /// Saves the new samples if a minute has passed, or `now`.
    pub fn save(&mut self, history: &History, info: &SystemInfo, settings: &Monitoring, now: bool) {
        let (Some(storage), Some(latest)) = (&self.storage, history.latest()) else {
            return;
        };
        let latest = latest.elapsed;
        let saved = self.saved.unwrap_or(-1e-6);
        if !settings.keep_history || latest <= saved || (!now && latest - saved < SAVE_EVERY) {
            return;
        }
        let new = history.between(saved, latest);
        let new = new.filter(|sample| sample.elapsed > saved).cloned();
        let header = Header {
            interval_ms: settings.interval_ms,
            info: info.clone(),
            ..Default::default()
        };
        storage.record(header, new.collect());
        self.saved = Some(latest);
    }

    /// Follows a change of settings.
    pub fn apply(&mut self, before: &Monitoring, after: &Monitoring) {
        if before.keep_usage && !after.keep_usage {
            self.save_usage();
            self.lows = LowMeter::default();
            self.growing.clear();
        }
        let Some(storage) = &self.storage else { return };
        if before.keep_history && !after.keep_history {
            storage.clear(Kinds {
                recordings: true,
                ..Default::default()
            });
            self.saved = None;
        }
        if before.probed() != after.probed() {
            if let Some(prober) = &mut self.prober {
                storage.save_probes(prober.finish());
            }
            self.prober = Prober::new(after.probed().to_vec());
        }
        if before.keep_trends && !after.keep_trends {
            storage.save_trends(self.trends.finish());
        }
    }

    /// Saves what is left, and waits until it is on the disk.
    pub fn close(&mut self, history: &History, info: &SystemInfo, settings: &Monitoring) {
        self.save(history, info, settings, true);
        self.save_usage();
        if let Some(storage) = self.storage.take() {
            if let Some(prober) = &mut self.prober {
                storage.save_probes(prober.finish());
            }
            if let Some((hour, lows)) = self.lows.take() {
                storage.save_lows(hour, lows);
            }
            storage.save_trends(self.trends.finish());
        }
    }
}

#[cfg(test)]
mod tests {
    use resourcemon_storage::Reader;

    use super::*;

    #[test]
    fn usage_is_saved_by_the_hour_and_when_the_app_closes() {
        let folder = tempfile::tempdir().unwrap();
        let mut keeper = Keeper {
            storage: Some(Storage::open(folder.path(), || {})),
            ..Default::default()
        };
        let info = SystemInfo {
            logical_processors: 2,
            ..Default::default()
        };
        let settings = Monitoring::default();
        let now = SystemTime::now();
        let hour = milliseconds(now) / 3_600_000;
        let mut process = ProcessSample::default();
        process.usage.cpu = Some(50.0);
        // The end of the hour before, and the beginning of this one.
        for (second, seconds) in [(0, -2), (1, -1), (2, 0), (3, 1)] {
            let time = hour * 3_600 + seconds;
            let mut sample = SystemSample {
                elapsed: f64::from(second),
                time: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(time as u64)),
                ..Default::default()
            };
            sample.cpu.total = Some(100.0);
            keeper.count(&sample, Some(&[process.clone()]), &info, &settings);
        }
        keeper.close(&History::new(Duration::from_secs(60)), &info, &settings);
        let reader = Reader::open(folder.path()).unwrap().unwrap();
        for hour in [hour - 1, hour] {
            let totals = reader.usage(hour, hour + 1).unwrap();
            assert_eq!((totals.seconds, totals.busy), (2.0, 4.0));
            assert_eq!(totals.programs[""].cpu, 2.0);
        }
        let both = reader.usage(hour - 1, hour + 1).unwrap();
        assert_eq!(both.programs[""].processes, 1, "it is one process");
    }

    #[test]
    fn growing_memory_is_found_across_hours() {
        let folder = tempfile::tempdir().unwrap();
        let mut keeper = Keeper {
            storage: Some(Storage::open(folder.path(), || {})),
            ..Default::default()
        };
        let (info, settings) = (SystemInfo::default(), Monitoring::default());
        let mut process = ProcessSample::default();
        let mut look = |keeper: &mut Keeper, ago: u32| {
            let time = SystemTime::now() - ago * Duration::from_secs(3_600);
            let sample = SystemSample {
                time: Some(time),
                ..Default::default()
            };
            process.private = Some(u64::from(20 - ago) << 30);
            keeper.count(&sample, Some(&[process.clone()]), &info, &settings);
        };
        for ago in (1..=14).rev() {
            look(&mut keeper, ago);
            // Storage takes the work of one hour at a time here.
            if let Some(found) = keeper.finding.take() {
                found.recv_timeout(Duration::from_secs(20)).unwrap();
            }
        }
        for _ in 0..500 {
            // The hour that this one ends is the last that is needed.
            look(&mut keeper, 0);
            if !keeper.growing.is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the growth was not found");
    }
}
