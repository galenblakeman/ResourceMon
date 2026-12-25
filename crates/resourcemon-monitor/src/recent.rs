//! What a program without a window remembers while it collects, and what it can record from that.

use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use resourcemon_core::{
    History, Metric, ProcessSample, Rule, Snapshot, SystemInfo, SystemSample, UsageMeter,
    milliseconds,
};
use resourcemon_storage::Header;
use serde_json::{Value, json};

use crate::{
    captures::{self, Captures, EXTENSION, Outcome, ReadServices},
    devices::Devices,
    format,
    measures::MEASURES,
    settings::Monitoring,
};

/// The longest time that is remembered, and so the longest recording.
pub const REMEMBERED: Duration = Duration::from_secs(300);
/// Recordings in one folder. Someone should look at them before there are more.
const MAX_RECORDINGS: usize = 1_000;

pub struct Recent {
    pub history: History,
    pub meter: UsageMeter,
    interval: Duration,
    watch: Option<Watch>,
    /// Added to the time of a collector that began later than the first.
    shift: f64,
}

impl Recent {
    pub fn new(interval: Duration) -> Self {
        Self {
            history: History::new(REMEMBERED),
            meter: UsageMeter::default(),
            interval,
            watch: None,
            shift: 0.0,
        }
    }

    pub fn observe(&mut self, snapshot: &Snapshot) {
        let (mut system, processes) = (snapshot.system.clone(), snapshot.processes.as_deref());
        let info = &snapshot.info;
        self.meter
            .observe(&system, processes, info.logical_processors, self.interval);
        if let Some(last) = self.history.latest()
            && system.elapsed + self.shift <= last.elapsed
        {
            // Another collector, whose seconds began again.
            let times = system.time.zip(last.time);
            let gap = times.map_or(0.0, |(now, last)| {
                (milliseconds(now) - milliseconds(last)) as f64 / 1_000.0
            });
            self.shift = last.elapsed + gap.max(self.interval.as_secs_f64()) - system.elapsed;
        }
        system.elapsed += self.shift;
        if let Some(watch) = &mut self.watch {
            watch.observe(&system, processes, info, self.interval);
        }
        self.history.push(system, self.interval);
        if let Some(watch) = &mut self.watch {
            watch.captures.write(|| {}, &self.history);
        }
    }

    /// Watches for a rule instead of what was watched before, which must have ended.
    pub fn start_watch(&mut self, watch: Watch) -> Result<(), String> {
        if self.is_watching() {
            return Err("Another watch is running. Stop it first.".into());
        }
        self.watch = Some(watch);
        Ok(())
    }

    /// Whether collecting must go on.
    pub fn is_watching(&self) -> bool {
        self.watch.as_ref().is_some_and(|watch| !watch.is_done())
    }

    /// Ends the watch at once. A capture that is not complete is not saved.
    pub fn stop_watch(&mut self, reason: &'static str) {
        if let Some(watch) = &mut self.watch
            && !watch.is_done()
        {
            watch.captures.cancel();
            watch.ended = Some(reason);
        }
    }

    pub fn watch_status(&self) -> Value {
        let Some(watch) = &self.watch else {
            return json!({ "state": "never started" });
        };
        let captures = watch.captures.notes.iter().map(|note| {
            let (state, file) = match &note.outcome {
                Outcome::Saved(path) => ("saved", path.file_name()),
                Outcome::Failed(_) => ("failed", None),
                Outcome::Waiting | Outcome::Alert => ("recording", None),
            };
            json!({
                "reason": note.text.chars().take(256).collect::<String>(),
                "timestamp_utc": note.time.map(format::utc),
                "state": state,
                "file": file.map(|file| file.to_string_lossy()),
            })
        });
        let rule = &watch.rule;
        let state = match watch.ended {
            None => "watching",
            Some(_) if !watch.is_done() => "finishing",
            Some(ended) => ended,
        };
        json!({
            "state": state,
            "metric": rule.metric,
            "limit": rule.limit,
            "unit": captures::unit(rule.metric).trim(),
            "hold_seconds": rule.seconds,
            "program": Some(&rule.program).filter(|program| !program.is_empty()),
            "saved": watch.captures.saved,
            "captures": captures.collect::<Vec<_>>(),
        })
    }
}

