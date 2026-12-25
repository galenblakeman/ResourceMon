//! Hands readings to storage: once a minute the new samples and the finished averages.

use std::{
    path::PathBuf,
    sync::mpsc::Receiver,
    time::{Duration, SystemTime},
};

use eframe::egui::Context;
use resourcemon_core::{History, ProbeOutcome, ProcessSample, SystemInfo, SystemSample};
use resourcemon_monitor::{probe::Prober, recorder::Recorder};
use resourcemon_storage::{Growing, Header, Kinds, Recording, Storage};

use crate::{
    resources::Devices,
    settings::{Monitoring, Store},
};

/// Seconds of samples that a crash can lose.
const SAVE_EVERY: f64 = 60.0;
/// After this long the background service has saved what it read until the app started.
const SETTLED: f64 = 75.0;

#[derive(Default)]
pub struct Keeper {
    /// `None` when there is no folder for settings either.
    recorder: Option<Recorder>,
    /// Samples up to this moment are saved. Those of earlier runs are negative.
    saved: Option<f64>,
    /// Processes whose memory kept growing until the last whole hour. Some may have ended since.
    pub growing: Growing,
    finding: Option<Receiver<Growing>>,
    prober: Option<Prober>,
    restored: Option<Receiver<Recording>>,
    /// From when until when the last minute before the start is still missing.
    unsettled: Option<[SystemTime; 2]>,
}

/// The folder of the background service. Tests must not read what it saved.
pub fn beside() -> Option<PathBuf> {
    resourcemon_storage::background().filter(|_| !cfg!(test))
}

impl Keeper {
    pub fn storage(&self) -> Option<&Storage> {
        self.recorder.as_ref().map(|recorder| &recorder.storage)
    }

    #[cfg(test)]
    pub fn save_in(&mut self, folder: &std::path::Path) {
        self.recorder = Some(Recorder::new(Storage::open(folder, None, || {})));
    }

    pub fn new(ctx: &Context, store: &Store) -> Self {
        let folder = store.path().and_then(|path| path.parent());
        let ctx = ctx.clone();
        let storage =
            folder.map(|folder| Storage::open(folder, beside(), move || ctx.request_repaint()));
        let settings = &store.settings.monitoring;
        // What the app does not keep itself, the service may have.
        let now = SystemTime::now();
        let since = now.checked_sub(settings.history());
        let restored = storage
            .as_ref()
            .zip(since)
            .map(|(storage, since)| storage.restore(since, now));
        Self {
            restored,
            unsettled: since
                .filter(|_| beside().is_some_and(|folder| folder.exists()))
                .map(|since| [since, now]),
            prober: Prober::new(settings.probed().to_vec(), resourcemon_collectors::probe),
            finding: storage
                .as_ref()
                .filter(|_| settings.keep_usage)
                .map(Storage::growing),
            recorder: storage.map(Recorder::new),
            ..Default::default()
        }
    }

    /// Adds the samples of earlier runs once they are read.
    pub fn restore(&mut self, history: &mut History, interval: Duration) {
        let settled = history
            .latest()
            .is_some_and(|latest| latest.elapsed >= SETTLED);
        if settled
            && self.restored.is_none()
            && let Some([since, started]) = self.unsettled.take()
        {
            let storage = self.recorder.as_ref().map(|recorder| &recorder.storage);
            self.restored = storage.map(|storage| storage.restore(since, started));
        }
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

    /// Takes one new sample into the averages of its minute. Returns what addresses answered since the last one.
    pub fn observe(
        &mut self,
        sample: &SystemSample,
        devices: &Devices,
        settings: &Monitoring,
    ) -> Vec<(String, ProbeOutcome)> {
        let (Some(recorder), Some(time)) = (&mut self.recorder, sample.time) else {
            return Vec::new();
        };
        let mut heard = Vec::new();
        if let Some(prober) = &mut self.prober {
            recorder.storage.save_probes(prober.take(time));
            heard.append(&mut prober.heard);
        }
        if settings.keep_trends {
            recorder.observe(sample, devices, settings.interval());
        }
        heard
    }

    /// Adds what programs used to the present hour.
    pub fn count(
        &mut self,
        sample: &SystemSample,
        processes: Option<&[ProcessSample]>,
        info: &SystemInfo,
        settings: &Monitoring,
    ) {
        let (Some(recorder), true) = (&mut self.recorder, settings.keep_usage) else {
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
        if recorder.count(sample, processes, info, settings.interval()) {
            self.finding = Some(recorder.storage.growing());
        }
    }

    /// Saves the new samples if a minute has passed, or `now`.
    pub fn save(&mut self, history: &History, info: &SystemInfo, settings: &Monitoring, now: bool) {
        let (Some(recorder), Some(latest)) = (&self.recorder, history.latest()) else {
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
        recorder.storage.record(header, new.collect());
        self.saved = Some(latest);
    }

    /// Follows a change of settings.
    pub fn apply(&mut self, before: &Monitoring, after: &Monitoring) {
        let Some(recorder) = &mut self.recorder else {
            return;
        };
        if before.keep_usage && !after.keep_usage {
            recorder.stop_usage();
            self.growing.clear();
        }
        if before.keep_history && !after.keep_history {
            recorder.storage.clear(Kinds {
                recordings: true,
                ..Default::default()
            });
            self.saved = None;
        }
        if before.probed() != after.probed() {
            if let Some(prober) = &mut self.prober {
                recorder.storage.save_probes(prober.finish());
            }
            self.prober = Prober::new(after.probed().to_vec(), resourcemon_collectors::probe);
        }
        if before.keep_trends && !after.keep_trends {
            recorder.stop_trends();
        }
    }

    /// Saves what is left, and waits until it is on the disk.
    pub fn close(&mut self, history: &History, info: &SystemInfo, settings: &Monitoring) {
        self.save(history, info, settings, true);
        if let Some(recorder) = self.recorder.take() {
            if let Some(prober) = &mut self.prober {
                recorder.storage.save_probes(prober.finish());
            }
            recorder.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use resourcemon_core::milliseconds;
    use resourcemon_storage::Reader;

    use super::*;

    #[test]
    fn usage_is_saved_by_the_hour_and_when_the_app_closes() {
        let folder = tempfile::tempdir().unwrap();
        let mut keeper = Keeper::default();
        keeper.save_in(folder.path());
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
        let reader = Reader::open(folder.path(), None).unwrap().unwrap();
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
        let mut keeper = Keeper::default();
        keeper.save_in(folder.path());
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
