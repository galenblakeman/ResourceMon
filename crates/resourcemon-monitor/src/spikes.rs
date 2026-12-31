//! Keeps the seconds around each time that something was at its limit, that an app did not answer or that the readings stood
//! still, if the user wants that. The programs of that moment are then still known days later, when only the averages of
//! its minute are left otherwise.

use std::time::Duration;

use resourcemon_core::{
    History, Metric, ProcessSample, Reading, Rule, Rules, SystemInfo, SystemSample,
};
use resourcemon_storage::{Header, Peak, Storage};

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
/// How the reasons of freezes begin and end. They are saved, so a change must still know the old ones.
const NO_READINGS: &str = "No readings for ";
const NO_RESPONSE: &str = " did not respond";

struct Pending {
    /// What has a highest reading. `None` after the readings stood still, which is then the moment.
    metric: Option<Metric>,
    devices: Devices,
    header: Header,
    from: f64,
    until: f64,
}

/// What was noticed at a sample.
struct Noticed {
    metric: Option<Metric>,
    reason: String,
    resource: &'static str,
    at: f64,
    /// Where the seconds before it begin.
    from: f64,
}

/// Notices peaks by the limits that a diagnosis uses, and what makes a computer feel frozen without one.
pub struct Spikes {
    rules: Rules,
    /// When the readings stood still last.
    stalled: Option<f64>,
    pending: Option<Pending>,
}

impl Default for Spikes {
    fn default() -> Self {
        let mut rules = Rule::defaults();
        rules.retain(|rule| {
            matches!(rule.metric, Metric::AnyProgram | Metric::NotResponding)
                || CHECKS.iter().any(|(metric, ..)| *metric == rule.metric)
        });
        for rule in &mut rules {
            rule.on = true;
            rule.seconds = match rule.metric {
                // Many programs use one processor for a moment, and starting one reads its files as paging does, so these
                // keep their longer time.
                Metric::AnyProgram | Metric::Paging => rule.seconds,
                // Windows itself waits five seconds before it says so.
                Metric::NotResponding => 1,
                _ => HOLD,
            };
        }
        Self {
            rules: Rules::new(&rules, COOLDOWN),
            stalled: None,
            pending: None,
        }
    }
}

impl Spikes {
    /// Looks at the newest sample with its processes, and saves a peak once what followed it is known.
    pub fn observe(
        &mut self,
        history: &History,
        processes: Option<&[ProcessSample]>,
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
            processes,
            logical_processors: info.logical_processors.max(1),
            services: None,
        });
        let mut noticed: Vec<Noticed> = Vec::new();
        for fired in fired {
            let reason = match (fired.rule.metric, &fired.program) {
                (Metric::NotResponding, Some(program)) => format!("{program}{NO_RESPONSE}"),
                _ => {
                    let settings = Monitoring::default();
                    lang::in_english(|| captures::describe(&fired, devices, &settings))
                }
            };
            noticed.push(Noticed {
                metric: Some(fired.rule.metric),
                reason,
                resource: resource(fired.rule.metric).key(),
                at: fired.peak_at,
                from: fired.peak_at - BEFORE,
            });
        }
        let cooled = |last: f64| sample.elapsed - last >= COOLDOWN.as_secs_f64();
        if let Some(seconds) = sample.stalled.filter(|_| self.stalled.is_none_or(cooled)) {
            self.stalled = Some(sample.elapsed);
            noticed.push(Noticed {
                metric: None,
                reason: no_readings(seconds),
                resource: resource(Metric::Cpu).key(),
                at: sample.elapsed,
                from: sample.elapsed - f64::from(seconds) - BEFORE,
            });
        }
        for noticed in noticed {
            let until = sample.elapsed + AFTER;
            if let Some(pending) = &mut self.pending {
                // A freeze can be longer than that, and the reading that tells it comes after it.
                let most = match noticed.metric {
                    Some(_) => pending.from + LONGEST,
                    None => until,
                };
                pending.until = pending.until.max(until.min(most));
                pending.header.reason += &format!("; {}", noticed.reason);
                if noticed.metric.is_none() {
                    (pending.metric, pending.header.moment) = (None, Some(noticed.at));
                }
                continue;
            }
            self.pending = Some(Pending {
                metric: noticed.metric,
                devices: devices.clone(),
                header: Header {
                    saved: sample.time,
                    reason: noticed.reason,
                    resource: noticed.resource.into(),
                    disks: devices.volumes(),
                    moment: Some(noticed.at),
                    interval_ms: interval.as_millis() as u32,
                    info: info.clone(),
                    events: None,
                },
                from: noticed.from,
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
            let value = |sample: &SystemSample| value(pending.metric?, &pending.devices, sample);
            let values = samples
                .iter()
                .filter_map(|sample| Some((sample.elapsed, value(sample)?)));
            let highest = values.reduce(|one, next| if next.1 > one.1 { next } else { one });
            pending.header.moment = highest.map(|(at, _)| at).or(pending.header.moment);
            storage.save_spike(pending.header, samples);
        }
    }
}

