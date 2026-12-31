//! Answers as text for people. Everything here comes from the same answers that `--json` prints.

use std::fmt::Write;

use resourcemon_core::{BoardSensorKind, SystemInfo, SystemSample};
use resourcemon_monitor::{
    Devices, devices, format,
    measures::{self, MEASURES},
};
use serde_json::Value;

/// Lines that a long time is shown in.
const LINES: usize = 20;
/// Longer names are cut.
const WIDTH: usize = 40;
/// Reasons are sentences.
const SENTENCE: usize = 100;

/// Names come from other programs. Control characters in them could change the terminal.
pub fn clean(text: &str) -> String {
    cut(text, WIDTH)
}

fn cut(text: &str, width: usize) -> String {
    let mut shown: String = text
        .chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .take(width)
        .collect();
    if text.chars().nth(width).is_some() {
        shown.pop();
        shown.push('…');
    }
    shown
}

/// Columns side by side, the first `left` of them starting at the left.
fn table(left: usize, head: &[&str], rows: Vec<Vec<String>>) -> String {
    let head = head.iter().map(|cell| (*cell).to_owned()).collect();
    let rows: Vec<Vec<String>> = std::iter::once(head).chain(rows).collect();
    // Some characters take two places.
    let count = |cell: &String| ratatui::text::Span::raw(cell).width();
    let columns = rows[0].len();
    let widths: Vec<usize> = (0..columns)
        .map(|column| {
            rows.iter()
                .map(|row| count(&row[column]))
                .max()
                .unwrap_or(0)
        })
        .collect();
    let mut text = String::new();
    for row in rows {
        let mut line = String::new();
        for (column, (cell, width)) in row.iter().zip(&widths).enumerate() {
            let space = " ".repeat(width - count(cell));
            let gap = if column > 0 { "  " } else { "" };
            if column < left {
                line += &format!("{gap}{cell}{space}");
            } else {
                line += &format!("{gap}{space}{cell}");
            }
        }
        text += line.trim_end();
        text.push('\n');
    }
    text
}

fn pairs(pairs: &[(&str, String)]) -> String {
    let width = pairs.iter().map(|(name, _)| name.chars().count()).max();
    let width = width.unwrap_or(0) + 2;
    let mut text = String::new();
    for (name, value) in pairs {
        // Writing to a string cannot fail.
        let _ = writeln!(text, "{name:width$}{value}");
    }
    text
}

fn name(value: &Value) -> String {
    value.as_str().map_or(format::MISSING.into(), clean)
}

fn sentence(value: &Value) -> String {
    cut(value.as_str().unwrap_or_default(), SENTENCE)
}

fn percent(value: &Value) -> String {
    format::percent(value.as_f64().map(|value| value as f32))
}

fn bytes(value: &Value) -> String {
    format::bytes(value.as_u64())
}

fn rate(value: &Value) -> String {
    format::rate(value.as_f64())
}

fn count(value: &Value) -> String {
    value.as_u64().map_or(format::MISSING.into(), format::count)
}

