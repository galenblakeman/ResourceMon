//! What was at its limit while a computer was slow, by the limits that capture rules have at first.

use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, SystemTime},
};

use resourcemon_core::{
    Event, EventKind, Events, History, Metric, ProcessSample, Rule, Snapshot, SortKey,
    SystemSample, Trend, milliseconds,
};
use resourcemon_storage::Recording;
use serde_json::{Value, json};

use crate::{
    captures,
    dates::DAY,
    devices::Devices,
    report::{self, Page, minute, name, number, utc},
    saved::Saved,
};

/// Seconds before and after a past moment that count.
const AROUND: f64 = 15.0;
/// Above this share of its limit, a resource is worth a look.
const NEAR: f64 = 0.8;
const PROGRAMS: usize = 5;
/// How far from a time an incident that holds it can have been saved. One that someone asked for takes five minutes.
const HELD: Duration = Duration::from_secs(330);
/// Incidents that are opened to find a time in them.
const OPENED: usize = 4;

/// What can slow a computer down, with the measure that is saved for longer and what ranks programs.
/// Traffic is not among them, because how much a connection can carry is not known.
const CHECKS: [(Metric, &str, SortKey); 13] = [
    (Metric::Cpu, "cpu_percent", SortKey::Cpu),
    (Metric::Memory, "memory_used_percent", SortKey::Memory),
    (
        Metric::Committed,
        "memory_committed_percent",
        SortKey::Memory,
    ),
    (
        Metric::Paging,
        "memory_paging_reads_per_second",
        SortKey::Memory,
    ),
    (Metric::Disk, "disk_active_percent", SortKey::Io),
    (
        Metric::DiskResponse,
        "disk_response_milliseconds",
        SortKey::Io,
    ),
    (
        Metric::SecondDisk,
        "secondary_disk_active_percent",
        SortKey::Io,
    ),
    (
        Metric::SecondDiskResponse,
        "secondary_disk_response_milliseconds",
        SortKey::Io,
    ),
    (Metric::ThirdDisk, "third_disk_active_percent", SortKey::Io),
    (
        Metric::ThirdDiskResponse,
        "third_disk_response_milliseconds",
        SortKey::Io,
    ),
    (
        Metric::FourthDisk,
        "fourth_disk_active_percent",
        SortKey::Io,
    ),
    (
        Metric::FourthDiskResponse,
        "fourth_disk_response_milliseconds",
        SortKey::Io,
    ),
    (Metric::Gpu, "gpu_percent", SortKey::Gpu),
];

const NOTE: &str = "Shows what was busy at the time, not that it caused the problem. A program is counted only in the \
    samples in which it was among the busiest.";

/// How a resource compares with its limit. The order is that of severity.
fn level(average: f64, most: f64, limit: f64) -> &'static str {
    if average >= limit {
        "at limit"
    } else if most >= limit {
        "briefly at limit"
    } else if average >= limit * NEAR {
        "near limit"
    } else {
        "normal"
    }
}

fn is_normal(finding: &Value) -> bool {
    finding["level"] == "normal"
}

fn finding(metric: Metric, devices: &Devices, average: f64, most: f64) -> Option<Value> {
    let limit = Rule::defaults()
        .iter()
        .find(|rule| rule.metric == metric)?
        .limit;
    Some(json!({
        "resource": metric,
        "label": name(&captures::name(metric, devices)),
        "level": level(average, most, limit),
        "average": number(Some(average)),
        "peak": number(Some(most)),
        "limit": limit,
        "unit": captures::unit(metric).trim(),
    }))
}

/// The programs that used most on average, with a unit of their own: under paging they are ranked by memory.
fn programs(samples: &[&SystemSample], key: SortKey) -> Value {
    let unit = match key {
        SortKey::Memory => "bytes of memory",
        SortKey::Io => "bytes/s read and written",
        _ => "%",
    };
    let mut sums: HashMap<&Arc<str>, f64> = HashMap::new();
    for app in samples.iter().flat_map(|sample| &sample.apps.top) {
        if let Some(value) = app.value(key) {
            *sums.entry(&app.name).or_default() += value;
        }
    }
    let mut sums: Vec<_> = sums.into_iter().filter(|(_, sum)| *sum > 0.0).collect();
    sums.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
    let programs = sums.into_iter().take(PROGRAMS);
    let programs = programs.map(|(program, sum)| {
        let average = number(Some(sum / samples.len() as f64));
        json!({ "name": name(program), "average": average, "unit": unit })
    });
    programs.collect()
}

