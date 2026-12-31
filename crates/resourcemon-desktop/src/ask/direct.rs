//! Deterministic reads and replies for explicit questions the desktop can answer from its own data.

use std::collections::{BTreeMap, BTreeSet};

use resourcemon_monitor::format;
use serde_json::{Value, json};

use super::{
    evidence::Evidence,
    talk::{DESKTOP_CONTEXT, INVESTIGATION_PEAK, PREVIOUS_MEASUREMENT, Reading},
};
use crate::{lang::tr, tf};

const SNAPSHOT: &str = "get_system_snapshot";
const HARDWARE: &str = "get_hardware_info";
const HISTORY: &str = "get_performance_history";
const TRENDS: &str = "get_resource_trends";
const COMPARE: &str = "compare_recent_performance";
/// All that a question about the processor over some time may say, beside numbers. Any other word can make it one about
/// something else, such as the name of a program.
const CPU_WORDS: &str = "a an the me my this i was is were has had what how show draw find compare with previous last past \
    of in on over during for from it its s cpu processor usage use used load utilization utilisation percent percentage \
    system wide whole total overall computer pc machine largest highest biggest maximum peak spike high chart graph \
    please one two five ten second seconds minute minutes hour hours";

#[derive(Debug)]
pub(super) enum Request {
    Health,
    Cpu,
    Memory,
    Disks(Vec<String>),
    DesktopJson,
    Selection { show: bool, earlier: bool },
    Peak(u32),
    AtPeak(AtPeak),
    Trend(u32),
    Windows(u32),
    Change,
}

#[derive(Debug)]
pub(super) enum AtPeak {
    Sample,
    Leader,
    Disk(Vec<String>),
    Process(String),
    Cause,
    Summary,
}

type Read = (&'static str, Value);

impl Request {
    pub(super) fn from_text(question: &str) -> Option<Self> {
        // Only handle explicit, complete requests that these readings can answer. Other wording,
        // languages and multi-part questions still go through the user's model.
        let words = Words::new(question);
        if words.want_desktop_json() {
            return Some(Self::DesktopJson);
        }
        if words.has(&["json", "csv"]) || words.text.contains('\n') {
            return None;
        }
        let known = words.selection().or_else(|| words.investigation());
        if known.is_some() {
            return known;
        }
        if words.has(&[
            "that cpu spike",
            "that exact timestamp",
            "that historical sample",
            "that historical peak",
            "that spike",
            "that peak",
            "the same sample",
        ]) {
            return words.same_sample().map(Self::AtPeak);
        }
        words
            .comparison()
            .or_else(|| words.cpu_history())
            .or_else(|| words.current())
    }

    pub(super) fn reads(&self, evidence: &Evidence) -> Vec<Read> {
        match self {
            Self::Health | Self::Cpu | Self::Disks(_) => vec![(SNAPSHOT, json!({}))],
            Self::Memory => vec![(HARDWARE, json!({})), (SNAPSHOT, json!({}))],
            Self::DesktopJson => vec![(SNAPSHOT, json!({})), (DESKTOP_CONTEXT, json!({}))],
            Self::Selection { show, .. } => {
                vec![(DESKTOP_CONTEXT, json!({ "show_in_processes": show }))]
            }
            Self::Peak(seconds) => vec![(
                HISTORY,
                json!({
                    "seconds": seconds, "metric": "cpu", "overview": true
                }),
            )],
            Self::AtPeak(_) => vec![(INVESTIGATION_PEAK, json!({}))],
            Self::Trend(minutes) => vec![(
                TRENDS,
                json!({
                    "minutes": minutes, "metric": "cpu", "limit": minutes
                }),
            )],
            Self::Windows(seconds) => {
                vec![(COMPARE, json!({ "seconds": seconds, "metric": "cpu" }))]
            }
            Self::Change => {
                let mut reads = vec![(PREVIOUS_MEASUREMENT, json!({}))];
                if evidence.is_live_snapshot() {
                    reads.push((SNAPSHOT, json!({})));
                }
                reads
            }
        }
    }

    pub(super) fn uses_earlier_selection(&self) -> bool {
        matches!(self, Self::Selection { earlier: true, .. })
    }

    pub(super) fn asks_for_selection(&self) -> bool {
        matches!(self, Self::Selection { show: false, .. })
    }

    pub(super) fn reply(&self, readings: &[Reading]) -> String {
        let values: BTreeMap<&str, Value> = readings
            .iter()
            .filter_map(|read| Some((read.tool.as_str(), serde_json::from_str(&read.result).ok()?)))
            .collect();
        let get = |key| values.get(key).unwrap_or(&Value::Null);
        let snapshot = get(SNAPSHOT);
        match self {
            Self::Health => health(snapshot),
            Self::Cpu => format!(
                "{}\n{}",
                stamp(&snapshot["timestamp_utc"]),
                row(tr("CPU"), &number(&snapshot["cpu"]["percent"], "%"))
            ),
            Self::Memory => [
                stamp(&snapshot["timestamp_utc"]),
                row(
                    tr("Installed memory"),
                    &number(&get(HARDWARE)["memory"]["installed_gib"], " GiB"),
                ),
                row(
                    tr("Memory in use"),
                    &number(&snapshot["memory"]["used_gib"], " GiB"),
                ),
            ]
            .join("\n"),
            Self::Disks(names) => format!(
                "{}\n{}",
                stamp(&snapshot["timestamp_utc"]),
                drive_lines(snapshot, names)
            ),
            Self::DesktopJson => {
                let memory = &snapshot["memory"];
                let numeric = |value: &Value| {
                    value
                        .as_number()
                        .map_or(Value::Null, |n| Value::Number(n.clone()))
                };
                serde_json::to_string_pretty(&json!({
                    "pid": get(DESKTOP_CONTEXT)["resourcemon_desktop_pid"].as_u64(),
                    "cpu_percent": numeric(&snapshot["cpu"]["percent"]),
                    "total_gib": numeric(&memory["total_gib"]),
                    "available_gib": numeric(&memory["available_gib"]),
                }))
                .expect("JSON numbers and null serialize")
            }
            Self::Selection { show, .. } => selection(get(DESKTOP_CONTEXT), *show),
            Self::Peak(_) => peak(get(HISTORY)),
            Self::AtPeak(request) => at_peak(request, get(INVESTIGATION_PEAK)),
            Self::Trend(_) => trend(get(TRENDS)),
            Self::Windows(_) => windows(get(COMPARE)),
            Self::Change => change(get(PREVIOUS_MEASUREMENT), snapshot),
        }
    }
}

/// A question in lower case, without what ends its sentence. Each method recognizes one kind of request.
struct Words<'a> {
    question: &'a str,
    text: String,
    cpu: bool,
    memory: bool,
    drives: Vec<String>,
}