/// Captures incidents while a condition holds, for a limited time and number.
pub struct Watch {
    rule: Rule,
    settings: Monitoring,
    captures: Captures,
    length: f64,
    most: u64,
    until: Option<f64>,
    ended: Option<&'static str>,
}

impl Watch {
    /// Incidents go to the folder of the app. `settings` decide which devices are watched, and `services` lists services
    /// for rules about them.
    pub fn new(
        folder: PathBuf,
        settings: &Monitoring,
        rule: Rule,
        length: Duration,
        most: u32,
        services: ReadServices,
    ) -> Result<Self, String> {
        new_path(&folder)?;
        let settings = Monitoring {
            capture: true,
            notify: false,
            rules: vec![Rule {
                on: true,
                ..rule.clone()
            }],
            ..settings.clone()
        };
        let mut captures = Captures::default();
        captures.folder = Some(folder);
        captures.on_request = true;
        captures.read_services = Some(services);
        captures.set_rules(&settings);
        Ok(Self {
            rule,
            settings,
            captures,
            length: length.as_secs_f64(),
            most: most.into(),
            until: None,
            ended: None,
        })
    }

    fn observe(
        &mut self,
        system: &SystemSample,
        processes: Option<&[ProcessSample]>,
        info: &SystemInfo,
        interval: Duration,
    ) {
        if self.ended.is_some() {
            return;
        }
        let until = *self.until.get_or_insert(system.elapsed + self.length);
        self.settings.interval_ms = interval.as_millis() as u32;
        let devices = Devices::new(&self.settings, system);
        self.captures
            .observe(system, processes, info, &devices, &self.settings);
        if self.captures.count() >= self.most {
            self.ended = Some("reached the number of captures");
        } else if system.elapsed >= until {
            self.ended = Some("reached the time");
        }
    }

    fn is_done(&self) -> bool {
        self.ended.is_some() && !self.captures.is_busy()
    }
}

/// A rule as someone asks for it. The metric has the name that settings use, such as `disk-response`.
pub fn rule(metric: &str, limit: Option<f64>, seconds: u32, program: &str) -> Result<Rule, String> {
    let kind: Metric = serde_json::from_value(json!(metric.trim())).map_err(|_| {
        let mut names: Vec<_> = Rule::defaults().iter().map(|rule| rule.metric).collect();
        names.extend([
            Metric::ProgramCpu,
            Metric::ProgramMemory,
            Metric::ProgramNetwork,
            Metric::ServiceCpu,
            Metric::ServiceMemory,
            Metric::ServiceNetwork,
        ]);
        names.retain(|metric| !metric.only_alerts());
        let names = names
            .iter()
            .filter_map(|metric| serde_json::to_value(metric).ok());
        let names: Vec<_> = names
            .filter_map(|name| name.as_str().map(str::to_owned))
            .collect();
        format!("That cannot be watched. Use {}.", names.join(", "))
    })?;
    if kind.only_alerts() {
        return Err(
            "That metric only alerts in the app, because readings do not show what led to it."
                .into(),
        );
    }
    if kind.is_probe() {
        return Err("Only the app asks addresses. Add this rule in its Preferences.".into());
    }
    let program = program.trim();
    if kind.is_named() == program.is_empty() {
        let text = if program.is_empty() {
            "needs"
        } else {
            "does not take"
        };
        return Err(format!(
            "This metric {text} the name of a program or service."
        ));
    }
    if !(1..=300).contains(&seconds) {
        return Err("The condition must hold for 1 to 300 seconds.".into());
    }
    let limits = kind.limits();
    let limit = if kind.has_limit() {
        limit.ok_or("This metric needs a limit.")?
    } else {
        *limits.end()
    };
    // Also refuses what is not a number.
    if !limits.contains(&limit) {
        return Err(format!(
            "The limit must be {} to {}{}.",
            limits.start(),
            limits.end(),
            captures::unit(kind)
        ));
    }
    let mut rule = Rule::new(kind, limit, seconds);
    rule.program = program.chars().take(260).collect();
    Ok(rule)
}