/// The worst first, and everything that could not be read.
fn answer(source: &str, mut findings: Vec<Value>, unavailable: Vec<Metric>) -> Value {
    let severity = |finding: &Value| match finding["level"].as_str() {
        Some("at limit") => 0,
        Some("briefly at limit") => 1,
        Some("near limit") => 2,
        _ => 3,
    };
    findings.sort_by_key(severity);
    let (normal, findings): (Vec<Value>, Vec<Value>) = findings.into_iter().partition(is_normal);
    json!({
        "source": source,
        "findings": findings,
        "normal": normal,
        "unavailable": unavailable,
        "note": NOTE,
    })
}

/// For how many seconds to read before telling what is busy now. One reading says little.
pub const LOOK: u32 = 5;

/// What was busy in the last ten seconds, as far as they are known, and what addresses answered lately.
pub fn present(
    history: &History,
    devices: &Devices,
    last: &Snapshot,
    saved: Option<&Saved>,
) -> Result<Value, String> {
    let to = history.latest().map_or(0.0, |sample| sample.elapsed);
    let processors = last.info.logical_processors;
    let processes = last.processes.as_deref();
    let mut value = recorded(
        "now",
        history,
        devices,
        (to - 10.0, to),
        processors,
        processes,
    )?;
    if let Some(saved) = saved {
        add_answers(&mut value, saved, latest_minutes(SystemTime::now()));
    }
    Ok(value)
}

/// What was busy between two moments. `processes` are those of now, if that is what is asked about.
pub fn recorded(
    source: &str,
    history: &History,
    devices: &Devices,
    (from, to): (f64, f64),
    processors: usize,
    processes: Option<&[ProcessSample]>,
) -> Result<Value, String> {
    let samples: Vec<&SystemSample> = history.between(from, to).collect();
    let (first, last) = samples
        .first()
        .zip(samples.last())
        .ok_or("Nothing was recorded then.")?;
    let (mut findings, mut unavailable) = (Vec::new(), Vec::new());
    for (metric, _, key) in CHECKS {
        let values = samples.iter();
        let values = values.filter_map(|sample| captures::value(metric, devices, sample));
        let values: Vec<f64> = values.filter(|value| value.is_finite()).collect();
        let Some(most) = values.iter().copied().reduce(f64::max) else {
            if devices.offers(captures::resource(metric)) {
                unavailable.push(metric);
            }
            continue;
        };
        let average = values.iter().sum::<f64>() / values.len() as f64;
        if let Some(mut finding) = finding(metric, devices, average, most) {
            if !is_normal(&finding) {
                finding["programs"] = programs(&samples, key);
            }
            findings.push(finding);
        }
    }
    // Many programs only use one processor, which is little of the whole machine.
    let mut busiest: HashMap<&Arc<str>, (f64, f64)> = HashMap::new();
    for app in samples.iter().flat_map(|sample| &sample.apps.top) {
        if let Some(value) = app.value(SortKey::Cpu) {
            let value = value * processors.max(1) as f64;
            let (sum, most) = busiest.entry(&app.name).or_default();
            (*sum, *most) = (*sum + value, most.max(value));
        }
    }
    let mut busiest: Vec<_> = busiest.into_iter().collect();
    busiest.sort_by(|a, b| b.1.0.total_cmp(&a.1.0).then(a.0.cmp(b.0)));
    for (program, (sum, most)) in busiest.into_iter().take(PROGRAMS) {
        let average = sum / samples.len() as f64;
        let finding = finding(Metric::AnyProgram, devices, average, most);
        if let Some(mut finding) = finding.filter(|finding| finding["level"] == "at limit") {
            finding["label"] = json!(format!("{} CPU", name(program)));
            finding["program"] = json!(name(program));
            findings.push(finding);
        }
    }
    let hung = processes.unwrap_or_default().iter();
    for process in hung
        .filter(|process| process.hung == Some(true))
        .take(PROGRAMS)
    {
        findings.insert(
            0,
            json!({
                "resource": Metric::NotResponding,
                "label": format!("{} does not respond", name(&process.name)),
                "level": "at limit",
                "program": name(&process.name),
                "pid": process.key.pid,
            }),
        );
    }
    let mut value = answer(source, findings, unavailable);
    value["from_utc"] = utc(first.time);
    value["to_utc"] = utc(last.time);
    value["observations"] = json!(samples.len());
    Ok(value)
}

