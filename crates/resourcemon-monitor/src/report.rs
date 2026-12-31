//! Answers as JSON, the same from the command line and the MCP server.
//!
//! Amounts are plain numbers in the unit that their name ends with, times are universal, and `null` means that a
//! reading is unavailable. Command lines, user names and paths are never part of an answer.

use std::{collections::BTreeMap, sync::Arc, time::SystemTime};

use resourcemon_core::{
    App, BoardSensorKind, Connections, DiskSample, DiskUser, Endpoints, Event, EventKind, Events,
    Failure, GROWTH_BYTES, GROWTH_HOURS, GpuSample, Growth, History, NetworkSample, Periods,
    ProbeOutcome, Probes, ProcessKey, ProcessQuery, ProcessSample, Protocol, RUNNING, Service,
    ServiceGroup, Signature, Snapshot, SortKey, StartMode, Startup, StartupApp, SystemInfo,
    SystemSample, TRAFFIC_SPAN, Traffic, Trend, Usage, UsageTotals, Used, any_name, arrange,
    by_program, compare, disk_use, leaders, milliseconds, port_owners, service_groups,
};
use resourcemon_storage::{Header, Reader, Recording};
use serde_json::{Map, Value, json};

use crate::{
    captures::{self, Incident},
    devices::{Devices, Resource},
    format,
    lang::mark,
    measures::{self, MEASURES, time},
    saved::Saved,
    settings::Monitoring,
    spikes::freezes_first,
};

/// Why there are no events and no crashes.
pub const ONLY_WINDOWS: &str = mark("ResourceMon can read these only on Windows.");
pub const NO_STARTUP: &str = "ResourceMon cannot list these on this system yet.";
pub const NO_SERVICES: &str = if cfg!(target_os = "macos") {
    "The jobs of launchd could not be read."
} else {
    "The services of this system could not be read."
};
pub const NO_CONNECTIONS: &str = "ResourceMon cannot read connections on this system yet.";
/// The longest text to search for, in characters.
pub const MAX_FILTER: usize = 256;

/// The processes of now, none if they could not be listed.
pub fn list(live: &Snapshot) -> &[ProcessSample] {
    live.processes.as_deref().unwrap_or_default()
}

/// Goes up when the meaning of a field changes or one goes away.
pub const SCHEMA: u32 = 1;
/// Names come from other programs and from files, so they have a limit.
const MAX_NAME: usize = 256;

/// What processes can be sorted by.
pub const SORTS: [(&str, SortKey); 10] = [
    ("cpu", SortKey::Cpu),
    ("memory", SortKey::Memory),
    ("gpu", SortKey::Gpu),
    ("io", SortKey::Io),
    ("network", SortKey::Network),
    ("threads", SortKey::Threads),
    ("handles", SortKey::Handles),
    ("gpu-memory", SortKey::GpuMemory),
    ("name", SortKey::Name),
    ("pid", SortKey::Pid),
];

pub fn sort_key(name: &str) -> Result<SortKey, String> {
    let found = SORTS.iter().find(|(key, _)| *key == name.trim());
    found.map(|(_, key)| *key).ok_or_else(|| {
        let names = SORTS.map(|(key, _)| key).join(", ");
        format!("Processes cannot be sorted by that. Use {names}.")
    })
}

/// Part of a longer list.
#[derive(Debug, Clone, Copy)]
pub struct Page {
    pub offset: usize,
    pub limit: usize,
    /// How many programs to name for each moment.
    pub top: usize,
}

/// Three decimals are more than any reading is worth.
pub(crate) fn number(value: Option<impl Into<f64>>) -> Value {
    let value = value.map(Into::into).filter(|value| value.is_finite());
    value.map_or(Value::Null, |value| {
        // Adding zero makes a negative zero a normal one.
        json!((value * 1_000.0).round() / 1_000.0 + 0.0)
    })
}

pub(crate) fn gibibytes(bytes: Option<u64>) -> Value {
    number(bytes.map(|bytes| bytes as f64 / 1_073_741_824.0))
}

pub(crate) fn name(text: &str) -> String {
    text.chars().take(MAX_NAME).collect()
}

pub(crate) fn utc(time: Option<SystemTime>) -> Value {
    time.map_or(Value::Null, |time| json!(format::utc(time)))
}

/// Adds what every answer has.
fn answer(when: Option<SystemTime>, mut value: Value) -> Value {
    value["schema_version"] = json!(SCHEMA);
    value["timestamp_utc"] = utc(when);
    value
}

/// Everything about the machine in one sample.
pub fn snapshot(info: &SystemInfo, sample: &SystemSample, devices: &Devices) -> Value {
    let selected = |resource| devices.disk(resource, sample).map(|disk| name(&disk.id));
    answer(
        sample.time,
        json!({
            "system": {
                "os": info.os,
                "architecture": info.architecture,
                "uptime_seconds": sample.uptime_seconds,
            },
            "cpu": cpu(info, sample),
            "memory": memory(sample),
            "disks": sample.disks.iter().map(disk).collect::<Vec<_>>(),
            "networks": sample.networks.iter().map(network).collect::<Vec<_>>(),
            "gpus": sample.gpus.iter().map(gpu).collect::<Vec<_>>(),
            "board": {
                "temperatures": board(sample, BoardSensorKind::Temperature, "temperature_celsius"),
                "fans": board(sample, BoardSensorKind::Fan, "rpm"),
                "voltages": board(sample, BoardSensorKind::Voltage, "volts"),
            },
            // What the gauges of the app show.
            "selected": {
                "disk": selected(Resource::Disk(0)),
                "second_disk": selected(Resource::Disk(1)),
                "third_disk": selected(Resource::Disk(2)),
                "fourth_disk": selected(Resource::Disk(3)),
                "network": devices.network(sample).map(|network| name(&network.id)),
                "gpu": devices.gpu(sample).map(|gpu| name(&gpu.name)),
            },
        }),
    )
}

/// One part of a [`snapshot`].
pub fn section(mut snapshot: Value, part: &str) -> Value {
    let mut value = json!({});
    for key in ["schema_version", "timestamp_utc", part] {
        value[key] = snapshot[key].take();
    }
    value
}

fn cpu(info: &SystemInfo, sample: &SystemSample) -> Value {
    let cpu = &sample.cpu;
    json!({
        "model": info.cpu_model,
        "physical_cores": info.physical_cores,
        "logical_processors": info.logical_processors,
        "percent": number(cpu.total),
        "kernel_percent": number(cpu.kernel),
        "user_percent": number(cpu.user),
        "clock_mhz": number(cpu.clock_mhz),
        "temperature_celsius": number(cpu.temperature),
        "package_power_watts": number(cpu.power),
        "performance_limit_percent": number(cpu.performance_limit),
        "thermal_zones": cpu.zones.iter().map(|zone| json!({
            "name": name(&zone.name),
            "temperature_celsius": number(Some(zone.celsius)),
        })).collect::<Vec<_>>(),
        "logical_percent": cpu.logical.iter().map(|value| number(Some(*value))).collect::<Vec<_>>(),
    })
}

fn board(sample: &SystemSample, kind: BoardSensorKind, unit: &str) -> Vec<Value> {
    let sensors = sample.board.iter().filter(|sensor| sensor.kind == kind);
    let sensors = sensors.map(|sensor| {
        json!({
            "name": name(&sensor.name),
            unit: number(Some(sensor.value)),
        })
    });
    sensors.collect()
}

fn memory(sample: &SystemSample) -> Value {
    let memory = &sample.memory;
    if memory.total == 0 {
        return Value::Null;
    }
    json!({
        "total_bytes": memory.total,
        "used_bytes": memory.used,
        "available_bytes": memory.available,
        "total_gib": gibibytes(Some(memory.total)),
        "used_gib": gibibytes(Some(memory.used)),
        "available_gib": gibibytes(Some(memory.available)),
        "used_percent": number(memory.used_percent()),
        "swap_total_bytes": memory.swap_total,
        "swap_used_bytes": memory.swap_used,
        "committed_bytes": memory.committed,
        "commit_limit_bytes": memory.commit_limit,
        "committed_percent": number(memory.committed_percent()),
        "paging_reads_per_second": number(memory.paging),
        "standby_bytes": memory.standby,
        "modified_bytes": memory.modified,
        "free_bytes": memory.free,
        "compression_store_bytes": memory.compressed,
        "cached_bytes": memory.cached,
        "pressure_percent": number(memory.pressure),
        "pressure_level": memory.pressure_level,
    })
}

fn disk(disk: &DiskSample) -> Value {
    json!({
        "id": name(&disk.id),
        "name": name(&disk.name),
        "total_bytes": disk.total,
        "available_bytes": disk.available,
        "total_gib": gibibytes(Some(disk.total)),
        "available_gib": gibibytes(Some(disk.available)),
        "used_percent": number(disk.used_percent()),
        "active_percent": number(disk.active),
        "read_bytes_per_second": number(disk.read),
        "write_bytes_per_second": number(disk.write),
        "combined_bytes_per_second": number(disk.read.zip(disk.write).map(|(read, write)| read + write)),
        "response_milliseconds": number(disk.response_ms),
        "queue_length": number(disk.queue),
        "temperature_celsius": number(disk.temperature),
        "health": disk.health.map(|health| json!({
            "life_used_percent": health.used_percent,
            "spare_percent": health.spare_percent,
            "warning": health.warning,
        })),
        "programs": disk.users.as_deref().map(|users| users.iter().map(disk_user).collect::<Vec<_>>()),
    })
}

/// What one program did that reached the disk.
fn disk_user(user: &DiskUser) -> Value {
    json!({
        "name": name(&user.name),
        "read_bytes_per_second": number(Some(user.read)),
        "write_bytes_per_second": number(Some(user.write)),
    })
}

/// Who used a disk around a moment. Null if that was not counted then.
fn disk_programs(history: &History, at: f64, disk: &str) -> Value {
    disk_use(history, at, disk).map_or(Value::Null, |used| {
        let (read, write) = used.rest();
        json!({
            "samples": used.samples,
            "read_bytes_per_second": number(used.read),
            "write_bytes_per_second": number(used.write),
            "programs": used.users.iter().map(disk_user).collect::<Vec<_>>(),
            "others": {
                "read_bytes_per_second": number(read),
                "write_bytes_per_second": number(write),
            },
        })
    })
}

fn network(network: &NetworkSample) -> Value {
    json!({
        "name": name(&network.id),
        "receive_bytes_per_second": number(network.receive),
        "send_bytes_per_second": number(network.transmit),
        "received_bytes": network.total_received,
        "sent_bytes": network.total_transmitted,
        "link_bits_per_second": network.link_bits_per_second,
    })
}

fn gpu(gpu: &GpuSample) -> Value {
    json!({
        "name": name(&gpu.name),
        "percent": number(gpu.usage),
        "busiest_engine": gpu.engine.as_deref().map(name),
        "memory_used_bytes": gpu.memory_used,
        "memory_total_bytes": gpu.memory_total,
        "memory_used_gib": gibibytes(gpu.memory_used),
        "memory_total_gib": gibibytes(gpu.memory_total),
        "shared_memory_used_bytes": gpu.memory_shared,
        "temperature_celsius": number(gpu.temperature),
        "fan_rpm": gpu.fan_rpm,
        "power_percent_of_limit": number(gpu.power_percent),
        "power_watts": number(gpu.power),
        "graphics_clock_mhz": number(gpu.clock_mhz),
        "warning_temperature_celsius": number(gpu.warning),
        "maximum_temperature_celsius": number(gpu.maximum),
    })
}

