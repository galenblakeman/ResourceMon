//! What the app saved, for programs without a window.

use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use resourcemon_core::{History, SystemSample};
use resourcemon_storage::Reader;

use crate::{Devices, Monitoring, settings};

/// The longest time of detailed history that is kept.
pub const MAX_DETAIL: Duration = Duration::from_secs(3_600);

/// The settings of the app and the folder with its files.
pub struct Saved {
    pub folder: PathBuf,
    pub settings: Monitoring,
}

impl Saved {
    pub fn open() -> Result<Self, String> {
        Self::at(&settings::default_path().ok_or("There is no folder for settings.")?)
    }

    /// With another settings file than that of the app.
    pub fn at(path: &Path) -> Result<Self, String> {
        let settings = Monitoring::load(path)
            .map_err(|error| format!("The settings of ResourceMon could not be read: {error}."))?;
        let folder = path.parent().unwrap_or(path).to_owned();
        Ok(Self { folder, settings })
    }

    pub fn captures(&self) -> PathBuf {
        self.folder.join("captures")
    }

    pub fn reader(&self) -> Result<Reader, String> {
        let reader = Reader::open(&self.folder)?;
        reader.ok_or_else(|| "The ResourceMon app has not saved any history yet.".into())
    }

    /// Every reading since a time, at most [`MAX_DETAIL`] ago. Its elapsed seconds count from `now`, so they are
    /// negative.
    pub fn detail(&self, since: SystemTime, now: SystemTime) -> Result<(History, Devices), String> {
        if !self.settings.keep_history {
            let off = "The ResourceMon app does not save detailed history. Turn on \"Keep history across \
                restarts\" in its preferences, or use the one-minute trends.";
            return Err(off.into());
        }
        let since = since.max(now.checked_sub(MAX_DETAIL).unwrap_or(since));
        let recording = self.reader()?.restore(since, now)?;
        let interval = Duration::from_millis(recording.header.interval_ms.into());
        let mut history = History::new(MAX_DETAIL);
        history.restore(recording.samples, interval);
        let none = SystemSample::default();
        let devices = Devices::new(&self.settings, history.latest().unwrap_or(&none));
        Ok((history, devices))
    }
}