/// Whether readings stood still or an app did not respond, also during a peak.
pub fn is_freeze(peak: &Peak) -> bool {
    let mut reasons = peak.reason.split("; ");
    reasons.any(|one| one.starts_with(NO_READINGS) || one.ends_with(NO_RESPONSE))
}

/// The first `most` to list: freezes before what was only busy, or a day of work would hide them.
pub fn freezes_first(mut peaks: Vec<Peak>, most: usize) -> Vec<Peak> {
    peaks.sort_by_key(|peak| !is_freeze(peak));
    peaks.truncate(most);
    peaks
}

/// What to call it when the readings stood still. Whether the computer did, nobody can tell from here.
pub(crate) fn no_readings(seconds: f32) -> String {
    format!("{NO_READINGS}{seconds:.0} s")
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
            recorder.watch(&history, Some(&processes), &info, &devices, SECOND);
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

    /// Watches one reading a second, but those that `leave_out` tells, and returns what was kept.
    fn kept(
        seconds: u32,
        leave_out: impl Fn(u32) -> bool,
        read: impl Fn(u32, &mut SystemSample) -> Vec<ProcessSample>,
    ) -> (
        tempfile::TempDir,
        Vec<resourcemon_storage::Peak>,
        SystemTime,
    ) {
        let folder = tempfile::tempdir().unwrap();
        let start = SystemTime::now() - Duration::from_secs(3_600);
        let mut recorder = Recorder::new(Storage::open(folder.path(), None, || {}));
        let mut history = History::new(Duration::from_secs(300));
        let info = SystemInfo {
            logical_processors: 16,
            ..Default::default()
        };
        for second in (0..seconds).filter(|second| !leave_out(*second)) {
            let mut sample = SystemSample {
                elapsed: second.into(),
                time: Some(start + SECOND * second),
                ..Default::default()
            };
            sample.cpu.total = Some(6.0);
            let processes = read(second, &mut sample);
            sample.apps = Apps::new(&processes);
            sample.hung = resourcemon_core::hung(&processes);
            history.push(sample, SECOND);
            recorder.watch(
                &history,
                Some(&processes),
                &info,
                &Devices::default(),
                SECOND,
            );
        }
        recorder.finish_spikes(&history);
        recorder.close();
        let reader = Reader::open(folder.path(), None).unwrap();
        let peaks = reader.map(|reader| reader.peaks().unwrap());
        (folder, peaks.unwrap_or_default(), start)
    }

    fn program(name: &str, cpu: f32, hung: bool) -> ProcessSample {
        let mut process = ProcessSample {
            name: name.into(),
            hung: Some(hung),
            ..Default::default()
        };
        process.usage.cpu = Some(cpu);
        process
    }

    #[test]
    fn a_freeze_with_an_idle_processor_is_kept_and_explained() {
        let frozen = 60..69;
        let (folder, peaks, start) = kept(
            120,
            |second| frozen.contains(&second),
            |second, sample| {
                sample.stalled = (second == 69).then_some(9.0);
                vec![program("editor.exe", 1.0, false)]
            },
        );
        assert_eq!(peaks.len(), 1);
        assert_eq!(peaks[0].reason, "No readings for 9 s");
        // The background service went on, because only the app stood still.
        let service = tempfile::tempdir().unwrap();
        let storage = Storage::open(service.path(), None, || {});
        let went_on = (40..100).step_by(2).map(|second| {
            let mut sample = SystemSample {
                elapsed: second.into(),
                time: Some(start + SECOND * second),
                ..Default::default()
            };
            sample.cpu.total = Some(6.0);
            sample
        });
        let header = Header {
            interval_ms: 2_000,
            ..Default::default()
        };
        storage.record(header, went_on.collect());
        drop(storage);
        let mut saved = Saved::at(&folder.path().join("settings.toml")).unwrap();
        saved.beside = Some(service.path().to_owned());
        let (detail, _) = saved.detail(start, SystemTime::now()).unwrap();
        assert_eq!(detail.samples().count(), 30);
        // Someone remembers the middle of it.
        for second in [64, 69, 72] {
            let at = start + SECOND * second;
            let found = diagnosis::past(&saved, at, SystemTime::now()).unwrap();
            assert_eq!(found["source"], diagnosis::SPIKE, "{found}");
            assert_eq!(found["findings"][0]["label"], "No readings for 9 s");
            assert_ne!(found["evidence"], "insufficient");
        }
    }

    #[test]
    fn a_long_freeze_keeps_the_readings_on_both_sides() {
        let (folder, peaks, start) = kept(
            200,
            |second| (60..150).contains(&second),
            |second, sample| {
                sample.stalled = (second == 150).then_some(90.0);
                vec![program("editor.exe", 1.0, false)]
            },
        );
        assert_eq!(peaks.len(), 1);
        let saved = Saved::at(&folder.path().join("settings.toml")).unwrap();
        let recording = saved.reader().unwrap().spike(start + SECOND * 105);
        let samples = recording.unwrap().unwrap().samples;
        assert_eq!(samples.first().unwrap().elapsed, 40.0);
        assert_eq!(samples.last().unwrap().elapsed, 165.0);
        let found = diagnosis::past(&saved, start + SECOND * 105, SystemTime::now()).unwrap();
        assert_eq!(found["findings"][0]["label"], "No readings for 90 s");
    }

    #[test]
    fn an_app_that_does_not_respond_is_kept() {
        let (folder, peaks, start) = kept(
            120,
            |_| false,
            |second, _| vec![program("editor.exe", 0.0, (60..64).contains(&second))],
        );
        assert_eq!(peaks.len(), 1);
        assert_eq!(peaks[0].reason, "editor.exe did not respond");
        let saved = Saved::at(&folder.path().join("settings.toml")).unwrap();
        let found = diagnosis::past(&saved, start + SECOND * 62, SystemTime::now()).unwrap();
        assert_eq!(found["findings"][0]["program"], "editor.exe");
    }

    #[test]
    fn one_busy_processor_is_kept_only_if_it_lasts() {
        // All of one of 16 processors is 6.25% of the machine.
        let busy = |length: u32| {
            let read = move |second: u32, _: &mut SystemSample| {
                let cpu = if (60..60 + length).contains(&second) {
                    6.25
                } else {
                    0.1
                };
                vec![program("stuck.exe", cpu, false)]
            };
            kept(150, |_| false, read).1
        };
        assert!(busy(10).is_empty());
        let peaks = busy(40);
        assert_eq!(peaks.len(), 1);
        assert!(peaks[0].reason.starts_with("stuck.exe CPU above 90"));
    }

    #[test]
    fn paging_is_kept_only_if_it_lasts() {
        let paging = |length: u32| {
            let read = move |second: u32, sample: &mut SystemSample| {
                let busy = (60..60 + length).contains(&second);
                sample.memory.paging = Some(if busy { 3_000.0 } else { 0.0 });
                vec![]
            };
            kept(150, |_| false, read).1
        };
        assert!(paging(10).is_empty(), "a program that starts");
        let peaks = paging(40);
        assert_eq!(peaks.len(), 1);
        assert!(peaks[0].reason.starts_with("Paging reads above 100/s"));
    }

    #[test]
    fn freezes_are_listed_before_busy_moments() {
        let now = SystemTime::now();
        let reasons = [
            "CPU above 90% for 3 s, peak 100.0%",
            "editor.exe did not respond",
            "rustc.exe CPU above 90% of one processor for 30 s, peak 1142.7%",
            "CPU above 90% for 3 s, peak 97.1%; No readings for 9 s",
        ];
        let peaks = reasons.iter().zip(0..).map(|(reason, ago)| Peak {
            time: now - SECOND * ago,
            reason: (*reason).into(),
        });
        let listed = freezes_first(peaks.collect(), 3);
        let listed: Vec<&str> = listed.iter().map(|peak| &*peak.reason).collect();
        assert_eq!(listed, [reasons[1], reasons[3], reasons[0]]);
    }

    #[test]
    fn a_freeze_during_a_peak_is_what_it_is_about() {
        let (_, peaks, start) = kept(
            120,
            |second| (66..75).contains(&second),
            |second, sample| {
                sample.cpu.total = Some(if (60..66).contains(&second) {
                    99.0
                } else {
                    5.0
                });
                sample.stalled = (second == 75).then_some(9.0);
                vec![program("editor.exe", 1.0, false)]
            },
        );
        assert_eq!(peaks.len(), 1);
        assert!(peaks[0].reason.starts_with("CPU above 90%"));
        assert!(peaks[0].reason.ends_with("; No readings for 9 s"));
        let away = peaks[0].time.duration_since(start).unwrap();
        assert_eq!(away.as_secs_f64().round(), 75.0);
    }

    #[test]
    fn a_long_freeze_during_a_peak_is_kept_with_it() {
        let (folder, peaks, _) = kept(
            220,
            |second| (66..176).contains(&second),
            |second, sample| {
                sample.cpu.total = Some(if (60..66).contains(&second) {
                    99.0
                } else {
                    5.0
                });
                sample.stalled = (second == 176).then_some(110.0);
                vec![program("editor.exe", 1.0, false)]
            },
        );
        assert_eq!(peaks.len(), 1);
        let saved = Saved::at(&folder.path().join("settings.toml")).unwrap();
        let recording = saved.reader().unwrap().spike(peaks[0].time);
        let samples = recording.unwrap().unwrap().samples;
        assert!(samples.iter().any(|sample| sample.stalled.is_some()));
        assert_eq!(samples.last().unwrap().elapsed, 191.0);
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
        assert!(Monitoring::default().keep_spikes, "on at first");
    }
}