/// What was busy around the moment that an incident is about, or in all of it.
pub fn incident(recording: Recording) -> Result<Value, String> {
    let (header, history, devices) = captures::review(recording);
    let around = |at: f64| (at - AROUND, at + AROUND);
    let range = header
        .moment
        .map_or((f64::NEG_INFINITY, f64::INFINITY), around);
    let processors = header.info.logical_processors;
    recorded("incident", &history, &devices, range, processors, None)
}

/// Adds what the addresses in the settings answered around a minute, if the app asked them then. A finding would say
/// too much, because an address can stay silent for its own reasons.
pub fn add_answers(value: &mut Value, saved: &Saved, minutes: (i64, i64)) {
    let answers = saved
        .reader()
        .and_then(|reader| reader.probes(minutes.0, minutes.1));
    let answers = answers.unwrap_or_default();
    let targets = report::network_reliability(&answers, &saved.settings, minutes)["targets"].take();
    let is_empty = targets.as_array().is_none_or(Vec::is_empty);
    value["network_answers"] = if is_empty { Value::Null } else { targets };
}

/// The minutes whose answers belong to a question about now.
pub fn latest_minutes(now: SystemTime) -> (i64, i64) {
    let minute = milliseconds(now).div_euclid(60_000);
    (minute - 4, minute + 1)
}

/// What was busy around a time that a saved incident holds.
fn captured(saved: &Saved, at: SystemTime) -> Option<Value> {
    let mut incidents = captures::list(&saved.captures(), captures::KEPT).ok()?;
    incidents.retain(|incident| apart(incident.time, at) <= HELD);
    incidents.sort_by_key(|incident| apart(incident.time, at));
    incidents.into_iter().take(OPENED).find_map(|incident| {
        let (header, history, devices) = captures::review(captures::open(&incident.path).ok()?);
        let last = history.latest()?;
        let away = (milliseconds(at) - milliseconds(last.time?)) as f64 / 1_000.0;
        let at = last.elapsed + away;
        let range = (at - AROUND, at + AROUND);
        let processors = header.info.logical_processors;
        let found = recorded("incident", &history, &devices, range, processors, None);
        let mut value = found.ok()?;
        value["file"] = json!(name(&incident.path.file_name()?.to_string_lossy()));
        Some(value)
    })
}

/// As [`past`], with what the system wrote down around that time. That is an answer too if nothing else was recorded.
/// `events` is `None` if its logs cannot be read.
pub fn past_with_events(
    saved: &Saved,
    at: SystemTime,
    now: SystemTime,
    events: Option<&Events>,
) -> Result<Value, String> {
    let around = events.map(|events| happened(events.list.iter(), at));
    let nothing = around.as_ref().and_then(Value::as_array);
    let nothing = nothing.is_none_or(Vec::is_empty);
    let mut value = past(saved, at, now).or_else(|problem| {
        if nothing {
            return Err(problem);
        }
        let all = CHECKS.iter().map(|(metric, ..)| *metric);
        let all = all.filter(|metric| is_offered(saved, *metric));
        let mut value = answer("the logs of the system", Vec::new(), all.collect());
        value["note"] = json!(problem);
        value["from_utc"] = utc(at.checked_sub(NEARBY));
        value["to_utc"] = utc(at.checked_add(NEARBY));
        Ok(value)
    })?;
    value["events_around"] = around.unwrap_or_default();
    Ok(value)
}