/// A page of the processes that a query finds.
pub fn processes(
    when: Option<SystemTime>,
    processes: &[ProcessSample],
    query: &ProcessQuery,
    page: Page,
) -> Value {
    let rows = arrange(processes, query).shown;
    let shown = rows.iter().skip(page.offset).take(page.limit);
    let shown: Vec<&ProcessSample> = shown
        .flat_map(|row| &row.members)
        .map(|index| &processes[*index])
        .collect();
    answer(
        when,
        json!({
            "running": processes.len(),
            "matching": rows.len(),
            "next_offset": next(page, rows.len()),
            "processes": shown.iter().map(|one| process(one)).collect::<Vec<_>>(),
            "program_totals": program_totals(processes, &shown),
        }),
    )
}

/// What all processes of a program use together, also those on other pages, for each program of a page that runs more
/// than once. A total is unavailable if the reading of one process is.
fn program_totals(processes: &[ProcessSample], shown: &[&ProcessSample]) -> Vec<Value> {
    let mut names: Vec<&Arc<str>> = Vec::new();
    for process in shown {
        if !names.contains(&&process.name) {
            names.push(&process.name);
        }
    }
    let totals = names.into_iter().filter_map(|program| {
        let same = processes.iter().filter(|process| process.name == *program);
        let same: Vec<&Usage> = same.map(|process| &process.usage).collect();
        let sum = |read: fn(&Usage) -> Option<f64>| {
            number(same.iter().map(|usage| read(usage)).sum::<Option<f64>>())
        };
        let count = |read: fn(&Usage) -> Option<u32>| {
            let all = same.iter().map(|usage| read(usage).map(u64::from));
            json!(all.sum::<Option<u64>>())
        };
        let memory = same.iter().map(|usage| usage.memory).sum::<Option<u64>>();
        (same.len() > 1).then(|| {
            json!({
                "name": name(program),
                "process_count": same.len(),
                "cpu_percent": sum(|usage| usage.cpu.map(f64::from)),
                "memory_bytes": memory,
                "memory_gib": gibibytes(memory),
                "read_bytes_per_second": sum(|usage| usage.read),
                "write_bytes_per_second": sum(|usage| usage.write),
                "threads": count(|usage| usage.threads),
                "handles": count(|usage| usage.handles),
            })
        })
    });
    totals.collect()
}

/// Adds why traffic is missing, if it is known of no process. `why` can take a while.
pub fn explain_traffic(value: &mut Value, processes: &[ProcessSample], why: fn() -> &'static str) {
    let known = |process: &ProcessSample| process.usage.network().is_some();
    if !processes.iter().any(known) {
        value["traffic_note"] = json!(why());
    }
}

fn next(page: Page, count: usize) -> Option<usize> {
    Some(page.offset.saturating_add(page.limit)).filter(|next| *next < count)
}

fn process(process: &ProcessSample) -> Value {
    let usage = &process.usage;
    json!({
        "pid": process.key.pid,
        // As text, because many programs read numbers in JSON with too few digits for it.
        "start_token": process.key.started.to_string(),
        "name": name(&process.name),
        "title": name(process.title()),
        "responding": process.hung.map(|hung| !hung),
        "cpu_percent": number(usage.cpu),
        "gpu_percent": number(usage.gpu),
        "gpu_engine": usage.gpu_engine.as_deref().map(name),
        "memory_bytes": usage.memory,
        "memory_gib": gibibytes(usage.memory),
        "private_memory_bytes": process.private,
        "gpu_memory_bytes": usage.gpu_memory,
        "read_bytes_per_second": number(usage.read),
        "write_bytes_per_second": number(usage.write),
        "received_bytes_per_second": number(usage.received),
        "sent_bytes_per_second": number(usage.sent),
        "threads": usage.threads,
        "handles": usage.handles,
    })
}

/// A process by its ID, and by its start token if someone wants to be sure that it is still the same.
pub fn lifetime<'a>(
    processes: &'a [ProcessSample],
    pid: u32,
    token: Option<&str>,
) -> Result<&'a ProcessSample, String> {
    let found = processes.iter().find(|process| process.key.pid == pid);
    let found = found.ok_or("No process has this ID now.")?;
    if token.is_some_and(|token| token != found.key.started.to_string()) {
        return Err("The process ended, and another one has its ID now.".into());
    }
    Ok(found)
}

/// Who signed the program of a process. Its path is not told, because it can contain a user name.
pub fn signature(process: &ProcessSample, signature: &Signature) -> Value {
    let (status, signer) = match signature {
        Signature::Valid(signer) => ("valid", signer.as_deref()),
        Signature::Missing => ("not_signed", None),
        Signature::Invalid => ("invalid", None),
        Signature::Unknown => ("unavailable", None),
    };
    now(json!({
        "pid": process.key.pid,
        "start_token": process.key.started.to_string(),
        "name": name(&process.name),
        "signature": status,
        "signer": signer.map(name),
    }))
}

/// One process with what started it. `token` makes sure that the ID was not given to another process since.
pub fn details(
    when: Option<SystemTime>,
    processes: &[ProcessSample],
    pid: u32,
    token: Option<&str>,
) -> Result<Value, String> {
    let found = lifetime(processes, pid, token)?;
    let parent = processes.iter().find(|parent| {
        // A parent that started later only has the ID of the real one, which ended.
        Some(parent.key.pid) == found.parent && parent.key.started <= found.key.started
    });
    let mut value = process(found);
    let program = found.program.as_deref();
    value["parent_pid"] = json!(found.parent);
    value["parent_name"] = json!(parent.map(|parent| name(&parent.name)));
    value["publisher"] = json!(program.and_then(|p| p.publisher.as_deref()).map(name));
    value["version"] = json!(program.and_then(|p| p.version.as_deref()).map(name));
    value["file_version"] = json!(program.and_then(|p| p.file_version.as_deref()).map(name));
    let children = processes.iter().filter(|child| {
        child.parent == Some(pid)
            && child.key != found.key
            && child.key.started >= found.key.started
    });
    value["children"] = json!(children.count());
    Ok(answer(when, json!({ "process": value })))
}

/// What services can be sorted by.
pub const SERVICE_SORTS: [&str; 4] = ["cpu", "memory", "io", "name"];

/// Services, those in one process together because it cannot be told which of them uses what.
pub fn services(
    when: Option<SystemTime>,
    services: &[Service],
    processes: &[ProcessSample],
    asked: &Services,
    page: Page,
) -> Result<Value, String> {
    if !SERVICE_SORTS.contains(&asked.sort) {
        let names = SERVICE_SORTS.join(", ");
        return Err(format!("Services cannot be sorted by that. Use {names}."));
    }
    let filter = asked.filter.trim().to_lowercase();
    let mut groups = service_groups(services, processes, asked.workers);
    groups.retain(|group| {
        let mut states = group.services.iter().map(|service| service.state);
        asked
            .state
            .is_none_or(|state| states.any(|one| one.eq_ignore_ascii_case(state.trim())))
            && group.matches(&filter, processes)
    });
    groups.sort_by_cached_key(|group| group.services[0].title.to_lowercase());
    if asked.sort != "name" {
        let key = sort_key(asked.sort)?;
        let value = |group: &ServiceGroup| key.value(&group.usage).unwrap_or(-1.0);
        groups.sort_by(|a, b| value(b).total_cmp(&value(a)));
    }
    let shown = groups.iter().skip(page.offset).take(page.limit);
    // macOS does not tell it. There this is all memory of the processes, which is something else.
    let private = processes.iter().any(|process| process.private.is_some());
    let shown = shown.map(|group| {
        let services = group.services.iter().map(|service| {
            json!({
                "name": name(&service.name),
                "title": name(&service.title),
                "state": service.state,
                "start": service.start.map(StartMode::name),
                "started_by_events": service.start.map(|_| service.triggered),
            })
        });
        let host = group.processes.first().map(|at| &processes[*at]);
        json!({
            "services": services.collect::<Vec<_>>(),
            "pid": group.services[0].pid,
            "start_token": host.map(|host| host.key.started.to_string()),
            "process": host.map(|host| name(&host.name)),
            "processes": group.processes.len(),
            "cpu_percent": number(group.usage.cpu),
            "private_memory_bytes": group.usage.memory.filter(|_| private),
            "memory_bytes": group.usage.memory.filter(|_| !private),
            "read_bytes_per_second": number(group.usage.read),
            "write_bytes_per_second": number(group.usage.write),
        })
    });
    Ok(answer(
        when,
        json!({
            "services": services.len(),
            "running": services.iter().filter(|one| one.state == RUNNING).count(),
            "matching": groups.len(),
            "next_offset": next(page, groups.len()),
            "groups": shown.collect::<Vec<_>>(),
        }),
    ))
}

/// Which services to list, and how.
pub struct Services<'a> {
    pub sort: &'a str,
    pub filter: &'a str,
    /// Only those in this state.
    pub state: Option<&'a str>,
    /// Whether to count the processes that a service started.
    pub workers: bool,
}

/// Some scheduled tasks have the user's name or identifier in theirs. Of names only whole words are replaced, because they
/// can be short.
fn without_identity(name: &str, user: &str) -> String {
    let length = |text: &str| {
        let same = |start: &str| !user.is_empty() && start.eq_ignore_ascii_case(user);
        if text.get(..user.len()).is_some_and(same) {
            return Some(user.len());
        }
        let numbers = text.strip_prefix("S-1-")?;
        let end = numbers.find(|next: char| !next.is_ascii_digit() && next != '-');
        Some(text.len() - numbers.len() + end.unwrap_or(numbers.len()))
    };
    let (mut shown, mut rest) = (String::new(), name);
    while let Some(first) = rest.chars().next() {
        let begins = !shown.ends_with(char::is_alphanumeric);
        let ends = |length: usize| !rest[length..].starts_with(char::is_alphanumeric);
        // The whole identifier of a user is long enough to tell even within a word.
        let is_user = |found: &str| found.starts_with("S-1-") && found.matches('-').count() > 4;
        let found =
            length(rest).filter(|length| begins && ends(*length) || is_user(&rest[..*length]));
        if let Some(length) = found {
            shown.push('~');
            rest = &rest[length..];
        } else {
            shown.push(first);
            rest = &rest[first.len_utf8()..];
        }
    }
    shown
}

/// What starts when someone signs in. Their commands stay out, because they can contain private paths.
pub fn startup(startup: &Startup, filter: &str, windows_tasks: bool, page: Page) -> Value {
    let filter = filter.trim().to_lowercase();
    let user = std::env::var(if cfg!(windows) { "USERNAME" } else { "USER" }).unwrap_or_default();
    let apps = startup.apps.iter();
    let mut apps: Vec<(String, &StartupApp)> = apps
        .map(|app| (without_identity(&app.name, &user), app))
        .collect();
    apps.retain(|(shown, app)| {
        (windows_tasks || !app.source.is_of_system())
            && any_name(&filter, |part| shown.to_lowercase().contains(part))
    });
    let count = |state| apps.iter().filter(|(_, app)| app.enabled == state).count();
    let shown = apps.iter().skip(page.offset).take(page.limit);
    let shown = shown.map(|(shown, app)| {
        let program = app.program.as_deref();
        json!({
            "name": name(shown),
            "source": app.source.name(),
            "enabled": app.enabled,
            "publisher": program.and_then(|one| one.publisher.as_deref()).map(name),
        })
    });
    let incomplete = startup.incomplete.iter().map(|source| source.name());
    now(json!({
        "matching": apps.len(),
        "enabled": count(Some(true)),
        "disabled": count(Some(false)),
        "unknown": count(None),
        "incomplete_sources": incomplete.collect::<Vec<_>>(),
        "next_offset": next(page, apps.len()),
        "apps": shown.collect::<Vec<_>>(),
    }))
}

