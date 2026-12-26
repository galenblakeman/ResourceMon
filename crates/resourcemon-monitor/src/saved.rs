//! What the app saved, for programs without a window.

use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use resourcemon_core::{History, SystemSample};
use resourcemon_storage::{FILE, Reader};

use crate::{Devices, Monitoring, measures::time, settings};

/// The longest time of detailed history that is kept.
pub const MAX_DETAIL: Duration = Duration::from_secs(3_600);

/// The settings of the app and the folder with its files.
pub struct Saved {
    pub folder: PathBuf,
    /// The folder of the background service.
    pub beside: Option<PathBuf>,
    /// Another history than that of the app and the service.
    pub file: Option<PathBuf>,
    pub settings: Monitoring,
}

impl Saved {
    pub fn open() -> Result<Self, String> {
        let path = settings::default_path().ok_or("There is no folder for settings.")?;
        Ok(Self {
            beside: resourcemon_storage::background(),
            ..Self::at(&path)?
        })
    }

    /// With another settings file than that of the app, and without the background service.
    pub fn at(path: &Path) -> Result<Self, String> {
        let settings = Monitoring::load(path)
            .map_err(|error| format!("The settings of ResourceMon could not be read: {error}."))?;
        let folder = path.parent().unwrap_or(path).to_owned();
        Ok(Self {
            folder,
            beside: None,
            file: None,
            settings,
        })
    }

    /// The history in another place, such as a copy from another computer: the file, or the folder that has it.
    pub fn elsewhere(self, place: &Path) -> Result<Self, String> {
        let file = if place.is_dir() {
            place.join(FILE)
        } else {
            place.to_owned()
        };
        if !file.is_file() {
            return Err(format!("There is no history file {}.", file.display()));
        }
        Ok(Self {
            file: Some(file),
            ..self
        })
    }

    /// Until when the history goes: now, or for another file its newest reading.
    pub fn end(&self) -> Result<SystemTime, String> {
        if self.file.is_none() {
            return Ok(SystemTime::now());
        }
        let bounds = self.reader()?.bounds()?;
        let minute = bounds.minutes.map(|(_, last)| last.saturating_mul(60_000));
        let newest = bounds
            .newest
            .max(minute)
            .ok_or("There is nothing in this history.")?;
        Ok(time(newest))
    }

    pub fn captures(&self) -> PathBuf {
        self.settings.incidents(&self.folder)
    }

    pub fn reader(&self) -> Result<Reader, String> {
        if let Some(file) = &self.file {
            return Reader::open_file(file);
        }
        let reader = Reader::open(&self.folder, self.beside.as_deref())?;
        reader.ok_or_else(|| "ResourceMon has not saved any history yet.".into())
    }

    /// Every reading since a time, at most [`MAX_DETAIL`] ago. Its elapsed seconds count from `now`, so they are
    /// negative.
    pub fn detail(&self, since: SystemTime, now: SystemTime) -> Result<(History, Devices), String> {
        let reader = self.reader();
        let background = reader.as_ref().ok().map(Reader::background).transpose()?;
        let background = background
            .flatten()
            .is_some_and(|saved| saved.newest.is_some());
        if !self.settings.keep_history && !background && self.file.is_none() {
            let off = "The ResourceMon app does not save detailed history. Turn on \"Keep history across \
                restarts\" in its preferences, or use the one-minute trends.";
            return Err(off.into());
        }
        let since = since.max(now.checked_sub(MAX_DETAIL).unwrap_or(since));
        let recording = reader?.restore(since, now)?;
        let interval = Duration::from_millis(recording.header.interval_ms.into());
        let mut history = History::new(MAX_DETAIL);
        history.restore(recording.samples, interval);
        let none = SystemSample::default();
        let devices = Devices::new(&self.settings, history.latest().unwrap_or(&none));
        Ok((history, devices))
    }
}