/// A new file name for a recording in the folder of the app.
pub fn new_path(folder: &Path) -> Result<PathBuf, String> {
    if captures::files(folder)
        .map_err(|error| error.to_string())?
        .len()
        >= MAX_RECORDINGS
    {
        return Err(format!(
            "There are already {MAX_RECORDINGS} incidents in that folder."
        ));
    }
    let name = format!("recording-{}", format::stamp(SystemTime::now()));
    let mut names = (1..100).map(|number| match number {
        1 => folder.join(format!("{name}.{EXTENSION}")),
        number => folder.join(format!("{name}-{number}.{EXTENSION}")),
    });
    names
        .find(|path| !path.exists())
        .ok_or_else(|| "Try again in a second.".into())
}

/// Checks a file that someone chose for a recording.
pub fn new_file(path: &Path) -> Result<&Path, String> {
    if path.extension().is_none_or(|ending| ending != EXTENSION) {
        return Err(format!("Incident files end with .{EXTENSION}."));
    }
    if path.exists() {
        return Err(format!("{} exists already.", path.display()));
    }
    if path
        .parent()
        .is_some_and(|folder| !folder.as_os_str().is_empty() && !folder.is_dir())
    {
        return Err("There is no such folder.".into());
    }
    Ok(path)
}

/// Saves the samples between two moments as an incident about a measure. Never replaces a file.
pub fn save(
    history: &History,
    (from, to): (f64, f64),
    measure: usize,
    info: &SystemInfo,
    interval: Duration,
    path: &Path,
) -> Result<Value, String> {
    if path.exists() {
        return Err(format!("{} exists already.", path.display()));
    }
    let samples: Vec<SystemSample> = history.between(from, to).cloned().collect();
    let (first, last) = samples
        .first()
        .zip(samples.last())
        .ok_or("Nothing was recorded.")?;
    let header = Header {
        saved: last.time,
        reason: format!(
            "Recorded for {:.0} s on request",
            last.elapsed - first.elapsed
        ),
        resource: MEASURES[measure].1.key().into(),
        moment: None,
        interval_ms: interval.as_millis() as u32,
        info: info.clone(),
    };
    let saved = header.save(path, &samples);
    saved.map_err(|error| format!("The recording could not be saved: {error}."))?;
    Ok(json!({
        "file": path.file_name().unwrap_or_default().to_string_lossy(),
        "metric": MEASURES[measure].0,
        "observations": samples.len(),
        "first_utc": first.time.map(format::utc),
        "last_utc": last.time.map(format::utc),
    }))
}