/// What usage can be sorted by.
pub const USAGE_SORTS: [&str; 6] = [
    "cpu-time",
    "io",
    "network",
    "gpu-time",
    "processes",
    "last-active",
];

pub fn usage_sort(name: &str) -> Result<fn(&Used) -> f64, String> {
    Ok(match name.trim() {
        "cpu-time" => |used| used.cpu.unwrap_or(-1.0),
        "io" => |used| used.io.unwrap_or(-1.0),
        "network" => |used| used.network().unwrap_or(-1.0),
        "gpu-time" => |used| used.gpu.unwrap_or(-1.0),
        "processes" => |used| used.processes.into(),
        "last-active" => |used| used.last.map_or(-1.0, |last| last as f64),
        _ => {
            let names = USAGE_SORTS.join(", ");
            return Err(format!("Usage cannot be sorted by that. Use {names}."));
        }
    })
}

/// Which programs to list, and how.
pub struct UsageAsked<'a> {
    pub sort: &'a str,
    pub filter: &'a str,
    pub page: Page,
}

/// What each program used. `processes` are those of now, if the totals reach until now.
pub fn usage(
    totals: &UsageTotals,
    processes: Option<&[ProcessSample]>,
    asked: &UsageAsked,
) -> Result<Value, String> {
    let order = usage_sort(asked.sort)?;
    let filter = asked.filter.trim().to_lowercase();
    let mut programs: Vec<_> = totals.programs.iter().collect();
    programs.retain(|(name, _)| any_name(&filter, |part| name.to_lowercase().contains(part)));
    programs.sort_by(|a, b| order(b.1).total_cmp(&order(a.1)).then_with(|| a.0.cmp(b.0)));
    let page = asked.page;
    let shown = programs.iter().skip(page.offset).take(page.limit);
    let gib = |bytes: Option<f64>| gibibytes(bytes.map(|bytes| bytes as u64));
    let shown = shown.map(|(program, used)| {
        let running = processes.map(|processes| {
            let same = processes.iter().filter(|process| process.name == **program);
            same.count()
        });
        json!({
            "name": name(program),
            "cpu_seconds": number(used.cpu),
            "cpu_share_percent": number(totals.share(used)),
            "io_bytes": number(used.io.map(f64::round)),
            "io_gib": gib(used.io),
            "received_bytes": number(used.received.map(f64::round)),
            "received_gib": gib(used.received),
            "sent_bytes": number(used.sent.map(f64::round)),
            "sent_gib": gib(used.sent),
            "received_and_sent_gib": gib(used.network()),
            "gpu_seconds": number(used.gpu),
            "processes": used.processes,
            "running": running,
            "last_active_utc": utc(used.last.map(time)),
        })
    });
    Ok(now(json!({
        "observed_seconds": number(Some(totals.seconds)),
        "busy_cpu_seconds": number(Some(totals.busy)),
        "unattributed_cpu_seconds": number(Some(totals.unattributed())),
        "matching": programs.len(),
        "next_offset": next(page, programs.len()),
        "programs": shown.collect::<Vec<_>>(),
    })))
}

/// What each program used in some hours that the app saved.
pub fn saved_usage(
    saved: &Saved,
    (from, to): (i64, i64),
    asked: &UsageAsked,
) -> Result<Value, String> {
    let totals = saved.reader()?.usage(from, to)?;
    let mut value = usage(&totals, None, asked)?;
    let hour = |hour: i64| json!(format::utc(time(hour.saturating_mul(3_600_000))));
    value["start_utc"] = hour(from);
    value["end_utc"] = hour(to);
    if totals.programs.is_empty() {
        value["note"] = json!("The app saved nothing about that time.");
    }
    Ok(value)
}

/// What traffic can be sorted by.
pub const TRAFFIC_SORTS: [&str; 4] = ["received", "sent", "receive", "send"];

/// What each program received and sent since `traffic` began. `processes` are those of now.
pub fn traffic(
    traffic: &Traffic,
    processes: &[ProcessSample],
    until: f64,
    asked: &UsageAsked,
) -> Result<Value, String> {
    let sort = TRAFFIC_SORTS.iter().position(|name| *name == asked.sort);
    let sort =
        sort.ok_or_else(|| format!("Traffic can be sorted by {}.", TRAFFIC_SORTS.join(", ")))?;
    let filter = asked.filter.trim().to_lowercase();
    let programs = traffic.programs();
    let programs =
        programs.filter(|name| any_name(&filter, |part| name.to_lowercase().contains(part)));
    let mut programs: Vec<(&Arc<str>, [Option<f64>; 4])> = programs
        .map(|name| {
            let [receive, send, received, sent] = traffic.of(name, Some(processes), until, None);
            (name, [received, sent, receive, send])
        })
        .collect();
    let value = |values: &[Option<f64>; 4]| values[sort].unwrap_or(-1.0);
    programs.sort_by(|a, b| {
        value(&b.1)
            .total_cmp(&value(&a.1))
            .then_with(|| a.0.cmp(b.0))
    });
    let page = asked.page;
    let shown = programs.iter().skip(page.offset).take(page.limit);
    let shown = shown.map(|(program, [received, sent, receive, send])| {
        json!({
            "name": name(program),
            "received_bytes": number(received.map(f64::round)),
            "sent_bytes": number(sent.map(f64::round)),
            "received_bytes_per_second": number(*receive),
            "sent_bytes_per_second": number(*send),
        })
    });
    let all = traffic.total(None, until, None);
    Ok(now(json!({
        "observed_seconds": number(Some(traffic.covered(until, TRAFFIC_SPAN))),
        "received_bytes": number(all.map(|all| all[0].round())),
        "sent_bytes": number(all.map(|all| all[1].round())),
        "matching": programs.len(),
        "next_offset": next(page, programs.len()),
        "programs": shown.collect::<Vec<_>>(),
    })))
}

/// How many connections of one program are listed.
const MAX_ENDPOINTS: usize = 200;

/// Connections by program. Addresses tell who this computer talks to, so they are only in the answer when asked for.
pub fn connections(
    connections: &Connections,
    processes: &[ProcessSample],
    filter: &str,
    page: Page,
    endpoints: bool,
) -> Value {
    let filter = filter.trim().to_lowercase();
    let matches = |program: &Endpoints| {
        any_name(&filter, |part| {
            let known = program.name.as_deref();
            known.is_some_and(|name| name.to_lowercase().contains(part))
                || program
                    .pids
                    .iter()
                    .any(|pid| pid.to_string().contains(part))
        })
    };
    let mut programs = by_program(&connections.list, processes);
    programs.retain(matches);
    let shown = programs.iter().skip(page.offset).take(page.limit);
    let shown: Vec<Value> = shown
        .map(|program| self::endpoints(program, endpoints))
        .collect();
    let count = |protocol| {
        let all = connections.list.iter();
        all.filter(|one| one.protocol == protocol).count()
    };
    now(json!({
        "ipv4_available": connections.ipv4,
        "ipv6_available": connections.ipv6,
        "own_programs_only": connections.own_only,
        "tcp": count(Protocol::Tcp),
        "udp": count(Protocol::Udp),
        "matching": programs.len(),
        "next_offset": next(page, programs.len()),
        "programs": shown,
    }))
}

fn endpoints(program: &Endpoints, addresses: bool) -> Value {
    let mut value = json!({
        "name": program.name.as_deref().map(name),
        "pids": program.pids,
        "tcp": program.count(Protocol::Tcp),
        "udp": program.count(Protocol::Udp),
    });
    if addresses {
        let listed = program.connections.iter().take(MAX_ENDPOINTS).map(|one| {
            json!({
                "protocol": one.protocol.name(),
                "local": one.local.to_string(),
                "remote": one.remote.map(|remote| remote.to_string()),
                "state": one.state,
                "pid": one.pid,
            })
        });
        value["endpoints"] = listed.collect();
        value["endpoints_complete"] = json!(program.connections.len() <= MAX_ENDPOINTS);
    }
    value
}

/// Which processes have a port of this computer.
pub fn port(connections: &Connections, processes: &[ProcessSample], port: u16) -> Value {
    let owners = port_owners(&connections.list, port);
    let owners = owners.iter().map(|owner| {
        let mut all = processes.iter();
        let process = all.find(|process| Some(process.key.pid) == owner.pid);
        json!({
            "pid": owner.pid,
            "start_token": process.map(|process| process.key.started.to_string()),
            "name": process.map(|process| name(&process.name)),
            "protocol": owner.protocol.name(),
            "state": owner.state,
        })
    });
    now(json!({
        "port": port,
        "ipv4_available": connections.ipv4,
        "ipv6_available": connections.ipv6,
        "own_programs_only": connections.own_only,
        "owners": owners.collect::<Vec<_>>(),
    }))
}

/// What a kind of ranking measures, for lists of programs.
fn ranked_by(key: SortKey) -> &'static str {
    match key {
        SortKey::Memory => "memory_bytes",
        SortKey::Io => "io_bytes_per_second",
        SortKey::Gpu => "gpu_percent",
        SortKey::Network => "network_bytes_per_second",
        _ => "cpu_percent",
    }
}

