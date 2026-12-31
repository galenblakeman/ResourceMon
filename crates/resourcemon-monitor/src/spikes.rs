//! Keeps the seconds around each time that something was at its limit, if the user wants that. The programs behind a peak
//! are then still known days later, when only the averages of its minute are left otherwise.

use std::time::Duration;

use resourcemon_core::{History, Metric, Reading, Rule, Rules, SystemInfo, SystemSample};
use resourcemon_storage::{Header, Storage};

use crate::{
    captures::{self, resource, value},
    devices::Devices,
    diagnosis::CHECKS,
    lang,
    settings::Monitoring,
};

/// How long something must be at its limit, in seconds.
pub const HOLD: u32 = 3;
/// Seconds that are kept before the peak and after it was noticed. A diagnosis looks at 15 on both sides.
const BEFORE: f64 = 20.0;
const AFTER: f64 = 15.0;
/// One that goes on, or others that follow at once, are kept together up to so many seconds.
const LONGEST: f64 = 120.0;
/// How long the same limit is not noticed again.
const COOLDOWN: Duration = Duration::from_secs(120);

struct Pending {
    metric: Metric,
    devices: Devices,
    header: Header,
    from: f64,
    until: f64,
}

/// Notices peaks by the limits that a diagnosis uses.
pub struct Spikes {
    rules: Rules,
    pending: Option<Pending>,
}

impl Default for Spikes {
    fn default() -> Self {
        let mut rules = Rule::defaults();
        rules.retain(|rule| CHECKS.iter().any(|(metric, ..)| *metric == rule.metric));
        for rule in &mut rules {
            (rule.on, rule.seconds) = (true, HOLD);
        }
        Self {
            rules: Rules::new(&rules, COOLDOWN),
            pending: None,
        }
    }
}

impl Spikes {
    /// Looks at the newest sample, and saves a peak once what followed it is known.
    pub fn observe(
        &mut self,
        history: &History,
        info: &SystemInfo,
        devices: &Devices,
        interval: Duration,
        storage: &Storage,
    ) {
        let Some(sample) = history.latest() else {
            return;
        };
        let fired = self.rules.observe(&Reading {
            elapsed: sample.elapsed,
            interval,
            machine: &|metric| value(metric, devices, sample),
            disks: &sample.disks,
            processes: None,
            logical_processors: info.logical_processors.max(1),
            services: None,
        });
        for fired in fired {
            let until = sample.elapsed + AFTER;
            if let Some(pending) = &mut self.pending {
                pending.until = until.min(pending.from + LONGEST);
                continue;
            }
            let settings = Monitoring::default();
            self.pending = Some(Pending {
                metric: fired.rule.metric,
                devices: devices.clone(),
                header: Header {
                    saved: sample.time,
                    reason: lang::in_english(|| captures::describe(&fired, devices, &settings)),
                    resource: resource(fired.rule.metric).key().into(),
                    disks: devices.volumes(),
                    moment: Some(fired.peak_at),
                    interval_ms: interval.as_millis() as u32,
                    info: info.clone(),
                    events: None,
                },
                from: fired.peak_at - BEFORE,
                until,
            });
        }
        let due = |pending: &mut Pending| pending.until <= sample.elapsed;
        if self.pending.as_mut().is_some_and(due) {
            self.finish(history, storage);
        }
    }

