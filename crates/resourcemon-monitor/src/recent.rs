//! What a program without a window remembers while it collects, and what it can record from that.

use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use resourcemon_core::{
    History, Metric, ProbeReading, ProcessSample, Rule, Snapshot, SystemInfo, SystemSample,
    UsageMeter, milliseconds,
};
use resourcemon_storage::Header;
use serde_json::{Value, json};

use crate::{
    captures::{self, Captures, EXTENSION, Outcome, ReadEvents, ReadServices},
    devices::Devices,
    format,
    measures::MEASURES,
    probe::{self, Ask, Prober},
    settings::Monitoring,
};

/// The longest time that is remembered, and so the longest recording.
pub const REMEMBERED: Duration = Duration::from_secs(900);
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
            // A rule can last that long, and its incident has what came before and after it too.
            history: History::new(REMEMBERED + Duration::from_secs(60)),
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
            system.probe = watch.hear();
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

    /// Ends the watch at once, and saves what there is of each capture. Waits for that.
    pub fn finish_watch(&mut self, reason: &'static str) {
        if let Some(watch) = &mut self.watch
            && !watch.is_done()
        {
            watch.captures.close(&self.history);
            watch.end(reason);
        }
    }

    /// Ends the watch at once. A capture that is not complete is not saved.
    pub fn stop_watch(&mut self, reason: &'static str) {
        if let Some(watch) = &mut self.watch
            && !watch.is_done()
        {
            watch.captures.cancel();
            watch.end(reason);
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
                Outcome::Waiting(_) => ("recording", None),
                Outcome::Alert => ("noticed", None),
            };
            json!({
                "reason": note.text.chars().take(256).collect::<String>(),
                "timestamp_utc": note.time.map(format::utc),
                "state": state,
                "file": file.map(|file| file.to_string_lossy()),
                "problem": match &note.outcome {
                    Outcome::Failed(problem) => Some(problem),
                    _ => None,
                },
            })
        });
        let rule = &watch.rule;
        let named = Some(&rule.program).filter(|program| !program.is_empty());
        let limited = rule.metric.has_limit();
        let state = match watch.ended {
            None => "watching",
            Some(_) if !watch.is_done() => "finishing",
            Some(ended) => ended,
        };
        json!({
            "state": state,
            "metric": rule.metric,
            "limit": limited.then_some(rule.limit),
            "unit": limited.then(|| captures::unit(rule.metric).trim()),
            "hold_seconds": rule.seconds,
            "program": named.filter(|_| !rule.metric.is_probe()),
            // Only its number, as everywhere outside the app.
            "address": captures::address(rule, &watch.settings),
            "saves_incidents": !rule.alert_only,
            "noticed": watch.captures.count(),
            "saved": watch.captures.saved,
            "captures": captures.collect::<Vec<_>>(),
        })
    }
}

/// How a watch learns what is not among the readings.
#[derive(Clone, Copy)]
pub struct Sources {
    /// Lists services, for rules about them.
    pub services: ReadServices,
    pub events: ReadEvents,
    /// Asks an address, for rules about its answers.
    pub ask: Ask,
}

/// Captures incidents while a condition holds, for a limited time and number.
pub struct Watch {
    rule: Rule,
    settings: Monitoring,
    captures: Captures,
    /// Asks the address that the rule is about.
    prober: Option<Prober>,
    length: f64,
    most: u64,
    until: Option<f64>,
    ended: Option<&'static str>,
}

impl Watch {
    /// Incidents go to the folder of the app. `settings` decide which devices are watched.
    pub fn new(
        folder: PathBuf,
        settings: &Monitoring,
        rule: Rule,
        length: Duration,
        most: u32,
        sources: Sources,
    ) -> Result<Self, String> {
        new_path(&folder)?;
        // It would have no readings, which looks as if nothing had happened.
        let devices = Devices::new(settings, &SystemSample::default());
        if !devices.offers(captures::resource(rule.metric)) {
            return Err(
                "The third and the fourth disk can be watched once they are chosen in Preferences, under Monitored \
                 devices. any-disk-space watches every drive."
                    .into(),
            );
        }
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
        captures.read_services = Some(sources.services);
        captures.read_events = Some(sources.events);
        captures.set_rules(&settings);
        let address = vec![rule.program.clone()];
        let prober = rule.metric.is_probe();
        let prober = prober.then(|| Prober::start(address, probe::EVERY, sources.ask));
        Ok(Self {
            prober: prober.flatten(),
            rule,
            settings,
            captures,
            length: length.as_secs_f64(),
            most: most.into(),
            until: None,
            ended: None,
        })
    }