/// The sample with the highest reading of a measure, the newest if there are several.
fn peak<'a>(
    samples: impl Iterator<Item = &'a SystemSample>,
    devices: &Devices,
    measure: usize,
) -> Option<(&'a SystemSample, f64)> {
    samples
        .filter_map(|sample| Some((sample, measures::value(devices, sample, measure)?)))
        .filter(|(_, value)| value.is_finite())
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

/// When a measure was highest.
pub fn peak_at(history: &History, devices: &Devices, measure: usize) -> Option<f64> {
    peak(history.samples(), devices, measure).map(|(sample, _)| sample.elapsed)
}

/// One retained sample. Group totals and individual CPU readings have different scopes.
pub fn observation(sample: &SystemSample, measure: usize) -> Value {
    let leaders = sample.apps.cpu_processes.as_deref().map(|processes| {
        processes
            .iter()
            .map(|process| {
                json!({
                    "name": name(&process.name),
                    "pid": process.key.pid,
                    "start_token": process.key.started.to_string(),
                    "cpu_percent": number(Some(process.percent)),
                })
            })
            .collect::<Vec<_>>()
    });
    let mut programs: Vec<_> = sample
        .apps
        .top
        .iter()
        .filter_map(|app| Some((app, app.value(SortKey::Cpu)?)))
        .collect();
    programs.sort_by(|a, b| b.1.total_cmp(&a.1));
    let programs = programs
        .into_iter()
        .take(5)
        .map(|(app, cpu)| {
            json!({
                "name": name(&app.name),
                "process_count": app.processes,
                "cpu_percent_combined": number(Some(cpu)),
            })
        })
        .collect::<Vec<_>>();
    json!({
        "metric": MEASURES[measure].0,
        "at_utc": utc(sample.time),
        "cpu_percent": number(sample.cpu.total),
        "memory_used_percent": number(sample.memory.used_percent()),
        "disks": sample.disks.iter().map(disk).collect::<Vec<_>>(),
        "networks": sample.networks.iter().map(network).collect::<Vec<_>>(),
        "gpus": sample.gpus.iter().map(gpu).collect::<Vec<_>>(),
        "cpu_process_leaders": leaders,
        "cpu_program_groups": programs,
        "note": "A bounded list of the busiest measured processes and executable groups. Absence from either list does not prove absence from the computer.",
    })
}

/// Exact statistics with a bounded chart covering the same range.
pub fn history_overview(
    history: &History,
    devices: &Devices,
    measure: usize,
    (from, to): (f64, f64),
) -> Value {
    let mut value = self::history(
        history,
        devices,
        measure,
        (from, to),
        Page {
            limit: 0,
            offset: 0,
            top: 0,
        },
        "",
    );
    if let Some(object) = value.as_object_mut() {
        object.remove("next_offset");
    }
    let read = |sample: &SystemSample| measures::value(devices, sample, measure);
    value["peak_sample"] = peak(history.between(from, to), devices, measure)
        .map_or(Value::Null, |(sample, _)| observation(sample, measure));
    let runs = history.runs(from, to, (to - from) / 45.0, read);
    let points = runs.iter().enumerate().flat_map(|(run, points)| {
        points
            .iter()
            .enumerate()
            .filter_map(move |(index, [elapsed, value])| {
                (*elapsed >= from && *elapsed <= to).then_some((
                    run > 0 && index == 0,
                    *elapsed,
                    *value,
                ))
            })
    });
    // Frequent gaps can defeat thinning. Keep the range endpoints by striding across the runs.
    let count = points.clone().count();
    let step = count.div_ceil(119).max(1);
    value["points"] = points
        .enumerate()
        .filter(|(index, _)| index % step == 0 || index + 1 == count)
        .map(|(_, (after_gap, elapsed, value))| {
            json!({
                "timestamp_utc": utc(history.nearest(elapsed).and_then(|sample| sample.time)),
                "value": number(Some(value)),
                "after_gap": after_gap || step > 1,
            })
        })
        .collect();
    value
}

/// How many programs that match are told for each sample, unless more are asked for.
const FOLLOWED: usize = 3;

/// Every sample of one measure between two moments, a page at a time.
/// With part of a name in `program`, the programs of each sample are only those that match.
pub fn history(
    history: &History,
    devices: &Devices,
    measure: usize,
    (from, to): (f64, f64),
    page: Page,
    program: &str,
) -> Value {
    let (metric, resource, part) = MEASURES[measure];
    let key = resource.sort_key();
    let program = program.trim().to_lowercase();
    let follows = !program.is_empty();
    let wanted = |app: &&App| !follows || app.name.to_lowercase().contains(&program);
    let top = if follows {
        page.top.max(FOLLOWED)
    } else {
        page.top
    };
    let reading = |sample: &SystemSample| measures::value(devices, sample, measure);
    let parts = history.unbroken(from, to);
    let samples = || parts.iter().flatten().copied();
    let count = samples().count();
    let values: Vec<f64> = samples().filter_map(reading).collect();
    let average = values.iter().sum::<f64>() / values.len() as f64;
    let peak = peak(samples(), devices, measure);
    let last = samples().last().and_then(reading);
    let points = parts.iter().enumerate().flat_map(|(part, samples)| {
        let samples = samples.iter().enumerate();
        samples.map(move |(index, sample)| (part > 0 && index == 0, *sample))
    });
    let points = points.skip(page.offset).take(page.limit);
    let network = resource == Resource::Network;
    let points = points.map(|(after_gap, sample)| {
        let mut point = json!({
            "timestamp_utc": utc(sample.time),
            "value": number(reading(sample)),
            "after_gap": after_gap,
        });
        if let Some(probe) = sample.probe.filter(|_| network) {
            let (outcome, milliseconds) = match probe.outcome {
                ProbeOutcome::Reply(milliseconds) => ("reply", Some(milliseconds)),
                ProbeOutcome::Timeout => ("timeout", None),
                ProbeOutcome::Unavailable => ("unavailable", None),
            };
            point["address_answer"] = json!({
                "target": probe.target,
                "outcome": outcome,
                "milliseconds": number(milliseconds),
            });
        }
        started_and_ended(&mut point, sample);
        if top > 0 {
            let mut apps: Vec<_> = sample.apps.top.iter().filter(wanted).collect();
            let value = |app: &&App| app.value(key).unwrap_or(-1.0);
            apps.sort_by(|a, b| value(b).total_cmp(&value(a)));
            let apps = apps.into_iter().filter(|app| app.value(key).is_some());
            let programs = apps.take(top).map(|app| {
                json!({
                    "name": name(&app.name),
                    "processes": app.processes,
                    "value": number(app.value(key)),
                })
            });
            point["programs"] = programs.collect();
        }
        point
    });
    let mut answer = json!({
        "metric": metric,
        "label": measures::name(devices, resource, part),
        "programs_ranked_by": ranked_by(key),
        "program_scope": "Executable groups. Started and ended are process events, not measurements of their CPU usage.",
        "first_utc": utc(samples().next().and_then(|sample| sample.time)),
        "last_utc": utc(samples().last().and_then(|sample| sample.time)),
        "first_value": number(samples().next().and_then(reading)),
        "last_value": number(last),
        "average": number(Some(average)),
        "peak": number(peak.map(|(_, value)| value)),
        "peak_utc": utc(peak.and_then(|(sample, _)| sample.time)),
        "last_minus_average": number(last.map(|last| last - average)),
        "last_minus_peak": number(last.zip(peak).map(|(last, (_, peak))| last - peak)),
        "observations": count,
        "next_offset": next(page, count),
        "points": points.collect::<Vec<_>>(),
    });
    if follows {
        let known = |app: &App| wanted(&app) && app.value(key).is_some();
        let known = samples().filter(|sample| sample.apps.top.iter().any(known));
        answer["program_observations"] = json!(known.count());
    }
    if network {
        answer["address_answers"] = address_answers(samples());
    }
    answer
}

/// What each address answered, under its number.
fn address_answers<'a>(samples: impl Iterator<Item = &'a SystemSample>) -> Value {
    let mut all: BTreeMap<u8, Probes> = BTreeMap::new();
    for probe in samples.filter_map(|sample| sample.probe) {
        all.entry(probe.target).or_default().count(probe.outcome);
    }
    let all = all
        .iter()
        .map(|(target, sum)| target_answers(Some((*target).into()), sum));
    all.collect()
}

fn target_answers(number_of: Option<usize>, sum: &Probes) -> Value {
    let all = sum.replies + sum.timeouts;
    let lost = (all > 0).then(|| 100.0 * f64::from(sum.timeouts) / f64::from(all));
    json!({
        "target": number_of,
        "replies_and_timeouts": all,
        "timeout_percent": number(lost),
        "replies": sum.replies,
        "timeouts": sum.timeouts,
        "unavailable": sum.unavailable,
        "average_milliseconds": number(sum.average()),
        "slowest_milliseconds": number(sum.slowest),
    })
}

fn periods(periods: &Periods) -> Value {
    let mean = |index: usize| {
        periods.0[index].map_or(
            Value::Null,
            |mean| json!({ "average": number(Some(mean.value)), "samples": mean.samples }),
        )
    };
    json!({
        "before": mean(0),
        "during": mean(1),
        "after": mean(2),
        "change": number(periods.change()),
    })
}

/// The ten seconds around a moment beside those before and after, for the machine and for the programs that changed
/// most. Without a moment, the peak. `None` if nothing was recorded then.
pub fn moment(
    history: &History,
    devices: &Devices,
    measure: usize,
    at: Option<f64>,
    top: usize,
) -> Option<Value> {
    let (metric, resource, part) = MEASURES[measure];
    let sample = match at {
        // Samples are at most five seconds apart.
        Some(at) => history
            .nearest(at)
            .filter(|sample| (sample.elapsed - at).abs() <= 3.0)?,
        None => peak(history.samples(), devices, measure)?.0,
    };
    let at = sample.elapsed;
    let key = resource.sort_key();
    let mut value = periods(&Periods::new(history, at, |sample| {
        measures::value(devices, sample, measure)
    }));
    let programs = compare(history, at, key, top);
    let programs = programs.iter().map(|(program, changes)| {
        let mut value = periods(changes);
        value["name"] = json!(name(program));
        value
    });
    value["programs"] = programs.collect();
    if let Some(leaders) = (top > 0).then(|| leaders(history, at, key)).flatten() {
        value["used_most"] = json!(name(&leaders.most.0));
        value["rose_most"] = json!(leaders.rose.map(|(program, _)| name(&program)));
    }
    if let Some(disk) = devices.disk(resource, sample) {
        value["disk_programs"] = disk_programs(history, at, &disk.id);
    }
    value["metric"] = json!(metric);
    value["label"] = json!(measures::name(devices, resource, part));
    value["programs_ranked_by"] = json!(ranked_by(key));
    value["at_utc"] = utc(sample.time);
    value["value"] = number(measures::value(devices, sample, measure));
    started_and_ended(&mut value, sample);
    Some(value)
}

/// What minutes add up to. `minutes` is how many there could be.
fn summary(trends: &[Trend], minutes: i64) -> Map<String, Value> {
    let seconds: f64 = trends.iter().map(|trend| trend.seconds).sum();
    let sum: f64 = trends
        .iter()
        .map(|trend| trend.average * trend.seconds)
        .sum();
    let peak = trends.iter().max_by(|a, b| a.most.total_cmp(&b.most));
    let mut summary = Map::new();
    let coverage = 100.0 * seconds / (minutes.max(1) * 60) as f64;
    summary.insert("observed_seconds".into(), number(Some(seconds)));
    summary.insert("coverage_percent".into(), number(Some(coverage.min(100.0))));
    summary.insert(
        "average".into(),
        number((seconds > 0.0).then_some(sum / seconds)),
    );
    summary.insert("peak".into(), number(peak.map(|trend| trend.most)));
    summary.insert("peak_utc".into(), utc(peak.map(|trend| time(trend.peak))));
    let device = peak.map(|trend| name(&trend.device));
    summary.insert("peak_device".into(), json!(device));
    summary
}

pub(crate) fn minute(minute: i64) -> Value {
    utc(Some(time(minute.saturating_mul(60_000))))
}

/// Adds which processes started and ended since the sample before, for how long there were no readings before it, and which
/// programs did not respond. Left out where nothing did, because most samples would
/// only say that.
fn started_and_ended(value: &mut Value, sample: &SystemSample) {
    if let Some(seconds) = sample.stalled {
        value["no_readings_before_seconds"] = number(Some(seconds));
    }
    if let Some(hung) = sample.hung.as_ref().filter(|hung| !hung.is_empty()) {
        value["not_responding"] = hung.iter().map(|program| name(program)).collect();
    }
    let Some(changes) = &sample.changes else {
        return;
    };
    for (key, changed) in [("started", &changes.started), ("ended", &changes.ended)] {
        if !changed.named.is_empty() {
            let named = changed.named.iter();
            let named = named.map(|(of, pid)| json!({ "name": name(of), "pid": pid }));
            value[key] =
                json!({ "processes": named.collect::<Vec<_>>(), "others": changed.others });
        }
    }
}

/// The one-minute averages of a measure from one minute until before another. `trends` are in order and can go beyond
/// them. The points are the newest `limit` minutes before the minute `before`, with where to go on for older ones.
pub fn trends(
    measure: usize,
    trends: &[Trend],
    (from, to): (i64, i64),
    before: i64,
    limit: usize,
) -> Value {
    let within = |trend: &&Trend| (from..to).contains(&trend.minute);
    let all: Vec<Trend> = trends.iter().filter(within).cloned().collect();
    let older = &all[..all.partition_point(|trend| trend.minute < before)];
    let page = &older[older.len().saturating_sub(limit)..];
    let points = page.iter().map(|trend| {
        json!({
            "minute_utc": minute(trend.minute),
            "device": name(&trend.device),
            "average": number(Some(trend.average)),
            "least": number(Some(trend.least)),
            "most": number(Some(trend.most)),
            "peak_utc": utc(Some(time(trend.peak))),
            "observed_seconds": number(Some(trend.seconds)),
        })
    });
    let mut value = trend_summary(measure, &all, (from, to));
    value["points"] = points.collect();
    let more = page.first().filter(|_| page.len() < older.len());
    value["next_before_utc"] = more.map_or(Value::Null, |first| minute(first.minute));
    value
}