/// Leaves out what names apps, their files and devices, for an answer that is passed on to others.
pub fn without_names(value: &mut Value) {
    const NAMES: [&str; 8] = [
        "name", "program", "app", "module", "label", "device", "pid", "file",
    ];
    match value {
        Value::Array(list) => list.iter_mut().for_each(without_names),
        Value::Object(fields) => {
            for (key, value) in fields {
                if NAMES.contains(&key.as_str()) {
                    *value = Value::Null;
                } else {
                    without_names(value);
                }
            }
        }
        _ => {}
    }
}

/// What was busy around a time in the saved history of the app: its samples if it kept them, an incident, or its minutes.
pub fn past(saved: &Saved, at: SystemTime, now: SystemTime) -> Result<Value, String> {
    let mut value = resources(saved, at, now)?;
    let minute = milliseconds(at).div_euclid(60_000);
    add_answers(&mut value, saved, (minute - 1, minute + 2));
    Ok(value)
}

fn resources(saved: &Saved, at: SystemTime, now: SystemTime) -> Result<Value, String> {
    let ago = (milliseconds(at) - milliseconds(now)) as f64 / 1_000.0;
    if ago > 0.0 {
        return Err("That time is in the future.".into());
    }
    if let Ok((history, devices)) = saved.detail(SystemTime::UNIX_EPOCH, now)
        && let range = (ago - AROUND, ago + AROUND)
        && history.between(range.0, range.1).next().is_some()
    {
        let processors = std::thread::available_parallelism().map_or(1, usize::from);
        return recorded(
            "detailed history",
            &history,
            &devices,
            range,
            processors,
            None,
        );
    }
    if let Some(value) = captured(saved, at) {
        return Ok(value);
    }
    let minute = milliseconds(at).div_euclid(60_000);
    let reader = saved.reader()?;
    let mut trends = Vec::new();
    for (metric, measure, _) in CHECKS {
        let near = reader.trends(measure, minute - 1)?;
        let near = near.into_iter().filter(|trend| trend.minute <= minute + 1);
        let near: Vec<_> = near.collect();
        if !near.is_empty() || is_offered(saved, metric) {
            trends.push((metric, near));
        }
    }
    by_minutes(&trends, minute)
}

/// Whether a missing reading is worth telling, which it is not for a disk that nobody chose.
fn is_offered(saved: &Saved, metric: Metric) -> bool {
    let devices = Devices::new(&saved.settings, &SystemSample::default());
    devices.offers(captures::resource(metric))
}

/// How far around a time the logs are searched. A hang is written down only when the app is closed.
const NEARBY: Duration = Duration::from_secs(300);
/// Without a time, failures of so many days count.
const FAILURE_DAYS: u32 = 30;
/// The logs are not searched further back.
const OLDEST_DAYS: u32 = 90;

/// How long ago the events begin and end that belong to a past moment, or to failures without one.
pub fn window(at: Option<SystemTime>, now: SystemTime) -> Result<(Duration, Duration), String> {
    let Some(at) = at else {
        return Ok((FAILURE_DAYS * DAY, Duration::ZERO));
    };
    let ago = now.duration_since(at);
    let ago = ago.map_err(|_| "That time is in the future.")?;
    if ago > OLDEST_DAYS * DAY {
        return Err(format!("Use a time in the last {OLDEST_DAYS} days."));
    }
    Ok((ago + NEARBY, ago.saturating_sub(NEARBY)))
}

fn apart(a: SystemTime, b: SystemTime) -> Duration {
    a.duration_since(b).unwrap_or_else(|error| error.duration())
}

/// Whether two times are at most [`NEARBY`] apart.
fn near(a: SystemTime, b: SystemTime) -> bool {
    apart(a, b) <= NEARBY
}

/// How many failures and events are listed.
const SHOWN: usize = 10;

/// The events near a time.
fn happened<'a>(events: impl Iterator<Item = &'a Event>, at: SystemTime) -> Value {
    let around = events.filter(|event| near(event.time, at)).take(SHOWN);
    let around = around.map(|event| {
        json!({
            "timestamp_utc": utc(Some(event.time)),
            "kind": event.kind.key(),
            "label": event.kind.name(),
        })
    });
    around.collect()
}