impl<'a> Words<'a> {
    fn new(question: &'a str) -> Self {
        let lower = question.to_ascii_lowercase();
        let text = lower.trim().trim_end_matches(['?', '.', '!']).trim_end();
        let mut words = Self {
            question,
            text: text.to_owned(),
            cpu: false,
            memory: false,
            drives: disks(text),
        };
        words.cpu = words.has(&["cpu", "processor"]);
        words.memory = words.has(&["memory", "ram"]);
        words
    }

    fn has(&self, words: &[&str]) -> bool {
        words.iter().any(|word| self.text.contains(word))
    }

    fn has_all(&self, words: &[&str]) -> bool {
        words.iter().all(|word| self.text.contains(word))
    }

    fn only_cpu_words(&self) -> bool {
        let mut words = self.text.split(|c: char| !c.is_alphanumeric());
        words.all(|word| {
            word.bytes().all(|byte| byte.is_ascii_digit())
                || CPU_WORDS.split_whitespace().any(|known| known == word)
        })
    }

    fn want_desktop_json(&self) -> bool {
        self.has(&["return only json", "json only", "only return json"])
            && self.has(&["resourcemon", "winmon", "this app"])
            && self.has_all(&["pid", "cpu", "total", "available", "gib"])
            && self.memory
            && !self.has(&[
                "installed",
                "used",
                "selected",
                "keys",
                "historical",
                "format:",
                "{",
            ])
    }

    fn selection(&self) -> Option<Request> {
        if self.has_all(&["selected", "process"])
            && self.has(&[
                "which process",
                "what process",
                "what is the selected process",
            ])
            && !self.has(&[" and ", " or ", "why ", "histor"])
        {
            return Some(Request::Selection {
                show: false,
                earlier: false,
            });
        }
        let shows = self.text.starts_with("show ")
            && self.has(&["that process", "the selected process"])
            && self.text.ends_with(" in processes")
            && !self.has(&[" and ", " or "]);
        shows.then(|| Request::Selection {
            show: true,
            earlier: self.text.contains("that process"),
        })
    }

    fn investigation(&self) -> Option<Request> {
        let q = &self.text;
        let about = if q.starts_with("summarize the investigation")
            && self.has_all(&["observed", "hypotheses", "unavailable"])
        {
            AtPeak::Summary
        } else if q.starts_with("did that prove ") && q.ends_with("was responsible") {
            AtPeak::Cause
        } else if q.starts_with("which process was responsible") && q.ends_with("what was its pid")
        {
            AtPeak::Leader
        } else {
            return None;
        };
        Some(Request::AtPeak(about))
    }

    fn same_sample(&self) -> Option<AtPeak> {
        let q = &self.text;
        if q.starts_with("show ") && self.has(&["historical sample", "exact sample"]) {
            return Some(AtPeak::Sample);
        }
        if q.starts_with("what ") {
            if let Some(program) = program_name(self.question) {
                return Some(AtPeak::Process(program));
            }
            if !self.drives.is_empty()
                && self.has(&["drive", "disk"])
                && !self.memory
                && !self.has(&["gpu", "network"])
            {
                return Some(AtPeak::Disk(self.drives.clone()));
            }
            if self.has_all(&["memory", "disk", "network", "gpu"]) {
                return Some(AtPeak::Sample);
            }
        }
        (q.starts_with("why ") && self.cpu && q.contains("100%")).then_some(AtPeak::Cause)
    }

    fn comparison(&self) -> Option<Request> {
        if self.has(&[
            "what changed since the previous measurement",
            "what changed since the last measurement",
        ]) && !self.text.contains(" and ")
        {
            return Some(Request::Change);
        }
        if !self.text.starts_with("compare the last ") || !self.only_cpu_words() {
            return None;
        }
        let (recent, older) = self.text.split_once(" with the previous ")?;
        let seconds = last_window(recent)?;
        (Some(seconds) == duration(older) && seconds <= 450).then_some(Request::Windows(seconds))
    }