/// As [`trends`], without the minutes.
pub fn trend_summary(measure: usize, trends: &[Trend], (from, to): (i64, i64)) -> Value {
    let within = |trend: &&Trend| (from..to).contains(&trend.minute);
    let all: Vec<Trend> = trends.iter().filter(within).cloned().collect();
    let mut value = Value::Object(summary(&all, to - from));
    value["metric"] = json!(MEASURES[measure].0);
    value["from_utc"] = minute(from);
    value["to_utc"] = minute(to);
    value["first_utc"] = all
        .first()
        .map_or(Value::Null, |trend| minute(trend.minute));
    value["last_utc"] = all
        .last()
        .map_or(Value::Null, |trend| minute(trend.minute + 1));
    let metric = MEASURES[measure].0;
    let note = match all.first() {
        None => Some("No readings in that time. That is unknown, not zero.".into()),
        Some(first) if first.minute - from > 1 + (to - from) / 20 => Some(format!(
            "There are readings only of the last {} minutes of this time. What came before is unknown.",
            to - first.minute
        )),
        Some(_) => None,
    };
    let disk = metric.starts_with("disk_").then(|| {
        format!("This is only the first disk of the app. The second is secondary_{metric}.")
    });
    let notes: Vec<String> = note.into_iter().chain(disk).collect();
    if !notes.is_empty() {
        value["note"] = json!(notes.join(" "));
    }
    value
}

/// Adds the present reading to a [`trend_summary`], and how far it is from the average and the peak.
pub fn compare_with_now(summary: &mut Value, now: Option<f64>) {
    for key in ["average", "peak"] {
        let change = now.zip(summary[key].as_f64()).map(|(now, then)| now - then);
        summary[format!("now_minus_{key}")] = number(change);
    }
    summary["now"] = number(now);
}

/// How much more the later of two answers has under a key.
pub fn change(earlier: &Value, later: &Value, key: &str) -> Value {
    let values = later[key].as_f64().zip(earlier[key].as_f64());
    number(values.map(|(later, earlier)| later - earlier))
}

/// Those of `growing` that still run, with their names.
pub fn still_running<'a>(
    growing: &[(ProcessKey, Growth)],
    processes: &'a [ProcessSample],
) -> Vec<(&'a ProcessSample, Growth)> {
    let running = growing.iter().filter_map(|(key, growth)| {
        let process = processes.iter().find(|process| process.key == *key)?;
        Some((process, *growth))
    });
    running.collect()
}

/// Running processes whose private memory kept growing while the app ran, the largest growth first.
pub fn memory_growth(
    growing: &[(ProcessKey, Growth)],
    processes: &[ProcessSample],
    settings: &Monitoring,
    limit: usize,
) -> Value {
    let running = still_running(growing, processes);
    let shown = running.iter().take(limit).map(|(process, growth)| {
        json!({
            "pid": process.key.pid,
            "start_token": process.key.started.to_string(),
            "name": name(&process.name),
            "title": name(process.title()),
            "from_bytes": growth.from,
            "to_bytes": growth.to,
            "growth_bytes": growth.bytes(),
            "growth_gib": gibibytes(Some(growth.bytes())),
            "hours": growth.hours,
            "private_memory_bytes": process.private,
            "private_memory_gib": gibibytes(process.private),
        })
    });
    now(json!({
        "is_recording_on": settings.keep_usage,
        "is_supported": processes.iter().any(|process| process.private.is_some()),
        "least_hours": GROWTH_HOURS + 2,
        "least_growth_bytes": GROWTH_BYTES,
        "count": running.len(),
        "processes": shown.collect::<Vec<_>>(),
    }))
}

/// What addresses answered from one minute until another. They have the numbers of the settings here, because an address
/// can tell where someone works. One that is not in the settings any more has none.
pub fn network_reliability(
    minutes: &[Probes],
    settings: &Monitoring,
    (from, to): (i64, i64),
) -> Value {
    const SHOWN: usize = 12;
    let mut observed: Vec<i64> = minutes.iter().map(|one| one.minute).collect();
    observed.dedup();
    let sums = Probes::sum(minutes, &settings.probe_targets);
    let targets = sums.iter().take(SHOWN);
    let targets =
        targets.map(|sum| target_answers(captures::number_of(&sum.target, settings), sum));
    now(json!({
        "from_utc": minute(from),
        "to_utc": minute(to),
        "is_recording_on": !settings.probed().is_empty(),
        "observed_minutes": observed.len(),
        "first_minute_utc": observed.first().map(|first| minute(*first)),
        "last_minute_utc": observed.last().map(|last| minute(*last)),
        "target_count": sums.len(),
        "targets": targets.collect::<Vec<_>>(),
    }))
}

pub fn incidents(incidents: &[Incident], limit: usize) -> Value {
    let shown = incidents.iter().take(limit).map(|incident| {
        let file = incident.path.file_name().unwrap_or_default();
        json!({
            "file": file.to_string_lossy(),
            "saved_utc": utc(Some(incident.time)),
            "reason": name(&incident.reason),
        })
    });
    json!({ "incidents": shown.collect::<Vec<_>>(), "more": incidents.len() > limit })
}

/// The measure to show of an incident, by default its own, and the moment that it was saved for. That moment says nothing
/// about another measure, whose peak counts instead.
pub fn subject(header: &Header, asked: Option<usize>) -> (usize, Option<f64>) {
    let own = measures::find(&header.resource).unwrap_or(0);
    let measure = asked.unwrap_or(own);
    (measure, header.moment.filter(|_| measure == own))
}

pub fn incident(header: &Header) -> Value {
    json!({
        "saved_utc": utc(header.saved),
        "reason": name(&header.reason),
        "interval_milliseconds": header.interval_ms,
        "os": name(&header.info.os),
        "cpu_model": name(&header.info.cpu_model),
    })
}

/// What Windows wrote down during an incident, newest first and at most `limit`. Null if nobody looked.
pub fn incident_events(header: &Header, limit: usize) -> Value {
    header.events.as_ref().map_or(Value::Null, |events| {
        json!({
            "logs": logs(events),
            "events": events.list.iter().take(limit).map(event).collect::<Vec<_>>(),
            "more": events.list.len() > limit,
        })
    })
}

/// The average, lowest and highest of some values.
fn spread(values: impl Iterator<Item = f64>) -> Value {
    let values: Vec<f64> = values.filter(|value| value.is_finite()).collect();
    let average = values.iter().sum::<f64>() / values.len() as f64;
    json!({
        "average": number(Some(average)),
        "least": number(values.iter().copied().reduce(f64::min)),
        "most": number(values.iter().copied().reduce(f64::max)),
        "observations": values.len(),
    })
}

/// Parts of a measurement, each as long as the others but the last one. For readings that come every second.
#[derive(Clone, Copy)]
struct Steps {
    from: f64,
    seconds: f64,
    count: usize,
}

impl Steps {
    fn new((from, to): (f64, f64), seconds: u32) -> Self {
        let seconds = f64::from(seconds.max(1));
        let count = ((to - from).round() / seconds).ceil().max(1.0) as usize;
        Self {
            from,
            seconds,
            count,
        }
    }

    /// A reading is about the second before it, and can come a little early or late.
    fn of(&self, elapsed: f64) -> usize {
        let step = ((elapsed - self.from - 0.5) / self.seconds).max(0.0) as usize;
        step.min(self.count - 1)
    }
}

/// The [`spread`] of values with their times, and that of each step.
fn spread_by(values: &[(f64, f64)], steps: Option<Steps>) -> Value {
    let mut all = spread(values.iter().map(|(_, value)| *value));
    if let Some(steps) = steps {
        let step = |number| {
            let values = values.iter().filter(move |(at, _)| steps.of(*at) == number);
            spread(values.map(|(_, value)| *value))
        };
        all["intervals"] = (0..steps.count).map(step).collect();
    }
    all
}

/// What every resource did between two moments, and what one process did, given its samples and when they were taken.
/// With `interval`, also what happened in each of so many seconds.
pub fn sample(
    history: &History,
    devices: &Devices,
    (from, to): (f64, f64),
    process: &[(f64, ProcessSample)],
    interval: Option<u32>,
) -> Value {
    let steps = interval.map(|seconds| Steps::new((from, to), seconds));
    let samples: Vec<&SystemSample> = history.between(from, to).collect();
    let measures = 0..MEASURES.len();
    let measures = measures.filter(|measure| devices.offers(MEASURES[*measure].1));
    let metrics = measures.map(|measure| {
        let (metric, resource, part) = MEASURES[measure];
        let values = samples.iter().filter_map(|sample| {
            Some((sample.elapsed, measures::value(devices, sample, measure)?))
        });
        let mut value = spread_by(&values.collect::<Vec<_>>(), steps);
        value["metric"] = json!(metric);
        value["label"] = json!(measures::name(devices, resource, part));
        value
    });
    let mut answer = json!({
        "first_utc": utc(samples.first().and_then(|sample| sample.time)),
        "last_utc": utc(samples.last().and_then(|sample| sample.time)),
        "observations": samples.len(),
        "metrics": metrics.collect::<Vec<_>>(),
    });
    if let Some(seconds) = interval {
        answer["interval_seconds"] = json!(seconds);
    }
    if let Some((_, last)) = process.last() {
        let spread = |read: &dyn Fn(&ProcessSample) -> Option<f64>| {
            let values = process.iter();
            let values = values.filter_map(|(at, sample)| Some((*at, read(sample)?)));
            spread_by(&values.collect::<Vec<_>>(), steps)
        };
        let metrics = SORTS
            .iter()
            .filter(|(_, key)| !matches!(key, SortKey::Name | SortKey::Pid));
        let metrics = metrics.map(|(metric, key)| {
            let mut value = spread(&|sample| key.value(&sample.usage));
            value["metric"] = json!(metric);
            value["unit"] = json!(match key {
                SortKey::Threads | SortKey::Handles => "count",
                SortKey::GpuMemory => "bytes",
                key => ranked_by(*key),
            });
            value
        });
        let mut metrics: Vec<Value> = metrics.collect();
        let mut private = spread(&|sample| Some(sample.private? as f64));
        private["metric"] = json!("private-memory");
        private["unit"] = json!("bytes");
        metrics.push(private);
        answer["process"] = json!({
            "pid": last.key.pid,
            "start_token": last.key.started.to_string(),
            "name": name(&last.name),
            "observations": process.len(),
            "metrics": metrics,
        });
    }
    answer
}

