//! What was at its limit while a computer was slow, by the limits that capture rules have at first.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
    time::{Duration, SystemTime},
};

use resourcemon_core::{
    Event, EventKind, Events, History, Metric, Minute, ProcessSample, Rule, Snapshot, SortKey,
    SystemSample, Trend, disk_use_of, milliseconds,
};
use resourcemon_storage::Recording;
use serde_json::{Value, json};

use crate::{
    captures,
    dates::DAY,
    devices::{Devices, Resource},
    measures::time,
    report::{self, Page, minute, name, number, utc},
    saved::Saved,
    settings::Monitoring,
    spikes::no_readings,
};

const NOW: &str = "now";
/// The source of an answer from the seconds that were kept around a peak.
pub const SPIKE: &str = "kept spike";

/// Seconds before and after a past moment that count.
const AROUND: f64 = 15.0;
/// Those that are the moment itself. What else is around it is only nearby.
const AT: f64 = 5.0;
/// The share of the requested time that needs readings before anything can be called normal.
const ENOUGH: f64 = 0.5;
/// Above this share of its limit, a resource is worth a look.
const NEAR: f64 = 0.8;
const PROGRAMS: usize = 5;
/// How far from a time an incident that holds it can have been saved. One that someone asked for takes five minutes.
const HELD: Duration = Duration::from_secs(330);
/// Incidents that are opened to find a time in them.
const OPENED: usize = 4;

