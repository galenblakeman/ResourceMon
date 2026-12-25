//! What was at its limit while a computer was slow, by the limits that capture rules have at first.

use std::{collections::HashMap, sync::Arc, time::SystemTime};

use resourcemon_core::{
    History, Metric, ProcessSample, Rule, SortKey, SystemSample, Trend, milliseconds,
};
use resourcemon_storage::Recording;
use serde_json::{Value, json};

use crate::{
    captures,
    devices::Devices,
    report::{minute, name, number, utc},
    saved::Saved,
};

/// Seconds before and after a past moment that count.
const AROUND: f64 = 15.0;
/// Above this share of its limit, a resource is worth a look.
const NEAR: f64 = 0.8;
const PROGRAMS: usize = 5;

/// What can slow a computer down, with the measure that is saved for longer and what ranks programs.
/// Traffic is not among them, because how much a connection can carry is not known.
const CHECKS: [(Metric, &str, SortKey); 8] = [
    (Metric::Cpu, "cpu_percent", SortKey::Cpu),
    (Metric::Memory, "memory_used_percent", SortKey::Memory),
    (
        Metric::Committed,
        "memory_committed_percent",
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

/// The programs that used most on average.
fn programs(samples: &[&SystemSample], key: SortKey) -> Value {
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
        json!({ "name": name(program), "average": number(Some(sum / samples.len() as f64)) })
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
            unavailable.push(metric);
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

/// What was busy around a time in the saved history of the app: its samples if it kept them, or its minutes.
pub fn past(saved: &Saved, at: SystemTime, now: SystemTime) -> Result<Value, String> {
    let ago = (milliseconds(at) - milliseconds(now)) as f64 / 1_000.0;
    if ago > 0.0 {
        return Err("That time is in the future.".into());
    }
    if saved.settings.keep_history
        && let Ok((history, devices)) = saved.detail(SystemTime::UNIX_EPOCH, now)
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
    let minute = milliseconds(at).div_euclid(60_000);
    let reader = saved.reader()?;
    let mut trends = Vec::new();
    for (metric, measure, _) in CHECKS {
        let near = reader.trends(measure, minute - 1)?;
        let near = near.into_iter().filter(|trend| trend.minute <= minute + 1);
        trends.push((metric, near.collect::<Vec<_>>()));
    }
    by_minutes(&trends, minute)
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
        return Err("Nothing was recorded then. The app keeps seven days while it runs.".into());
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
        assert_eq!(answer["findings"][1]["program"], "busy");
        let unavailable = answer["unavailable"].as_array().unwrap();
        assert!(unavailable.contains(&json!("gpu")), "missing is not normal");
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
}