/// One measure in two incidents. Without a measure, the one that the first is about.
pub fn compare_incidents(
    recordings: [Recording; 2],
    measure: Option<usize>,
) -> Result<Value, String> {
    let reviewed = recordings.map(captures::review);
    let subjects = [&reviewed[0], &reviewed[1]].map(|(header, _, _)| subject(header, None).0);
    let measure = match measure {
        Some(measure) => measure,
        None if subjects[0] == subjects[1] => subjects[0],
        None => return Err("The incidents are about different metrics. Choose one.".into()),
    };
    let sides = reviewed.each_ref().map(|(header, history, devices)| {
        let (_, at) = subject(header, Some(measure));
        let values = history.samples();
        let mut value =
            spread(values.filter_map(|sample| measures::value(devices, sample, measure)));
        value["incident"] = incident(header);
        value["moment"] = moment(history, devices, measure, at, 0).unwrap_or(Value::Null);
        value
    });
    let change = |part: &[&str]| {
        let read = |side: &Value| {
            let value = part.iter().fold(side, |value, name| &value[*name]);
            value.as_f64()
        };
        number(
            read(&sides[1])
                .zip(read(&sides[0]))
                .map(|(second, first)| second - first),
        )
    };
    let change = json!({
        "average": change(&["average"]),
        "most": change(&["most"]),
        "during_moment": change(&["moment", "during", "average"]),
    });
    let [first, second] = sides;
    Ok(json!({
        "metric": MEASURES[measure].0,
        "first": first,
        "second": second,
        "change_second_minus_first": change,
    }))
}

/// What the logs cover. Without it, an empty list could mean that nothing was looked at.
fn logs(events: &Events) -> Value {
    let logs = events.logs.iter().map(|log| {
        json!({
            "log": name(&log.name),
            "complete": log.complete,
            "limited": log.limited,
            "oldest_utc": utc(log.oldest),
        })
    });
    logs.collect()
}

/// What an exception code means, for the common ones.
fn exception(code: &str) -> Option<&'static str> {
    Some(
        match code.trim_start_matches("0x").to_ascii_lowercase().as_str() {
            "c0000005" => "access violation",
            "c0000374" => "damaged heap",
            "c0000409" => "ended itself after an error",
            "c00000fd" => "stack overflow",
            "c000001d" => "illegal instruction",
            "c0000094" => "division by zero",
            "c06d007e" => "missing library",
            "e06d7363" => "C++ exception",
            "e0434352" => ".NET exception",
            "80000003" => "breakpoint",
            _ => return None,
        },
    )
}

/// Without the zeros in front.
fn hexadecimal(text: &str) -> Value {
    let digits = text.trim_start_matches("0x").trim_start_matches('0');
    match text {
        "" => Value::Null,
        _ if digits.is_empty() => json!("0x0"),
        _ => json!(format!("0x{}", name(digits))),
    }
}

fn failure(failure: &Failure) -> Value {
    let some = |text: &str| (!text.is_empty()).then(|| name(text));
    json!({
        "app": name(&failure.app),
        "app_version": some(&failure.app_version),
        "module": some(&failure.module),
        "module_version": some(&failure.module_version),
        "exception_code": hexadecimal(&failure.code),
        "exception": exception(&failure.code),
        "offset": hexadecimal(&failure.offset),
    })
}

fn event(event: &Event) -> Value {
    json!({
        "timestamp_utc": utc(Some(event.time)),
        "kind": event.kind.key(),
        "label": event.kind.name(),
        "source": name(&event.source),
        "event_id": event.id,
        "failure": event.failure.as_ref().map(failure),
    })
}

/// How often each kind of event happened, and the crashes, lost shutdowns and disk errors one by one, newest first.
pub fn reliability(events: &Events, page: Page) -> Value {
    let mut kinds: BTreeMap<EventKind, (usize, SystemTime)> = BTreeMap::new();
    for event in &events.list {
        let (count, last) = kinds.entry(event.kind).or_insert((0, event.time));
        *count += 1;
        *last = event.time.max(*last);
    }
    let kinds = kinds.into_iter().map(|(kind, (count, last))| {
        json!({
            "kind": kind.key(),
            "label": kind.name(),
            "count": count,
            "last_utc": utc(Some(last)),
        })
    });
    let problems = events.list.iter().filter(|event| event.kind.is_problem());
    let matching = problems.clone().count();
    let shown = problems.skip(page.offset).take(page.limit).map(event);
    now(json!({
        "logs": logs(events),
        "kinds": kinds.collect::<Vec<_>>(),
        "matching": matching,
        "next_offset": next(page, matching),
        "problems": shown.collect::<Vec<_>>(),
    }))
}

/// Failures of apps by their signature, the most frequent first.
pub fn crashes(events: &Events, filter: &str, page: Page) -> Value {
    let filter = filter.trim().to_lowercase();
    let mut groups = events.recurring();
    groups.retain(|group| {
        any_name(&filter, |part| {
            group.failure.app.to_lowercase().contains(part)
        })
    });
    let shown = groups.iter().skip(page.offset).take(page.limit);
    let shown = shown.map(|group| {
        let mut value = failure(&group.failure);
        value["kind"] = json!(group.kind.key());
        value["count"] = json!(group.count);
        value["first_utc"] = utc(Some(group.first));
        value["last_utc"] = utc(Some(group.last));
        let versions = group.versions.iter().map(|version| name(version));
        value["app_versions"] = versions.collect();
        value
    });
    now(json!({
        "logs": logs(events),
        "matching": groups.len(),
        "next_offset": next(page, groups.len()),
        "failures": shown.collect::<Vec<_>>(),
    }))
}

/// The rules of the app for captures and alerts.
pub fn rules(settings: &Monitoring) -> Value {
    let devices = Devices::new(settings, &SystemSample::default());
    let rules = settings.rules.iter();
    let rules = rules.filter(|rule| {
        captures::is_measured(rule.metric) && devices.offers(captures::resource(rule.metric))
    });
    let rules = rules.map(|rule| {
        let limited = rule.metric.has_limit();
        json!({
            "metric": rule.metric,
            "label": captures::name(rule.metric, &devices),
            // An address can tell where someone works, so it has its number instead.
            "program": (!rule.program.is_empty() && !rule.metric.is_probe()).then(|| name(&rule.program)),
            "address": captures::address(rule, settings),
            "on": rule.on,
            "limit": limited.then_some(rule.limit),
            "unit": limited.then(|| captures::unit(rule.metric).trim()),
            // Of a rule for an address, this many answers instead.
            "seconds": rule.seconds,
            "only_notifies": rule.alert_only,
        })
    });
    json!({
        "watching": settings.capture,
        "cooldown_minutes": settings.cooldown_minutes,
        "announces_captures": settings.notify,
        "rules": rules.collect::<Vec<_>>(),
    })
}

/// How many kept moments are listed.
const PEAKS: usize = 10;

/// Whether the app saves readings, and how recent they are.
pub fn recorder(saved: &Saved, now: SystemTime) -> Result<Value, String> {
    let reader = Reader::open(&saved.folder, saved.beside.as_deref())?;
    let bounds = reader.as_ref().map(Reader::bounds).transpose()?;
    let bounds = bounds.unwrap_or_default();
    let background = reader.as_ref().and_then(Reader::background);
    let background = background.unwrap_or_default();
    let newest = bounds.newest.map(time);
    let last = bounds
        .minutes
        .map(|(_, last)| time(last.saturating_add(1).saturating_mul(60_000)));
    // Both are saved once a minute, about finished minutes.
    let recent = [newest, last].into_iter().flatten().any(|time| {
        now.duration_since(time)
            .is_ok_and(|age| age.as_secs() <= 150)
    });
    let end = milliseconds(now).div_euclid(60_000);
    let hour = reader
        .as_ref()
        .map(|reader| reader.trends("cpu_percent", end - 60))
        .transpose()?;
    let hour = hour.map(|trends| trend_summary(0, &trends, (end - 60, end)));
    let settings = &saved.settings;
    let peaks = reader.as_ref().map(Reader::peaks).transpose()?;
    let peaks = freezes_first(peaks.unwrap_or_default(), PEAKS).into_iter();
    let peaks = peaks.map(|peak| {
        json!({
            "timestamp_utc": utc(Some(peak.time)),
            "reason": name(&peak.reason),
        })
    });
    Ok(answer(
        Some(now),
        json!({
            "saves_detailed_history": settings.keep_history,
            "saves_trends": settings.keep_trends,
            "trend_days": settings.keep_trend_days,
            "saves_usage": settings.keep_usage,
            "usage_days": settings.keep_usage_days,
            // The seconds around peaks, with their programs.
            "saves_spikes": settings.keep_spikes,
            "spike_days": settings.keep_spike_days,
            // The busiest programs of each minute, which a diagnosis of a past time names.
            "saves_programs_by_minute": settings.keep_minutes,
            "program_minute_days": settings.keep_minute_days,
            // Freezes and apps that did not respond first, and then the newest others, also those of the background service.
            // Ask for a diagnosis of one of these times.
            "kept_moments": peaks.collect::<Vec<_>>(),
            "interval_milliseconds": settings.interval_ms,
            "newest_detail_utc": utc(newest),
            "newest_background_detail_utc": utc(background.newest.map(time)),
            "first_trend_utc": bounds.minutes.map(|(first, _)| minute(first)),
            "last_trend_utc": bounds.minutes.map(|(_, last)| minute(last)),
            "first_background_trend_utc": background.minutes.map(|(first, _)| minute(first)),
            "last_background_trend_utc": background.minutes.map(|(_, last)| minute(last)),
            // Says nothing about whether the app still runs.
            "has_recent_observations": recent,
            // Of the last 60 finished minutes.
            "last_hour_coverage_percent": hour.map(|mut hour| hour["coverage_percent"].take()),
        }),
    ))
}

/// Adds the version and the present time to an answer about the past.
pub fn now(value: Value) -> Value {
    answer(Some(SystemTime::now()), value)
}

#[cfg(test)]
mod tests {
    use resourcemon_core::StartupSource;

    use std::{sync::Arc, time::Duration};

    use resourcemon_core::{Connection, ProbeReading, ProcessKey, Program, Usage};

    use super::*;

    #[test]
    fn a_summary_tells_what_it_lacks() {
        let find = |metric| crate::measures::find(metric).unwrap();
        let trend = |minute| Trend {
            minute,
            seconds: 60.0,
            average: 5.0,
            least: 1.0,
            most: 9.0,
            peak: minute * 60_000,
            device: "".into(),
        };
        let all = [trend(90), trend(99)];
        let late = trend_summary(find("cpu"), &all, (0, 100));
        assert!(late["note"].as_str().unwrap().contains("last 10 minutes"));
        assert_eq!(late["first_utc"], minute(90));
        assert_eq!(late["last_utc"], minute(100));
        assert!(trend_summary(find("cpu"), &all, (90, 100))["note"].is_null());
        let none = trend_summary(find("disk_response_milliseconds"), &[], (0, 100));
        let other = "secondary_disk_response_milliseconds";
        assert!(none["note"].as_str().unwrap().contains(other));
        assert!(none["average"].is_null() && find(other) > 0);
    }

    #[test]
    fn common_exception_codes_have_a_name() {
        for (code, name) in [
            ("0xC0000005", "access violation"),
            ("c0000374", "damaged heap"),
            ("c0000409", "ended itself after an error"),
            ("c00000fd", "stack overflow"),
            ("c000001d", "illegal instruction"),
            ("c0000094", "division by zero"),
            ("c06d007e", "missing library"),
            ("e06d7363", "C++ exception"),
            ("0xe0434352", ".NET exception"),
            ("80000003", "breakpoint"),
        ] {
            assert_eq!(exception(code), Some(name));
        }
        assert_eq!(exception("c0000006"), None);
        assert_eq!(exception(""), None);
    }