    fn cpu_history(&self) -> Option<Request> {
        if !self.cpu || !self.only_cpu_words() {
            return None;
        }
        let seconds = last_window(&self.text)?;
        let peak =
            self.has(&["largest", "highest", "biggest", "maximum"]) && self.has(&["spike", "peak"]);
        let chart = self.has(&["show", "draw"]) && self.text.contains("chart");
        if (peak || chart) && seconds <= 900 {
            return Some(Request::Peak(seconds));
        }
        (chart && seconds % 60 == 0 && seconds <= 240 * 60).then_some(Request::Trend(seconds / 60))
    }

    fn current(&self) -> Option<Request> {
        if self.want_health() {
            Some(Request::Health)
        } else if self.want_cpu() {
            Some(Request::Cpu)
        } else if self.want_memory() {
            Some(Request::Memory)
        } else if self.want_disks() {
            Some(Request::Disks(self.drives.clone()))
        } else {
            None
        }
    }

    fn want_health(&self) -> bool {
        let health = self.has(&["current health", "overall health"])
            && self.has(&["summary", "summarize", "how is"]);
        let whole_machine = self.text.starts_with("take a reading of ")
            && self.has(&[
                "the whole machine",
                "the whole computer",
                "the whole system",
            ]);
        let refresh =
            self.text.starts_with("refresh ") && self.has(&["overall numbers", "overall readings"]);
        (health || whole_machine || refresh)
            && !self.has(&["why ", " and ", " or ", "yesterday", "history", "database"])
    }

    fn want_cpu(&self) -> bool {
        self.cpu
            && !self.memory
            && self.has(&[
                "system-wide",
                "whole system",
                "overall",
                "total cpu",
                "system cpu",
            ])
            && self.has(&["current", "right now", "at the moment", "in use"])
            && self.has(&["utilization", "usage", "use", "load", "percent"])
            && !self.has(&[
                " and ",
                " or ",
                // One program's.
                " of ",
                " by ",
                " for ",
                ".exe",
                "why ",
                " temperature",
                "history",
                "last ",
                "peak",
                "during",
                "yesterday",
            ])
    }

    fn want_memory(&self) -> bool {
        self.memory
            && self.text.contains("installed")
            && self.has(&["in use", "currently used", "being used"])
            && self.text.starts_with("how much")
            && !self.has(&["cpu", "gpu", "swap", "disk", "process", "history", " by "])
    }

    fn want_disks(&self) -> bool {
        !self.drives.is_empty()
            && !self.memory
            && !self.cpu
            && self.has(&["current", "right now"])
            && self.has(&["activity", "throughput", "read and write"])
            && !self.has(&[
                "free space",
                "capacity",
                "history",
                "temperature",
                " and why",
                "gpu",
                "network",
            ])
    }
}

/// Present a bounded set of collected readings without making any new claims about them.
pub(super) fn recorded_reply(readings: &[Reading]) -> String {
    if readings.is_empty() {
        return String::new();
    }
    let mut names = BTreeSet::new();
    let mut sections = vec![tr("Readings collected for this question").to_owned()];
    for reading in readings
        .iter()
        .rev()
        .filter(|read| names.insert(&read.tool))
        .take(4)
    {
        let Ok(value) = serde_json::from_str::<Value>(&reading.result) else {
            continue;
        };
        let section = match reading.tool.as_str() {
            SNAPSHOT => health(&value),
            HARDWARE => [
                stamp(&value["timestamp_utc"]),
                row(
                    tr("Installed memory"),
                    &number(&value["memory"]["installed_gib"], " GiB"),
                ),
            ]
            .join("\n"),
            DESKTOP_CONTEXT => selection(&value, value["show_in_processes"] == true),
            HISTORY if value["peak_sample"].is_object() => peak(&value),
            TRENDS => trend(&value),
            "get_resource_trend_summary" => list(&value["metrics"])
                .take(4)
                .map(trend)
                .collect::<Vec<_>>()
                .join("\n"),
            "get_history_sample" | INVESTIGATION_PEAK => at_peak(&AtPeak::Sample, &value),
            COMPARE if value["metric"] == "cpu_percent" => windows(&value),
            "get_recorder_status" => [
                stamp(&value["timestamp_utc"]),
                row(
                    tr("Newest detailed sample"),
                    &time(&value["newest_detail_utc"]),
                ),
                row(tr("First recorded trend"), &time(&value["first_trend_utc"])),
                row(tr("Last recorded trend"), &time(&value["last_trend_utc"])),
            ]
            .join("\n"),
            _ if value["timestamp_utc"].is_string() => stamp(&value["timestamp_utc"]),
            _ => continue,
        };
        sections.push(section);
    }
    sections.join("\n\n")
}

fn trend(value: &Value) -> String {
    let metric = value["metric"].as_str();
    let percent = metric.is_some_and(|label| label.ends_with("_percent"));
    let unit = if percent { "%" } else { "" };
    [
        range(&value["from_utc"], &value["to_utc"]),
        row(tr("Average"), &number(&value["average"], unit)),
        row(tr("Peak utilization"), &number(&value["peak"], unit)),
        row(tr("Coverage"), &number(&value["coverage_percent"], "%")),
    ]
    .join("\n")
}

pub(super) fn duration(words: &str) -> Option<u32> {
    let mut words = words.split_whitespace();
    let first = words.next()?;
    let (amount, unit) = match first {
        "one" => (1, words.next()?),
        "two" => (2, words.next()?),
        "five" => (5, words.next()?),
        "ten" => (10, words.next()?),
        _ => first
            .parse::<u32>()
            .ok()
            .map_or((1, first), |n| (n, words.next().unwrap_or(""))),
    };
    let seconds = amount.checked_mul(match unit.trim_end_matches('s') {
        "second" => 1,
        "minute" => 60,
        "hour" => 3600,
        _ => return None,
    })?;
    (seconds > 0).then_some(seconds)
}