/// Apps that crashed, or only those that stopped responding, and what else happened around the last time. `events` are
/// those in the [`window`]. `resources` gets the moment that is looked at, if there is any.
pub fn failures(
    freezes: bool,
    app: &str,
    at: Option<SystemTime>,
    events: &Events,
    resources: impl FnOnce(Option<SystemTime>) -> Result<Value, String>,
) -> Value {
    let filter = app.trim().to_lowercase();
    let in_time = |event: &&Event| at.is_none_or(|at| near(event.time, at));
    let matching = |event: &&Event| {
        let failure = event.failure.as_ref();
        failure.is_some_and(|failure| failure.app.to_lowercase().contains(&filter))
            && (!freezes || event.kind == EventKind::Hang)
    };
    let list = events.list.iter().filter(in_time).filter(matching);
    let found = Events {
        list: list.cloned().collect(),
        logs: events.logs.clone(),
    };
    let groups = found.recurring();
    let shutdowns = events.list.iter().filter(in_time);
    let shutdowns = shutdowns.filter(|event| event.kind == EventKind::LostPower);
    let shutdowns: Vec<SystemTime> = shutdowns.map(|event| event.time).collect();
    let lost = shutdowns.iter().copied().max();
    // The first group is the one with the most failures, not the latest.
    let last = groups.iter().map(|group| group.last).max();
    // A question about one app is not answered with the computer.
    let moment = at.or(last).or(lost.filter(|_| filter.is_empty()));
    let around = events.list.iter().filter(|event| event.failure.is_none());
    let around = moment.map_or(json!([]), |moment| happened(around, moment));
    let page = Page {
        offset: 0,
        limit: SHOWN,
        top: 0,
    };
    let mut value = report::crashes(&found, "", page);
    value["symptom"] = json!(if freezes { "freeze" } else { "crash" });
    value["moment_utc"] = utc(moment);
    value["events_around"] = around;
    value["unexpected_shutdowns"] = json!({ "count": shutdowns.len(), "last_utc": utc(lost) });
    (value["resources"], value["resources_missing"]) = match resources(moment) {
        Ok(resources) => (resources, Value::Null),
        Err(problem) => (Value::Null, json!(problem)),
    };
    value["next_check"] = json!(match groups.first().map(|group| group.kind) {
        Some(EventKind::Hang) =>
            "If it stops responding again, record it with Windows Performance Recorder, which shows what its \
            threads wait for.",
        Some(_) =>
            "Tell the maker of the app its version, the module and the code. Several apps that fail in the same \
            module point to that module instead.",
        None if filter.is_empty() && lost.is_some() =>
            "The computer went off without being shut down. Look for a hardware or disk error before it, and at \
            power and temperature.",
        None =>
            "Check the name of the app, and how far back the logs reach. If it happens again, note the time and \
            ask about it.",
    });
    value
}