    fn sample(second: u64, cpu: Option<f32>) -> SystemSample {
        let mut sample = SystemSample {
            elapsed: second as f64,
            time: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(second)),
            ..Default::default()
        };
        sample.cpu.total = cpu;
        sample
    }

    fn page(offset: usize, limit: usize) -> Page {
        Page {
            offset,
            limit,
            top: 0,
        }
    }

    #[test]
    fn unavailable_is_null_and_not_zero() {
        let mut sample = sample(0, None);
        sample.disks.push(DiskSample::default());
        sample.disks.push(DiskSample {
            total: 100,
            available: 24,
            users: Some([].into()),
            ..Default::default()
        });
        let info = SystemInfo::default();
        let value = snapshot(&info, &sample, &Devices::default());
        assert_eq!(value["cpu"]["percent"], Value::Null);
        assert_eq!(value["memory"], Value::Null);
        assert_eq!(value["disks"][0]["read_bytes_per_second"], Value::Null);
        assert_eq!(value["disks"][0]["programs"], Value::Null);
        assert_eq!(value["disks"][0]["used_percent"], Value::Null);
        assert_eq!(value["disks"][1]["used_percent"], 76.0);
        assert_eq!(value["disks"][1]["programs"], json!([]));
        assert_eq!(value["timestamp_utc"], "1970-01-01T00:00:00.000Z");
        let cpu = section(value, "cpu");
        assert_eq!(cpu["schema_version"], SCHEMA);
        assert!(cpu["cpu"].is_object() && cpu["disks"].is_null());
        assert_eq!(number(Some(f64::NAN)), Value::Null);
    }

    #[test]
    fn snapshot_memory_has_direct_gib_values() {
        let mut sample = sample(0, None);
        sample.memory.total = 134_813_700_096;
        sample.memory.used = 61_577_371_648;
        sample.memory.available = sample.memory.total - sample.memory.used;
        let report = snapshot(&SystemInfo::default(), &sample, &Devices::default());
        assert_eq!(report["memory"]["total_gib"], 125.555);
        assert_eq!(report["memory"]["used_gib"], 57.348);
        assert_eq!(report["memory"]["available_gib"], 68.207);
    }

    fn started(pid: u32, parent: Option<u32>, started: u64) -> ProcessSample {
        ProcessSample {
            key: resourcemon_core::ProcessKey { pid, started },
            parent,
            name: format!("p{pid}").into(),
            program: Some(Arc::new(Program {
                path: "C:\\Users\\somebody\\secret.exe".into(),
                ..Default::default()
            })),
            usage: Usage {
                cpu: Some(pid as f32),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn processes_come_in_pages_without_paths() {
        let all = [
            started(1, None, 5),
            started(2, Some(1), 9),
            started(3, Some(2), 4),
        ];
        let query = ProcessQuery::default();
        let value = processes(None, &all, &query, page(0, 2));
        assert_eq!(value["processes"][0]["pid"], 3);
        assert_eq!(
            (&value["matching"], &value["next_offset"]),
            (&json!(3), &json!(2))
        );
        let rest = processes(None, &all, &query, page(2, 2));
        assert_eq!(rest["processes"].as_array().unwrap().len(), 1);
        assert_eq!(rest["next_offset"], Value::Null);
        assert!(!value.to_string().contains("somebody"));

        let mut noted = value.clone();
        explain_traffic(&mut noted, &all, || "no service");
        assert_eq!(noted["traffic_note"], "no service");
        let mut counted = started(4, None, 1);
        counted.usage.sent = Some(0.0);
        let mut noted = value.clone();
        explain_traffic(&mut noted, &[started(1, None, 5), counted], || "no service");
        assert_eq!(noted, value, "nothing sent is known too");

        let two = details(None, &all, 2, Some("9")).unwrap();
        assert_eq!(two["process"]["parent_name"], "p1");
        assert_eq!(
            two["process"]["children"], 0,
            "the third one started before it"
        );
        assert!(!two.to_string().contains("somebody"));
        let three = details(None, &all, 3, None).unwrap();
        assert_eq!(three["process"]["parent_name"], Value::Null);
        assert!(details(None, &all, 2, Some("8")).is_err());
        assert!(details(None, &all, 4, None).is_err());
    }

    #[test]
    fn programs_have_totals_across_their_processes() {
        let one = |pid, name: &str, cpu, gib: Option<u64>| {
            let mut process = started(pid, None, 1);
            process.name = name.into();
            process.usage.cpu = Some(cpu);
            process.usage.memory = gib.map(|gib| gib << 30);
            process.usage.threads = Some(4);
            process
        };
        let all = [
            one(1, "twice.exe", 1.9, Some(2)),
            one(2, "twice.exe", 0.7, Some(1)),
            one(3, "once.exe", 1.0, Some(1)),
            one(4, "partly.exe", 0.2, None),
            one(5, "partly.exe", 0.1, Some(1)),
        ];
        // The second process is on another page, and still counts.
        let value = processes(None, &all, &ProcessQuery::default(), page(0, 1));
        assert_eq!(value["processes"].as_array().unwrap().len(), 1);
        let totals = value["program_totals"].as_array().unwrap();
        assert_eq!(totals.len(), 1);
        assert_eq!(totals[0]["name"], "twice.exe");
        assert_eq!(totals[0]["process_count"], 2);
        assert_eq!(totals[0]["cpu_percent"], 2.6);
        assert_eq!(totals[0]["memory_gib"], 3.0);
        assert_eq!(totals[0]["threads"], 8);
        let value = processes(None, &all, &ProcessQuery::default(), page(0, 9));
        let totals = value["program_totals"].as_array().unwrap();
        assert_eq!(totals.len(), 2, "one process needs no total");
        let partly = &totals[1];
        assert_eq!(partly["cpu_percent"], 0.3);
        // What is known of one of them is not the total.
        for key in [
            "memory_bytes",
            "memory_gib",
            "handles",
            "read_bytes_per_second",
        ] {
            assert_eq!(partly[key], Value::Null, "{key}");
        }
    }

    #[test]
    fn the_present_is_compared_with_the_time_before() {
        let then = json!({ "average": 18.0, "peak": 71.3 });
        let mut summary = then.clone();
        compare_with_now(&mut summary, Some(23.4));
        assert_eq!(summary["now"], 23.4);
        assert_eq!(summary["now_minus_average"], 5.4);
        assert_eq!(summary["now_minus_peak"], -47.9);
        for (mut summary, now) in [(then, None), (json!({ "average": null }), Some(1.0))] {
            compare_with_now(&mut summary, now);
            assert_eq!(summary["now"], number(now));
            assert_eq!(summary["now_minus_average"], Value::Null);
            assert_eq!(summary["now_minus_peak"], Value::Null);
        }
        let of = |average: Option<f64>| json!({ "average": average });
        assert_eq!(
            change(&of(Some(17.3)), &of(Some(31.049)), "average"),
            13.749
        );
        assert_eq!(change(&of(None), &of(Some(31.0)), "average"), Value::Null);

        let mut kept = History::new(Duration::from_secs(600));
        for (second, cpu) in [(1, 10.0), (2, 60.0), (3, 20.0)] {
            kept.push(sample(second, Some(cpu)), Duration::from_secs(1));
        }
        let devices = Devices::default();
        let value = history(&kept, &devices, 0, (0.0, 9.0), page(0, 9), "");
        assert_eq!(value["last_minus_average"], -10.0);
        assert_eq!(value["last_minus_peak"], -40.0);
    }

    #[test]
    fn history_tells_gaps_peaks_and_what_changed() {
        let mut kept = History::new(Duration::from_secs(600));
        for second in (0..40).chain(60..100) {
            let cpu = if (75..80).contains(&second) {
                90.0
            } else {
                10.0
            };
            let cpu = (second != 3).then_some(cpu);
            kept.push(sample(second, cpu), Duration::from_secs(1));
        }
        let devices = Devices::default();
        let value = history(&kept, &devices, 0, (0.0, 99.0), page(39, 2), "");
        assert_eq!(value["observations"], 80);
        assert_eq!(value["peak"], 90.0);
        assert_eq!(value["points"][0]["after_gap"], false);
        assert_eq!(value["points"][1]["after_gap"], true);
        assert_eq!(value["next_offset"], 41);
        let none = history(&kept, &devices, 0, (45.0, 50.0), page(0, 5), "");
        assert_eq!(
            (&none["average"], &none["peak"]),
            (&Value::Null, &Value::Null)
        );

        assert!(value["points"][0].get("started").is_none());
        let mut answered = sample(100, Some(1.0));
        answered.changes = Some(resourcemon_core::Changes {
            started: resourcemon_core::Changed {
                named: [("new.exe".into(), 7)].into(),
                others: 2,
            },
            ..Default::default()
        });
        answered.probe = Some(ProbeReading {
            target: 1,
            outcome: ProbeOutcome::Reply(8.0),
        });
        kept.push(answered, Duration::from_secs(1));
        let receive = measures::find("network_receive_bytes_per_second").unwrap();
        let network = history(&kept, &devices, receive, (99.0, 100.0), page(0, 5), "");
        assert_eq!(network["address_answers"][0]["average_milliseconds"], 8.0);
        assert_eq!(network["points"][1]["address_answer"]["outcome"], "reply");
        let started = json!({ "processes": [{ "name": "new.exe", "pid": 7 }], "others": 2 });
        assert_eq!(network["points"][1]["started"], started);
        assert!(network["points"][1].get("ended").is_none());
        let now = moment(&kept, &devices, receive, Some(100.0), 3).unwrap();
        assert_eq!(now["started"], started);
        assert!(
            value.get("address_answers").is_none(),
            "only for the network"
        );

        let at = moment(&kept, &devices, 0, Some(77.0), 3).unwrap();
        assert_eq!(at["before"]["average"], 10.0);
        assert!(at["change"].as_f64().unwrap() > 30.0);
        assert!(moment(&kept, &devices, 0, Some(50.0), 3).is_none());
        let highest = moment(&kept, &devices, 0, None, 3).unwrap();
        assert_eq!(highest["value"], 90.0);
    }

    #[test]
    fn a_program_is_followed_through_history() {
        let mut kept = History::new(Duration::from_secs(60));
        for second in 0..4 {
            let mut sample = sample(second, Some(50.0));
            let busy = (1..=6).map(|pid| started(pid, None, 1));
            // The seventh is there half of the time, and uses least.
            let quiet = (second % 2 == 0).then(|| {
                let mut quiet = started(7, None, 1);
                quiet.usage.cpu = Some(0.5);
                quiet
            });
            sample.apps = resourcemon_core::Apps::new(&busy.chain(quiet).collect::<Vec<_>>());
            kept.push(sample, Duration::from_secs(1));
        }
        let devices = Devices::default();
        let ask = |program| history(&kept, &devices, 0, (0.0, 3.0), page(0, 5), program);
        let value = ask("P7");
        assert_eq!(value["program_observations"], 2);
        assert_eq!(value["points"][0]["programs"][0]["value"], 0.5);
        assert_eq!(value["points"][1]["programs"], json!([]));
        assert_eq!(value["points"][1]["value"], 50.0, "of the whole computer");
        assert_eq!(ask("absent")["program_observations"], 0);
        let all = ask("");
        assert!(all.get("program_observations").is_none());
        assert!(all["points"][0].get("programs").is_none());
    }

    #[test]
    fn a_measurement_is_split_into_intervals() {
        let mut kept = History::new(Duration::from_secs(60));
        let mut process = Vec::new();
        for second in 0..=5_u32 {
            let mut sample = sample(second.into(), Some(second as f32));
            // Readings are never exactly a second apart.
            sample.elapsed += if second % 2 == 0 { 0.02 } else { -0.02 };
            let mut one = started(1, None, 5);
            one.private = (second < 3).then_some(100);
            process.push((sample.elapsed, one));
            kept.push(sample, Duration::from_secs(1));
        }
        let (devices, range) = (Devices::default(), (0.02, 4.98));
        let value = super::sample(&kept, &devices, range, &process, Some(2));
        let cpu = &value["metrics"][0];
        assert_eq!((&cpu["average"], &cpu["most"]), (&json!(2.5), &json!(5.0)));
        let parts = cpu["intervals"].as_array().unwrap().iter();
        let parts: Vec<_> = parts.map(|part| (&part["least"], &part["most"])).collect();
        assert_eq!(
            parts,
            [
                (&json!(0.0), &json!(2.0)),
                (&json!(3.0), &json!(4.0)),
                (&json!(5.0), &json!(5.0))
            ],
            "the last one is shorter"
        );
        let metrics = value["process"]["metrics"].as_array().unwrap();
        for metric in metrics {
            let expected = match metric["metric"].as_str().unwrap() {
                "cpu" => "cpu_percent",
                "gpu" => "gpu_percent",
                "memory" => "memory_bytes",
                "private-memory" | "gpu-memory" => "bytes",
                "io" => "io_bytes_per_second",
                "network" => "network_bytes_per_second",
                _ => "count",
            };
            assert_eq!(metric["unit"], expected, "{metric}");
        }
        let private = metrics.last().unwrap();
        assert_eq!(
            (&private["metric"], &private["average"]),
            (&json!("private-memory"), &json!(100.0))
        );
        assert_eq!(private["intervals"][2]["average"], Value::Null);
        let whole = super::sample(&kept, &devices, range, &[], None);
        assert!(whole["metrics"][0].get("intervals").is_none());
    }

    #[test]
    fn trends_are_weighted_by_what_was_observed() {
        let trend = |minute, average, seconds| Trend {
            minute,
            device: "".into(),
            average,
            least: average,
            most: average,
            peak: minute * 60_000,
            seconds,
        };
        let all = [
            trend(1, 100.0, 60.0),
            trend(2, 10.0, 60.0),
            trend(3, 40.0, 30.0),
        ];
        let value = trends(0, &all, (2, 5), 5, 1);
        assert_eq!(value["average"], 20.0);
        assert_eq!(value["coverage_percent"], 50.0);
        assert_eq!(value["points"].as_array().unwrap().len(), 1);
        assert_eq!(value["next_before_utc"], "1970-01-01T00:03:00.000Z");
        let older = trends(0, &all, (2, 5), 3, 1);
        assert_eq!(older["points"][0]["average"], 10.0);
        assert_eq!(older["average"], 20.0, "of the whole time");
        assert_eq!(older["next_before_utc"], Value::Null);
        let empty = trends(0, &[], (0, 5), 5, 9);
        assert_eq!(empty["average"], Value::Null);
    }

    #[test]
    fn rules_are_listed_with_their_units() {
        let value = rules(&Monitoring::default());
        assert_eq!(value["watching"], false);
        assert_eq!(value["rules"][0]["metric"], "cpu");
        assert_eq!(value["rules"][0]["unit"], "%");
        let rules = value["rules"].as_array().unwrap();
        let paging = rules.iter().any(|rule| rule["metric"] == "paging");
        assert_eq!(paging, cfg!(windows), "only what this system measures");
    }

    #[test]
    fn addresses_are_only_told_when_asked_for() {
        let mut list = vec![
            Connection {
                protocol: Protocol::Tcp,
                local: ([10, 0, 0, 1], 443).into(),
                remote: Some(([203, 0, 113, 7], 5_000).into()),
                state: Some("established"),
                pid: Some(7),
            };
            MAX_ENDPOINTS + 1
        ];
        list[0].pid = None;
        let connections = Connections {
            list,
            ipv4: true,
            ipv6: false,
            own_only: false,
        };
        let processes = [ProcessSample {
            key: ProcessKey { pid: 7, started: 1 },
            name: "web".into(),
            ..Default::default()
        }];
        let page = Page {
            offset: 0,
            limit: 5,
            top: 0,
        };
        let short = super::connections(&connections, &processes, "", page, false);
        assert!(!short.to_string().contains("203.0"));
        assert_eq!(short["programs"][0]["tcp"], MAX_ENDPOINTS);
        assert_eq!(short["programs"][1]["name"], Value::Null);
        assert_eq!(short["ipv6_available"], false);
        let long = super::connections(&connections, &processes, "WEB", page, true);
        assert_eq!(long["matching"], 1);
        assert_eq!(
            long["programs"][0]["endpoints"][0]["remote"],
            "203.0.113.7:5000"
        );
        assert_eq!(long["programs"][0]["endpoints_complete"], true);
        let owners = port(&connections, &processes, 443);
        assert_eq!(owners["owners"].as_array().unwrap().len(), 2);
        assert_eq!(owners["owners"][1]["start_token"], "1");
        assert!(!owners.to_string().contains("203.0"));
    }

    #[test]
    fn services_are_sorted_and_searched_with_their_processes() {
        let service = |name: &str, pid: Option<u32>| Service {
            name: name.into(),
            title: name.to_uppercase(),
            state: if pid.is_some() { RUNNING } else { "stopped" },
            pid,
            start: Some(StartMode::Delayed),
            triggered: true,
            stoppable: true,
        };
        let all = [
            service("b", None),
            service("a", Some(7)),
            service("c", Some(7)),
        ];
        let processes = [ProcessSample {
            key: ProcessKey { pid: 7, started: 1 },
            name: "host".into(),
            private: Some(5),
            ..Default::default()
        }];
        let page = Page {
            offset: 0,
            limit: 1,
            top: 0,
        };
        let mut asked = Services {
            sort: "memory",
            filter: "",
            state: None,
            workers: true,
        };
        let ask = |asked: &Services| services(None, &all, &processes, asked, page);
        let value = ask(&asked).unwrap();
        assert_eq!(
            (&value["matching"], &value["next_offset"]),
            (&json!(2), &json!(1))
        );
        assert_eq!(value["groups"][0]["services"][1]["title"], "C");
        assert_eq!(value["groups"][0]["private_memory_bytes"], 5);
        asked.state = Some("stopped");
        let value = ask(&asked).unwrap();
        assert_eq!(value["groups"][0]["services"][0]["name"], "b");
        assert_eq!(value["groups"][0]["private_memory_bytes"], Value::Null);
        asked.state = None;
        asked.filter = "HOST";
        assert_eq!(ask(&asked).unwrap()["matching"], 1);
        asked.sort = "pid";
        assert!(ask(&asked).is_err());
    }

    #[test]
    fn usage_is_sorted_and_adds_up() {
        let used = |cpu, last| Used {
            cpu: Some(cpu),
            io: Some(21_600_000_000.0),
            gpu: None,
            processes: 2,
            last,
            received: None,
            sent: None,
        };
        let programs = [
            ("a.exe", used(1.0, Some(9_000))),
            ("B.exe", used(3.0, None)),
        ];
        let totals = UsageTotals {
            seconds: 10.0,
            busy: 5.0,
            programs: programs.map(|(name, used)| (name.into(), used)).into(),
        };
        let page = Page {
            offset: 0,
            limit: 1,
            top: 0,
        };
        let ask = |sort, filter| usage(&totals, Some(&[]), &UsageAsked { sort, filter, page });
        let value = ask("cpu-time", "").unwrap();
        let first = &value["programs"][0];
        assert_eq!(
            (&first["name"], &first["cpu_share_percent"]),
            (&json!("B.exe"), &json!(60.0))
        );
        assert_eq!(
            (&first["gpu_seconds"], &first["running"]),
            (&Value::Null, &json!(0))
        );
        assert_eq!(
            (&first["io_gib"], &first["received_gib"], &first["sent_gib"]),
            (&json!(20.117), &Value::Null, &Value::Null)
        );
        assert_eq!(
            (&value["unattributed_cpu_seconds"], &value["next_offset"]),
            (&json!(1.0), &json!(1))
        );
        assert_eq!(
            ask("last-active", "").unwrap()["programs"][0]["name"],
            "a.exe"
        );
        assert_eq!(ask("io", "b.").unwrap()["matching"], 1);
        assert_eq!(ask("io", "a.exe, B").unwrap()["matching"], 2);
        assert!(ask("size", "").is_err());
    }

    #[test]
    fn the_moment_of_an_incident_belongs_to_its_measure() {
        let header = Header {
            resource: "memory_used_percent".into(),
            moment: Some(5.0),
            ..Default::default()
        };
        let own = measures::find("memory_used_percent").unwrap();
        assert_eq!(subject(&header, None), (own, Some(5.0)));
        assert_eq!(subject(&header, Some(own)), (own, Some(5.0)));
        assert_eq!(subject(&header, Some(0)), (0, None), "its peak counts");
    }

    #[test]
    fn names_of_tasks_do_not_tell_who_uses_the_computer() {
        for (task, shown) in [
            ("Autorun for Ann", "Autorun for ~"),
            ("ann_Annual report (ANN)", "~_Annual report (~)"),
            (
                "OneDrive Startup Task-S-1-5-21-12-3-1001",
                "OneDrive Startup Task-~",
            ),
            ("S-1-5-21-7 é", "~ é"),
            (
                "UpdateTaskUserS-1-5-21-12-3-4-1001Core",
                "UpdateTaskUser~Core",
            ),
            ("TLS-1-2 check", "TLS-1-2 check"),
            ("Updater", "Updater"),
        ] {
            assert_eq!(without_identity(task, "Ann"), shown);
        }
        assert_eq!(without_identity("Autorun", ""), "Autorun");
    }

    #[test]
    fn addresses_have_the_numbers_of_the_settings() {
        let settings = Monitoring {
            probe_targets: vec!["new.example".into(), "b.example".into()],
            ..Default::default()
        };
        let minute = |target: &str| Probes {
            minute: 1,
            target: target.into(),
            replies: 1,
            ..Default::default()
        };
        // The first one was replaced, and has no minutes yet.
        let minutes = [minute("old.example"), minute("b.example")];
        let answer = network_reliability(&minutes, &settings, (0, 2));
        assert_eq!(answer["targets"][0]["target"], 2);
        assert_eq!(answer["targets"][1]["target"], Value::Null);
        assert_eq!(answer["targets"][0]["timeout_percent"], 0.0);
        let lossy = |replies, timeouts| Probes {
            replies,
            timeouts,
            ..minute("b.example")
        };
        let lost = |replies, timeouts| {
            let answer = network_reliability(&[lossy(replies, timeouts)], &settings, (0, 2));
            answer["targets"][0]["timeout_percent"].clone()
        };
        assert_eq!(lost(1_404, 36), 2.5);
        assert_eq!(lost(0, 0), Value::Null, "nothing was asked");
    }

    #[test]
    fn startup_apps_are_listed_without_their_commands() {
        let app = |name: &str, source, enabled| StartupApp {
            name: name.into(),
            source,
            enabled,
            command: "C:\\Users\\somebody\\a.exe".into(),
            program: None,
        };
        let all = Startup {
            apps: vec![
                app("One", StartupSource::UserRun, Some(true)),
                app("two", StartupSource::Packaged, None),
                app("three", StartupSource::WindowsTask, Some(false)),
            ],
            incomplete: vec![StartupSource::Task],
        };
        let page = Page {
            offset: 0,
            limit: 1,
            top: 0,
        };
        let value = startup(&all, "", false, page);
        assert!(!value.to_string().contains("somebody"));
        assert_eq!(
            (&value["matching"], &value["unknown"]),
            (&json!(2), &json!(1))
        );
        assert_eq!(value["next_offset"], 1);
        assert_eq!(value["incomplete_sources"][0], "scheduled task");
        assert_eq!(startup(&all, "T", true, page)["matching"], 2);
    }
}
