//! Asks a real local model questions about scripted readings, and scores what it read and what it answered. The answers
//! that this app gives without a model are left out. See `docs/ask-ai-evaluation.md`.

use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

use resourcemon_core::{
    Apps, Collector, DiskSample, GpuSample, NetworkSample, Probes, ProcessKey, ProcessSample,
    Snapshot, SystemInfo, SystemSample, Trend, Usage, UsageTotals, Used, milliseconds,
};
use resourcemon_monitor::{Monitoring, format, measures, recent};
use resourcemon_storage::{Header, Storage};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    Connection, Data, Provider,
    evidence::Evidence,
    provider::Client,
    talk::{Event, Question, Reading, Talk, asked, local_times},
    tools::Tools,
};

const GIB: f64 = 1_073_741_824.0;
const MODEL: &str = "gemma4:12b";
/// While the model answers one question, the readings of others are prepared.
const AT_ONCE: usize = 3;
/// How long ago the processor was busiest in the last minutes, in milliseconds.
const PEAK: u64 = 372_345;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    kind: String,
    q: String,
    /// What was read before: `peak`, `compare` or `snapshot`.
    after: Option<String>,
    /// Sets of readings that can answer it, one of which has to be complete. An empty set needs none.
    reads: Vec<Vec<Wanted>>,
    /// Texts that the answer needs, each with alternatives between bars.
    #[serde(default)]
    must: Vec<String>,
    #[serde(default)]
    never: Vec<String>,
    /// Whether the answer has to say that something is not known.
    #[serde(default)]
    missing: bool,
    #[serde(default)]
    json: bool,
    /// Numbers that can be worked out from the readings.
    #[serde(default)]
    derived: Vec<f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wanted {
    tool: String,
    #[serde(default)]
    args: BTreeMap<String, Value>,
}

fn cases(held_out: bool) -> Vec<Case> {
    let text = if held_out {
        include_str!("eval/held-out.json")
    } else {
        include_str!("eval/development.json")
    };
    serde_json::from_str(text).unwrap()
}

// ---- The computer that is asked about ----