/// What can slow a computer down, with the measure that is saved for longer and what ranks programs.
/// Traffic is not among them, because how much a connection can carry is not known.
pub(crate) const CHECKS: [(Metric, &str, SortKey); 13] = [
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

/// What a finding is about if the readings stood still.
const PAUSE: &str = "readings";
/// What a pause of the readings means, and what it does not.
const STALLED: &str = "ResourceMon could not read anything for so long, though the computer was awake. Either the whole \
    computer stood still, such as for a driver or a disk that did not answer, or only ResourceMon was held up.";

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

/// The level of what was low, but hardly observed at the requested time.
const TOO_LITTLE: &str = "insufficient evidence";

/// How much of some time has readings, in seconds, and what they were.
struct Observed {
    seconds: f64,
    length: f64,
    average: Option<f64>,
    peak: Option<f64>,
}

impl Observed {
    fn percent(&self) -> Value {
        let share = 100.0 * self.seconds / self.length;
        number((self.length > 0.0).then_some(share.min(100.0)))
    }

    fn is_enough(&self) -> bool {
        self.seconds >= self.length * ENOUGH
    }
}

/// Adds how much of the time a finding is about was observed, and apart from that of the requested moment, if there is
/// one. Without enough readings of that, low ones nearby do not make it normal.
fn cover(finding: &mut Value, all: &Observed, requested: Option<&Observed>) {
    finding["observed_seconds"] = number(Some(all.seconds));
    finding["coverage_percent"] = all.percent();
    if let Some(requested) = requested {
        finding["requested_time"] = json!({
            "observed_seconds": number(Some(requested.seconds)),
            "coverage_percent": requested.percent(),
            "average": number(requested.average),
            "peak": number(requested.peak),
        });
    }
    let enough = requested.unwrap_or(all).is_enough();
    finding["evidence"] = json!(if enough { "sufficient" } else { "insufficient" });
    if !enough && is_normal(finding) {
        finding["level"] = json!(TOO_LITTLE);
    }
}

fn average(values: &[f64]) -> Option<f64> {
    (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
}

fn highest(values: &[f64]) -> Option<f64> {
    values.iter().copied().reduce(f64::max)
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

/// What programs are ranked by for a disk: what reached that volume, or everything that they read and wrote.
const THIS_VOLUME: &str = "this volume";
const ALL_IO: &str = "all files, networks and devices, so who used this volume is not known";

/// The volume that a finding is about, if it is about one.
fn volume(metric: Metric, devices: &Devices) -> Option<String> {
    let Resource::Disk(place) = captures::resource(metric) else {
        return None;
    };
    let volume = devices.volumes().into_iter().nth(place);
    volume.filter(|volume| !volume.is_empty())
}

/// Adds the programs behind a finding. Those of a disk are the ones that used this volume, if the samples tell. Otherwise
/// their traffic with everything has to do, which is said.
fn add_programs(
    finding: &mut Value,
    metric: Metric,
    devices: &Devices,
    samples: &[&SystemSample],
    key: SortKey,
) {
    if !matches!(captures::resource(metric), Resource::Disk(_)) {
        finding["programs"] = programs(samples, key);
        return;
    }
    let used =
        volume(metric, devices).and_then(|volume| disk_use_of(samples.iter().copied(), &volume));
    let Some(used) = used else {
        finding["programs"] = programs(samples, key);
        finding["programs_scope"] = json!(ALL_IO);
        return;
    };
    let users = used.users.iter().take(PROGRAMS).map(|user| {
        json!({
            "name": name(&user.name),
            "average": number(Some(user.read + user.write)),
            "unit": "bytes/s read and written",
        })
    });
    finding["programs"] = users.collect();
    finding["programs_scope"] = json!(THIS_VOLUME);
    finding["programs_observations"] = json!(used.samples);
}

/// The programs that used most on average, with a unit of their own: under paging they are ranked by memory.
fn programs(samples: &[&SystemSample], key: SortKey) -> Value {
    let apps = samples.iter().flat_map(|sample| &sample.apps.top);
    let used = apps.filter_map(|app| Some((&app.name, app.value(key)?)));
    ranked(used, samples.len() as f64, key)
}

/// The programs with the highest sums, each divided by the `whole` that was observed.
fn ranked<'a>(used: impl Iterator<Item = (&'a Arc<str>, f64)>, whole: f64, key: SortKey) -> Value {
    let unit = match key {
        SortKey::Memory => "bytes of memory",
        SortKey::Io => "bytes/s read and written",
        _ => "%",
    };
    let mut sums: HashMap<&Arc<str>, f64> = HashMap::new();
    for (program, value) in used {
        *sums.entry(program).or_default() += value;
    }
    let mut sums: Vec<_> = sums.into_iter().filter(|(_, sum)| *sum > 0.0).collect();
    sums.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
    let programs = sums.into_iter().take(PROGRAMS);
    let programs = programs.map(|(program, sum)| {
        let average = number(Some(sum / whole));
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
    let observed = findings
        .iter()
        .any(|finding| finding["evidence"] == "sufficient");
    let (normal, findings): (Vec<Value>, Vec<Value>) = findings.into_iter().partition(is_normal);
    let is_unknown = |finding: &Value| finding["level"] == TOO_LITTLE;
    let (unknown, findings): (Vec<Value>, Vec<Value>) = findings.into_iter().partition(is_unknown);
    let mut value = json!({
        "source": source,
        "findings": findings,
        "normal": normal,
        "unavailable": unavailable,
        "note": NOTE,
    });
    if source != NOW {
        value["evidence"] = json!(match (observed, unknown.is_empty()) {
            (false, _) => "insufficient",
            (true, false) => "partial",
            (true, true) => "sufficient",
        });
        value["insufficient_evidence"] = json!(unknown);
    }
    value
}

/// Tells which time was asked about, and what is missing if that was hardly observed.
fn add_request(value: &mut Value, at: Option<SystemTime>) {
    value["requested_utc"] = utc(at);
    // Without a time, such as for a whole incident, each finding tells what was observed.
    value["evidence_note"] = match value["evidence"].as_str().filter(|_| at.is_some()) {
        Some("insufficient") => json!(
            "The requested time has too few readings to tell what was normal then. What is listed was read nearby, and \
            requested_time tells what was read at the time itself."
        ),
        Some("partial") => json!(
            "What is in insufficient_evidence has too few readings of the requested time to be called normal."
        ),
        _ => return,
    };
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
    let range = (to - 10.0, to);
    let mut value = recorded(NOW, history, devices, range, None, processors, processes)?;
    if let Some(saved) = saved {
        add_answers(&mut value, saved, latest_minutes(SystemTime::now()));
    }
    Ok(value)
}

/// What was busy between two moments. `at` is the past moment that was asked about, if there is one, and `processes` are
/// those of now, if that is what is asked about.
fn recorded(
    source: &str,
    history: &History,
    devices: &Devices,
    (from, to): (f64, f64),
    at: Option<f64>,
    processors: usize,
    processes: Option<&[ProcessSample]>,
) -> Result<Value, String> {
    // The reading after a pause tells about all of it, also if someone asks about its middle.
    let after = history.samples().find(|sample| {
        let began = |seconds: f32| sample.elapsed - f64::from(seconds);
        sample.elapsed > to && sample.stalled.is_some_and(|seconds| began(seconds) < to)
    });
    let to = after.map_or(to, |sample| sample.elapsed);
    let samples: Vec<&SystemSample> = history.between(from, to).collect();
    let (first, last) = samples
        .first()
        .zip(samples.last())
        .ok_or("Nothing was recorded then.")?;
    let spacing = history.spacing();
    // All of an incident is not a request for more than it has.
    let (start, end) = if at.is_some() {
        (from, to)
    } else {
        (first.elapsed - spacing.as_secs_f64(), last.elapsed)
    };
    let read = |from: f64, to: f64, value: &dyn Fn(&SystemSample) -> Option<f64>| {
        let value = |sample: &SystemSample| value(sample).filter(|value| value.is_finite());
        let values: Vec<f64> = history.between(from, to).filter_map(value).collect();
        Observed {
            seconds: history.observed(from, to, spacing, |sample| value(sample).is_some()),
            length: to - from,
            average: average(&values),
            peak: highest(&values),
        }
    };
    let cover = |finding: &mut Value, value: &dyn Fn(&SystemSample) -> Option<f64>| {
        if source != NOW {
            let requested = at.map(|at| read(at - AT, at + AT, value));
            cover(finding, &read(start, end, value), requested.as_ref());
        }
    };
    let (mut findings, mut unavailable) = (Vec::new(), Vec::new());
    for (metric, _, key) in CHECKS {
        let value = |sample: &SystemSample| captures::value(metric, devices, sample);
        let values = samples.iter().filter_map(|sample| value(sample));
        let values: Vec<f64> = values.filter(|value| value.is_finite()).collect();
        let Some((average, most)) = average(&values).zip(highest(&values)) else {
            if devices.offers(captures::resource(metric)) {
                unavailable.push(metric);
            }
            continue;
        };
        if let Some(mut finding) = finding(metric, devices, average, most) {
            if let Some(volume) = volume(metric, devices) {
                finding["device"] = json!(name(&volume));
            }
            if !is_normal(&finding) {
                add_programs(&mut finding, metric, devices, &samples, key);
            }
            cover(&mut finding, &value);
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
            // A program that is not among the busiest of a sample used less than those, which is not known more exactly.
            cover(&mut finding, &|sample| {
                let mut apps = sample.apps.top.iter();
                let used = apps.find(|app| app.name == *program)?.value(SortKey::Cpu)?;
                Some(used * processors.max(1) as f64)
            });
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
    // Without a list of processes this is about the past. These two are known whatever else was not read then.
    let past = samples.iter().filter(|_| processes.is_none());
    let past: BTreeSet<&Arc<str>> = past.flat_map(|one| one.hung.iter().flatten()).collect();
    for program in past.into_iter().take(PROGRAMS) {
        findings.insert(
            0,
            json!({
                "resource": Metric::NotResponding,
                "label": format!("{} did not respond", name(program)),
                "level": "at limit",
                "program": name(program),
                "evidence": "sufficient",
            }),
        );
    }
    let stalls = samples.iter().filter_map(|sample| sample.stalled);
    if let Some(longest) = stalls.reduce(f32::max) {
        findings.insert(
            0,
            json!({
                "resource": PAUSE,
                "label": no_readings(longest),
                "level": "at limit",
                "seconds": number(Some(longest)),
                "about": STALLED,
                "evidence": "sufficient",
            }),
        );
    }
    let mut value = answer(source, findings, unavailable);
    value["from_utc"] = utc(first.time);
    value["to_utc"] = utc(last.time);
    value["observations"] = json!(samples.len());
    if source != NOW {
        let requested = at.and_then(|at| {
            let after = Duration::try_from_secs_f64((at - first.elapsed).abs()).ok()?;
            if at < first.elapsed {
                first.time?.checked_sub(after)
            } else {
                first.time?.checked_add(after)
            }
        });
        add_request(&mut value, requested);
    }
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
    recorded(
        "incident",
        &history,
        &devices,
        range,
        header.moment,
        processors,
        None,
    )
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
    // Those that the user saved are never deleted, so there can be more than are kept of the others.
    let mut incidents = captures::list(&saved.captures(), usize::MAX).ok()?;
    incidents.retain(|incident| apart(incident.time, at) <= HELD);
    incidents.sort_by_key(|incident| apart(incident.time, at));
    incidents.into_iter().take(OPENED).find_map(|incident| {
        let recording = captures::open(&incident.path).ok()?;
        let mut value = around("incident", recording, at)?;
        value["file"] = json!(name(&incident.path.file_name()?.to_string_lossy()));
        Some(value)
    })
}

/// What was busy around a time that a recording holds.
fn around(source: &str, recording: Recording, at: SystemTime) -> Option<Value> {
    let (header, history, devices) = captures::review(recording);
    let last = history.latest()?;
    let away = (milliseconds(at) - milliseconds(last.time?)) as f64 / 1_000.0;
    let at = last.elapsed + away;
    let range = (at - AROUND, at + AROUND);
    let processors = header.info.logical_processors;
    recorded(
        source,
        &history,
        &devices,
        range,
        Some(at),
        processors,
        None,
    )
    .ok()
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
        add_request(&mut value, Some(at));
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
    value["requested_utc"] = utc(Some(at));
    let minute = milliseconds(at).div_euclid(60_000);
    if value["source"] != SPIKE
        && let Ok(reader) = saved.reader()
    {
        let nearby = reader.spikes((minute - 1) * 60_000, (minute + 2) * 60_000)?;
        if !nearby.is_empty() {
            let nearby = nearby.into_iter().take(SHOWN).map(|at| utc(Some(time(at))));
            value["spikes_nearby_utc"] = nearby.collect();
        }
    }
    add_answers(&mut value, saved, (minute - 1, minute + 2));
    Ok(value)
}

fn resources(saved: &Saved, at: SystemTime, now: SystemTime) -> Result<Value, String> {
    let ago = (milliseconds(at) - milliseconds(now)) as f64 / 1_000.0;
    if ago > 0.0 {
        return Err("That time is in the future.".into());
    }
    let detailed = || {
        let (history, devices) = saved.detail(SystemTime::UNIX_EPOCH, now).ok()?;
        let range = (ago - AROUND, ago + AROUND);
        // This program may be allowed fewer of them than the computer has.
        let processors = history.latest().map(|sample| sample.cpu.logical.len());
        let processors = processors.filter(|count| *count > 0);
        let processors = processors
            .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, usize::from));
        let source = "detailed history";
        recorded(
            source,
            &history,
            &devices,
            range,
            Some(ago),
            processors,
            None,
        )
        .ok()
    };
    let spike = || around(SPIKE, saved.reader().ok()?.spike(at).ok()??, at);
    // What was only read nearby gives way to what knows the time itself.
    let mut nearby = None;
    let captured = || captured(saved, at);
    let found = detailed();
    // The background service goes on reading while only the app stands still, and sees no app that does not respond.
    if !found.as_ref().is_some_and(froze)
        && let Some(kept) = spike().filter(froze)
    {
        return Ok(kept);
    }
    let detailed = || found.clone();
    let sources: [&dyn Fn() -> Option<Value>; 3] = [&detailed, &spike, &captured];
    for find in sources {
        match find() {
            Some(value) if value["evidence"] != "insufficient" => return Ok(value),
            value => nearby = nearby.or(value),
        }
    }
    match (from_minutes(saved, at), nearby) {
        (Ok(value), Some(nearby)) if value["evidence"] == "insufficient" => Ok(nearby),
        (Err(_), Some(nearby)) => Ok(nearby),
        (value, _) => value,
    }
}

/// Whether readings stood still or an app did not respond.
fn froze(value: &Value) -> bool {
    let findings = value["findings"].as_array();
    findings.into_iter().flatten().any(|finding| {
        finding["resource"] == PAUSE || finding["resource"] == json!(Metric::NotResponding)
    })
}

fn from_minutes(saved: &Saved, at: SystemTime) -> Result<Value, String> {
    let minute = milliseconds(at).div_euclid(60_000);
    let reader = saved.reader()?;
    let mut trends = Vec::new();
    for (metric, measure, _) in CHECKS {
        let near = reader.trends_of_all(measure, minute - 1)?;
        let near = near.into_iter().filter(|trend| trend.minute <= minute + 1);
        let near: Vec<_> = near.collect();
        if !near.is_empty() || is_offered(saved, metric) {
            trends.push((metric, near));
        }
    }
    let programs = reader.minutes(minute - 1, minute + 2)?;
    by_minutes(&trends, &programs, minute)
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

/// What to call a measure of one device, so that two volumes never share a name.
fn devices_of(metric: Metric, device: &str) -> Devices {
    let mut volumes = vec![String::new(); Devices::default().volumes().len()];
    if let Resource::Disk(place) = captures::resource(metric) {
        volumes[place] = device.into();
    }
    Devices::new(
        &Monitoring::with_volumes(&volumes),
        &SystemSample::default(),
    )
}

/// From the minute of the moment, and those before and after it. Each device has a finding of its own, because another one
/// can have been chosen in between. `kept` are the busiest programs of the same minutes, as far as they were kept.
fn by_minutes(trends: &[(Metric, Vec<Trend>)], kept: &[Minute], at: i64) -> Result<Value, String> {
    let whole: f64 = kept.iter().map(|minute| minute.seconds).sum();
    let programs = |metric: Metric| {
        let (.., key) = CHECKS.into_iter().find(|(known, ..)| *known == metric)?;
        let used = kept.iter().flat_map(|minute| {
            let busiest = minute.programs.iter();
            busiest.filter_map(move |app| Some((&app.name, app.value(key)? * minute.seconds)))
        });
        Some(ranked(used, whole, key))
    };
    let read = |trends: &[&Trend], length: f64| {
        let seconds: f64 = trends.iter().map(|trend| trend.seconds).sum();
        let sum: f64 = trends
            .iter()
            .map(|trend| trend.average * trend.seconds)
            .sum();
        Observed {
            seconds,
            length,
            average: (!trends.is_empty()).then(|| sum / seconds.max(1e-9)),
            peak: highest(&trends.iter().map(|trend| trend.most).collect::<Vec<_>>()),
        }
    };
    let (mut findings, mut unavailable) = (Vec::new(), Vec::new());
    for (metric, trends) in trends {
        if trends.is_empty() {
            unavailable.push(*metric);
        }
        let mut devices: BTreeMap<&str, Vec<&Trend>> = BTreeMap::new();
        for trend in trends {
            devices.entry(&trend.device).or_default().push(trend);
        }
        for (device, trends) in devices {
            let all = read(&trends, 180.0);
            let then: Vec<&Trend> = trends
                .iter()
                .copied()
                .filter(|one| one.minute == at)
                .collect();
            let Some((average, most)) = all.average.zip(all.peak) else {
                continue;
            };
            if let Some(mut finding) = finding(*metric, &devices_of(*metric, device), average, most)
            {
                if !device.is_empty() {
                    finding["device"] = json!(name(device));
                }
                if !kept.is_empty() && !is_normal(&finding) {
                    finding["programs"] = programs(*metric).unwrap_or_default();
                    if matches!(captures::resource(*metric), Resource::Disk(_)) {
                        finding["programs_scope"] = json!(ALL_IO);
                    }
                }
                cover(&mut finding, &all, Some(&read(&then, 60.0)));
                findings.push(finding);
            }
        }
    }
    if findings.is_empty() {
        return Err("Nothing was recorded then. The app records only while it runs, and keeps as many days as its preferences say.".into());
    }
    let source = if kept.is_empty() {
        "one-minute trends, which have no programs"
    } else {
        "one-minute trends"
    };
    let mut value = answer(source, findings, unavailable);
    value["from_utc"] = minute(at - 1);
    value["to_utc"] = minute(at + 2);
    add_request(&mut value, Some(time(at.saturating_mul(60_000))));
    Ok(value)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use resourcemon_core::{App, Apps, DiskSample, DiskUser, Usage};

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
        recorded(
            "now",
            history,
            &devices,
            (0.0, 9.0),
            None,
            8,
            Some(processes),
        )
        .unwrap()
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
        assert!(
            recorded(
                "now",
                &empty,
                &Devices::default(),
                (0.0, 9.0),
                None,
                8,
                None
            )
            .is_err()
        );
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
        let answer = by_minutes(&trends, &[], 10).unwrap();
        assert_eq!(answer["findings"][0]["average"], 95.0);
        assert_eq!(answer["findings"][0]["device"], "C:");
        assert_eq!(answer["unavailable"], json!(["gpu"]));
        assert!(by_minutes(&trends[1..], &[], 10).is_err());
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
        let programs = |name: &str, cpu| {
            let value = |key| (key == SortKey::Cpu).then_some(cpu);
            vec![App::new(name.into(), 1, value)]
        };
        for (before, seconds, name, cpu) in
            [(1, 20.0, "early.exe", 90.0), (0, 60.0, "busy.exe", 80.0)]
        {
            storage.save_minute(Minute {
                minute: trend.minute - before,
                seconds,
                programs: programs(name, cpu),
            });
        }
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
        assert_eq!(minutes["source"], "one-minute trends");
        let programs = json!([
            { "name": "busy.exe", "average": 60.0, "unit": "%" },
            { "name": "early.exe", "average": 22.5, "unit": "%" },
        ]);
        assert_eq!(minutes["findings"][0]["programs"], programs);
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

    fn disk(id: &str, active: f32, users: Option<&[(&str, f32)]>) -> DiskSample {
        DiskSample {
            id: id.into(),
            active: Some(active),
            users: users.map(|users| {
                let users = users.iter().map(|(name, read)| DiskUser {
                    name: (*name).into(),
                    read: *read,
                    write: 0.0,
                });
                users.collect()
            }),
            ..Default::default()
        }
    }

    /// Ten seconds in which D: is busy. By everything it reads and writes, `network.exe` is ahead.
    fn busy_disk(users: Option<&[(&str, f32)]>) -> Value {
        let mut network = process("network.exe", 0.0);
        network.usage.read = Some(900_000_000.0);
        let mut history = History::new(Duration::from_secs(60));
        for second in 0..10 {
            let sample = SystemSample {
                elapsed: second.into(),
                apps: Apps::new(&[network.clone()]),
                disks: vec![disk("C:", 1.0, None), disk("D:", 100.0, users)],
                ..Default::default()
            };
            history.push(sample, SECOND);
        }
        let settings = Monitoring::with_volumes(&["C:".into(), "D:".into()]);
        let devices = Devices::new(&settings, history.latest().unwrap());
        recorded(
            "incident",
            &history,
            &devices,
            (0.0, 9.0),
            Some(5.0),
            8,
            None,
        )
        .unwrap()
    }

    #[test]
    fn a_disk_is_attributed_to_who_used_that_volume() {
        let known = busy_disk(Some(&[("copy.exe", 5_000_000.0)]));
        let found = &known["findings"][0];
        assert_eq!(
            (&found["resource"], &found["device"]),
            (&json!("second-disk"), &json!("D:"))
        );
        assert_eq!(found["programs"].as_array().unwrap().len(), 1, "{found}");
        assert_eq!(found["programs"][0]["name"], "copy.exe");
        assert_eq!(found["programs_scope"], THIS_VOLUME);

        let unknown = busy_disk(None);
        let found = &unknown["findings"][0];
        assert_eq!(found["programs"][0]["name"], "network.exe");
        assert_eq!(
            found["programs_scope"], ALL_IO,
            "not presented as use of D:"
        );
    }

    fn minute_of(minute: i64, device: &str, average: f64, seconds: f64) -> Trend {
        Trend {
            minute,
            device: device.into(),
            average,
            least: 0.0,
            most: average,
            peak: 0,
            seconds,
        }
    }

    #[test]
    fn volumes_stay_apart_when_another_one_was_chosen() {
        let trends = [(
            Metric::Disk,
            vec![
                minute_of(9, "C:", 5.0, 60.0),
                minute_of(10, "C:", 6.0, 40.0),
                minute_of(10, "D:", 100.0, 20.0),
                minute_of(11, "D:", 100.0, 60.0),
            ],
        )];
        let answer = by_minutes(&trends, &[], 10).unwrap();
        let findings = answer["findings"].as_array().unwrap();
        assert_eq!(findings.len(), 1, "{answer}");
        assert_eq!(findings[0]["device"], "D:");
        assert!(findings[0]["label"].as_str().unwrap().contains("D:"));
        assert_eq!(findings[0]["evidence"], "insufficient", "20 of 60 seconds");
        let quiet = &answer["normal"][0];
        assert_eq!(
            (&quiet["device"], &quiet["peak"]),
            (&json!("C:"), &json!(6.0))
        );
        assert!(quiet["label"].as_str().unwrap().contains("C:"));
    }

    #[test]
    fn a_few_seconds_nearby_do_not_make_a_minute_normal() {
        let next = [(Metric::Cpu, vec![minute_of(11, "", 3.0, 4.0)])];
        let answer = by_minutes(&next, &[], 10).unwrap();
        assert_eq!(answer["evidence"], "insufficient");
        assert_eq!(answer["normal"], json!([]));
        assert!(answer["evidence_note"].is_string());
        let cpu = &answer["insufficient_evidence"][0];
        assert_eq!(
            (&cpu["level"], &cpu["observed_seconds"]),
            (&json!(TOO_LITTLE), &json!(4.0))
        );
        assert_eq!(cpu["requested_time"]["observed_seconds"], 0.0);
        assert_eq!(cpu["requested_time"]["average"], Value::Null, "not zero");

        // Each metric counts for itself.
        let both = [
            (Metric::Cpu, vec![minute_of(10, "", 3.0, 60.0)]),
            (Metric::Memory, vec![minute_of(9, "", 30.0, 60.0)]),
        ];
        let answer = by_minutes(&both, &[], 10).unwrap();
        assert_eq!(answer["evidence"], "partial");
        assert_eq!(answer["normal"][0]["resource"], "cpu");
        assert_eq!(answer["insufficient_evidence"][0]["resource"], "memory");
    }

    #[test]
    fn samples_nearby_are_told_from_those_of_the_moment() {
        let history = history(|_| 3.0, &[]);
        let look = |at: f64| {
            let range = (at - AROUND, at + AROUND);
            let devices = Devices::default();
            recorded("incident", &history, &devices, range, Some(at), 8, None).unwrap()
        };
        assert_eq!(look(5.0)["normal"][0]["evidence"], "sufficient");
        let nearby = look(20.0);
        assert_eq!(
            (&nearby["evidence"], &nearby["normal"]),
            (&json!("insufficient"), &json!([]))
        );
        // Nobody asked for a time.
        let all = (f64::NEG_INFINITY, f64::INFINITY);
        let whole = recorded(
            "incident",
            &history,
            &Devices::default(),
            all,
            None,
            8,
            None,
        )
        .unwrap();
        assert_eq!(whole["normal"][0]["coverage_percent"], 100.0);
        assert_eq!(whole["evidence"], "sufficient");
        assert!(whole["evidence_note"].is_null());
    }
}