    /// Takes what the address answered since the last sample.
    fn hear(&mut self) -> Option<ProbeReading> {
        let prober = self.prober.as_mut()?;
        // Whole minutes are for the app, which saves them.
        prober.take(SystemTime::now());
        self.captures.answers.append(&mut prober.heard);
        probe::reading(&self.captures.answers, &self.settings.probe_targets)
    }

    fn end(&mut self, reason: &'static str) {
        self.ended = Some(reason);
        self.prober = None;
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
            self.end("reached the number of captures");
        } else if system.elapsed >= until {
            self.end("reached the time");
        }
    }

    fn is_done(&self) -> bool {
        self.ended.is_some() && !self.captures.is_busy()
    }
}

/// A rule as someone asks for it. The metric has the name that settings use, such as `disk-response`. `addresses` are
/// those that the user lets ResourceMon ask. A rule can name one of them, also by its number.
pub fn rule(
    metric: &str,
    limit: Option<f64>,
    seconds: u32,
    program: &str,
    addresses: &[String],
) -> Result<Rule, String> {
    let kind: Metric = serde_json::from_value(json!(metric.trim())).map_err(|_| {
        let mut names: Vec<_> = Rule::defaults().iter().map(|rule| rule.metric).collect();
        names.extend([
            Metric::ProgramCpu,
            Metric::ProgramMemory,
            Metric::ProgramNetwork,
            Metric::ProgramExit,
            Metric::ServiceCpu,
            Metric::ServiceMemory,
            Metric::ServiceNetwork,
            Metric::ServiceStop,
            Metric::ProbeSlow,
            Metric::ProbeTimeout,
        ]);
        let names = names
            .iter()
            .filter(|metric| captures::is_measured(**metric))
            .filter_map(|metric| serde_json::to_value(metric).ok());
        let names: Vec<_> = names
            .filter_map(|name| name.as_str().map(str::to_owned))
            .collect();
        format!("That cannot be watched. Use {}.", names.join(", "))
    })?;
    let mut program = program.trim();
    if kind.is_named() == program.is_empty() {
        let text = if program.is_empty() {
            "needs"
        } else {
            "does not take"
        };
        return Err(format!(
            "This metric {text} the name of a program or service, or the number of an address."
        ));
    }
    if kind.is_probe() {
        if !cfg!(windows) {
            return Err("ResourceMon can ask addresses only on Windows.".into());
        }
        let number = program.parse::<usize>().ok();
        let numbered = number.and_then(|number| addresses.get(number.checked_sub(1)?));
        let mut known = addresses.iter();
        program = numbered
            .or_else(|| known.find(|address| address.eq_ignore_ascii_case(program)))
            .ok_or(
                "Only an address that the app records can be watched. Add it in its Preferences, under Monitored devices, \
                 and then use its number.",
            )?;
    }
    if !captures::is_measured(kind) {
        return Err(
            "This system does not tell what that needs, so it would never be noticed.".into(),
        );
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
    // Another program can begin one in the same second.
    let (stamp, program) = (format::stamp(SystemTime::now()), std::process::id());
    let name = format!("recording-{stamp}-{program}");
    let mut names = (1..100).map(|number| match number {
        1 => folder.join(format!("{name}.{EXTENSION}")),
        number => folder.join(format!("{name}-{number}.{EXTENSION}")),
    });
    names
        .find(|path| !path.exists())
        .ok_or_else(|| "Try again in a second.".into())
}

/// Without the folder, which can name the user.
fn exists(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    format!("{name} exists already.")
}

/// Checks a file that someone chose for a recording.
pub fn new_file(path: &Path) -> Result<&Path, String> {
    if path.extension().is_none_or(|ending| ending != EXTENSION) {
        return Err(format!("Incident files end with .{EXTENSION}."));
    }
    if path.exists() {
        return Err(exists(path));
    }
    if path
        .parent()
        .is_some_and(|folder| !folder.as_os_str().is_empty() && !folder.is_dir())
    {
        return Err("There is no such folder.".into());
    }
    Ok(path)
}

/// Saves the samples between two moments as an incident about a measure of these devices. Never replaces a file.
pub fn save(
    history: &History,
    (from, to): (f64, f64),
    (measure, devices): (usize, &Devices),
    info: &SystemInfo,
    interval: Duration,
    path: &Path,
    events: ReadEvents,
) -> Result<Value, String> {
    if path.exists() {
        return Err(exists(path));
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
            // Each sample stands for the time since the one before it.
            last.elapsed - first.elapsed + interval.as_secs_f64()
        ),
        resource: MEASURES[measure].1.key().into(),
        disks: devices.volumes(),
        moment: None,
        interval_ms: interval.as_millis() as u32,
        info: info.clone(),
        events: None,
    };
    let saved = captures::save(header, path, &samples, Some(events));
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
    use resourcemon_core::ProbeOutcome;
    use resourcemon_storage::Recording;

    use super::*;

    const SECOND: Duration = Duration::from_secs(1);
    const NOTHING: Sources = Sources {
        services: || None,
        events: |_, _| None,
        ask: |_| ProbeOutcome::Unavailable,
    };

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
            let rule = rule("cpu", Some(80.0), 3, "", &[]).unwrap();
            let settings = Monitoring::default();
            Watch::new(
                folder.path().into(),
                &settings,
                rule,
                60 * SECOND,
                most,
                NOTHING,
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

        recent.start_watch(start(1)).unwrap();
        for second in 210..216 {
            recent.observe(&snapshot(second, 95.0));
        }
        assert_eq!(recent.watch_status()["captures"][0]["state"], "recording");
        recent.finish_watch("stopped");
        assert!(!recent.is_watching());
        let status = recent.watch_status();
        assert_eq!(
            (&status["state"], &status["saved"]),
            (&json!("stopped"), &json!(1))
        );
        let file = status["captures"][0]["file"].as_str().unwrap();
        let recording = Recording::open(&folder.path().join(file)).unwrap();
        assert_eq!(recording.samples.last().unwrap().elapsed, 215.0);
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
        let rule = rule("cpu", Some(80.0), 3, "", &[]).unwrap();
        let settings = Monitoring::default();
        let watch = Watch::new("nowhere".into(), &settings, rule, 5 * SECOND, 1, NOTHING).unwrap();
        recent.start_watch(watch).unwrap();
        for second in 0..5 {
            recent.observe(&snapshot(second, 5.0));
            assert!(recent.is_watching());
        }
        recent.observe(&snapshot(5, 5.0));
        assert_eq!(recent.watch_status()["state"], "reached the time");
    }

    #[test]
    fn a_disk_that_is_not_chosen_cannot_be_watched() {
        let mut settings = Monitoring::default();
        let watch = |settings: &Monitoring, metric| {
            let rule = rule(metric, Some(10.0), 3, "", &[]).unwrap();
            Watch::new("nowhere".into(), settings, rule, SECOND, 1, NOTHING).is_ok()
        };
        assert!(watch(&settings, "disk-space") && watch(&settings, "any-disk-space"));
        assert!(!watch(&settings, "third-disk-space"));
        settings.third_disk = "F:\\".into();
        assert!(watch(&settings, "third-disk-space"));
        assert!(!watch(&settings, "fourth-disk-space"));
    }

    #[test]
    fn an_address_without_an_answer_is_captured_under_its_number() {
        let folder = tempfile::tempdir().unwrap();
        let settings = Monitoring {
            probe_targets: vec!["one.example.com".into(), "two.example.com".into()],
            ..Default::default()
        };
        let mut rule = Rule::new(Metric::ProbeTimeout, 1.0, 1);
        rule.program = "two.example.com".into();
        let sources = Sources {
            ask: |_| ProbeOutcome::Timeout,
            ..NOTHING
        };
        let folder = folder.path().into();
        let watch = Watch::new(folder, &settings, rule, 900 * SECOND, 1, sources).unwrap();
        let mut recent = Recent::new(SECOND);
        recent.start_watch(watch).unwrap();
        for second in 0..500 {
            recent.observe(&snapshot(second, 5.0));
            if recent.watch_status()["noticed"] == 1 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let status = recent.watch_status();
        assert_eq!(
            (&status["noticed"], &status["address"]),
            (&json!(1), &json!(2))
        );
        assert!(!status.to_string().contains("example"), "{status}");
        let heard = recent.history.latest().unwrap().probe.unwrap();
        assert_eq!((heard.target, heard.outcome), (2, ProbeOutcome::Timeout));
        recent.stop_watch("stopped");
    }

    #[test]
    fn a_program_that_ends_is_noticed_without_a_file() {
        let folder = tempfile::tempdir().unwrap();
        let rule = rule("program-exit", None, 2, "a.exe", &[]).unwrap();
        let settings = Monitoring::default();
        let place = folder.path().into();
        let watch = Watch::new(place, &settings, rule, 60 * SECOND, 1, NOTHING).unwrap();
        let mut recent = Recent::new(SECOND);
        recent.start_watch(watch).unwrap();
        for second in 0..12 {
            let mut snapshot = snapshot(second, 5.0);
            if second < 5 {
                snapshot.processes = Some(vec![ProcessSample {
                    name: "a.exe".into(),
                    ..Default::default()
                }]);
            }
            recent.observe(&snapshot);
        }
        let status = recent.watch_status();
        assert_eq!(status["captures"][0]["state"], "noticed", "{status}");
        assert_eq!(status["limit"], Value::Null);
        assert!(!recent.is_watching());
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    #[test]
    fn rules_are_checked() {
        let addresses = ["one.example.com".to_owned(), "192.0.2.1".to_owned()];
        let rule =
            |metric, limit, seconds, program| rule(metric, limit, seconds, program, &addresses);
        assert!(rule("program-cpu", Some(90.0), 5, "a.exe").is_ok());
        assert!(rule("disk-space", Some(50.0), 5, "").unwrap().alert_only);
        // Only Windows tells these. Elsewhere such a rule would wait in vain.
        for (metric, limit, program) in [
            ("service-memory", Some(90.0), "Spooler"),
            ("service-stop", None, "Spooler"),
            ("paging", Some(500.0), ""),
        ] {
            assert_eq!(
                rule(metric, limit, 5, program).is_ok(),
                cfg!(windows),
                "{metric}"
            );
        }
        for known in ["2", "192.0.2.1"].iter().filter(|_| cfg!(windows)) {
            let rule = rule("probe-timeout", None, 5, known).unwrap();
            assert_eq!(rule.program, "192.0.2.1");
        }
        for (metric, limit, seconds, program) in [
            ("cpu", None, 5, ""),
            ("cpu", Some(101.0), 5, ""),
            ("cpu", Some(f64::NAN), 5, ""),
            ("cpu", Some(50.0), 0, ""),
            ("cpu", Some(50.0), 5, "a.exe"),
            ("program-cpu", Some(50.0), 5, " "),
            ("service-stop", None, 5, ""),
            ("probe-timeout", None, 5, "1.1.1.1"),
            ("probe-timeout", None, 5, "3"),
            ("probe-timeout", None, 5, "0"),
            ("probe-slow", Some(2_000.0), 5, "1"),
            ("speed", Some(50.0), 5, ""),
        ] {
            assert!(
                rule(metric, limit, seconds, program).is_err(),
                "{metric} {limit:?}"
            );
        }
    }

    #[test]
    fn a_capture_that_is_being_written_when_the_watch_stops_is_told() {
        fn slow(_: Duration, _: Duration) -> Option<resourcemon_core::Events> {
            std::thread::sleep(Duration::from_millis(300));
            None
        }
        let folder = tempfile::tempdir().unwrap();
        let mut recent = Recent::new(SECOND);
        let sources = Sources {
            events: slow,
            ..NOTHING
        };
        let rule = rule("cpu", Some(80.0), 3, "", &[]).unwrap();
        let folder = folder.path().to_owned();
        let settings = Monitoring::default();
        let watch = Watch::new(folder, &settings, rule, 600 * SECOND, 5, sources).unwrap();
        recent.start_watch(watch).unwrap();
        for second in 0..60 {
            recent.observe(&snapshot(second, if second < 10 { 95.0 } else { 5.0 }));
        }
        recent.stop_watch("stopped");
        let status = recent.watch_status();
        assert_eq!(status["saved"], 1, "{status}");
        assert!(status["captures"][0]["file"].is_string(), "{status}");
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
        let cpu = (0, &Devices::default());
        let save =
            |range, path: &Path| save(&history, range, cpu, &info, SECOND, path, NOTHING.events);
        assert_eq!(save((1.0, 3.0), &path).unwrap()["observations"], 3);
        let error = save((1.0, 3.0), &path).unwrap_err();
        assert!(error.starts_with("recording-"), "no folder: {error}");
        assert!(save((9.0, 10.0), &folder.path().join("b.rmincident")).is_err());
        assert!(new_file(&path).is_err());
        assert!(new_file(&folder.path().join("b.txt")).is_err());
        assert!(new_file(&folder.path().join("none").join("b.rmincident")).is_err());
        assert!(new_file(&folder.path().join("b.rmincident")).is_ok());
        assert_ne!(new_path(folder.path()).unwrap(), path);
    }
}
