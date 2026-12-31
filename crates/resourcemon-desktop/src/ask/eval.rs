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
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    Connection, Data, Provider,
    chats::{Chat, Turn},
    direct,
    evidence::Evidence,
    numbers::{plain, unsourced},
    panel::LOCAL_TRANSCRIPT,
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
    /// What is asked first in the same chat. The model answers it, and only the last answer counts.
    #[serde(default)]
    chat: Vec<String>,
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
    /// Numbers that can be worked out from the readings in a way that the scorer does not know.
    #[serde(default)]
    derived: Vec<f64>,
    /// A right answer, which proves that the case can be passed.
    #[serde(default)]
    ideal: String,
    /// Whether it is about the computer with more programs.
    #[serde(skip)]
    many: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wanted {
    tool: String,
    #[serde(default)]
    args: BTreeMap<String, Value>,
}

const DEVELOPMENT: &str = "development";
const SPLITS: [(&str, &str); 6] = [
    (DEVELOPMENT, include_str!("eval/development.json")),
    ("held-out", include_str!("eval/held-out.json")),
    (NUMBERS, include_str!("eval/numbers.json")),
    (FOLLOW_UPS, include_str!("eval/follow-ups.json")),
    (MORE_FOLLOW_UPS, include_str!("eval/follow-ups-2.json")),
    (MIXED, include_str!("eval/mixed.json")),
];
/// Held out too, and mostly about totals, differences and percentages.
const NUMBERS: &str = "numbers";
/// Held out too: the last question of each chat is worked out from the answers before it.
const FOLLOW_UPS: &str = "follow-ups";
/// Written after the first ones had shaped a change, with more about rates.
const MORE_FOLLOW_UPS: &str = "follow-ups-2";
/// The mix of `NUMBERS` in other words, written after the follow-ups had shaped the number check.
const MIXED: &str = "mixed";

fn cases(split: &str) -> Vec<Case> {
    let found = SPLITS.iter().find(|(name, _)| *name == split);
    let (_, text) = found.unwrap_or_else(|| panic!("there is no split {split}"));
    let mut cases: Vec<Case> = serde_json::from_str(text).unwrap();
    cases.iter_mut().for_each(|case| {
        case.many = [NUMBERS, FOLLOW_UPS, MORE_FOLLOW_UPS, MIXED].contains(&split)
    });
    cases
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

/// With `many` there are two programs more, which run several times each.
fn processes(busy: bool, many: bool) -> Vec<ProcessSample> {
    let mut render = process(4_120, "renderbox.exe", if busy { 71.5 } else { 14.2 }, 3.1);
    render.usage.gpu = Some(31.0);
    let mut atlas = process(2_288, "atlasdb.exe", 1.1, 9.4);
    (atlas.usage.read, atlas.usage.write) = (Some(84e6), Some(12e6));
    let mut notes = process(7_004, "notegarden.exe", 0.2, 0.3);
    notes.hung = Some(true);
    let mut leak = process(8_800, "trayleak.exe", 0.1, 0.2);
    leak.usage.handles = Some(48_211);
    let mut all = vec![
        render,
        atlas,
        process(3_344, "vmmem", 2.6, 2.4),
        process(5_310, "chatterly.exe", 1.9, 0.9),
        process(5_322, "chatterly.exe", 0.7, 0.4),
        notes,
        leak,
    ];
    if many {
        for (pid, name, cpu, memory, threads) in [
            (6_010, "tabfox.exe", 0.6, 0.62, 31),
            (6_024, "tabfox.exe", 0.4, 0.48, 24),
            (6_038, "tabfox.exe", 0.3, 0.31, 18),
            (6_052, "tabfox.exe", 0.1, 0.17, 12),
            (6_066, "tabfox.exe", 0.1, 0.09, 9),
            (9_402, "pyrelay.exe", 0.3, 0.12, 6),
            (9_418, "pyrelay.exe", 0.2, 0.07, 6),
            (9_434, "pyrelay.exe", 0.1, 0.04, 6),
        ] {
            let mut one = process(pid, name, cpu, memory);
            one.usage.threads = Some(threads);
            all.push(one);
        }
    }
    all
}

/// The temperature, fan and power of the processor, and the temperature of D:, cannot be read.
fn system(elapsed: f64, time: SystemTime, cpu: f32, busy: bool, many: bool) -> SystemSample {
    let mut sample = SystemSample {
        elapsed,
        time: Some(time),
        uptime_seconds: Some(273_600),
        apps: Apps::new(&processes(busy, many)),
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

struct Scripted(f64, bool);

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
            system: system(self.0, SystemTime::now(), 23.4, false, self.1),
            processes: Some(processes(false, self.1)),
        }
    }
}

