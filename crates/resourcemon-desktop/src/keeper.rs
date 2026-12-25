//! Hands readings to storage: once a minute the new samples and the finished averages.

use std::{
    sync::mpsc::Receiver,
    time::{Duration, SystemTime},
};

use eframe::egui::Context;
use resourcemon_core::{History, SystemInfo, SystemSample, Trends};
use resourcemon_monitor::measures;
use resourcemon_storage::{Header, Recording, Storage};

use crate::{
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
    /// Samples up to this moment are saved. Those of earlier runs are negative.
    saved: Option<f64>,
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
            storage,
            restored,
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

    /// Takes one new sample into the averages of its minute.
    pub fn observe(&mut self, sample: &SystemSample, devices: &Devices, settings: &Monitoring) {
        let (Some(storage), Some(time)) = (&self.storage, sample.time) else {
            return;
        };
        if settings.keep_trends {
            let readings = measures::readings(devices, sample);
            let interval = settings.interval();
            let finished = self.trends.push(time, sample.elapsed, interval, readings);
            storage.save_trends(finished);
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
        let Some(storage) = &self.storage else { return };
        if before.keep_history && !after.keep_history {
            storage.clear(true, false);
            self.saved = None;
        }
        if before.keep_trends && !after.keep_trends {
            storage.save_trends(self.trends.finish());
        }
    }

    /// Saves what is left, and waits until it is on the disk.
    pub fn close(&mut self, history: &History, info: &SystemInfo, settings: &Monitoring) {
        self.save(history, info, settings, true);
        if let Some(storage) = self.storage.take() {
            storage.save_trends(self.trends.finish());
        }
    }
}