fn last_window(question: &str) -> Option<u32> {
    ["last ", "past "].into_iter().find_map(|window| {
        question
            .split_once(window)
            .and_then(|(_, words)| duration(words))
    })
}

fn disks(question: &str) -> Vec<String> {
    let mut drives = Vec::new();
    for word in question.split_whitespace() {
        let token = word.trim_matches(|c| matches!(c, '(' | ')' | ',' | ';' | '\'' | '"'));
        if token.len() == 2 && token.as_bytes()[0].is_ascii_alphabetic() && token.ends_with(':') {
            let drive = token.to_ascii_uppercase();
            if !drives.contains(&drive) {
                drives.push(drive);
                if drives.len() > 4 {
                    return Vec::new();
                }
            }
        }
    }
    drives
}

fn program_name(question: &str) -> Option<String> {
    question
        .split_whitespace()
        .map(|word| word.trim_matches(|c| matches!(c, '\'' | '"' | '?' | ',' | '.' | ')' | '(')))
        .find(|word| word.to_ascii_lowercase().ends_with(".exe"))
        .map(str::to_owned)
}

fn scalar(value: &Value) -> String {
    value
        .as_number()
        .map_or_else(|| tr("Unavailable").into(), ToString::to_string)
}

fn number(value: &Value, unit: &str) -> String {
    value
        .as_number()
        .map_or_else(|| tr("Unavailable").into(), |n| format!("{n}{unit}"))
}

fn time(value: &Value) -> String {
    value
        .as_str()
        .and_then(format::with_offset)
        .unwrap_or_else(|| tr("Unavailable").into())
}

fn stamp(at: &Value) -> String {
    tf!("Recorded at {when}", when = time(at))
}

fn range(from: &Value, to: &Value) -> String {
    tf!(
        "Recorded from {from} to {to}",
        from = time(from),
        to = time(to)
    )
}

fn row(label: &str, value: &str) -> String {
    format!("{label} · {value}")
}

fn text(value: &Value) -> &str {
    value
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| tr("Unavailable"))
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn disk_label(value: &Value) -> &str {
    value["name"]
        .as_str()
        .or_else(|| value["id"].as_str())
        .unwrap_or_else(|| tr("Disk"))
}

fn disk_line(name: &str, disk: &Value) -> String {
    format!(
        "{name} · {} · {} · {} · {}",
        row(tr("Active time"), &number(&disk["active_percent"], "%")),
        row(tr("Read"), &number(&disk["read_bytes_per_second"], " B/s")),
        row(
            tr("Write"),
            &number(&disk["write_bytes_per_second"], " B/s")
        ),
        row(
            tr("Total"),
            &number(&disk["combined_bytes_per_second"], " B/s")
        ),
    )
}