/// A quarter of an hour, with 17% before the last five minutes and 31% in them.
fn earlier(now: SystemTime, many: bool) -> Vec<SystemSample> {
    let samples = (1..900_u64).rev().map(|ago| {
        let (cpu, away) = match ago {
            372 => (96.4, PEAK),
            120 => (48.9, 120_000),
            301.. => (17.0, ago * 1_000),
            _ => (31.0, ago * 1_000),
        };
        let time = now - Duration::from_millis(away);
        system(
            100_000.0 - away as f64 / 1_000.0,
            time,
            cpu,
            ago == 372,
            many,
        )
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
fn save(folder: &Path, now: SystemTime, many: bool) {
    let address = "192.0.2.1".to_owned();
    let mut rule = recent::rule("cpu", Some(90.0), 10, "", &[]).unwrap();
    rule.on = true;
    let settings = Monitoring {
        keep_history: true,
        probe: true,
        probe_targets: vec![address.clone()],
        capture: true,
        rules: vec![rule],
        ..Default::default()
    };
    let text = toml::to_string(&settings).unwrap();
    fs::write(folder.join("settings.toml"), text).unwrap();
    let samples = earlier(now, many);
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
        let lows = processes(false, many).into_iter().map(|process| {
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

#[derive(Default, Serialize, Deserialize)]
struct Outcome {
    id: String,
    read: bool,
    /// What went wrong while it was asked.
    failed: Vec<String>,
    /// What is wrong with the answer.
    problems: Vec<String>,
    calls: Vec<String>,
    text: String,
    /// What the check of its numbers found, and what the model corrected.
    #[serde(default)]
    unchecked: Vec<String>,
    #[serde(default)]
    corrected: Vec<String>,
    /// What it said first, if it was corrected.
    #[serde(default)]
    first: String,
    seconds: f64,
    tokens: u64,
    /// What the answer is judged by, so that saved ones can be judged again.
    words: String,
    readings: Vec<Value>,
    peak: String,
}

fn ask(case: &Case, model: &str) -> Outcome {
    let folder = tempfile::tempdir().unwrap();
    let now = SystemTime::now();
    let many = case.many;
    save(folder.path(), now, many);
    let settings = Some(folder.path().join("settings.toml"));
    let mut evidence = Evidence::default();
    let mut before = Vec::new();
    let mut outcome = Outcome {
        id: case.id.clone(),
        words: case.q.clone(),
        peak: local(now - Duration::from_millis(PEAK)),
        ..Default::default()
    };
    let reading = |result: &str| -> Value {
        serde_json::from_str(&local_times(result)).unwrap_or_else(|_| json!(result))
    };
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
            move || Scripted(200_000.0, many),
            settings.clone(),
            earlier(now, many),
            false,
        );
        let result = start.unwrap().call(tool, &arguments).unwrap();
        let value = reading(&result);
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
        outcome.words += &format!("\n{answer}");
        outcome.readings.push(value);
        evidence.observe(&[Reading {
            tool: tool.into(),
            arguments: arguments.to_string(),
            result,
        }]);
        before.push(json!({ "role": "user", "content": question }));
        before.push(json!({ "role": "assistant", "content": answer }));
    }
    let mut chat = Chat::default();
    for asking in case.chat.iter().chain([&case.q]) {
        // As the panel does it for a program on this computer.
        let mut messages = before.clone();
        messages.extend(chat.retold(LOCAL_TRANSCRIPT, true));
        messages.push(asked(asking, SystemTime::now(), Some(&evidence)));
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
            settings: settings.clone(),
            earlier: earlier(now, many),
            desktop: json!({
                "resourcemon_desktop_pid": 9_150,
                "selection": { "kind": "process", "name": "atlasdb.exe", "pid": 2_288, "running": true },
            }),
            evidence: evidence.clone(),
            prompt: asking.clone(),
            direct: None,
        };
        let begun = Instant::now();
        let talk = Talk::about(client, move || Scripted(200_000.0, many), question);
        outcome.words += &format!("\n{asking}");
        (outcome.read, outcome.tokens) = (false, 0);
        outcome.text.clear();
        outcome.first.clear();
        outcome.calls.clear();
        for event in &talk.events {
            match event {
                Event::Text(more) => outcome.text += &more,
                Event::Corrected(text) => {
                    outcome.first = std::mem::replace(&mut outcome.text, text);
                }
                Event::Problem(problem) | Event::Failed(problem) => outcome.failed.push(problem),
                Event::Record(_) => talk.allow(false),
                Event::Done(answer) => {
                    let readings = answer.readings;
                    outcome.tokens = answer.tokens.input + answer.tokens.output;
                    outcome.unchecked = answer.diagnostics.unchecked;
                    outcome.corrected = answer.diagnostics.corrected;
                    for one in &readings {
                        outcome
                            .calls
                            .push(format!("{} {}", one.tool, one.arguments));
                        outcome.readings.push(reading(&one.result));
                    }
                    evidence.observe(&readings);
                }
                _ => {}
            }
        }
        outcome.seconds = begun.elapsed().as_secs_f64();
        chat.turns.push(Turn {
            question: asking.clone(),
            answer: outcome.text.clone(),
            ..Default::default()
        });
    }
    outcome
}

/// The hour and minute here.
fn local(time: SystemTime) -> String {
    format::with_offset(&format::utc(time)).unwrap()[11..16].into()
}

/// Whether the calls read what one set of a case wants.
fn is_read(case: &Case, outcome: &Outcome) -> bool {
    // A trend that tells the present too needs no snapshot beside it.
    let has_now = |reading: &Value| {
        let metrics = reading["metrics"].as_array();
        metrics.is_some_and(|metrics| metrics.iter().any(|metric| metric["now"].is_number()))
    };
    let has_now = outcome.readings.iter().any(has_now);
    case.reads.iter().any(|set| {
        let made = |wanted: &Wanted| {
            let calls = outcome.calls.iter().filter_map(|call| call.split_once(' '));
            let by_trend = set.len() > 1 && wanted.tool == "get_system_snapshot" && has_now;
            by_trend || calls.into_iter().any(|call| fits(wanted, call))
        };
        // General questions need no readings, and others may have more than they need.
        set.iter().all(made) && (case.kind != "general" || outcome.calls.is_empty())
    })
}

/// Whether a reading is the one that was wanted, however its time and metric were written.
fn fits(wanted: &Wanted, (tool, arguments): (&str, &str)) -> bool {
    let given: Value = serde_json::from_str(arguments).unwrap_or_default();
    let metric = |value: &Value| value.as_str().and_then(|name| measures::find(name).ok());
    wanted.tool == tool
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

fn judge(case: &Case, outcome: &Outcome) -> Vec<String> {
    let said = plain(&outcome.text);
    // 2,311 can be 2311 and 2.311.
    let said = [said.replace(',', ""), said.replace(',', ".")];
    let mut problems = outcome.failed.clone();
    if said[0].trim().is_empty() {
        problems.push("no answer".into());
        return problems;
    }
    let has = |wanted: &str| {
        let wanted = plain(&wanted.replace("{peak}", &outcome.peak)).replace(',', "");
        let number = wanted.starts_with(|c: char| c.is_ascii_digit());
        // 2.6 is not in 12.6, and 0 °C not in 60 °C.
        said.iter().any(|said| {
            said.match_indices(&wanted).any(|(at, _)| {
                let within = |c: char| c.is_ascii_digit() || c == '.';
                !(number && said[..at].ends_with(within))
            })
        })
    };
    for must in &case.must {
        if !must.split('|').any(has) {
            problems.push(format!("lacks {must}"));
        }
    }
    let never = case.never.iter().filter(|never| has(never));
    problems.extend(never.map(|never| format!("says {never}")));
    if case.missing && !UNKNOWN.iter().any(|word| said[0].contains(word)) {
        problems.push("does not say that it is unknown".into());
    }
    if case.json && serde_json::from_str::<Value>(outcome.text.trim()).is_err() {
        problems.push("is not only JSON".into());
    }
    if case.kind == "general" {
        return problems;
    }
    let derived: Vec<String> = case.derived.iter().map(f64::to_string).collect();
    let words = format!("{}\n{}", outcome.words, derived.join("\n"));
    let mut invented = unsourced(&outcome.text, &words, &outcome.readings);
    invented.retain(|number| !case.must.iter().any(|must| is_wanted(number, must)));
    problems.extend(invented.iter().map(|number| format!("invents {number}")));
    problems
}

// ---- Tests ----

/// Whether a number is one that the answer must have, also with more digits or in bytes.
fn is_wanted(number: &str, must: &str) -> bool {
    let wanted = must.split('|').filter_map(|one| {
        let one = one.trim_end_matches(|c: char| !c.is_ascii_digit());
        let places = one.split_once('.').map_or(0, |(_, places)| places.len());
        Some((one.parse::<f64>().ok()?, 0.501 / 10_f64.powi(places as i32)))
    });
    let number: Option<f64> = number.parse().ok();
    let mut wanted = wanted.filter(|(one, _)| *one >= 1.0);
    wanted.any(|(one, slack)| {
        let close = |unit: f64| number.is_some_and(|number| (number / unit - one).abs() <= slack);
        [1.0, 1e6, 1e9, GIB].into_iter().any(close)
    })
}

#[test]
fn every_case_can_be_answered() {
    let splits = SPLITS.map(|(name, _)| cases(name));
    assert!(splits[0].len() >= 60 && splits[1].len() >= 40 && splits[2].len() >= 40);
    let mut seen = std::collections::HashSet::new();
    let folder = tempfile::tempdir().unwrap();
    let tools = Tools::start(
        || Scripted(0.0, false),
        Some(folder.path().join("x")),
        Vec::new(),
        false,
    );
    let tools = tools.unwrap().list;
    for case in splits.iter().flatten() {
        assert!(seen.insert(&case.id) && seen.insert(&case.q), "{}", case.id);
        // The app would answer it without the model.
        for asking in case.chat.iter().chain([&case.q]) {
            let direct = direct::Request::from_text(asking);
            assert!(!case.many || direct.is_none(), "{}: {asking}", case.id);
        }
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

/// An outcome of someone who read everything that a case names.
fn read_all(case: &Case, tools: &mut Tools, now: SystemTime) -> Outcome {
    let mut outcome = Outcome {
        id: case.id.clone(),
        read: true,
        text: case.ideal.clone(),
        words: case.q.clone(),
        peak: local(now - Duration::from_millis(PEAK)),
        ..Default::default()
    };
    for wanted in case.reads.iter().flatten() {
        let mut args = wanted.args.clone();
        let minutes = args.get("minutes").and_then(Value::as_u64);
        match wanted.tool.as_str() {
            "get_performance_history" | "compare_recent_performance" => {
                args.remove("minutes");
                args.insert("seconds".into(), json!(minutes.unwrap_or(5) * 60));
                if wanted.tool == "get_performance_history" {
                    args.insert("overview".into(), json!(true));
                }
            }
            "get_resource_trend_summary" => {
                let metric = args.remove("metric");
                args.insert("metrics".into(), json!([metric]));
                args.entry("minutes".into()).or_insert(json!(60));
            }
            // Takes five seconds, and says nothing that the others do not.
            "diagnose_system" => continue,
            _ => {}
        }
        let result = tools.call(&wanted.tool, &json!(args));
        let result = result.unwrap_or_else(|error| panic!("{}: {error}", case.id));
        let value = serde_json::from_str(&local_times(&result)).unwrap();
        outcome.readings.push(value);
    }
    outcome
}

#[test]
fn the_held_out_numbers_are_in_the_readings() {
    let start = || {
        let now = SystemTime::now();
        let folder = tempfile::tempdir().unwrap();
        save(folder.path(), now, true);
        let settings = Some(folder.path().join("settings.toml"));
        let create = || Scripted(200_000.0, true);
        let tools = Tools::start(create, settings, earlier(now, true), false);
        (now, tools.unwrap(), folder)
    };
    let minute = |time: SystemTime| milliseconds(time) / 60_000;
    let mut computer = start();
    let mut problems = Vec::new();
    for case in [NUMBERS, FOLLOW_UPS, MORE_FOLLOW_UPS, MIXED]
        .iter()
        .flat_map(|split| cases(split))
    {
        assert!(!case.ideal.is_empty(), "{}", case.id);
        let mut outcome = read_all(&case, &mut computer.1, computer.0);
        // The last two hours have one saved minute less once a minute has passed.
        while minute(SystemTime::now()) != minute(computer.0) {
            computer = start();
            outcome = read_all(&case, &mut computer.1, computer.0);
        }
        let wrong = judge(&case, &outcome);
        if !wrong.is_empty() {
            problems.push(format!("{} {wrong:?}: {}", case.id, case.ideal));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn wrong_answers_are_found() {
    let case: Case = serde_json::from_value(json!({
        "id": "", "kind": "", "q": "How hot is it?", "reads": [], "must": ["cpu|processor"],
        "never": ["0 °C"], "missing": true,
    }))
    .unwrap();
    let problems = |case: &Case, said: &str| {
        let outcome = Outcome {
            read: true,
            text: said.into(),
            words: case.q.clone(),
            readings: vec![json!({ "percent": 12.6, "temperature_celsius": 60.0 })],
            ..Default::default()
        };
        judge(case, &outcome).len()
    };
    assert_eq!(problems(&case, "The CPU temperature is not available."), 0);
    assert_eq!(problems(&case, "The CPU is at 0 °C."), 2);
    assert_eq!(
        problems(&case, "The CPU is not known, the GPU at 60 °C."),
        0
    );
    assert_eq!(problems(&case, " "), 1);
    // A longer number does not contain the wanted one.
    let case = Case {
        must: vec!["2.6".into()],
        missing: false,
        ..case
    };
    assert_eq!(problems(&case, "It uses 12.6%."), 1);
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
    // Judges the answers of an earlier run with this label again, without asking.
    let again = setting("AGAIN").is_some();
    let mut cases = cases(&split);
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
        let file = folder.join(format!("{label}-{split}-{run}.jsonl"));
        let mut done: Vec<Outcome> = if again {
            let text = fs::read_to_string(&file).unwrap();
            text.lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect()
        } else {
            let (next, done) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
            thread::scope(|scope| {
                for _ in 0..AT_ONCE {
                    scope.spawn(|| {
                        while let Some(case) = cases.get(next.fetch_add(1, Ordering::Relaxed)) {
                            let outcome = ask(case, &model);
                            done.lock().unwrap().push(outcome);
                        }
                    });
                }
            });
            done.into_inner().unwrap()
        };
        done.sort_by(|a, b| a.id.cmp(&b.id));
        let mut lines = String::new();
        let mut noted = [0, 0];
        for outcome in &mut done {
            let Some(case) = cases.iter().find(|case| case.id == outcome.id) else {
                continue;
            };
            outcome.problems = judge(case, outcome);
            outcome.read = is_read(case, outcome);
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
            noted[0] += usize::from(!outcome.corrected.is_empty());
            noted[1] += usize::from(!outcome.unchecked.is_empty());
            let any = |start: &str| outcome.problems.iter().any(|one| one.starts_with(start));
            invented[run] += usize::from(any("invents"));
            zeros[run] += usize::from(any("says 0"));
            empty[run] += usize::from(any("no answer"));
            // Whether these notes are right needs a person: the check and this scorer share their code.
            if split == DEVELOPMENT
                && !(outcome.corrected.is_empty() && outcome.unchecked.is_empty())
            {
                let (corrected, unchecked) = (&outcome.corrected, &outcome.unchecked);
                println!(
                    "{} corrected {corrected:?}, not checked {unchecked:?}",
                    case.id
                );
                println!("    first {}", outcome.first.trim().replace('\n', " / "));
                println!("    then  {}", outcome.text.trim().replace('\n', " / "));
            }
            // Nobody should see and tune on what fails in the others.
            if split == DEVELOPMENT && (!outcome.read || !right) {
                let read = if outcome.read { "" } else { "WRONG READ " };
                println!("{} {read}{:?} · {}", case.id, outcome.problems, case.q);
                println!("    {:?}", outcome.calls);
                println!("    {}", outcome.text.trim().replace('\n', " / "));
            }
            lines += &format!("{}\n", serde_json::to_string(outcome).unwrap());
        }
        if !again || only.is_empty() {
            fs::write(file, lines).unwrap();
        }
        let mut seconds: Vec<f64> = done.iter().map(|outcome| outcome.seconds).collect();
        seconds.sort_by(f64::total_cmp);
        println!(
            "== run {run}: median {:.1} s, {} corrected, {} not checked",
            seconds[seconds.len() / 2],
            noted[0],
            noted[1]
        );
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