    /// Saves what is there of a peak that is still followed.
    pub fn finish(&mut self, history: &History, storage: &Storage) {
        if let Some(mut pending) = self.pending.take() {
            let samples = history.between(pending.from, pending.until);
            let samples: Vec<SystemSample> = samples.cloned().collect();
            // It was noticed before it was over, so the highest reading can have come later.
            let value = |sample: &SystemSample| value(pending.metric, &pending.devices, sample);
            let values = samples
                .iter()
                .filter_map(|sample| Some((sample.elapsed, value(sample)?)));
            let highest = values.reduce(|one, next| if next.1 > one.1 { next } else { one });
            pending.header.moment = highest.map(|(at, _)| at).or(pending.header.moment);
            storage.save_spike(pending.header, samples);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use resourcemon_core::{Apps, ProcessSample, milliseconds};
    use resourcemon_storage::{Kept, Kinds, Reader};

    use super::*;
    use crate::{diagnosis, recorder::Recorder, saved::Saved};

    const SECOND: Duration = Duration::from_secs(1);
    const PEAK: u32 = 60;

    /// Two minutes from `start` on with a peak of seven seconds, as the app would read them.
    fn day_before(folder: &std::path::Path, start: SystemTime) {
        let storage = Storage::open(folder, None, || {});
        storage.keep(Kept::default());
        let mut recorder = Recorder::new(storage);
        let mut history = History::new(Duration::from_secs(120));
        let devices = Devices::default();
        let info = SystemInfo::default();
        for second in 0..120 {
            let peak = (PEAK - 3..=PEAK + 3).contains(&second);
            let process = |name: &str, cpu| {
                let mut process = ProcessSample {
                    name: name.into(),
                    ..Default::default()
                };
                process.usage.cpu = Some(cpu);
                process
            };
            let mut processes = vec![process("quiet.exe", 2.0)];
            if peak {
                processes.push(process("renderer.exe", 80.0));
            }
            let mut sample = SystemSample {
                elapsed: second.into(),
                time: Some(start + SECOND * second),
                apps: Apps::new(&processes),
                ..Default::default()
            };
            let more = if second == PEAK { 1.0 } else { 0.0 };
            sample.cpu.total = Some(if peak { 95.0 + more } else { 5.0 });
            recorder.observe(&sample, &devices, SECOND);
            history.push(sample, SECOND);
            recorder.watch(&history, &info, &devices, SECOND);
        }
        recorder.finish_spikes(&history);
        recorder.close();
    }

    #[test]
    fn a_peak_can_be_diagnosed_the_next_day() {
        let folder = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        let start = now - Duration::from_secs(26 * 3_600);
        day_before(folder.path(), start);
        // Another start of the app, which cleans up.
        let storage = Storage::open(folder.path(), None, || {});
        storage.keep(Kept::default());
        storage.save_events(vec![]);
        drop(storage);

        let saved = Saved::at(&folder.path().join("settings.toml")).unwrap();
        let peak = start + SECOND * PEAK;
        let found = diagnosis::past(&saved, peak, now).unwrap();
        assert_eq!(found["source"], diagnosis::SPIKE, "{found}");
        assert_eq!(found["evidence"], "sufficient");
        let cpu = &found["findings"][0];
        assert_eq!(cpu["programs"][0]["name"], "renderer.exe");
        assert_eq!(cpu["peak"], 96.0);
        // Someone who only knows the minute is told where the programs are.
        let near = peak + SECOND * 45;
        let found = diagnosis::past(&saved, near, now).unwrap();
        assert_eq!(found["spikes_nearby_utc"][0], crate::format::utc(peak));
        let reader = saved.reader().unwrap();
        let nothing = reader.spike(peak - Duration::from_secs(600)).unwrap();
        assert!(nothing.is_none());
    }

    #[test]
    fn peaks_are_deleted_by_age_and_when_nobody_wants_them() {
        let folder = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        let hours = |hours: u64| now - Duration::from_secs(hours * 3_600);
        day_before(folder.path(), hours(50));
        day_before(folder.path(), hours(2));
        let left = || {
            let reader = Reader::open(folder.path(), None).unwrap().unwrap();
            reader.spikes(0, milliseconds(now)).unwrap().len()
        };
        assert_eq!(left(), 2);
        let storage = Storage::open(folder.path(), None, || {});
        storage.keep(Kept {
            spikes: 1,
            ..Kept::default()
        });
        drop(storage);
        assert_eq!(left(), 1, "one was older than a day");
        let storage = Storage::open(folder.path(), None, || {});
        storage.clear(Kinds {
            spikes: true,
            ..Default::default()
        });
        drop(storage);
        assert_eq!(left(), 0);
        assert!(!Monitoring::default().keep_spikes, "off at first");
    }
}