fn drive_lines(snapshot: &Value, names: &[String]) -> String {
    names
        .iter()
        .map(|name| {
            let matches = |name_or_id: &str| {
                let name_or_id = name_or_id.to_ascii_uppercase();
                name_or_id == *name
                    || name_or_id.starts_with(&format!("{name}\\"))
                    || name_or_id.ends_with(&format!("({name})"))
            };
            let mut found = list(&snapshot["disks"]).filter(|disk| {
                [disk["name"].as_str(), disk["id"].as_str()]
                    .into_iter()
                    .flatten()
                    .any(matches)
            });
            let disk = found.next().filter(|_| found.next().is_none());
            disk_line(name, disk.unwrap_or(&Value::Null))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn memory_line(value: &Value) -> String {
    format!(
        "{} · {}",
        number(&value["used_percent"], "%"),
        number(&value["used_gib"], " GiB")
    )
}

fn health(snapshot: &Value) -> String {
    let cpu = &snapshot["cpu"];
    let memory = &snapshot["memory"];
    let cpu = format!(
        "{} · {}",
        number(&cpu["percent"], "%"),
        number(&cpu["temperature_celsius"], " °C")
    );
    let pressure = if memory["pressure_percent"].is_number() {
        number(&memory["pressure_percent"], "%")
    } else {
        text(&memory["pressure_level"]).to_owned()
    };
    let mut lines = vec![
        stamp(&snapshot["timestamp_utc"]),
        row(tr("CPU"), &cpu),
        row(tr("Memory"), &memory_line(memory)),
        row(tr("Memory pressure"), &pressure),
    ];
    for disk in list(&snapshot["disks"]) {
        let health = &disk["health"];
        let health = if health.is_object() {
            format!(
                "{} · {}",
                row(tr("Life used"), &number(&health["life_used_percent"], "%")),
                row(tr("Spare blocks"), &number(&health["spare_percent"], "%"))
            )
        } else {
            row(tr("Health"), tr("Unavailable"))
        };
        lines.push(format!(
            "{} · {}",
            disk_line(disk_label(disk), disk),
            health,
        ));
    }
    lines.extend(devices(snapshot, true));
    lines.join("\n")
}

fn devices(sample: &Value, temperatures: bool) -> Vec<String> {
    let mut lines = Vec::new();
    for gpu in list(&sample["gpus"]) {
        let mut reading = row(text(&gpu["name"]), &number(&gpu["percent"], "%"));
        if temperatures {
            reading.push_str(&format!(
                " · {}",
                number(&gpu["temperature_celsius"], " °C")
            ));
        }
        lines.push(reading);
    }
    if sample["gpus"].as_array().is_none_or(Vec::is_empty) {
        lines.push(row(tr("GPU"), tr("Unavailable")));
    }
    for network in list(&sample["networks"]) {
        lines.push(format!(
            "{} · {} · {}",
            text(&network["name"]),
            row(
                tr("Received"),
                &number(&network["receive_bytes_per_second"], " B/s")
            ),
            row(
                tr("Sent"),
                &number(&network["send_bytes_per_second"], " B/s")
            ),
        ));
    }
    if sample["networks"].as_array().is_none_or(Vec::is_empty) {
        lines.push(row(tr("Network"), tr("Unavailable")));
    }
    lines
}

fn selection(context: &Value, show: bool) -> String {
    let selection = &context["selection"];
    if selection["kind"] != "process" || !selection["pid"].is_u64() {
        return tr("No individual process is selected.").into();
    }
    let process = format!(
        "{} · PID {}",
        text(&selection["name"]),
        scalar(&selection["pid"])
    );
    if show && context["show_in_processes"] == true {
        format!("{process}\n{}", tr("Show in Processes"))
    } else {
        process
    }
}

fn peak(value: &Value) -> String {
    let sample = &value["peak_sample"];
    let mut lines = vec![
        range(&value["requested_from_utc"], &value["requested_to_utc"]),
        row(tr("Recorded samples"), &scalar(&value["observations"])),
    ];
    if !sample["at_utc"].is_string() {
        lines.push(tr("No exact peak was retained in this conversation.").into());
    } else {
        lines.extend(peak_identity(sample));
        lines.push(range(&value["first_utc"], &value["last_utc"]));
    }
    lines.join("\n")
}

fn peak_identity(sample: &Value) -> Vec<String> {
    let other = sample["metric"]
        .as_str()
        .is_some_and(|metric| metric != "cpu_percent");
    // At the peak of something else, this is only what the processor did then.
    let name = tr(if other { "CPU" } else { "Peak utilization" });
    vec![
        stamp(&sample["at_utc"]),
        row(name, &number(&sample["cpu_percent"], "%")),
        row(tr("Process"), &leader(&sample["cpu_process_leaders"][0])),
    ]
}

fn leader(process: &Value) -> String {
    if process.is_object() {
        format!(
            "{} · PID {} · CPU {}",
            text(&process["name"]),
            scalar(&process["pid"]),
            number(&process["cpu_percent"], "%")
        )
    } else {
        tr("Unavailable").into()
    }
}

fn at_peak(request: &AtPeak, sample: &Value) -> String {
    if !sample["at_utc"].is_string() {
        return tr("No exact peak was retained in this conversation.").into();
    }
    let mut lines = peak_identity(sample);
    match request {
        AtPeak::Sample => {
            lines.push(row(
                tr("Memory"),
                &number(&sample["memory_used_percent"], "%"),
            ));
            if sample["disks"].as_array().is_none_or(Vec::is_empty) {
                lines.push(row(tr("Disk"), tr("Unavailable")));
            }
            for disk in list(&sample["disks"]) {
                lines.push(disk_line(disk_label(disk), disk));
            }
            lines.extend(devices(sample, false));
        }
        AtPeak::Disk(names) => lines.push(drive_lines(sample, names)),
        AtPeak::Process(name) => {
            let process = list(&sample["cpu_process_leaders"]).find(|process| {
                process["name"]
                    .as_str()
                    .is_some_and(|value| value.eq_ignore_ascii_case(name))
            });
            lines.push(process.map_or_else(
                || {
                    tf!(
                        "{name} was not found among the retained CPU leaders.",
                        name = name
                    )
                },
                leader,
            ));
        }
        AtPeak::Cause => lines.push(tr("The recorded readings do not establish the cause.").into()),
        AtPeak::Summary => {
            lines.insert(0, tr("Observed facts").into());
            lines.push(tr("Hypotheses").into());
            lines.push(tr("The recorded readings do not establish the cause.").into());
            lines.push(tr("Unavailable information").into());
            lines.push(tr("Only the busiest measured processes were retained.").into());
        }
        AtPeak::Leader => {}
    }
    lines.join("\n")
}

fn delta(before: &Value, after: &Value, unit: &str) -> String {
    let change = || Some(after.as_f64()? - before.as_f64()?);
    change().map_or_else(
        || tr("Unavailable").into(),
        |change| {
            if change.abs() < 0.0005 {
                format!("0{unit}")
            } else {
                format!("{change:+.3}{unit}")
            }
        },
    )
}

fn windows(value: &Value) -> String {
    let interval = |name: &str, span: &Value| {
        format!(
            "{name} · {} · {} · {}",
            range(&span["from_utc"], &span["to_utc_exclusive"]),
            row(tr("Average"), &number(&span["average"], "%")),
            row(tr("Recorded samples"), &scalar(&span["observations"])),
        )
    };
    let earlier = &value["earlier"];
    let later = &value["later"];
    [
        interval(tr("Earlier"), earlier),
        interval(tr("Later"), later),
        row(
            tr("Change in average CPU"),
            &delta(&earlier["average"], &later["average"], " pp"),
        ),
        tr("Averages use retained samples only.").into(),
    ]
    .join("\n")
}

fn change(previous: &Value, current: &Value) -> String {
    let time = |value: &Value| format::from_utc(value.as_str()?).ok();
    let later = time(&current["timestamp_utc"])
        .zip(time(&previous["at_utc"]))
        .is_some_and(|(now, before)| now > before);
    match previous["kind"].as_str() {
        Some("adjacent_intervals") if previous["metric"] == "cpu_percent" => windows(previous),
        Some("system_snapshot") if later => [
            range(&previous["at_utc"], &current["timestamp_utc"]),
            row(
                tr("CPU"),
                &delta(&previous["cpu_percent"], &current["cpu"]["percent"], " pp"),
            ),
            row(
                tr("Memory in use"),
                &delta(
                    &previous["memory_used_gib"],
                    &current["memory"]["used_gib"],
                    " GiB",
                ),
            ),
        ]
        .join("\n"),
        _ => tr("Which two measurements should I compare?").into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(tool: &str, value: Value) -> Reading {
        Reading {
            tool: tool.into(),
            arguments: "{}".into(),
            result: value.to_string(),
        }
    }

    #[test]
    fn exact_reads_do_not_take_over_ambiguous_or_combined_questions() {
        for prompt in [
            "Why is my current system-wide CPU high?",
            "Show the last hour of CPU usage and explain application crashes",
            "Read drive C: throughput right now and why is it slow?",
            "Show a chart of CPU temperature for the last 30 minutes",
            "What was the highest CPU temperature peak in the last 10 minutes?",
            "Compare the last 5 minutes of memory use with the previous 5 minutes",
            "What is the total CPU usage of Chrome right now?",
            "How much of my installed RAM is being used by Chrome?",
        ] {
            assert!(Request::from_text(prompt).is_none(), "{prompt}");
        }
        let peak =
            Request::from_text("What was my highest CPU peak in the last five minutes?").unwrap();
        assert_eq!(
            peak.reads(&Evidence::default()),
            vec![(
                HISTORY,
                json!({"seconds":300,"metric":"cpu","overview":true})
            )]
        );
        let sample =
            Request::from_text("Show me the historical sample associated with that peak.").unwrap();
        assert_eq!(
            sample.reads(&Evidence::default()),
            vec![(INVESTIGATION_PEAK, json!({}))]
        );
    }

    #[test]
    fn only_complete_questions_are_answered_directly() {
        for (question, request) in [
            (
                "Return only JSON with ResourceMon's PID, CPU percent, total and available memory GiB",
                "DesktopJson",
            ),
            (
                "Return only JSON with ResourceMon's PID, CPU percent, total, used and available memory GiB",
                "",
            ),
            ("Show the current overall CPU usage as CSV", ""),
            ("What is the current overall CPU usage?\nBe short", ""),
            (
                "Which process is selected?",
                "Selection { show: false, earlier: false }",
            ),
            ("Which process is selected and why is it slow?", ""),
            (
                "Show that process in Processes.",
                "Selection { show: true, earlier: true }",
            ),
            (
                "Show the selected process in Processes",
                "Selection { show: true, earlier: false }",
            ),
            ("Show that process and its parent in Processes", ""),
            (
                "Summarize the investigation: observed facts, hypotheses, unavailable information",
                "AtPeak(Summary)",
            ),
            ("Summarize the investigation", ""),
            ("Did that prove Chrome was responsible?", "AtPeak(Cause)"),
            (
                "Which process was responsible, and what was its PID?",
                "AtPeak(Leader)",
            ),
            ("Show me the exact sample of that spike", "AtPeak(Sample)"),
            (
                "What was chrome.exe using at that exact timestamp?",
                "AtPeak(Process(\"chrome.exe\"))",
            ),
            (
                "What was drive C: doing in the same sample?",
                "AtPeak(Disk([\"C:\"]))",
            ),
            (
                "What were memory, disk, network and GPU at that peak?",
                "AtPeak(Sample)",
            ),
            ("What were memory and drive C: at that peak?", ""),
            (
                "Why was the CPU at 100% during that spike?",
                "AtPeak(Cause)",
            ),
            ("Why was the CPU busy during that spike?", ""),
            ("What changed since the previous measurement?", "Change"),
            ("What changed since the last measurement and why?", ""),
            (
                "Compare the last 5 minutes with the previous 5 minutes",
                "Windows(300)",
            ),
            (
                "Compare the last 5 minutes with the previous 10 minutes",
                "",
            ),
            ("Compare the last 8 minutes with the previous 8 minutes", ""),
            (
                "What was the highest CPU peak in the last 15 minutes?",
                "Peak(900)",
            ),
            ("What was the highest CPU peak in the last 16 minutes?", ""),
            (
                "What was Chrome's highest CPU peak in the last 10 minutes?",
                "",
            ),
            (
                "Compare the last 5 minutes of Chrome with the previous 5 minutes",
                "",
            ),
            (
                "Compare the last 5 minutes with the previous 5 minutes of Chrome",
                "",
            ),
            (
                "What was the highest CPU temperature peak in the last 5 minutes?",
                "",
            ),
            ("Show a CPU chart for the last 10 minutes", "Peak(600)"),
            ("Draw a CPU chart for the last hour", "Trend(60)"),
            ("Draw a CPU chart for the last 4 hours", "Trend(240)"),
            ("Draw a CPU chart for the last 5 hours", ""),
            ("Draw a CPU chart for the last 901 seconds", ""),
            ("Give me a summary of the current health", "Health"),
            ("Give me a summary of the current health and history", ""),
            ("Take a reading of the whole machine", "Health"),
            ("Refresh the overall numbers", "Health"),
            ("What is the current system-wide CPU usage?", "Cpu"),
            ("What was the peak system-wide CPU usage right now?", ""),
            ("How much of the installed memory is in use?", "Memory"),
            ("How much of the installed memory is in use by swap?", ""),
            ("What is the current activity of D: ?", "Disks([\"D:\"])"),
            ("What is the current activity and capacity of D: ?", ""),
        ] {
            let found = Request::from_text(question);
            let found = found.map_or(String::new(), |found| format!("{found:?}"));
            assert_eq!(found, request, "{question}");
        }
    }

    #[test]
    fn a_request_reads_only_what_its_reply_needs() {
        let reads = |request: Request| request.reads(&Evidence::default());
        let snapshot = || (SNAPSHOT, json!({}));
        assert_eq!(reads(Request::Cpu), [snapshot()]);
        assert_eq!(reads(Request::Memory), [(HARDWARE, json!({})), snapshot()]);
        assert_eq!(
            reads(Request::DesktopJson),
            [snapshot(), (DESKTOP_CONTEXT, json!({}))]
        );
        let show = Request::Selection {
            show: true,
            earlier: true,
        };
        assert!(show.uses_earlier_selection() && !show.asks_for_selection());
        assert_eq!(
            reads(show),
            [(DESKTOP_CONTEXT, json!({"show_in_processes":true}))]
        );
        assert_eq!(
            reads(Request::Trend(60)),
            [(TRENDS, json!({"minutes":60,"metric":"cpu","limit":60}))]
        );
        assert_eq!(
            reads(Request::Windows(300)),
            [(COMPARE, json!({"seconds":300,"metric":"cpu"}))]
        );
        // Without a snapshot from before there is nothing to compare a new one with.
        assert_eq!(reads(Request::Change), [(PREVIOUS_MEASUREMENT, json!({}))]);
    }

    const AT: &str = "2026-12-30T20:32:00Z";

    #[test]
    fn replies_tell_each_reading_with_its_unit() {
        let snapshot = json!({"timestamp_utc":AT,"cpu":{"percent":12.5},"memory":{"used_gib":9.5}});
        let cpu = Request::Cpu.reply(&[reading(SNAPSHOT, snapshot.clone())]);
        assert_eq!(cpu, format!("{}\nCPU · 12.5%", stamp(&json!(AT))));
        let hardware = reading(HARDWARE, json!({"memory":{"installed_gib":32}}));
        let memory = Request::Memory.reply(&[hardware, reading(SNAPSHOT, snapshot)]);
        assert!(memory.ends_with("Installed memory · 32 GiB\nMemory in use · 9.5 GiB"));
        let trend = json!({"metric":"cpu_percent","average":4});
        let trend = Request::Trend(60).reply(&[reading(TRENDS, trend)]);
        assert!(trend.contains("Average · 4%"), "{trend}");

        let select = |show, selection: Value| {
            let context = json!({"show_in_processes":true,"selection":selection});
            let request = Request::Selection {
                show,
                earlier: false,
            };
            request.reply(&[reading(DESKTOP_CONTEXT, context)])
        };
        let process = json!({"kind":"process","name":"a.exe","pid":7});
        assert_eq!(select(false, process.clone()), "a.exe · PID 7");
        assert_eq!(select(true, process), "a.exe · PID 7\nShow in Processes");
        assert_eq!(
            select(true, json!({"kind":"program_group","name":"a.exe"})),
            "No individual process is selected."
        );
    }

    #[test]
    fn a_peak_is_told_without_guessing_its_cause() {
        let sample = json!({
            "at_utc":AT, "metric":"cpu_percent", "cpu_percent":97, "memory_used_percent":40,
            "cpu_process_leaders":[
                {"name":"busy.exe","pid":7,"cpu_percent":80},
                {"name":"other.exe","pid":8,"cpu_percent":5}
            ],
            "disks":[{"name":"Main (C:)","active_percent":3}],
            "gpus":[{"name":"Arc","percent":0}],
            "networks":[{"name":"Wi-Fi","receive_bytes_per_second":10}]
        });
        let of = |request, sample: &Value| {
            Request::AtPeak(request).reply(&[reading(INVESTIGATION_PEAK, sample.clone())])
        };
        let leader = of(AtPeak::Leader, &sample);
        assert!(
            leader.ends_with("Peak utilization · 97%\nProcess · busy.exe · PID 7 · CPU 80%"),
            "{leader}"
        );
        let all = of(AtPeak::Sample, &sample);
        for line in [
            "Memory · 40%",
            "Main (C:) · Active time · 3%",
            "Arc · 0%",
            "Wi-Fi · Received · 10 B/s · Sent · Unavailable",
        ] {
            assert!(all.contains(line), "{line}: {all}");
        }
        let nothing = of(AtPeak::Sample, &json!({"at_utc":AT}));
        assert!(
            nothing.ends_with("Disk · Unavailable\nGPU · Unavailable\nNetwork · Unavailable"),
            "{nothing}"
        );
        let disk = of(AtPeak::Disk(vec!["C:".into()]), &sample);
        assert!(disk.contains("\nC: · Active time · 3%"), "{disk}");
        let other = of(AtPeak::Process("OTHER.EXE".into()), &sample);
        assert!(other.ends_with("\nother.exe · PID 8 · CPU 5%"), "{other}");
        let gone = of(AtPeak::Process("gone.exe".into()), &sample);
        assert!(gone.ends_with("\ngone.exe was not found among the retained CPU leaders."));
        let unknown = "The recorded readings do not establish the cause.";
        assert!(of(AtPeak::Cause, &sample).ends_with(unknown));
        let summary = of(AtPeak::Summary, &sample);
        assert!(summary.starts_with("Observed facts\n") && summary.contains(unknown));
        assert_eq!(
            of(AtPeak::Leader, &json!({})),
            "No exact peak was retained in this conversation."
        );
    }

    #[test]
    fn the_newest_readings_are_kept_when_the_model_gives_no_answer() {
        assert_eq!(recorded_reply(&[]), "");
        let hardware = |gib| reading(HARDWARE, json!({"memory":{"installed_gib":gib}}));
        let trend = json!({"metric":"cpu_percent","average":4});
        let text = recorded_reply(&[
            reading("get_startup_apps", json!({"timestamp_utc":AT})),
            hardware(16),
            reading(
                "get_resource_trend_summary",
                json!({"metrics":[trend.clone(), trend]}),
            ),
            reading("broken", json!("no reading")),
            reading(
                DESKTOP_CONTEXT,
                json!({"selection":{"kind":"process","name":"a.exe","pid":7}}),
            ),
            hardware(32),
        ]);
        let sections: Vec<&str> = text.split("\n\n").collect();
        assert_eq!(sections[0], "Readings collected for this question");
        assert!(sections[1].ends_with("Installed memory · 32 GiB"));
        assert_eq!(sections[2], "a.exe · PID 7");
        assert_eq!(sections[3].matches("Average · 4%").count(), 2);
        assert_eq!(
            sections.len(),
            4,
            "four tools at most, and one said nothing: {text}"
        );

        let text = recorded_reply(&[
            reading("get_startup_apps", json!({"timestamp_utc":AT})),
            reading("get_recorder_status", json!({"newest_detail_utc":AT})),
            reading(TRENDS, json!({"metric":"cpu_percent","average":6})),
            reading("get_history_sample", json!({"at_utc":AT,"cpu_percent":97})),
        ]);
        assert!(text.contains("Peak utilization · 97%") && text.contains("Average · 6%"));
        let newest = format!("Newest detailed sample · {}", time(&json!(AT)));
        assert!(text.contains(&newest) && text.contains("First recorded trend · Unavailable"));
        assert!(
            text.ends_with(&format!("\n\n{}", stamp(&json!(AT)))),
            "{text}"
        );
    }

    #[test]
    fn desktop_json_uses_the_app_pid_and_keeps_missing_values_distinct_from_zero() {
        let request = Request::from_text("Return only JSON with ResourceMon's PID, system CPU percent, total and available physical memory GiB").unwrap();
        let reply = request.reply(&[
            reading(
                SNAPSHOT,
                json!({"cpu":{"percent":0},"memory":{"total_gib":31.5,"available_gib":null}}),
            ),
            reading(
                DESKTOP_CONTEXT,
                json!({"resourcemon_desktop_pid":123,"selection":{"pid":456}}),
            ),
        ]);
        assert_eq!(
            serde_json::from_str::<Value>(&reply).unwrap(),
            json!({"pid":123,"cpu_percent":0,"total_gib":31.5,"available_gib":null})
        );
    }

    #[test]
    fn readings_of_something_else_are_not_called_processor_use() {
        let at = "2026-12-30T20:32:00Z";
        let text = recorded_reply(&[
            reading(
                COMPARE,
                json!({"metric":"network_receive","timestamp_utc":at,"earlier":{"average":5},"later":{"average":9}}),
            ),
            reading(
                HISTORY,
                json!({"peak_sample":{"metric":"memory_percent","at_utc":at,"cpu_percent":4}}),
            ),
        ]);
        assert!(!text.contains("Change in average CPU"), "{text}");
        assert!(!text.contains("Peak utilization"), "{text}");
        assert!(text.contains("CPU · 4%"), "{text}");
    }

    #[test]
    fn named_disk_values_distinguish_idle_from_unavailable() {
        let request =
            Request::from_text("Compare current activity and throughput for C: and D:.").unwrap();
        let reply = request.reply(&[reading(
            SNAPSHOT,
            json!({"disks":[
                {"name":"Main (C:)","active_percent":0,"read_bytes_per_second":0,
                 "write_bytes_per_second":0,"combined_bytes_per_second":0},
                {"name":"Data (D:)","active_percent":null}
            ]}),
        )]);
        assert!(reply.contains("C: · Active time · 0%"));
        assert!(reply.contains("D: · Active time · Unavailable"));
    }

    #[test]
    fn comparisons_use_only_compatible_measurements() {
        let now = reading(
            SNAPSHOT,
            json!({"timestamp_utc":"2026-12-30T20:00:05.200Z", "cpu":{"percent":15}, "memory":{"used_gib":4}}),
        );
        let before = reading(
            PREVIOUS_MEASUREMENT,
            json!({"kind":"system_snapshot", "at_utc":"2026-12-30T20:00:00.100Z", "cpu_percent":20, "memory_used_gib":4}),
        );
        let peak = reading(
            PREVIOUS_MEASUREMENT,
            json!({"kind":"recent_peak", "at_utc":"2026-12-30T20:00:00.100Z", "cpu_percent":50}),
        );
        assert!(
            Request::Change
                .reply(&[before, now.clone()])
                .contains("CPU · -5.000 pp\nMemory in use · 0 GiB")
        );
        assert_eq!(
            Request::Change.reply(&[peak, now]),
            "Which two measurements should I compare?"
        );
    }
}