fn items(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

/// A universal time from an answer as local time.
fn local(value: &Value) -> String {
    let time = value.as_str().and_then(|text| format::from_utc(text).ok());
    time.map_or(format::MISSING.into(), format::date_and_time)
}

/// A reading of the measure that an answer names.
fn reading(answer: &Value, value: &Value) -> String {
    let measure = answer["metric"].as_str();
    let part = measure.and_then(|key| MEASURES.iter().find(|(known, _, _)| *known == key));
    match (part, value.as_f64()) {
        (Some((_, _, part)), Some(value)) => measures::text(*part, value),
        _ => format::MISSING.into(),
    }
}

pub fn machine(info: &SystemInfo, sample: &SystemSample, devices: &Devices) -> String {
    let rows = devices.shown().map(|resource| {
        let mut detail = devices.detail(resource, sample);
        if resource == resourcemon_monitor::devices::Resource::Gpu
            && let Some(gpu) = devices.gpu(sample).filter(|gpu| gpu.clock_mhz.is_some())
        {
            // The clock took the place of the memory.
            detail += &format!(" · {}", format::part(gpu.memory_used, gpu.memory_total));
        }
        vec![
            clean(&devices.name(resource)),
            devices.text(resource, sample),
            detail,
        ]
    });
    let mut board = String::new();
    for (title, kind) in [
        ("Motherboard", BoardSensorKind::Temperature),
        ("Fans", BoardSensorKind::Fan),
        ("Voltages", BoardSensorKind::Voltage),
    ] {
        let sensors = devices::board(sample, kind);
        if !sensors.is_empty() {
            let sensors: Vec<String> = sensors.iter().map(|sensor| clean(sensor)).collect();
            let _ = writeln!(board, "{title:12}{}", sensors.join(", "));
        }
    }
    format!(
        "{}, {}, up {}\n\n{}{board}",
        clean(&info.os),
        clean(&info.cpu_model),
        format::uptime(sample.uptime_seconds),
        table(1, &["Resource", "Now", ""], rows.collect())
    )
}

pub fn cpu(answer: &Value) -> String {
    let cpu = &answer["cpu"];
    let mut text = pairs(&[
        ("Processor", name(&cpu["model"])),
        ("Use", percent(&cpu["percent"])),
        ("Kernel time", percent(&cpu["kernel_percent"])),
        ("Clock", format::clock(cpu["clock_mhz"].as_f64())),
        ("Cores", count(&cpu["physical_cores"])),
        ("Logical processors", count(&cpu["logical_processors"])),
    ]);
    let logical: Vec<String> = items(&cpu["logical_percent"]).map(percent).collect();
    for (line, values) in logical.chunks(8).enumerate() {
        let title = if line == 0 { "Each" } else { "" };
        let values: String = values.iter().map(|value| format!("{value:>7}")).collect();
        let _ = writeln!(text, "{title:20}{}", values.trim_start());
    }
    text
}

pub fn memory(answer: &Value) -> String {
    let memory = &answer["memory"];
    let part =
        |used: &str, total: &str| format::part(memory[used].as_u64(), memory[total].as_u64());
    let used = percent(&memory["used_percent"]);
    pairs(&[
        (
            "Used",
            format!("{} ({used})", part("used_bytes", "total_bytes")),
        ),
        ("Available", bytes(&memory["available_bytes"])),
        ("Committed", part("committed_bytes", "commit_limit_bytes")),
        (
            "Paging reads",
            memory["paging_reads_per_second"]
                .as_f64()
                .map_or_else(|| format::MISSING.into(), |reads| format!("{reads:.0}/s")),
        ),
        ("Standby", bytes(&memory["standby_bytes"])),
        ("Modified", bytes(&memory["modified_bytes"])),
        ("Free and zero", bytes(&memory["free_bytes"])),
        (
            "Compression store",
            bytes(&memory["compression_store_bytes"]),
        ),
        (
            if cfg!(windows) { "Page file" } else { "Swap" },
            part("swap_used_bytes", "swap_total_bytes"),
        ),
    ])
}

pub fn disks(answer: &Value) -> String {
    let rows = items(&answer["disks"]).map(|disk| {
        let response = disk["response_milliseconds"].as_f64();
        vec![
            name(&disk["id"]),
            name(&disk["name"]),
            bytes(&disk["available_bytes"]),
            bytes(&disk["total_bytes"]),
            percent(&disk["active_percent"]),
            rate(&disk["read_bytes_per_second"]),
            rate(&disk["write_bytes_per_second"]),
            response.map_or(format::MISSING.into(), |ms| format!("{ms:.1} ms")),
        ]
    });
    let head = [
        "Volume", "Name", "Free", "Size", "Active", "Read", "Write", "Response",
    ];
    let mut text = table(2, &head, rows.collect());
    let users = items(&answer["disks"]).flat_map(|disk| {
        items(&disk["programs"]).map(|user| {
            let mut row = vec![name(&disk["id"])];
            row.extend(disk_user(name(&user["name"]), user));
            row
        })
    });
    let users: Vec<_> = users.collect();
    if !users.is_empty() {
        text += "\n";
        text += &table(2, &["Volume", "Program", "Read", "Write"], users);
    }
    text
}

fn disk_user(title: String, of: &Value) -> Vec<String> {
    vec![
        title,
        rate(&of["read_bytes_per_second"]),
        rate(&of["write_bytes_per_second"]),
    ]
}

pub fn networks(answer: &Value) -> String {
    let rows = items(&answer["networks"]).map(|network| {
        vec![
            name(&network["name"]),
            rate(&network["receive_bytes_per_second"]),
            rate(&network["send_bytes_per_second"]),
            bytes(&network["received_bytes"]),
            bytes(&network["sent_bytes"]),
            format::link_speed(network["link_bits_per_second"].as_u64()),
        ]
    });
    let head = ["Adapter", "Receive", "Send", "Received", "Sent", "Link"];
    table(1, &head, rows.collect())
}

pub fn gpus(answer: &Value) -> String {
    let rows: Vec<Vec<String>> = items(&answer["gpus"])
        .map(|gpu| {
            vec![
                name(&gpu["name"]),
                percent(&gpu["percent"]),
                bytes(&gpu["memory_used_bytes"]),
                bytes(&gpu["memory_total_bytes"]),
                name(&gpu["busiest_engine"]),
            ]
        })
        .collect();
    if rows.is_empty() {
        return "No supported GPU found.\n".into();
    }
    let head = ["Adapter", "Use", "Memory used", "Memory", "Busiest engine"];
    table(1, &head, rows)
}

/// What a list of connections may lack.
fn gaps(answer: &Value) -> String {
    let mut text = String::new();
    for (key, name) in [("ipv4_available", "IPv4"), ("ipv6_available", "IPv6")] {
        if answer[key] == false {
            let _ = writeln!(text, "{name} connections could not be read completely.");
        }
    }
    if answer["own_programs_only"] == true {
        text += "The system tells only about the connections of your own programs.\n";
    }
    text
}

fn owner(value: &Value) -> String {
    value.as_str().map_or("(not known)".into(), clean)
}

/// Program, processes, TCP and UDP.
pub fn connection_rows(answer: &Value) -> Vec<Vec<String>> {
    let rows = items(&answer["programs"]).map(|program| {
        let pids: Vec<String> = items(&program["pids"]).map(Value::to_string).collect();
        vec![
            owner(&program["name"]),
            cut(&pids.join(", "), WIDTH),
            count(&program["tcp"]),
            count(&program["udp"]),
        ]
    });
    rows.collect()
}

/// The connections of one program, by its name in [`connection_rows`].
pub fn endpoint_lines(answer: &Value, program: &str) -> Vec<String> {
    let mut programs = items(&answer["programs"]);
    let found = programs.find(|one| owner(&one["name"]) == program);
    let text = found.map_or("It has no connections now.".into(), endpoints);
    text.lines().map(str::to_owned).collect()
}

fn endpoints(program: &Value) -> String {
    let rows = items(&program["endpoints"]).map(|one| {
        let part = |key: &str| one[key].as_str().unwrap_or_default().to_owned();
        let parts = ["protocol", "local", "remote", "state"];
        parts.into_iter().map(part).collect()
    });
    let mut text = table(4, &["Kind", "Local", "Remote", "State"], rows.collect());
    if program["endpoints_complete"] == false {
        text += "There are more.\n";
    }
    text
}

pub fn connections(answer: &Value) -> String {
    let programs: Vec<&Value> = items(&answer["programs"]).collect();
    let mut text = gaps(answer);
    if programs.is_empty() {
        return text + "No program matches.\n";
    }
    let head = ["Program", "PID", "TCP", "UDP"];
    text += &table(2, &head, connection_rows(answer));
    let _ = writeln!(
        text,
        "{} of {} programs, {} TCP and {} UDP in all",
        programs.len(),
        count(&answer["matching"]),
        count(&answer["tcp"]),
        count(&answer["udp"]),
    );
    for program in programs {
        if items(&program["endpoints"]).next().is_some() {
            let _ = writeln!(text, "\n{}", owner(&program["name"]));
            text += &endpoints(program);
        }
    }
    text
}

/// Title, name, state, start, process, CPU, memory and I/O.
pub fn service_rows(answer: &Value) -> Vec<Vec<String>> {
    let rows = items(&answer["groups"]).map(|group| {
        let services: Vec<&Value> = items(&group["services"]).collect();
        let first = services[0];
        let mut title = name(&first["title"]);
        if services.len() > 1 {
            title += &format!(" +{}", services.len() - 1);
        }
        let mut start = sentence(&first["start"]);
        if first["started_by_events"] == true {
            start += ", events";
        }
        vec![
            title,
            name(&first["name"]),
            name(&first["state"]),
            start,
            group["pid"]
                .as_u64()
                .map_or(String::new(), |pid| pid.to_string()),
            percent(&group["cpu_percent"]),
            bytes(match &group["private_memory_bytes"] {
                Value::Null => &group["memory_bytes"],
                private => private,
            }),
            format::rate(sum(
                &group["read_bytes_per_second"],
                &group["write_bytes_per_second"],
            )),
        ]
    });
    rows.collect()
}

pub fn services(answer: &Value) -> String {
    let rows = service_rows(answer);
    if rows.is_empty() {
        return "No service matches.\n".into();
    }
    let shown = rows.len();
    let head = [
        "Service", "Name", "State", "Start", "PID", "CPU", "Memory", "I/O",
    ];
    let mut text = table(4, &head, rows);
    let _ = writeln!(
        text,
        "{shown} of {} rows, {} services, {} running. +1 means one more service in the same process.",
        count(&answer["matching"]),
        count(&answer["services"]),
        count(&answer["running"]),
    );
    text
}

/// Program, processor time and its share, I/O, GPU time, processes and last activity.
pub fn usage_rows(answer: &Value) -> Vec<Vec<String>> {
    let spent = |value: &Value| format::spent(value.as_f64());
    let rows = items(&answer["programs"]).map(|program| {
        let (received, sent) = (
            program["received_bytes"].as_f64(),
            program["sent_bytes"].as_f64(),
        );
        let network = received.zip(sent).map(|(received, sent)| received + sent);
        vec![
            name(&program["name"]),
            spent(&program["cpu_seconds"]),
            percent(&program["cpu_share_percent"]),
            format::bytes(program["io_bytes"].as_f64().map(|bytes| bytes as u64)),
            format::bytes(network.map(|bytes| bytes as u64)),
            spent(&program["gpu_seconds"]),
            count(&program["processes"]),
            local(&program["last_active_utc"]),
        ]
    });
    rows.collect()
}

pub fn usage(answer: &Value) -> String {
    let spent = |value: &Value| format::spent(value.as_f64());
    let rows = usage_rows(answer);
    let mut text = String::new();
    if !rows.is_empty() {
        let head = [
            "Program",
            "CPU time",
            "Share",
            "I/O",
            "Network",
            "GPU time",
            "Processes",
            "Last active",
        ];
        text = table(1, &head, rows);
    }
    if answer["start_utc"].is_string() {
        let (start, end) = (local(&answer["start_utc"]), local(&answer["end_utc"]));
        let _ = writeln!(text, "From {start} until {end}");
    }
    let _ = writeln!(
        text,
        "{} programs, observed for {}. The machine was busy for {} of processor time, {} of it by no known program.",
        count(&answer["matching"]),
        spent(&answer["observed_seconds"]),
        spent(&answer["busy_cpu_seconds"]),
        spent(&answer["unattributed_cpu_seconds"]),
    );
    if let Some(note) = answer["note"].as_str() {
        let _ = writeln!(text, "{note}");
    }
    // Whether the service was there on past days is not known.
    if !answer["start_utc"].is_string() && is_unknown(&answer["programs"], "received_bytes") {
        text += NO_TRAFFIC;
    }
    text
}

pub fn traffic(answer: &Value) -> String {
    if let Some(note) = answer["traffic_note"].as_str() {
        return format!("{note}\n");
    }
    let rows: Vec<Vec<String>> = items(&answer["programs"])
        .map(|program| {
            vec![
                name(&program["name"]),
                size(&program["received_bytes"]),
                size(&program["sent_bytes"]),
                rate(&program["received_bytes_per_second"]),
                rate(&program["sent_bytes_per_second"]),
            ]
        })
        .collect();
    let mut text = String::new();
    if rows.is_empty() {
        text += "No program received or sent anything.\n";
    } else {
        let shown = rows.len();
        let head = ["Program", "Received", "Sent", "Receive/s", "Send/s"];
        text += &table(1, &head, rows);
        let _ = writeln!(text, "{shown} of {} programs", count(&answer["matching"]));
    }
    let _ = writeln!(
        text,
        "All programs received {} and sent {} in {}.",
        size(&answer["received_bytes"]),
        size(&answer["sent_bytes"]),
        format::spent(answer["observed_seconds"].as_f64()),
    );
    text
}

/// Amounts that were added up are not whole numbers in JSON.
fn size(value: &Value) -> String {
    format::bytes(value.as_f64().map(|bytes| bytes as u64))
}

/// The background service.
pub fn background(answer: &Value) -> String {
    let mut text = match answer["state"].as_str() {
        Some("running") => "The background service runs.\n",
        Some("stopped") => {
            "The background service is installed, but does not run. `resourcemon background install` starts it.\n"
        }
        Some(_) => {
            "The background service is not installed. `resourcemon background install` does that.\n"
        }
        None => "Not known whether the background service is installed.\n",
    }
    .to_owned();
    if answer["answers"] == true {
        let yes = |value: &Value| if value == true { "yes" } else { "no" }.to_owned();
        text += &pairs(&[
            ("Version", name(&answer["version"])),
            ("Traffic by program", yes(&answer["counts_traffic"])),
            ("Disk use by program", yes(&answer["counts_disk_use"])),
            ("Processor temperature", yes(&answer["reads_processor"])),
        ]);
    } else if answer["state"] == "running" {
        text += "It does not answer this user.\n";
    }
    for note in items(&answer["notes"]) {
        let _ = writeln!(text, "{}", sentence(note));
    }
    text
}

pub fn mcp(answer: &Value) -> String {
    let rows = items(&answer["agents"]).map(|agent| {
        let server = match agent["server"].as_str() {
            Some("added") => "added",
            Some("off") => "added, but switched off",
            Some("another") => "uses another copy",
            Some(_) if agent["installed"] == false => "not found on this computer",
            Some(_) => "not added",
            None => "not known",
        };
        vec![name(&agent["name"]), server.to_owned()]
    });
    let mut text = table(2, &["Agent", "MCP server"], rows.collect());
    for problem in items(&answer["agents"]).filter(|agent| agent["problem"].is_string()) {
        let problem = problem["problem"].as_str().unwrap_or_default();
        // The reason is at the end, after a path.
        let _ = writeln!(text, "{}.", cut(problem, usize::MAX));
    }
    text += "`resourcemon mcp add` and `resourcemon mcp remove` change that. An agent sees it in its next session.\n";
    text
}

pub fn startup(answer: &Value) -> String {
    let rows = items(&answer["apps"]).map(|app| {
        let state = match app["enabled"].as_bool() {
            Some(true) => "enabled",
            Some(false) => "disabled",
            None => "not known",
        };
        vec![
            name(&app["name"]),
            state.to_owned(),
            sentence(&app["source"]),
            name(&app["publisher"]),
        ]
    });
    let head = ["Name", "State", "Starts from", "Publisher"];
    let mut text = table(4, &head, rows.collect());
    let _ = writeln!(
        text,
        "{} in all, {} enabled, {} disabled",
        count(&answer["matching"]),
        count(&answer["enabled"]),
        count(&answer["disabled"]),
    );
    for source in items(&answer["incomplete_sources"]) {
        let _ = writeln!(text, "Could not be read completely: {}.", sentence(source));
    }
    text
}

/// What the logs do not cover. An empty list alone would look like good news.
fn coverage(answer: &Value) -> String {
    let mut text = String::new();
    for log in items(&answer["logs"]) {
        let state = match (log["complete"].as_bool(), log["limited"].as_bool()) {
            (_, Some(true)) => "holds more; only the newest were read",
            (Some(true), _) => "was read completely",
            _ => "could not be read completely",
        };
        let _ = writeln!(
            text,
            "The {} log {state}. Its oldest event is of {}.",
            name(&log["log"]),
            local(&log["oldest_utc"]),
        );
    }
    text
}

pub fn crashes(answer: &Value) -> String {
    let rows = items(&answer["failures"]).map(|failure| {
        let hang = failure["kind"] == "hang";
        let how = if hang {
            "stopped responding"
        } else {
            "crashed"
        };
        vec![
            name(&failure["app"]),
            how.to_owned(),
            name(&failure["module"]),
            name(&failure["exception_code"]),
            count(&failure["count"]),
            local(&failure["last_utc"]),
        ]
    });
    let head = ["App", "What happened", "In", "Code", "Times", "Last"];
    let rows: Vec<Vec<String>> = rows.collect();
    if rows.is_empty() {
        return "No app failures were found.\n".to_owned() + &coverage(answer);
    }
    table(4, &head, rows) + &coverage(answer)
}

pub fn memory_growth(answer: &Value) -> String {
    let bytes = |value: &Value| format::bytes(value.as_u64());
    let rows = items(&answer["processes"]).map(|process| {
        vec![
            name(&process["title"]),
            count(&process["pid"]).replace(',', ""),
            bytes(&process["growth_bytes"]),
            bytes(&process["from_bytes"]),
            bytes(&process["to_bytes"]),
            count(&process["hours"]),
        ]
    });
    let rows: Vec<Vec<String>> = rows.collect();
    let mut text = if answer["is_supported"] == false {
        "This system does not tell how much memory belongs to a process alone.\n".to_owned()
    } else if rows.is_empty() {
        format!(
            "No running process kept growing. The app must see one for {} hours to tell.\n",
            count(&answer["least_hours"])
        )
    } else {
        let head = ["Process", "PID", "Growth", "From", "To", "Hours"];
        table(1, &head, rows)
            + "\nThis is not always a fault: a cache that is still filling looks the same.\n"
    };
    if answer["is_recording_on"] == false {
        text += "Recording is off. Turn on usage by program in the app, in Preferences.\n";
    }
    text
}

fn answers(targets: &Value) -> Option<String> {
    let limit = |value: &Value| match value.as_f64() {
        Some(value) => format!("{value:.0} ms"),
        None => format::MISSING.into(),
    };
    let rows = items(targets).map(|target| {
        vec![
            format!("Address {}", count(&target["target"])),
            count(&target["replies"]),
            count(&target["timeouts"]),
            count(&target["unavailable"]),
            limit(&target["average_milliseconds"]),
            limit(&target["slowest_milliseconds"]),
        ]
    });
    let rows: Vec<Vec<String>> = rows.collect();
    let head = [
        "",
        "Replies",
        "Timeouts",
        "Unavailable",
        "Average",
        "Slowest",
    ];
    (!rows.is_empty()).then(|| table(1, &head, rows))
}

pub fn network_reliability(answer: &Value) -> String {
    let mut text = String::new();
    match answers(&answer["targets"]) {
        None => text += "No answers were recorded in this time.\n",
        Some(table) => {
            text += &table;
            text += &format!(
                "\nObserved minutes: {}, the last at {}. A missing reply does not prove an outage.\n",
                count(&answer["observed_minutes"]),
                local(&answer["last_minute_utc"])
            );
        }
    }
    if answer["is_recording_on"] == false {
        text += "Recording is off. Turn it on in the app, in Preferences under Devices.\n";
    }
    text
}

fn event(event: &Value) -> Vec<String> {
    let app = &event["failure"];
    let about = if app.is_null() {
        &event["source"]
    } else {
        &app["app"]
    };
    vec![
        local(&event["timestamp_utc"]),
        sentence(&event["label"]),
        name(about),
    ]
}

pub fn reliability(answer: &Value) -> String {
    let mut text = String::new();
    let rows: Vec<Vec<String>> = items(&answer["problems"]).map(event).collect();
    if rows.is_empty() {
        text += "No problems were found.\n";
    } else {
        text += &table(3, &["Time", "Problem", "About"], rows);
    }
    let kinds = items(&answer["kinds"]).map(|kind| {
        vec![
            sentence(&kind["label"]),
            count(&kind["count"]),
            local(&kind["last_utc"]),
        ]
    });
    let kinds: Vec<Vec<String>> = kinds.collect();
    if !kinds.is_empty() {
        text.push('\n');
        text += &table(1, &["All events", "Times", "Last"], kinds);
    }
    text.push('\n');
    text + &coverage(answer)
}

pub fn port(answer: &Value) -> String {
    let text = gaps(answer);
    let rows = items(&answer["owners"]).map(|owner| {
        vec![
            count(&owner["pid"]).replace(',', ""),
            self::owner(&owner["name"]),
            name(&owner["protocol"]),
            sentence(&owner["state"]),
        ]
    });
    let rows: Vec<Vec<String>> = rows.collect();
    if rows.is_empty() {
        return text + &format!("Nothing uses port {}.\n", answer["port"]);
    }
    text + &table(4, &["PID", "Program", "Kind", "State"], rows)
}

/// Unavailable only if both are.
fn sum(a: &Value, b: &Value) -> Option<f64> {
    match (a.as_f64(), b.as_f64()) {
        (None, None) => None,
        (a, b) => Some(a.unwrap_or(0.0) + b.unwrap_or(0.0)),
    }
}

/// Why the network column is empty.
const NO_TRAFFIC: &str = if cfg!(windows) {
    "Network by program needs the background service. `resourcemon background` tells more.\n"
} else {
    "Network by program cannot be read on this system.\n"
};

/// Whether nothing in a list has this reading. An empty list tells nothing about that.
fn is_unknown(list: &Value, key: &str) -> bool {
    items(list).next().is_some() && items(list).all(|item| item[key].is_null())
}

pub fn processes(answer: &Value) -> String {
    let rows: Vec<Vec<String>> = items(&answer["processes"])
        .map(|process| {
            let io = sum(
                &process["read_bytes_per_second"],
                &process["write_bytes_per_second"],
            );
            let network = sum(
                &process["received_bytes_per_second"],
                &process["sent_bytes_per_second"],
            );
            vec![
                process["pid"].to_string(),
                name(&process["name"]),
                percent(&process["cpu_percent"]),
                bytes(&process["memory_bytes"]),
                percent(&process["gpu_percent"]),
                format::rate(io),
                format::rate(network),
                count(&process["threads"]),
                count(&process["handles"]),
            ]
        })
        .collect();
    if rows.is_empty() {
        return "No process matches.\n".into();
    }
    let shown = rows.len();
    let head = [
        "PID", "Name", "CPU", "Memory", "GPU", "I/O", "Network", "Threads", "Handles",
    ];
    let mut text = table(2, &head, rows);
    let _ = writeln!(text, "{shown} of {} processes", count(&answer["running"]));
    if is_unknown(&answer["processes"], "received_bytes_per_second") {
        text += NO_TRAFFIC;
    }
    text
}

/// What `details` tells about a process beyond its readings.
pub fn process_lines(process: &Value) -> Vec<String> {
    let number = |value: &Value| {
        value
            .as_u64()
            .map_or(format::MISSING.into(), |pid| pid.to_string())
    };
    let responds = match process["responding"].as_bool() {
        Some(true) => "yes",
        Some(false) => "no",
        None => format::MISSING,
    };
    let parent = format!(
        "{} ({})",
        name(&process["parent_name"]),
        number(&process["parent_pid"])
    );
    let text = pairs(&[
        ("Title", name(&process["title"])),
        ("Publisher", name(&process["publisher"])),
        ("Version", name(&process["version"])),
        ("Started by", parent),
        ("Children", count(&process["children"])),
        ("Responds", responds.into()),
        ("GPU engine", name(&process["gpu_engine"])),
    ]);
    text.lines().map(str::to_owned).collect()
}

fn summary(answer: &Value) -> String {
    format!(
        "average {}, peak {} at {}",
        reading(answer, &answer["average"]),
        reading(answer, &answer["peak"]),
        local(&answer["peak_utc"])
    )
}

/// A row for each of some equal parts of many points: when it began, its average and its peak.
fn parts(answer: &Value, average: &str, most: &str, time: &str) -> String {
    let points: Vec<&Value> = items(&answer["points"]).collect();
    let rows = points
        .chunks(points.len().div_ceil(LINES).max(1))
        .map(|part| {
            let values = |key: &str| {
                let values = part.iter().filter_map(|point| point[key].as_f64());
                values.collect::<Vec<f64>>()
            };
            let averages = values(average);
            let mean = averages.iter().sum::<f64>() / averages.len() as f64;
            let peak = values(most).into_iter().reduce(f64::max);
            vec![
                local(&part[0][time]),
                // No reading gives no number, which JSON turns into null.
                reading(answer, &mean.into()),
                reading(answer, &peak.into()),
            ]
        });
    table(1, &["From", "Average", "Peak"], rows.collect())
}

pub fn history(answer: &Value) -> String {
    let answers = answers(&answer["address_answers"]);
    let answers = answers.map_or(String::new(), |table| format!("\n{table}"));
    format!(
        "{}: {}, {} readings\n\n{}{answers}",
        name(&answer["label"]),
        summary(answer),
        count(&answer["observations"]),
        parts(answer, "value", "value", "timestamp_utc")
    )
}

pub fn trends(answer: &Value) -> String {
    if answer["points"].as_array().is_none_or(Vec::is_empty) {
        return "The app saved nothing for this metric in this time.\n".into();
    }
    format!(
        "{}: {}, observed {} of the time\n\n{}",
        name(&answer["metric"]),
        summary(answer),
        percent(&answer["coverage_percent"]),
        parts(answer, "average", "most", "minute_utc")
    )
}

fn signed(change: &Value, text: impl Fn(&Value) -> String) -> String {
    let text = |size: f64| text(&size.into());
    let change = change.as_f64();
    change.map_or(format::MISSING.into(), |change| {
        format::change(change, '-', text)
    })
}

pub fn moment(answer: &Value) -> String {
    let program = |value: &Value| match answer["programs_ranked_by"].as_str() {
        Some("memory_bytes") => format::bytes(value.as_f64().map(|value| value as u64)),
        Some("io_bytes_per_second") => rate(value),
        _ => percent(value),
    };
    let row = |title: String, of: &Value, text: &dyn Fn(&Value) -> String| {
        let change = signed(&of["change"], text);
        let mean = |period: &str| text(&of[period]["average"]);
        vec![title, mean("before"), mean("during"), mean("after"), change]
    };
    let mut rows = vec![row(name(&answer["label"]), answer, &|value| {
        reading(answer, value)
    })];
    let programs = items(&answer["programs"]);
    rows.extend(programs.map(|of| row(name(&of["name"]), of, &program)));
    let head = ["", "Before", "During", "After", "Change"];
    let mut text = format!(
        "{} {} at {}\n\n{}",
        name(&answer["label"]),
        reading(answer, &answer["value"]),
        local(&answer["at_utc"]),
        table(1, &head, rows)
    );
    for (title, key) in [("Used most", "used_most"), ("Rose most", "rose_most")] {
        if answer[key].is_string() {
            text += &format!("\n{title} during it: {}", name(&answer[key]));
        }
    }
    if answer["used_most"].is_string() {
        text += "\n";
    }
    let used = &answer["disk_programs"];
    if used.is_object() {
        let users = items(&used["programs"]);
        let mut rows: Vec<_> = users
            .map(|user| disk_user(name(&user["name"]), user))
            .collect();
        rows.push(disk_user("Others".into(), &used["others"]));
        rows.push(disk_user("Whole disk".into(), used));
        text += "\n";
        text += &table(1, &["On the disk, during", "Read", "Write"], rows);
    }
    if let Some(seconds) = answer["no_readings_before_seconds"].as_f64() {
        text += &format!("\nNo readings for {seconds:.0} s before it\n");
    }
    let hung: Vec<String> = items(&answer["not_responding"]).map(name).collect();
    if !hung.is_empty() {
        text += &format!("\nNot responding: {}\n", hung.join(", "));
    }
    let changed = [("Started", "started"), ("Ended", "ended")].map(|(title, key)| {
        let named = items(&answer[key]["processes"]);
        let mut named: Vec<_> = named
            .map(|of| format!("{} ({})", name(&of["name"]), of["pid"]))
            .collect();
        if let Some(others @ 1..) = answer[key]["others"].as_u64() {
            named.push(format!("and {others} more"));
        }
        (title, named.join(", "))
    });
    let changed: Vec<_> = changed
        .into_iter()
        .filter(|(_, named)| !named.is_empty())
        .collect();
    if !changed.is_empty() {
        text += "\n";
        text += &pairs(&changed);
    }
    text
}

pub fn update(answer: &Value) -> String {
    let current = name(&answer["version"]);
    // Whole, because it is there to be opened.
    let page = cut(answer["page"].as_str().unwrap_or_default(), usize::MAX);
    match answer["newer_version"].as_str() {
        None => format!("ResourceMon {current} is the newest version.\n"),
        // There the new app is in place already.
        Some(newer) if answer["installing"] == true && cfg!(target_os = "macos") => {
            format!(
                "ResourceMon {newer} is installed. If the app is open, close it and open it again.\n"
            )
        }
        Some(newer) if answer["installing"] == true => {
            format!("The installer of ResourceMon {newer} has started.\n")
        }
        Some(newer) => format!("ResourceMon {newer} is available, this is {current}. See {page}\n"),
    }
}

pub fn incidents(answer: &Value) -> String {
    let rows: Vec<Vec<String>> = items(&answer["incidents"])
        .map(|incident| {
            // Whole, because it is needed to open the file.
            let file = incident["file"].as_str().unwrap_or_default();
            let file = file.replace(|c: char| c.is_control(), "?");
            vec![
                local(&incident["saved_utc"]),
                file,
                sentence(&incident["reason"]),
            ]
        })
        .collect();
    if rows.is_empty() {
        return "There are no saved incidents.\n".into();
    }
    table(3, &["Saved", "File", "Reason"], rows)
}

pub fn incident(answer: &Value) -> String {
    let about = pairs(&[
        ("Reason", sentence(&answer["reason"])),
        ("Saved", local(&answer["saved_utc"])),
        ("System", name(&answer["os"])),
        ("Processor", name(&answer["cpu_model"])),
    ]);
    let mut text = format!("{about}\n{}", moment(&answer["moment"]));
    let events: Vec<Vec<String>> = items(&answer["windows_events"]["events"])
        .map(event)
        .collect();
    if !events.is_empty() {
        text += "\n";
        text += &table(3, &["Time", "Windows event", "About"], events);
    }
    text
}

pub fn compare(answer: &Value) -> String {
    let change = &answer["change_second_minus_first"];
    let row = |title: &str, value: &dyn Fn(&Value) -> Value, change: &Value| {
        let sides = ["first", "second"].map(|side| reading(answer, &value(&answer[side])));
        let change = signed(change, |value| reading(answer, value));
        let [first, second] = sides;
        vec![title.into(), first, second, change]
    };
    let rows = vec![
        row(
            "Average",
            &|side| side["average"].clone(),
            &change["average"],
        ),
        row("Peak", &|side| side["most"].clone(), &change["most"]),
        row(
            "Around the moment",
            &|side| side["moment"]["during"]["average"].clone(),
            &change["during_moment"],
        ),
    ];
    let about = ["first", "second"].map(|side| {
        let incident = &answer[side]["incident"];
        format!(
            "{}, {}",
            sentence(&incident["reason"]),
            local(&incident["saved_utc"])
        )
    });
    let [first, second] = about;
    format!(
        "{}\n{}",
        pairs(&[("First", first), ("Second", second)]),
        table(
            1,
            &[
                &name(&answer["first"]["moment"]["label"]),
                "First",
                "Second",
                "Change"
            ],
            rows
        )
    )
}

pub fn sample(answer: &Value) -> String {
    let row = |label: String, metric: &Value| {
        let value = |key: &str| reading(metric, &metric[key]);
        vec![label, value("average"), value("least"), value("most")]
    };
    let metrics = items(&answer["metrics"]).filter(|metric| metric["observations"] != 0);
    let rows = metrics
        .map(|metric| row(name(&metric["label"]), metric))
        .collect();
    let mut text = table(1, &["", "Average", "Lowest", "Highest"], rows);
    let process = &answer["process"];
    if process.is_object() {
        let amount = |unit: &Value, value: &Value| match unit.as_str() {
            Some("memory_bytes" | "bytes") => {
                format::bytes(value.as_f64().map(|value| value as u64))
            }
            Some("io_bytes_per_second" | "network_bytes_per_second") => rate(value),
            Some("count") => value
                .as_f64()
                .map_or(format::MISSING.into(), |value| format!("{value:.0}")),
            _ => percent(value),
        };
        let metrics = items(&process["metrics"]).filter(|metric| metric["observations"] != 0);
        let rows = metrics.map(|metric| {
            let value = |key: &str| amount(&metric["unit"], &metric[key]);
            vec![
                name(&metric["metric"]),
                value("average"),
                value("least"),
                value("most"),
            ]
        });
        let title = format!("{} ({})", name(&process["name"]), process["pid"]);
        let rows = rows.collect();
        text += &format!(
            "\n{}",
            table(1, &[&title, "Average", "Lowest", "Highest"], rows)
        );
    }
    text
}

fn amount(finding: &Value, key: &str) -> String {
    let unit = finding["unit"].as_str().unwrap_or_default();
    let space = if unit.starts_with('%') { "" } else { " " };
    finding[key]
        .as_f64()
        .map_or(format::MISSING.into(), |value| {
            format!("{value:.1}{space}{unit}")
        })
}

/// A sentence of this program, which needs no cleaning.
fn whole(value: &Value) -> &str {
    value.as_str().unwrap_or(format::MISSING)
}

pub fn failures(answer: &Value) -> String {
    let mut text = crashes(answer);
    let shutdowns = &answer["unexpected_shutdowns"];
    if shutdowns["count"] != 0 {
        text += &format!(
            "\nUnexpected shutdowns: {}, the last at {}\n",
            count(&shutdowns["count"]),
            local(&shutdowns["last_utc"])
        );
    }
    if answer["moment_utc"].is_string() {
        text += &format!("\nAround {}:\n", local(&answer["moment_utc"]));
        text += &events_around(answer);
    }
    text.push('\n');
    if answer["resources"].is_object() {
        text += &diagnosis(&answer["resources"]);
    } else {
        text += &format!("Resources: {}\n", whole(&answer["resources_missing"]));
    }
    text + "\n" + whole(&answer["next_check"]) + "\n"
}

fn events_around(answer: &Value) -> String {
    let events = items(&answer["events_around"]).map(|event| {
        let label = sentence(&event["label"]);
        format!("    {}  {label}\n", local(&event["timestamp_utc"]))
    });
    events.collect()
}

pub fn diagnosis(answer: &Value) -> String {
    let mut text = format!(
        "{} to {}, from {}.\n\n",
        local(&answer["from_utc"]),
        local(&answer["to_utc"]),
        match answer["source"].as_str() {
            Some("now") => "readings of now",
            Some(source) => source,
            None => format::MISSING,
        }
    );
    if answer["requested_utc"].is_string() {
        text = format!("Asked about {}.\n{text}", local(&answer["requested_utc"]));
    }
    let findings: Vec<&Value> = items(&answer["findings"]).collect();
    if findings.is_empty() {
        text += match answer["evidence"].as_str() {
            Some("insufficient") => {
                "There are too few readings to tell whether anything was near its limit.\n"
            }
            Some("partial") => "Nothing that was observed enough was near its limit.\n",
            _ => "Nothing that was measured was near its limit.\n",
        };
    }
    let observed = |of: &Value| {
        let share = of["coverage_percent"].as_f64()?;
        Some(format!("{share:.0}% observed"))
    };
    for finding in findings {
        text += &sentence(&finding["label"]);
        if finding["average"].is_number() {
            text += &format!(
                ": {}. Average {}, peak {}, limit {}",
                sentence(&finding["level"]),
                amount(finding, "average"),
                amount(finding, "peak"),
                amount(finding, "limit")
            );
        }
        if let Some(observed) = observed(finding) {
            text += &format!(", {observed}");
        }
        text.push('\n');
        if finding["about"].is_string() {
            text += &format!("    {}\n", whole(&finding["about"]));
        }
        if finding["evidence"] == "insufficient" {
            let requested = observed(&finding["requested_time"]);
            text += &format!(
                "    Mostly from nearby readings. Of the requested time itself: {}\n",
                requested.unwrap_or(format::MISSING.into())
            );
        }
        let programs: Vec<String> = items(&finding["programs"])
            .map(|program| name(&program["name"]))
            .collect();
        if !programs.is_empty() {
            text += &format!("    Used most by {}\n", programs.join(", "));
            if finding["programs_scope"].is_string() {
                text += &format!("    Counted: {}\n", whole(&finding["programs_scope"]));
            }
        }
    }
    let list = |key: &str| {
        let label = |value: &Value| {
            let label = value["label"].as_str().or(value.as_str()).map(clean)?;
            let requested = &value["requested_time"];
            let observed = observed(if requested.is_object() {
                requested
            } else {
                value
            });
            Some(observed.map_or(label.clone(), |observed| format!("{label} ({observed})")))
        };
        items(&answer[key])
            .filter_map(label)
            .collect::<Vec<_>>()
            .join(", ")
    };
    for (title, key) in [
        ("Normal", "normal"),
        ("Too little evidence", "insufficient_evidence"),
        ("Not available", "unavailable"),
    ] {
        let list = list(key);
        if !list.is_empty() {
            text += &format!("\n{title}: {list}");
        }
    }
    if answer["evidence_note"].is_string() {
        text += &format!("\n{}", whole(&answer["evidence_note"]));
    }
    let nearby: Vec<String> = items(&answer["spikes_nearby_utc"]).map(local).collect();
    if !nearby.is_empty() {
        text += &format!(
            "\nThe programs of peaks nearby are kept. Ask about {}",
            nearby.join(", ")
        );
    }
    for target in items(&answer["network_answers"]) {
        let [replies, missing] =
            ["replies", "timeouts"].map(|key| target[key].as_u64().unwrap_or(0));
        text += &format!(
            "\nAddress {}: {missing} of {} answers missing",
            count(&target["target"]),
            replies + missing
        );
        if let Some(average) = target["average_milliseconds"].as_f64() {
            text += &format!(", {average:.0} ms on average");
        }
    }
    let events = events_around(answer);
    if !events.is_empty() {
        text += &format!("\n\nIn the logs of the system:\n{}", events.trim_end());
    }
    text + "\n\nThis shows what was busy, not what caused a problem.\n"
}

pub fn recorded(answer: &Value) -> String {
    format!(
        "{} samples from {} to {}\n",
        answer["observations"],
        local(&answer["first_utc"]),
        local(&answer["last_utc"])
    )
}

pub fn captured(answer: &Value) -> String {
    let captures = items(&answer["captures"]);
    let rows: Vec<Vec<String>> = captures
        .map(|capture| {
            let file = capture["file"].as_str().unwrap_or("not saved").to_owned();
            vec![
                local(&capture["timestamp_utc"]),
                file,
                sentence(&capture["reason"]),
            ]
        })
        .collect();
    let ended = format!(
        "Ended: {}, {} saved.\n",
        sentence(&answer["state"]),
        answer["saved"]
    );
    if rows.is_empty() {
        return ended;
    }
    format!(
        "{ended}\n{}",
        table(3, &["Noticed", "File", "Reason"], rows)
    )
}

pub fn rules(answer: &Value) -> String {
    let rows = items(&answer["rules"]).map(|rule| {
        let limit = match (rule["limit"].as_f64(), rule["unit"].as_str()) {
            (Some(limit), Some(unit)) if unit.starts_with(['%', '/']) => format!("{limit}{unit}"),
            (Some(limit), Some(unit)) => format!("{limit} {unit}"),
            _ => String::new(),
        };
        let label = match (rule["program"].as_str(), rule["address"].as_u64()) {
            (Some(program), _) => format!("{}: {}", clean(program), name(&rule["label"])),
            (_, Some(number)) => format!("Address {number}: {}", name(&rule["label"])),
            _ => name(&rule["label"]),
        };
        let yes =
            |value: &Value, yes: &str, no: &str| if value == true { yes } else { no }.to_owned();
        vec![
            yes(&rule["on"], "on", "off"),
            label,
            limit,
            match rule["address"].is_null() {
                true => format!("{} s", rule["seconds"]),
                false => format!("{} in a row", rule["seconds"]),
            },
            yes(&rule["only_notifies"], "notifies", "captures"),
        ]
    });
    let watching = if answer["watching"] == true {
        "The app watches the rules that are on"
    } else {
        "Automatic captures are off, so no rule is watched"
    };
    format!(
        "{watching}. A rule waits {} min after it fired.\n\n{}",
        answer["cooldown_minutes"],
        table(2, &["", "Watches", "Limit", "For", "Then"], rows.collect())
    )
}

pub fn recorder(answer: &Value) -> String {
    let moments = items(&answer["kept_moments"]);
    let moments: Vec<Vec<String>> = moments
        .map(|one| vec![local(&one["timestamp_utc"]), sentence(&one["reason"])])
        .collect();
    let moments = if moments.is_empty() {
        String::new()
    } else {
        format!(
            "\n{}\nAsk about one with `resourcemon diagnose --at`.\n",
            table(2, &["Kept moment", "Reason"], moments)
        )
    };
    let on = |key: &str| {
        if answer[key] == true {
            "saved"
        } else {
            "not saved"
        }
        .to_owned()
    };
    pairs(&[
        ("Detailed history", on("saves_detailed_history")),
        ("Newest reading", local(&answer["newest_detail_utc"])),
        ("One-minute trends", on("saves_trends")),
        ("Usage by program", on("saves_usage")),
        ("Programs of spikes", on("saves_spikes")),
        ("Programs by minute", on("saves_programs_by_minute")),
        ("First minute", local(&answer["first_trend_utc"])),
        ("Last minute", local(&answer["last_trend_utc"])),
    ]) + &moments
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn columns_line_up_and_names_cannot_control_the_terminal() {
        let rows = vec![
            vec![clean("a\u{1b}[31m"), "1".into()],
            vec!["längst".into(), "100".into()],
        ];
        assert_eq!(
            table(1, &["N", "V"], rows),
            "N         V\na?[31m    1\nlängst  100\n"
        );
        assert_eq!(clean(&"x".repeat(50)).chars().count(), WIDTH);
    }

    #[test]
    fn columns_line_up_after_wide_characters() {
        let rows = [["微信", "1"], ["abcd", "2"]].map(|row| row.map(String::from).to_vec());
        let text = table(1, &["Name", "N"], rows.to_vec());
        assert_eq!(text, "Name  N\n微信  1\nabcd  2\n");
    }

    #[test]
    fn the_page_of_an_update_is_whole() {
        let page = "https://github.com/galenblakeman/ResourceMon/releases/latest";
        let answer = json!({ "version": "8.0.0", "newer_version": "8.1.0", "page": page });
        assert!(update(&answer).ends_with(&format!("See {page}\n")));
    }

    #[test]
    fn long_times_are_summed_up_and_missing_readings_are_a_dash() {
        let point =
            |value: Value| json!({ "timestamp_utc": "2026-01-01T00:00:00Z", "value": value });
        let mut points = vec![point(Value::Null)];
        points.extend((0..99).map(|_| point(json!(50.0))));
        let answer = json!({ "metric": "cpu_percent", "label": "CPU", "points": points });
        let text = history(&answer);
        assert_eq!(text.lines().count(), 3 + LINES);
        assert!(text.contains("average –"));
        let empty = json!({ "metric": "cpu_percent", "points": [point(Value::Null)] });
        assert!(history(&empty).lines().last().unwrap().ends_with("–"));
    }

    #[test]
    fn lists_without_traffic_say_why() {
        for received in [Value::Null, json!(0)] {
            let process = json!({ "pid": 1, "received_bytes_per_second": received });
            let program = json!({ "received_bytes": received });
            let known = !received.is_null();
            let answer = json!({ "processes": [process, { "pid": 2 }], "programs": [program] });
            assert_eq!(processes(&answer).ends_with(NO_TRAFFIC), !known);
            assert_eq!(usage(&answer).ends_with(NO_TRAFFIC), !known);
        }
        assert_eq!(processes(&json!({})), "No process matches.\n");
        assert!(!usage(&json!({ "programs": [] })).ends_with(NO_TRAFFIC));
    }

    #[test]
    fn traffic_and_the_service_tell_what_they_know() {
        let missing = json!({ "traffic_note": "Nobody counts.", "programs": [] });
        assert_eq!(traffic(&missing), "Nobody counts.\n");
        let answer = json!({
            "observed_seconds": 20.0, "received_bytes": 2048.0, "sent_bytes": 0.0, "matching": 3,
            "programs": [{
                "name": "a", "received_bytes": 1024.0, "sent_bytes": 0.0,
                "received_bytes_per_second": 1000.0, "sent_bytes_per_second": null,
            }],
        });
        let text = traffic(&answer);
        assert!(text.contains("1 of 3 programs"), "{text}");
        assert!(
            text.contains("received 2.0 KiB and sent 0 B in 20.0 s"),
            "{text}"
        );
        let state = |state: Value| background(&json!({ "state": state, "answers": false }));
        assert!(state(json!("stopped")).contains("does not run"));
        assert!(state(json!("missing")).contains("not installed"));
        assert!(state(json!("running")).contains("does not answer this user"));
        assert!(state(Value::Null).starts_with("Not known"));
    }

    #[test]
    fn a_diagnosis_tells_what_was_busy_and_what_is_not_known() {
        let answer = json!({
            "source": "now",
            "findings": [{
                "label": "CPU", "level": "at limit", "average": 95.0, "peak": 99.0, "limit": 90.0,
                "unit": "percent", "programs": [{ "name": "a.exe" }, { "name": "b\u{1b}.exe" }],
            }, { "label": "app is not responding" }],
            "normal": [{ "label": "Memory" }],
            "unavailable": ["gpu"],
            "network_answers": [
                { "target": 1, "replies": 3, "timeouts": 1, "average_milliseconds": 20.4 },
                { "target": 2, "replies": 0, "timeouts": 4 },
            ],
        });
        let text = diagnosis(&answer);
        for part in [
            "from readings of now",
            ": at limit. Average 95.0 ",
            "Used most by a.exe, b?.exe",
            "\nNormal: Memory",
            "\nNot available: gpu",
            "Address 1: 1 of 4 answers missing, 20 ms on average",
            "Address 2: 4 of 4 answers missing\n",
        ] {
            assert!(text.contains(part), "no {part:?} in {text}");
        }
        let nothing = diagnosis(&json!({ "source": "incident" }));
        assert!(nothing.contains("from incident") && nothing.contains("Nothing that was measured"));
        assert!(!nothing.contains("Normal:") && !nothing.contains("Address"));

        let nearby = json!({ "observed_seconds": 0.0, "coverage_percent": 0.0 });
        let little = diagnosis(&json!({
            "source": "one-minute trends",
            "requested_utc": "2026-01-01T00:00:00Z",
            "evidence": "insufficient",
            "evidence_note": "Too few.",
            "insufficient_evidence": [{ "label": "CPU", "requested_time": nearby }],
        }));
        for part in [
            "Asked about",
            "too few readings",
            "Too little evidence: CPU (0% observed)",
            "\nToo few.",
        ] {
            assert!(little.contains(part), "no {part:?} in {little}");
        }
        assert!(!little.contains("Normal") && !little.contains("Nothing that was"));
        let disk = diagnosis(&json!({
            "source": "incident",
            "findings": [{
                "label": "Disk (D:)", "level": "at limit", "average": 99.0, "coverage_percent": 40.0,
                "programs": [{ "name": "a.exe" }], "programs_scope": "all files",
                "evidence": "insufficient", "requested_time": nearby,
            }],
        }));
        for part in [
            ", 40% observed\n",
            "itself: 0% observed\n",
            "Counted: all files\n",
        ] {
            assert!(disk.contains(part), "no {part:?} in {disk}");
        }

        let failed = failures(&json!({
            "unexpected_shutdowns": { "count": 0 },
            "resources": answer,
            "next_check": "Look again.",
        }));
        assert!(!failed.contains("Unexpected shutdowns") && failed.contains("a.exe"));
        assert!(failed.ends_with("Look again.\n"));
        let failed = failures(&json!({
            "unexpected_shutdowns": { "count": 2 },
            "moment_utc": "2026-01-01T00:00:00Z",
            "events_around": [{ "label": "Disk error" }],
            "resources_missing": "Nothing was recorded.",
        }));
        assert!(failed.contains("Unexpected shutdowns: 2") && failed.contains("Disk error"));
        assert!(failed.contains("Resources: Nothing was recorded."));
    }

    #[test]
    fn changes_have_a_sign() {
        let answer = json!({
            "metric": "cpu_percent",
            "label": "CPU",
            "programs_ranked_by": "memory_bytes",
            "value": 90.0,
            "change": 80.0,
            "programs": [{ "name": "a", "during": { "average": 1024.0 }, "change": -1024.0 }],
            "used_most": "a",
            "rose_most": null,
            "started": { "processes": [{ "name": "new.exe", "pid": 7 }], "others": 2 },
        });
        let text = moment(&answer);
        assert!(text.contains("Started  new.exe (7), and 2 more"), "{text}");
        assert!(!text.contains("Ended"), "{text}");
        assert!(text.contains("\nUsed most during it: a\n"), "{text}");
        assert!(!text.contains("Rose most"), "{text}");
        assert!(text.contains("+80.0 points"), "{text}");
        assert_eq!(signed(&json!(-0.04), percent), "+0.0 points");
        assert_eq!(signed(&json!(-0.06), percent), "-0.1 points");
        assert!(text.contains("-1.0 KiB"), "{text}");
    }
}