#[cfg(test)]
mod tests {
    use resourcemon_storage::Recording;

    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn snapshot(second: u32, cpu: f32) -> Snapshot {
        let mut snapshot = Snapshot {
            info: SystemInfo::default().into(),
            system: SystemSample {
                elapsed: second.into(),
                time: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(second.into())),
                ..Default::default()
            },
            processes: Some(Vec::new()),
        };
        snapshot.system.cpu.total = Some(cpu);
        snapshot
    }

    #[test]
    fn a_watch_captures_and_ends() {
        let folder = tempfile::tempdir().unwrap();
        let mut recent = Recent::new(SECOND);
        assert_eq!(recent.watch_status()["state"], "never started");
        let start = |most| {
            let rule = rule("cpu", Some(80.0), 3, "").unwrap();
            let settings = Monitoring::default();
            Watch::new(
                folder.path().into(),
                &settings,
                rule,
                60 * SECOND,
                most,
                || None,
            )
            .unwrap()
        };
        recent.start_watch(start(1)).unwrap();
        assert!(recent.start_watch(start(1)).is_err());
        for second in 0..20 {
            recent.observe(&snapshot(second, if second < 10 { 5.0 } else { 90.0 }));
        }
        assert_eq!(recent.watch_status()["state"], "finishing");
        for second in 20..40 {
            recent.observe(&snapshot(second, 5.0));
        }
        // The file is written on another thread.
        for second in 40..200 {
            if !recent.is_watching() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
            recent.observe(&snapshot(second, 5.0));
        }
        let status = recent.watch_status();
        assert_eq!(
            status["state"], "reached the number of captures",
            "{status}"
        );
        let file = status["captures"][0]["file"].as_str().unwrap();
        let recording = Recording::open(&folder.path().join(file)).unwrap();
        assert!(recording.samples.len() > 20);

        recent.start_watch(start(1)).unwrap();
        for second in 200..210 {
            recent.observe(&snapshot(second, 95.0));
        }
        recent.stop_watch("stopped");
        assert!(!recent.is_watching());
        assert_eq!(
            std::fs::read_dir(folder.path()).unwrap().count(),
            1,
            "not complete, so not saved"
        );
    }

    #[test]
    fn a_collector_that_starts_again_goes_on_in_time() {
        let mut recent = Recent::new(SECOND);
        for second in 0..3 {
            recent.observe(&snapshot(second, 1.0));
        }
        let mut later = snapshot(0, 2.0);
        later.system.time = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(50));
        recent.observe(&later);
        recent.observe(&snapshot(1, 2.0));
        let seconds: Vec<f64> = recent
            .history
            .samples()
            .map(|sample| sample.elapsed)
            .collect();
        assert_eq!(seconds, [0.0, 1.0, 2.0, 50.0, 51.0]);
    }

    #[test]
    fn a_watch_ends_after_its_time() {
        let mut recent = Recent::new(SECOND);
        let rule = rule("not-responding", None, 3, "").unwrap();
        let settings = Monitoring::default();
        let watch = Watch::new("nowhere".into(), &settings, rule, 5 * SECOND, 1, || None).unwrap();
        recent.start_watch(watch).unwrap();
        for second in 0..5 {
            recent.observe(&snapshot(second, 5.0));
            assert!(recent.is_watching());
        }
        recent.observe(&snapshot(5, 5.0));
        assert_eq!(recent.watch_status()["state"], "reached the time");
    }

    #[test]
    fn rules_are_checked() {
        assert!(rule("program-cpu", Some(90.0), 5, "a.exe").is_ok());
        assert!(rule("service-memory", Some(90.0), 5, "Spooler").is_ok());
        assert!(rule("paging", Some(500.0), 5, "").is_ok());
        for (metric, limit, seconds, program) in [
            ("cpu", None, 5, ""),
            ("cpu", Some(101.0), 5, ""),
            ("cpu", Some(f64::NAN), 5, ""),
            ("cpu", Some(50.0), 0, ""),
            ("cpu", Some(50.0), 5, "a.exe"),
            ("program-cpu", Some(50.0), 5, " "),
            ("disk-space", Some(50.0), 5, ""),
            ("service-stop", None, 5, "Spooler"),
            ("probe-timeout", None, 5, "1.1.1.1"),
            ("speed", Some(50.0), 5, ""),
        ] {
            assert!(
                rule(metric, limit, seconds, program).is_err(),
                "{metric} {limit:?}"
            );
        }
    }

    #[test]
    fn recordings_never_replace_a_file() {
        let folder = tempfile::tempdir().unwrap();
        let mut history = History::new(REMEMBERED);
        for second in 0..5 {
            history.push(snapshot(second, 1.0).system, SECOND);
        }
        let path = new_path(folder.path()).unwrap();
        let info = SystemInfo::default();
        let save = |range, path: &Path| save(&history, range, 0, &info, SECOND, path);
        assert_eq!(save((1.0, 3.0), &path).unwrap()["observations"], 3);
        assert!(save((1.0, 3.0), &path).is_err());
        assert!(save((9.0, 10.0), &folder.path().join("b.rmincident")).is_err());
        assert!(new_file(&path).is_err());
        assert!(new_file(&folder.path().join("b.txt")).is_err());
        assert!(new_file(&folder.path().join("none").join("b.rmincident")).is_err());
        assert!(new_file(&folder.path().join("b.rmincident")).is_ok());
        assert_ne!(new_path(folder.path()).unwrap(), path);
    }
}