/// From the minute of the moment, and those before and after it.
fn by_minutes(trends: &[(Metric, Vec<Trend>)], at: i64) -> Result<Value, String> {
    let (mut findings, mut unavailable) = (Vec::new(), Vec::new());
    for (metric, trends) in trends {
        let seconds: f64 = trends.iter().map(|trend| trend.seconds).sum();
        let sum: f64 = trends
            .iter()
            .map(|trend| trend.average * trend.seconds)
            .sum();
        let Some(most) = trends.iter().map(|trend| trend.most).reduce(f64::max) else {
            unavailable.push(*metric);
            continue;
        };
        if let Some(mut finding) =
            finding(*metric, &Devices::default(), sum / seconds.max(1e-9), most)
        {
            if let Some(device) = trends
                .iter()
                .map(|trend| &trend.device)
                .find(|name| !name.is_empty())
            {
                finding["device"] = json!(name(device));
            }
            findings.push(finding);
        }
    }
    if findings.is_empty() {
        return Err("Nothing was recorded then. The app records only while it runs, and keeps as many days as its preferences say.".into());
    }
    let mut value = answer(
        "one-minute trends, which have no programs",
        findings,
        unavailable,
    );
    value["from_utc"] = minute(at - 1);
    value["to_utc"] = minute(at + 2);
    Ok(value)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use resourcemon_core::{Apps, Usage};

    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn process(name: &str, cpu: f32) -> ProcessSample {
        ProcessSample {
            name: name.into(),
            usage: Usage {
                cpu: Some(cpu),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn history(cpu: impl Fn(u32) -> f32, processes: &[ProcessSample]) -> History {
        let mut history = History::new(Duration::from_secs(60));
        for second in 0..10 {
            let mut sample = SystemSample {
                elapsed: second.into(),
                apps: Apps::new(processes),
                ..Default::default()
            };
            sample.cpu.total = Some(cpu(second));
            history.push(sample, SECOND);
        }
        history
    }

    fn diagnose(history: &History, processes: &[ProcessSample]) -> Value {
        let devices = Devices::default();
        recorded("now", history, &devices, (0.0, 9.0), 8, Some(processes)).unwrap()
    }

    #[test]
    fn a_busy_processor_is_found_with_its_programs() {
        let processes = [process("little", 1.0), process("busy", 90.0)];
        let answer = diagnose(&history(|_| 95.0, &processes), &processes);
        let first = &answer["findings"][0];
        assert_eq!(
            (&first["resource"], &first["level"]),
            (&json!("cpu"), &json!("at limit"))
        );
        assert_eq!(first["programs"][0]["name"], "busy");
        assert_eq!(first["programs"][0]["unit"], "%");
        assert_eq!(answer["findings"][1]["program"], "busy");
        let unavailable = answer["unavailable"].as_array().unwrap();
        assert!(unavailable.contains(&json!("gpu")), "missing is not normal");
    }

    #[test]
    fn programs_under_paging_have_the_unit_of_memory() {
        let mut large = process("large", 0.0);
        large.usage.memory = Some(1 << 30);
        let sample = SystemSample {
            apps: Apps::new(&[large]),
            ..Default::default()
        };
        let programs = programs(&[&sample], SortKey::Memory);
        let expected =
            json!([{ "name": "large", "average": 1_073_741_824.0, "unit": "bytes of memory" }]);
        assert_eq!(programs, expected);
    }

    #[test]
    fn one_busy_processor_and_a_hanging_app_are_found() {
        let mut hanging = process("hanging", 0.0);
        hanging.hung = Some(true);
        // 12.5% of eight processors is one whole.
        let processes = [process("single", 12.5), hanging];
        let answer = diagnose(&history(|_| 14.0, &processes), &processes);
        let programs: Vec<&Value> = answer["findings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|finding| &finding["program"])
            .collect();
        assert_eq!(programs, ["hanging", "single"]);
        assert_eq!(answer["normal"][0]["resource"], "cpu");
    }

    #[test]
    fn a_short_peak_is_not_a_lasting_one() {
        let answer = diagnose(
            &history(|second| if second == 5 { 99.0 } else { 5.0 }, &[]),
            &[],
        );
        assert_eq!(answer["findings"][0]["level"], "briefly at limit");
        let empty = History::new(SECOND);
        assert!(recorded("now", &empty, &Devices::default(), (0.0, 9.0), 8, None).is_err());
    }

    #[test]
    fn minutes_are_weighted_by_what_was_observed() {
        let trend = |minute, average, seconds| Trend {
            minute,
            device: "C:".into(),
            average,
            least: 0.0,
            most: average,
            peak: 0,
            seconds,
        };
        let trends = [
            (
                Metric::Disk,
                vec![trend(9, 100.0, 57.0), trend(10, 0.0, 3.0)],
            ),
            (Metric::Gpu, Vec::new()),
        ];
        let answer = by_minutes(&trends, 10).unwrap();
        assert_eq!(answer["findings"][0]["average"], 95.0);
        assert_eq!(answer["findings"][0]["device"], "C:");
        assert_eq!(answer["unavailable"], json!(["gpu"]));
        assert!(by_minutes(&trends[1..], 10).is_err());
    }

    #[test]
    fn a_past_time_is_answered_from_samples_or_from_minutes() {
        let folder = tempfile::tempdir().unwrap();
        let settings = folder.path().join("settings.toml");
        let now = SystemTime::now();
        let ago = |seconds| now - Duration::from_secs(seconds);
        let saved = Saved::at(&settings).unwrap();
        assert!(past(&saved, now + Duration::from_secs(60), now).is_err());
        assert!(past(&saved, ago(60), now).is_err(), "nothing was saved yet");

        let storage = resourcemon_storage::Storage::open(folder.path(), None, || {});
        let trend = Trend {
            minute: milliseconds(ago(7_200)).div_euclid(60_000),
            device: "".into(),
            average: 96.0,
            least: 95.0,
            most: 97.0,
            peak: 0,
            seconds: 60.0,
        };
        storage.save_trends(vec![("cpu_percent", trend)]);
        let samples = (0..60).rev().map(|second| {
            let mut sample = SystemSample {
                elapsed: 100.0 - second as f64,
                time: Some(ago(second)),
                ..Default::default()
            };
            sample.cpu.total = Some(99.0);
            sample
        });
        let header = resourcemon_storage::Header {
            interval_ms: 1_000,
            ..Default::default()
        };
        storage.record(header, samples.collect());
        drop(storage);

        let minutes = past(&saved, ago(7_200), now).unwrap();
        assert_eq!(minutes["findings"][0]["average"], 96.0);
        std::fs::write(&settings, "keep_history = true").unwrap();
        let saved = Saved::at(&settings).unwrap();
        let detailed = past(&saved, ago(30), now).unwrap();
        assert_eq!(detailed["source"], "detailed history");
        assert_eq!(detailed["findings"][0]["average"], 99.0);
        let older = past(&saved, ago(7_200), now).unwrap();
        assert_eq!(
            older["findings"][0]["average"], 96.0,
            "older than the samples"
        );
    }

    #[test]
    fn a_past_time_is_answered_from_an_incident_or_the_logs() {
        let folder = tempfile::tempdir().unwrap();
        let saved = Saved::at(&folder.path().join("settings.toml")).unwrap();
        let now = SystemTime::now();
        let long_ago = now - Duration::from_secs(20 * 86_400);
        let samples: Vec<SystemSample> = (0..45)
            .map(|second| {
                let mut sample = SystemSample {
                    elapsed: second.into(),
                    time: Some(long_ago + SECOND * second),
                    apps: Apps::new(&[process("busy.exe", 90.0)]),
                    ..Default::default()
                };
                sample.cpu.total = Some(95.0);
                sample
            })
            .collect();
        let header = resourcemon_storage::Header {
            saved: Some(long_ago + SECOND * 30),
            interval_ms: 1_000,
            ..Default::default()
        };
        header
            .save(&saved.captures().join("a.rmincident"), &samples)
            .unwrap();

        let mut found = past(&saved, long_ago + SECOND * 20, now).unwrap();
        assert_eq!(
            (&found["source"], &found["file"]),
            (&json!("incident"), &json!("a.rmincident"))
        );
        assert_eq!(found["findings"][0]["programs"][0]["name"], "busy.exe");
        without_names(&mut found);
        let told = found.to_string();
        assert!(
            !told.contains("busy.exe") && !told.contains("a.rm"),
            "{told}"
        );
        assert_eq!(found["findings"][0]["resource"], "cpu");

        // Near the incident, but not in it.
        let later = long_ago + SECOND * 200;
        assert!(past(&saved, later, now).is_err());
        let events = |kind| Events {
            list: vec![Event {
                time: later,
                kind,
                source: "Test".into(),
                id: 1,
                failure: None,
            }],
            logs: Vec::new(),
        };
        let disk = events(EventKind::Disk);
        let logged = past_with_events(&saved, later, now, Some(&disk)).unwrap();
        assert_eq!(logged["events_around"][0]["kind"], "disk_error");
        assert!(logged["note"].as_str().unwrap().contains("history"));
        let both = past_with_events(&saved, long_ago, now, Some(&disk)).unwrap();
        assert_eq!(both["source"], "incident");
        assert_eq!(both["events_around"].as_array().unwrap().len(), 1);
        let unread = past_with_events(&saved, long_ago, now, None).unwrap();
        assert_eq!(unread["events_around"], Value::Null);
        assert!(past_with_events(&saved, later, now, None).is_err());
    }

    #[test]
    fn answers_around_the_moment_are_added_without_their_address() {
        let folder = tempfile::tempdir().unwrap();
        let mut saved = Saved::at(&folder.path().join("settings.toml")).unwrap();
        saved.settings.probe_targets = vec!["intranet.example.com".into()];
        let storage = resourcemon_storage::Storage::open(folder.path(), None, || {});
        // Older ones than some days would be deleted at once.
        let now = milliseconds(SystemTime::now()).div_euclid(60_000);
        let answers = [now - 60, now].map(|minute| resourcemon_core::Probes {
            minute,
            target: "intranet.example.com".into(),
            replies: 1,
            timeouts: 3,
            unavailable: 0,
            total: 20.0,
            slowest: Some(20.0),
        });
        storage.save_probes(answers.into());
        drop(storage);
        let mut value = json!({});
        add_answers(&mut value, &saved, (now - 61, now - 58));
        assert_eq!(value["network_answers"].as_array().unwrap().len(), 1);
        assert_eq!(value["network_answers"][0]["timeouts"], 3);
        assert!(!value.to_string().contains("intranet"));
        add_answers(&mut value, &saved, (now - 50, now - 40));
        assert_eq!(value["network_answers"], Value::Null);
    }

    #[test]
    fn failures_are_told_with_what_happened_around_them() {
        let now = SystemTime::now();
        let event = |ago: u64, kind, app: Option<&str>| Event {
            time: now - Duration::from_secs(ago),
            kind,
            source: "Test".into(),
            id: 1,
            failure: app.map(|app| resourcemon_core::Failure {
                app: app.into(),
                ..Default::default()
            }),
        };
        let events = Events {
            list: vec![
                event(50, EventKind::Crash, Some("other.exe")),
                event(1_000, EventKind::Hang, Some("Slow.exe")),
                event(1_100, EventKind::Disk, None),
                event(5_000, EventKind::LostPower, None),
                event(9_000, EventKind::Hang, Some("slow.exe")),
            ],
            logs: Vec::new(),
        };
        let missing = |_| Err("Nothing was recorded then.".to_owned());
        let freeze = failures(true, "", None, &events, missing);
        assert_eq!(freeze["matching"], 1, "a crash is no freeze");
        assert_eq!(freeze["failures"][0]["count"], 2);
        assert_eq!(freeze["events_around"][0]["kind"], "disk_error");
        assert_eq!(freeze["resources_missing"], "Nothing was recorded then.");
        let mut asked = None;
        let crash = failures(false, "OTHER", None, &events, |at| {
            asked = at;
            Ok(json!({}))
        });
        assert_eq!(
            (crash["matching"].as_u64(), asked),
            (Some(1), Some(events.list[0].time))
        );

        let any = failures(false, "", None, &events, missing);
        assert_eq!(any["failures"][0]["count"], 2, "the most frequent is first");
        let latest = utc(Some(events.list[0].time));
        assert_eq!(any["moment_utc"], latest, "but the latest one is looked at");

        let at = Some(events.list[3].time);
        let then = failures(false, "", at, &events, missing);
        assert_eq!(
            (&then["matching"], &then["unexpected_shutdowns"]["count"]),
            (&json!(0), &json!(1))
        );
        let none = failures(false, "absent", None, &events, missing);
        assert_eq!(
            none["moment_utc"],
            Value::Null,
            "nothing of another app is told"
        );
        assert_eq!(none["events_around"], json!([]));
        assert!(
            none["next_check"]
                .as_str()
                .unwrap()
                .starts_with("Check the name")
        );
    }

    #[test]
    fn a_moment_must_be_in_the_last_days() {
        let now = SystemTime::now();
        let ago = |seconds| Some(now - Duration::from_secs(seconds));
        let seconds = Duration::from_secs;
        assert_eq!(window(ago(1_000), now), Ok((seconds(1_300), seconds(700))));
        assert_eq!(window(ago(10), now), Ok((seconds(310), Duration::ZERO)));
        assert_eq!(window(None, now), Ok((30 * DAY, Duration::ZERO)));
        assert!(
            window(ago(91 * 86_400), now)
                .unwrap_err()
                .contains("90 days")
        );
        let later = Some(now + seconds(1));
        assert!(window(later, now).unwrap_err().contains("future"));
    }
}