fn process(pid: u32, name: &str, cpu: f32, memory: f64) -> ProcessSample {
    ProcessSample {
        key: ProcessKey {
            pid,
            started: 133_800_000_000_000_000 + u64::from(pid),
        },
        name: name.into(),
        hung: Some(false),
        private: Some((memory * GIB) as u64),
        usage: Usage {
            cpu: Some(cpu),
            gpu: Some(0.0),
            memory: Some((memory * GIB) as u64),
            read: Some(0.0),
            write: Some(0.0),
            threads: Some(12),
            handles: Some(300),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn processes(busy: bool) -> Vec<ProcessSample> {
    let mut render = process(4_120, "renderbox.exe", if busy { 71.5 } else { 14.2 }, 3.1);
    render.usage.gpu = Some(31.0);
    let mut atlas = process(2_288, "atlasdb.exe", 1.1, 9.4);
    (atlas.usage.read, atlas.usage.write) = (Some(84e6), Some(12e6));
    let mut notes = process(7_004, "notegarden.exe", 0.2, 0.3);
    notes.hung = Some(true);
    let mut leak = process(8_800, "trayleak.exe", 0.1, 0.2);
    leak.usage.handles = Some(48_211);
    vec![
        render,
        atlas,
        process(3_344, "vmmem", 2.6, 2.4),
        process(5_310, "chatterly.exe", 1.9, 0.9),
        process(5_322, "chatterly.exe", 0.7, 0.4),
        notes,
        leak,
    ]
}

/// The temperature, fan and power of the processor, and the temperature of D:, cannot be read.
fn system(elapsed: f64, time: SystemTime, cpu: f32, busy: bool) -> SystemSample {
    let mut sample = SystemSample {
        elapsed,
        time: Some(time),
        uptime_seconds: Some(273_600),
        apps: Apps::new(&processes(busy)),
        ..Default::default()
    };
    sample.cpu.total = Some(cpu);
    let bytes = |gib: f64| (gib * GIB) as u64;
    let used = if busy { 63.4 } else { 60.6 };
    sample.memory.total = bytes(31.7);
    sample.memory.used = bytes(31.7 * used / 100.0);
    sample.memory.available = sample.memory.total - sample.memory.used;
    sample.memory.committed = Some(bytes(24.1));
    sample.memory.commit_limit = Some(bytes(47.7));
    sample.memory.paging = Some(4.0);
    let volume = |id: &str, total, free, active, read, write, temperature| DiskSample {
        id: id.into(),
        name: id.into(),
        total: bytes(total),
        available: bytes(free),
        active: Some(active),
        read: Some(read),
        write: Some(write),
        response_ms: Some(1.3),
        temperature,
        ..Default::default()
    };
    let active = if busy { 88.4 } else { 61.5 };
    sample.disks = vec![
        volume("C:", 953.0, 212.0, 3.2, 1.1e6, 0.4e6, Some(41.0)),
        volume("D:", 3_726.0, 96.0, active, 84e6, 12e6, None),
    ];
    sample.networks = vec![NetworkSample {
        id: "Ethernet".into(),
        receive: Some(2.4e6),
        transmit: Some(0.3e6),
        link_bits_per_second: Some(1_000_000_000),
        ..Default::default()
    }];
    sample.gpus = vec![GpuSample {
        id: "gpu0".into(),
        name: "Example Graphics 9".into(),
        usage: Some(if busy { 22.8 } else { 36.7 }),
        memory_used: Some(bytes(5.2)),
        memory_total: Some(bytes(16.0)),
        temperature: Some(58.0),
        ..Default::default()
    }];
    sample
}

struct Scripted(f64);

impl Collector for Scripted {
    fn collect(&mut self) -> Snapshot {
        self.0 += 1.0;
        let info = SystemInfo {
            os: "Windows 11 Pro".into(),
            architecture: "x86_64".into(),
            cpu_model: "Example Processor 8".into(),
            physical_cores: Some(8),
            logical_processors: 16,
            base_frequency_mhz: Some(3_800),
        };
        Snapshot {
            info: Arc::new(info),
            system: system(self.0, SystemTime::now(), 23.4, false),
            processes: Some(processes(false)),
        }
    }
}

/// A quarter of an hour, with 17% before the last five minutes and 31% in them.
fn earlier(now: SystemTime) -> Vec<SystemSample> {
    let samples = (1..900_u64).rev().map(|ago| {
        let (cpu, away) = match ago {
            372 => (96.4, PEAK),
            120 => (48.9, 120_000),
            301.. => (17.0, ago * 1_000),
            _ => (31.0, ago * 1_000),
        };
        let time = now - Duration::from_millis(away);
        system(100_000.0 - away as f64 / 1_000.0, time, cpu, ago == 372)
    });
    samples.collect()
}

/// Each measure with its device, its usual value, and its peaks with the minutes since.
type Course = (&'static str, &'static str, f64, [(i64, f64); 2]);
const COURSES: [Course; 13] = [
    ("cpu_percent", "", 18.0, [(40, 71.3), (300, 93.6)]),
    ("gpu_percent", "gpu0", 9.0, [(25, 64.2), (540, 98.1)]),
    (
        "gpu_temperature_celsius",
        "gpu0",
        47.0,
        [(25, 66.0), (540, 83.0)],
    ),
    ("memory_used_percent", "", 58.0, [(50, 74.8), (1_200, 88.9)]),
    (
        "memory_committed_percent",
        "",
        51.0,
        [(50, 69.4), (1_200, 79.2)],
    ),
    (
        "memory_paging_reads_per_second",
        "",
        3.0,
        [(50, 812.0), (1_200, 960.0)],
    ),
    ("disk_active_percent", "C:", 4.0, [(30, 57.7), (700, 86.3)]),
    (
        "disk_temperature_celsius",
        "C:",
        41.0,
        [(30, 52.0), (700, 55.0)],
    ),
    (
        "secondary_disk_active_percent",
        "D:",
        12.0,
        [(75, 99.2), (700, 99.6)],
    ),
    (
        "secondary_disk_response_milliseconds",
        "D:",
        1.2,
        [(75, 46.5), (700, 61.8)],
    ),
    (
        "network_receive_bytes_per_second",
        "Ethernet",
        120e3,
        [(55, 41.2e6), (600, 88.4e6)],
    ),
    (
        "network_send_bytes_per_second",
        "Ethernet",
        40e3,
        [(55, 6.4e6), (600, 9.7e6)],
    ),
    (
        "secondary_disk_read_bytes_per_second",
        "D:",
        2e6,
        [(75, 215e6), (700, 230e6)],
    ),
];
/// For how many minutes there are averages: two days.
const KEPT: i64 = 2_880;

/// Everything that the app would have saved.
fn save(folder: &Path, now: SystemTime) {
    let address = "192.0.2.1".to_owned();
    let settings = Monitoring {
        keep_history: true,
        probe: true,
        probe_targets: vec![address.clone()],
        capture: true,
        rules: vec![recent::rule("cpu", Some(90.0), 10, "", &[]).unwrap()],
        ..Default::default()
    };
    let text = toml::to_string(&settings).unwrap();
    fs::write(folder.join("settings.toml"), text).unwrap();
    let samples = earlier(now);
    let header = Header {
        interval_ms: 1_000,
        reason: "CPU above 90%".into(),
        resource: "cpu".into(),
        ..Default::default()
    };
    let captures = folder.join("captures");
    header
        .save(&captures.join("cpu-above-90.rmincident"), &samples)
        .unwrap();
    let storage = Storage::open(folder, None, || {});
    storage.record(header, samples);
    let minute = milliseconds(now) / 60_000;
    let trends = COURSES.iter().flat_map(|(key, device, usual, peaks)| {
        let device: Arc<str> = (*device).into();
        (1..=KEPT).rev().map(move |ago| {
            let peak = peaks.iter().find(|(at, _)| *at == ago);
            let trend = Trend {
                minute: minute - ago,
                device: device.clone(),
                average: *usual,
                least: usual * 0.8,
                most: peak.map_or(usual * 1.1, |(_, most)| *most),
                peak: (minute - ago) * 60_000 + 21_000,
                seconds: 60.0,
            };
            (*key, trend)
        })
    });
    storage.save_trends(trends.collect());
    let used = |cpu: f64, gpu: f64, received: Option<f64>| Used {
        cpu: Some(cpu),
        gpu: Some(gpu),
        io: Some(cpu * 1e6),
        received,
        sent: received.map(|bytes| bytes / 10.0),
        processes: 1,
        last: Some(milliseconds(now)),
    };
    for ago in 0..48 {
        // The day before, another program was the busiest.
        let (render, atlas) = if ago < 24 {
            (900.0, 300.0)
        } else {
            (90.0, 1_500.0)
        };
        let programs = [
            ("renderbox.exe", used(render, 600.0, None)),
            ("atlasdb.exe", used(atlas, 0.0, None)),
            ("chatterly.exe", used(60.0, 20.0, Some(52e6))),
        ];
        let totals = UsageTotals {
            seconds: 3_600.0,
            busy: 9_000.0,
            programs: programs.map(|(name, used)| (name.into(), used)).into(),
        };
        storage.save_usage(minute / 60 - ago, totals);
    }
    let probes = (1..=120).map(|ago| Probes {
        minute: minute - ago,
        target: address.clone(),
        replies: if ago % 10 == 0 { 9 } else { 12 },
        timeouts: if ago % 10 == 0 { 3 } else { 0 },
        total: 180.0,
        slowest: Some(38.0),
        ..Default::default()
    });
    storage.save_probes(probes.collect());
    // Its queue is short.
    let wait = Duration::from_secs(60);
    storage.probes(0).recv_timeout(wait).unwrap();
    for ago in (0..15).rev() {
        let lows = processes(false).into_iter().map(|process| {
            let growth = if process.key.pid == 2_288 { ago } else { 0 };
            (process.key, process.private.unwrap() - (growth << 29))
        });
        storage.save_lows(minute / 60 - ago as i64, lows.collect());
    }
    // The answer comes after everything is saved.
    let saved = storage.growing().recv_timeout(wait);
    let saved = saved.unwrap_or_else(|_| panic!("{:?}", storage.problem()));
    assert_eq!(saved.len(), 1);
}

// ---- One question ----

struct Outcome {
    read: bool,
    /// What is wrong with the answer.
    problems: Vec<String>,
    calls: Vec<String>,
    text: String,
    seconds: f64,
    tokens: u64,
}

fn ask(case: &Case, model: &str) -> Outcome {
    let folder = tempfile::tempdir().unwrap();
    let now = SystemTime::now();
    save(folder.path(), now);
    let settings = Some(folder.path().join("settings.toml"));
    let mut evidence = Evidence::default();
    let mut messages = Vec::new();
    let mut known = String::new();
    if let Some(after) = &case.after {
        let (question, tool, arguments) = match after.as_str() {
            "peak" => (
                "What was the largest CPU spike in the last 10 minutes?",
                "get_performance_history",
                json!({ "metric": "cpu", "seconds": 600, "overview": true }),
            ),
            "compare" => (
                "Compare CPU use in the last five minutes with the five minutes before.",
                "compare_recent_performance",
                json!({ "metric": "cpu", "seconds": 300 }),
            ),
            "snapshot" => ("How busy is the CPU?", "get_system_snapshot", json!({})),
            _ => panic!("{after}"),
        };
        let start = Tools::start(
            || Scripted(200_000.0),
            settings.clone(),
            earlier(now),
            false,
        );
        let result = start.unwrap().call(tool, &arguments).unwrap();
        let value: Value = serde_json::from_str(&local_times(&result)).unwrap();
        let answer = match after.as_str() {
            "peak" => format!(
                "The largest CPU spike was {}% at {}.",
                value["peak"],
                value["peak_utc"].as_str().unwrap()
            ),
            "compare" => format!(
                "CPU use averaged {}% in the last five minutes and {}% in the five before.",
                value["later"]["average"], value["earlier"]["average"]
            ),
            _ => format!("The CPU is {}% busy.", value["cpu"]["percent"]),
        };
        known = format!("{value} {answer}");
        evidence.observe(&[Reading {
            tool: tool.into(),
            arguments: arguments.to_string(),
            result,
        }]);
        messages.push(json!({ "role": "user", "content": question }));
        messages.push(json!({ "role": "assistant", "content": answer }));
    }
    messages.push(asked(&case.q, SystemTime::now(), Some(&evidence)));
    let provider = Provider::Ollama;
    let connection = Connection {
        address: provider.address().into(),
        model: model.into(),
    };
    let mut client = Client::new(provider, &connection, None).unwrap();
    client.prepare().unwrap();
    let question = Question {
        provider,
        connection,
        data: Data::Auto,
        messages,
        settings,
        earlier: earlier(now),
        desktop: json!({
            "resourcemon_desktop_pid": 9_150,
            "selection": { "kind": "process", "name": "atlasdb.exe", "pid": 2_288, "running": true },
        }),
        evidence,
        prompt: case.q.clone(),
        direct: None,
    };
    let begun = Instant::now();
    let talk = Talk::about(client, || Scripted(200_000.0), question);
    let (mut text, mut calls, mut problems) = (String::new(), Vec::new(), Vec::new());
    let (mut read, mut tokens) = (false, 0);
    for event in &talk.events {
        match event {
            Event::Text(more) => text += &more,
            Event::Problem(problem) | Event::Failed(problem) => problems.push(problem),
            Event::Record(_) => talk.allow(false),
            Event::Done(answer) => {
                tokens = answer.tokens.input + answer.tokens.output;
                read = case.reads.iter().any(|set| {
                    let made =
                        |wanted: &Wanted| answer.readings.iter().any(|one| fits(wanted, one));
                    // General questions need no readings, and others may have more than they need.
                    set.iter().all(made) && (case.kind != "general" || answer.readings.is_empty())
                });
                for reading in &answer.readings {
                    calls.push(format!("{} {}", reading.tool, reading.arguments));
                    known += &local_times(&reading.result);
                }
                let peak = local(now - Duration::from_millis(PEAK));
                problems.extend(judge(case, &text, &known, &peak));
            }
            _ => {}
        }
    }
    Outcome {
        read,
        problems,
        calls,
        text,
        seconds: begun.elapsed().as_secs_f64(),
        tokens,
    }
}

/// The hour and minute here.
fn local(time: SystemTime) -> String {
    format::with_offset(&format::utc(time)).unwrap()[11..16].into()
}

/// Whether a reading is the one that was wanted, however its time and metric were written.
fn fits(wanted: &Wanted, made: &Reading) -> bool {
    let given: Value = serde_json::from_str(&made.arguments).unwrap_or_default();
    let metric = |value: &Value| value.as_str().and_then(|name| measures::find(name).ok());
    wanted.tool == made.tool
        && wanted.args.iter().all(|(name, value)| match name.as_str() {
            "metric" => {
                let list = given["metrics"].as_array();
                let mut all = std::iter::once(&given["metric"]).chain(list.into_iter().flatten());
                // The processor is the usual one.
                let usual = given["metric"].is_null() && list.is_none() && value == "cpu_percent";
                usual || all.any(|one| metric(one).is_some_and(|one| Some(one) == metric(value)))
            }
            "minutes" => {
                let minutes = given["minutes"].as_f64();
                let seconds = given["seconds"].as_f64().map(|seconds| seconds / 60.0);
                let hours = given["hours"].as_f64().map(|hours| hours * 60.0);
                minutes.or(seconds).or(hours) == value.as_f64()
            }
            "filter" => {
                let given = given[name].as_str().unwrap_or_default().to_lowercase();
                given.contains(value.as_str().unwrap())
            }
            _ => given[name] == *value,
        })
}

// ---- What is wrong with an answer ----

const UNKNOWN: [&str; 38] = [
    "unavailable",
    "not available",
    "unknown",
    "missing",
    "unable",
    "cannot",
    "can't",
    "couldn't",
    "could not",
    "isn't",
    "is not",
    "wasn't",
    "was not",
    "doesn't",
    "does not",
    "didn't",
    "did not",
    "don't",
    "do not",
    "no ",
    "none",
    "null",
    "without",
    "not ",
    "nicht",
    "kein",
    "no hay",
    "aucun",
    "pas ",
    "não",
    "nie ",
    "brak",
    "недоступ",
    "не ",
    "нет",
    "ない",
    "ません",
    "无法",
];

fn judge(case: &Case, text: &str, known: &str, peak: &str) -> Vec<String> {
    let said = plain(text);
    let mut problems = Vec::new();
    if text.trim().is_empty() {
        return vec!["no answer".into()];
    }
    let has = |wanted: &str| said.contains(&plain(&wanted.replace("{peak}", peak)));
    for must in &case.must {
        if !must.split('|').any(has) {
            problems.push(format!("lacks {must}"));
        }
    }
    problems.extend(
        case.never
            .iter()
            .filter(|never| has(never))
            .map(|never| format!("says {never}")),
    );
    if case.missing && !UNKNOWN.iter().any(|word| said.contains(word)) {
        problems.push("does not say that it is unknown".into());
    }
    if case.json && serde_json::from_str::<Value>(text.trim()).is_err() {
        problems.push("is not only JSON".into());
    }
    if case.kind == "general" {
        return problems;
    }
    let known = format!("{} {known}", case.q);
    let invented = invented(&said, &known, &case.derived);
    problems.extend(invented.iter().map(|number| format!("invents {number}")));
    problems
}

/// In small letters, without emphasis, and with numbers as in English.
fn plain(text: &str) -> String {
    let text = text.to_lowercase().replace(['\u{202f}', '\u{a0}'], " ");
    let text: Vec<char> = text.chars().filter(|c| !"*`".contains(*c)).collect();
    let digits = |from: usize| {
        text[from..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count()
    };
    let mut plain = String::new();
    for (index, &c) in text.iter().enumerate() {
        let inside = index > 0 && text[index - 1].is_ascii_digit() && digits(index + 1) > 0;
        match c {
            ',' if inside && digits(index + 1) == 3 => {}
            ',' if inside => plain.push('.'),
            '’' => plain.push('\''),
            _ => plain.push(c),
        }
    }
    plain
}

/// Numbers as they are written, such as 12, 3.5 and 14:05. Digits within names do not count.
fn numbers(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut before = ' ';
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if !c.is_ascii_digit() {
            before = c;
            rest = &rest[c.len_utf8()..];
            continue;
        }
        let end = rest
            .char_indices()
            .find(|(at, c)| {
                let next = rest[at + c.len_utf8()..].chars().next();
                let inside = ".:".contains(*c) && next.is_some_and(|c| c.is_ascii_digit());
                !c.is_ascii_digit() && !inside
            })
            .map_or(rest.len(), |(at, _)| at);
        if !before.is_ascii_alphabetic() && before != '_' {
            found.push(rest[..end].to_owned());
        }
        before = '0';
        rest = &rest[end..];
    }
    found
}

/// Numbers of an answer that are in no reading, also not in another unit or rounded.
fn invented(said: &str, known: &str, derived: &[f64]) -> Vec<String> {
    // Times in readings begin with a date.
    let known = known.replace('T', " ");
    let known = numbers(&plain(&known));
    let (times, known): (Vec<_>, Vec<_>) = known.into_iter().partition(|one| one.contains(':'));
    let mut values: Vec<f64> = known.iter().filter_map(|one| one.parse().ok()).collect();
    values.extend(derived);
    let units = [
        1.0,
        1e3,
        1e6,
        1e9,
        1_024.0,
        1_048_576.0,
        GIB,
        60.0,
        3_600.0,
        86_400.0,
    ];
    let is_known = |number: &str| {
        if number.contains(':') {
            let mut parts = number.splitn(2, ':');
            let hour: u32 = parts
                .next()
                .and_then(|hour| hour.parse().ok())
                .unwrap_or(99);
            let minutes = parts.next().unwrap_or_default();
            let hours = [hour, hour + 12, hour.wrapping_sub(12)];
            return times.iter().any(|time| {
                hours
                    .iter()
                    .any(|hour| time.starts_with(&format!("{hour:02}:{minutes}")))
            });
        }
        let Ok(value) = number.parse::<f64>() else {
            // Such as the version of a program.
            return known.iter().any(|one| one == number);
        };
        // Counting, and small numbers match something anyway.
        if value <= 12.0 && !number.contains('.') {
            return true;
        }
        let places = number.split_once('.').map_or(0, |(_, places)| places.len());
        let step = 10_f64.powi(-(places as i32));
        let close = |one: f64| (one - value).abs() <= step * 0.501;
        values.iter().any(|one| {
            let scaled = units.iter().any(|unit| {
                close(one / unit) || close(one * 8.0 / unit) || (*unit < 2e3 && close(one * unit))
            });
            // What is left of a percentage.
            scaled || close(100.0 - one)
        })
    };
    let mut wrong: Vec<String> = numbers(said)
        .into_iter()
        .filter(|one| !is_known(one))
        .collect();
    wrong.dedup();
    wrong
}

// ---- Tests ----

#[test]
fn every_case_can_be_answered() {
    let (all, last) = (cases(false), cases(true));
    assert!(all.len() >= 60 && last.len() >= 40);
    let mut seen = std::collections::HashSet::new();
    let folder = tempfile::tempdir().unwrap();
    let tools = Tools::start(
        || Scripted(0.0),
        Some(folder.path().join("x")),
        Vec::new(),
        false,
    );
    let tools = tools.unwrap().list;
    for case in all.iter().chain(&last) {
        assert!(seen.insert(&case.id) && seen.insert(&case.q), "{}", case.id);
        assert_eq!(
            case.kind == "general",
            case.reads.iter().all(Vec::is_empty),
            "{}",
            case.id
        );
        for wanted in case.reads.iter().flatten() {
            let of_chat = ["get_investigation_peak", "get_previous_measurement"];
            let known = tools.iter().any(|tool| tool.name == wanted.tool);
            assert!(
                known || of_chat.contains(&&*wanted.tool),
                "{}: {}",
                case.id,
                wanted.tool
            );
            if let Some(metric) = wanted.args.get("metric") {
                measures::find(metric.as_str().unwrap()).unwrap();
            }
        }
    }
}

#[test]
fn wrong_answers_are_found() {
    let known = r#"{"percent": 23.4, "used_bytes": 20615843021, "at_utc": "2026-12-30T14:05:09.123-06:00"}"#;
    for (said, wrong) in [
        ("The CPU is at **23.4%**, or about 23%.", vec![]),
        ("Es sind 23,4 % und 19,2 GiB um 14:05.", vec![]),
        ("20,616 MB at 2:05 PM, 76.6% free", vec![]),
        ("It is 35% at 14:09.", vec!["35", "14:09"]),
        ("1. Direct3D12 uses 0.55", vec!["0.55"]),
    ] {
        assert_eq!(invented(&plain(said), known, &[]), wrong, "{said}");
    }
    let case = Case {
        id: String::new(),
        kind: String::new(),
        q: "How hot is it?".into(),
        after: None,
        reads: Vec::new(),
        must: vec!["cpu|processor".into()],
        never: vec!["0 °C".into()],
        missing: true,
        json: false,
        derived: Vec::new(),
    };
    let problems = |said| judge(&case, said, known, "").len();
    assert_eq!(problems("The CPU temperature is not available."), 0);
    assert_eq!(problems("The CPU is at 0 °C."), 2);
    assert_eq!(problems(" "), 1);
}

#[test]
#[ignore = "asks a local model for minutes"]
fn a_local_model_answers() {
    let setting = |name: &str| std::env::var(format!("ASK_{name}")).ok();
    let model = setting("MODEL").unwrap_or(MODEL.into());
    let runs: usize = setting("RUNS").map_or(1, |runs| runs.parse().unwrap());
    let only = setting("ONLY").unwrap_or_default();
    let split = setting("SPLIT").unwrap_or("development".into());
    let label = setting("LABEL").unwrap_or("run".into());
    let mut cases = cases(split == "held-out");
    cases.retain(|case| {
        let mut only = only.split(',');
        only.any(|part| case.id.starts_with(part) || case.kind == part)
    });
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ask-eval");
    fs::create_dir_all(&folder).unwrap();
    // For each kind and run: how many, how many read right, and how many answers were right.
    let mut table: BTreeMap<String, Vec<[usize; 3]>> = BTreeMap::new();
    let (mut invented, mut zeros, mut empty) = (vec![0; runs], vec![0; runs], vec![0; runs]);
    for run in 0..runs {
        let (next, done) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
        thread::scope(|scope| {
            for _ in 0..AT_ONCE {
                scope.spawn(|| {
                    while let Some(case) = cases.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let outcome = ask(case, &model);
                        done.lock().unwrap().push((case, outcome));
                    }
                });
            }
        });
        let mut done = done.into_inner().unwrap();
        done.sort_by(|a, b| a.0.id.cmp(&b.0.id));
        let mut lines = String::new();
        for (case, outcome) in &done {
            let right = outcome.problems.is_empty();
            for kind in [case.kind.as_str(), "~all"] {
                let rows = table
                    .entry(kind.into())
                    .or_insert_with(|| vec![[0; 3]; runs]);
                let row = &mut rows[run];
                row[0] += 1;
                row[1] += usize::from(outcome.read);
                row[2] += usize::from(right);
            }
            let any = |start: &str| outcome.problems.iter().any(|one| one.starts_with(start));
            invented[run] += usize::from(any("invents"));
            zeros[run] += usize::from(any("says 0"));
            empty[run] += usize::from(any("no answer"));
            if !outcome.read || !right {
                let read = if outcome.read { "" } else { "WRONG READ " };
                println!("{} {read}{:?} · {}", case.id, outcome.problems, case.q);
                println!("    {:?}", outcome.calls);
                println!("    {}", outcome.text.trim().replace('\n', " / "));
            }
            let line = json!({
                "id": case.id, "kind": case.kind, "q": case.q, "read": outcome.read,
                "problems": outcome.problems, "calls": outcome.calls, "text": outcome.text,
                "seconds": outcome.seconds, "tokens": outcome.tokens,
            });
            lines += &format!("{line}\n");
        }
        fs::write(folder.join(format!("{label}-{split}-{run}.jsonl")), lines).unwrap();
        let mut seconds: Vec<f64> = done.iter().map(|(_, outcome)| outcome.seconds).collect();
        seconds.sort_by(f64::total_cmp);
        println!("== run {run}: median {:.1} s", seconds[seconds.len() / 2]);
    }
    println!("== {label} · {model} · {split}: right reads and right answers of each run");
    for (kind, rows) in &table {
        let show = |place: usize| {
            let all: Vec<String> = rows.iter().map(|row| row[place].to_string()).collect();
            all.join(" ")
        };
        println!(
            "{kind:12} of {:3}   reads {:12} answers {}",
            rows[0][0],
            show(1),
            show(2)
        );
    }
    println!(
        "answers with invented numbers {invented:?}, with zero for missing {zeros:?}, empty {empty:?}"
    );
}
