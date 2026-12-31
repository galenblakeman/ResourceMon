//! Reads the incident files of WinMon, version 3: one line of compressed JSON.
//!
//! Such a file can come from anyone, so it is checked as strictly as one of ResourceMon.

use std::{
    borrow::Cow,
    fmt,
    fs::File,
    io::{self, Error, ErrorKind, Read},
    path::Path,
    sync::Arc,
    time::SystemTime,
};

use flate2::read::GzDecoder;
use resourcemon_core::{
    Apps, Changed, Changes, DiskSample, DiskUser, Event, EventKind, Events, Failure, GpuSample,
    LogState, MAX_HISTORY_SAMPLES, MemorySample, NetworkSample, ProcessKey, ProcessSample,
    SystemInfo, SystemSample, ThermalZone,
};
use resourcemon_storage::{Header, Recording};
use serde::{
    Deserialize, Deserializer,
    de::{Error as _, SeqAccess, Visitor},
};

pub const EXTENSION: &str = "wmincident";
const VERSION: u32 = 3;
const MAX_FILE: u64 = 16 << 20;
const MAX_CONTENT: u64 = 64 << 20;
/// Each can take much more memory than text. Gaps are left out later, so there may be more than a recording has.
const MAX_OBSERVATIONS: usize = 2 * MAX_HISTORY_SAMPLES;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Incident {
    version: u32,
    frequency: f64,
    #[serde(deserialize_with = "observations")]
    observations: Vec<Observation>,
    metric: String,
    selected_index: usize,
    windows_events: Option<WindowsEvents>,
    disk_trace: Option<DiskTrace>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct WindowsEvents {
    events: Vec<WindowsEvent>,
    coverage: Vec<Coverage>,
    limit_reached: bool,
}

/// Its message is not taken over: ResourceMon keeps none.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct WindowsEvent {
    timestamp: jiff::Timestamp,
    provider: String,
    event_id: u32,
    level: u32,
    crash_signature: Option<Signature>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Signature {
    application: String,
    application_version: String,
    module: Option<String>,
    module_version: Option<String>,
    exception_code: Option<u32>,
    offset: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Coverage {
    log: String,
    /// 0 is unknown and 1 complete. Others say why it was not read.
    status: u8,
}

/// What WinMon counted for some seconds after a rule for a disk.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct DiskTrace {
    volume: String,
    start_utc: Option<jiff::Timestamp>,
    end_utc: Option<jiff::Timestamp>,
    events_lost: u64,
    processes: Vec<DiskProcess>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct DiskProcess {
    name: Arc<str>,
    read_bytes: u64,
    write_bytes: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Observation {
    sample: Sample,
    started: Option<Vec<Process>>,
    stopped: Option<Vec<Process>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Sample {
    timestamp: jiff::Timestamp,
    monotonic_timestamp: i64,
    #[serde(default)]
    is_gap: bool,
    total_cpu_percent: Option<f32>,
    interval_seconds: Option<f64>,
    logical_processor_percents: Option<Vec<Option<f32>>>,
    #[serde(default)]
    processes: Vec<Process>,
    resources: Option<Resources>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Process {
    process_id: u32,
    #[serde(default)]
    creation_ticks: u64,
    name: String,
    image_path: Option<String>,
    cpu_percent: Option<f32>,
    working_set_bytes: Option<u64>,
    io_bytes_per_second: Option<f64>,
    gpu_percent: Option<f32>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Resources {
    cpu_temperature: Option<Temperature>,
    cpu_performance_limit_percent: Option<f32>,
    thermal_zones: Option<Vec<Zone>>,
    cpu_clock_mhz: Option<f64>,
    cpu_kernel_percent: Option<f32>,
    total_memory_bytes: Option<u64>,
    used_memory_bytes: Option<u64>,
    available_memory_bytes: Option<u64>,
    committed_bytes: Option<u64>,
    commit_limit_bytes: Option<u64>,
    paging_reads_per_second: Option<f64>,
    standby_bytes: Option<u64>,
    modified_bytes: Option<u64>,
    free_bytes: Option<u64>,
    compression_store_bytes: Option<u64>,
    gpu_name: Option<Arc<str>>,
    gpu_id: Option<Arc<str>>,
    gpu_percent: Option<f32>,
    gpu_engine: Option<Arc<str>>,
    gpu_memory_used_bytes: Option<u64>,
    gpu_memory_total_bytes: Option<u64>,
    gpu_shared_memory_used_bytes: Option<u64>,
    gpu_graphics_clock_mhz: Option<f64>,
    gpu_thermals: Option<Vec<Thermal>>,
    network_name: Option<Arc<str>>,
    link_bits_per_second: Option<u64>,
    receive_bytes_per_second: Option<f64>,
    send_bytes_per_second: Option<f64>,
    received_bytes_since_start: Option<u64>,
    sent_bytes_since_start: Option<u64>,
    disk_name: Option<Arc<str>>,
    disk_active_percent: Option<f32>,
    disk_read_bytes_per_second: Option<f64>,
    disk_write_bytes_per_second: Option<f64>,
    disk_response_seconds: Option<f64>,
    disk_queue_length: Option<f64>,
    disk_free_bytes: Option<u64>,
    disk_total_bytes: Option<u64>,
    disk_temperature_celsius: Option<f32>,
    secondary_disk_name: Option<Arc<str>>,
    secondary_disk_active_percent: Option<f32>,
    secondary_disk_read_bytes_per_second: Option<f64>,
    secondary_disk_write_bytes_per_second: Option<f64>,
    secondary_disk_response_seconds: Option<f64>,
    secondary_disk_queue_length: Option<f64>,
    secondary_disk_free_bytes: Option<u64>,
    secondary_disk_total_bytes: Option<u64>,
    secondary_disk_temperature_celsius: Option<f32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Temperature {
    hardware_name: Option<String>,
    celsius: Option<f32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Thermal {
    name: Option<String>,
    temperature_celsius: Option<f32>,
    fan_rpm: Option<f64>,
    power_percent: Option<f32>,
    warning_celsius: Option<f32>,
    max_celsius: Option<f32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Zone {
    name: Arc<str>,
    celsius: f32,
}

/// Stops at the limit, before the rest takes memory.
fn observations<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<Observation>, D::Error> {
    struct Limited;
    impl<'de> Visitor<'de> for Limited {
        type Value = Vec<Observation>;

        fn expecting(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(to, "at most {MAX_OBSERVATIONS} observations")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut from: A) -> Result<Self::Value, A::Error> {
            let mut all = Vec::new();
            while let Some(one) = from.next_element()? {
                if all.len() == MAX_OBSERVATIONS {
                    return Err(A::Error::invalid_length(all.len() + 1, &self));
                }
                all.push(one);
            }
            Ok(all)
        }
    }
    from.deserialize_seq(Limited)
}

pub fn open(path: &Path) -> io::Result<Recording> {
    let file = File::open(path)?;
    if file.metadata()?.len() > MAX_FILE {
        return Err(Error::new(ErrorKind::InvalidData, "the file is too large"));
    }
    read(file)
}

fn read(from: impl Read) -> io::Result<Recording> {
    let invalid = |text: &str| Error::new(ErrorKind::InvalidData, text);
    let mut content = Vec::new();
    let unpacked = GzDecoder::new(from.take(MAX_FILE)).take(MAX_CONTENT);
    let foreign = |_| invalid("this is not an incident of WinMon");
    { unpacked }.read_to_end(&mut content).map_err(foreign)?;
    let incident: Incident = serde_json::from_slice(&content)
        .map_err(|_| invalid("this is not an incident of WinMon, or it is too large"))?;
    drop(content);
    if incident.version != VERSION {
        return Err(invalid("another version of WinMon made this incident"));
    }
    if !(incident.frequency >= 1.0 && incident.frequency <= 1e12) {
        return Err(invalid("the incident has an impossible clock"));
    }
    let first = incident.observations.first();
    let first = first.map_or(0, |first| first.sample.monotonic_timestamp);
    let elapsed = |sample: &Sample| {
        sample.monotonic_timestamp.saturating_sub(first) as f64 / incident.frequency
    };
    let selected = incident.observations.get(incident.selected_index);
    let moment = selected.map(|one| elapsed(&one.sample));
    let mut info = SystemInfo {
        os: "Windows".into(),
        ..Default::default()
    };
    let mut intervals = Vec::new();
    let mut samples = Vec::new();
    for observation in incident.observations {
        let sample = observation.sample;
        let changes = observation.started.zip(observation.stopped);
        let changes = changes.map(|(started, stopped)| Changes {
            started: changed(started),
            ended: changed(stopped),
        });
        let logical = sample.logical_processor_percents.as_ref();
        info.logical_processors = logical.map_or(info.logical_processors, Vec::len);
        let resources = sample.resources.as_ref();
        let cpu = resources.and_then(|all| all.cpu_temperature.as_ref());
        if let Some(name) = cpu.and_then(|cpu| cpu.hardware_name.as_ref()) {
            info.cpu_model.clone_from(name);
        }
        intervals.extend(sample.interval_seconds.filter(|seconds| *seconds > 0.0));
        // WinMon marks here that it missed something. ResourceMon sees that from the times.
        if !sample.is_gap {
            let elapsed = elapsed(&sample);
            samples.push(SystemSample {
                changes,
                ..convert(sample, elapsed)
            });
        }
    }
    if let Some(trace) = incident.disk_trace {
        add_users(&mut samples, &trace);
    }
    intervals.sort_by(f64::total_cmp);
    let interval = intervals.get(intervals.len() / 2).copied().unwrap_or(1.0);
    let selected = samples
        .iter()
        .find(|sample| Some(sample.elapsed) >= moment)
        .or(samples.last());
    let header = Header {
        saved: selected.and_then(|sample| sample.time),
        reason: format!("From WinMon: {}", words(&incident.metric)),
        resource: resource(&incident.metric).into(),
        disks: Vec::new(),
        moment,
        interval_ms: (interval.clamp(0.1, 60.0) * 1_000.0).round() as u32,
        info,
        events: incident.windows_events.and_then(events),
    };
    // What ResourceMon would not have written itself is refused here.
    let mut checked = Vec::new();
    header.write(&mut checked, &samples)?;
    Recording::read(&checked[..])
}

/// `None` if WinMon did not look.
fn events(from: WindowsEvents) -> Option<Events> {
    if from.coverage.iter().all(|log| log.status == 0) {
        return None;
    }
    let logs = from.coverage.into_iter().map(|log| LogState {
        name: Cow::Owned(log.log),
        complete: log.status == 1 && !from.limit_reached,
        limited: from.limit_reached,
        oldest: None,
    });
    let failure = |from: Signature| Failure {
        app: from.application,
        app_version: from.application_version,
        module: from.module.unwrap_or_default(),
        module_version: from.module_version.unwrap_or_default(),
        code: from
            .exception_code
            .map_or_else(String::new, |code| format!("{code:x}")),
        offset: from
            .offset
            .map_or_else(String::new, |offset| format!("{offset:x}")),
    };
    let list = from.events.into_iter().filter_map(|event| {
        Some(Event {
            time: SystemTime::try_from(event.timestamp).ok()?,
            // WinMon keeps some that ResourceMon has no kind for.
            kind: EventKind::of(&event.provider, event.event_id, event.level)?,
            source: event.provider,
            id: event.event_id,
            failure: event.crash_signature.map(failure),
        })
    });
    let mut events = Events {
        logs: logs.collect(),
        list: list.collect(),
    };
    events.tidy();
    Some(events)
}

/// Spreads what WinMon counted evenly over the seconds it counted, as it keeps only the sum.
fn add_users(samples: &mut [SystemSample], trace: &DiskTrace) {
    let (Some(start), Some(end), 0) = (trace.start_utc, trace.end_utc, trace.events_lost) else {
        return;
    };
    let (Ok(start), Ok(end)) = (SystemTime::try_from(start), SystemTime::try_from(end)) else {
        return;
    };
    let seconds = end.duration_since(start).unwrap_or_default().as_secs_f32();
    if seconds <= 0.0 {
        return;
    }
    let users = trace.processes.iter().map(|process| DiskUser {
        name: process.name.clone(),
        read: process.read_bytes as f32 / seconds,
        write: process.write_bytes as f32 / seconds,
    });
    let users = DiskUser::busiest(users);
    let during = |sample: &&mut SystemSample| {
        sample
            .time
            .is_some_and(|time| (start..=end).contains(&time))
    };
    for sample in samples.iter_mut().filter(during) {
        let mut disks = sample.disks.iter_mut();
        if let Some(disk) = disks.find(|disk| *disk.id == *trace.volume) {
            disk.users = Some(users.clone());
        }
    }
}

fn convert(sample: Sample, elapsed: f64) -> SystemSample {
    let time = SystemTime::try_from(sample.timestamp).ok();
    let processes: Vec<ProcessSample> = sample.processes.into_iter().map(process).collect();
    let mut converted = SystemSample {
        elapsed,
        time,
        apps: Apps::new(&processes),
        ..Default::default()
    };
    converted.cpu.total = sample.total_cpu_percent;
    let logical = sample.logical_processor_percents.unwrap_or_default();
    // Without one of them the others would get the wrong numbers.
    converted.cpu.logical = logical
        .into_iter()
        .collect::<Option<_>>()
        .unwrap_or_default();
    let Some(all) = sample.resources else {
        return converted;
    };
    converted.cpu.temperature = all.cpu_temperature.and_then(|one| one.celsius);
    converted.cpu.performance_limit = all.cpu_performance_limit_percent;
    let zones = all.thermal_zones.unwrap_or_default().into_iter();
    let zones = zones.map(|Zone { name, celsius }| ThermalZone { name, celsius });
    converted.cpu.zones = zones.collect();
    converted.cpu.clock_mhz = all.cpu_clock_mhz;
    converted.cpu.kernel = all.cpu_kernel_percent;
    converted.memory = MemorySample {
        total: all.total_memory_bytes.unwrap_or(0),
        used: all.used_memory_bytes.unwrap_or(0),
        // Read apart from the others, so it can be missing alone.
        available: all
            .available_memory_bytes
            .or_else(|| all.total_memory_bytes?.checked_sub(all.used_memory_bytes?))
            .unwrap_or(0),
        committed: all.committed_bytes,
        commit_limit: all.commit_limit_bytes,
        paging: all.paging_reads_per_second,
        standby: all.standby_bytes,
        modified: all.modified_bytes,
        free: all.free_bytes,
        compressed: all.compression_store_bytes,
        ..Default::default()
    };
    // WinMon writes an empty name for what it did not watch.
    let named = |name: Option<Arc<str>>| name.filter(|name| !name.is_empty());
    let disk = |id: Option<Arc<str>>, space: [Option<u64>; 2]| {
        let id = named(id);
        Some(DiskSample {
            name: id.clone()?,
            id: id?,
            total: space[0].unwrap_or(0),
            available: space[1].unwrap_or(0),
            ..Default::default()
        })
    };
    let first = disk(all.disk_name, [all.disk_total_bytes, all.disk_free_bytes]);
    let second = disk(
        all.secondary_disk_name,
        [
            all.secondary_disk_total_bytes,
            all.secondary_disk_free_bytes,
        ],
    );
    let milliseconds = |seconds: Option<f64>| seconds.map(|seconds| seconds * 1_000.0);
    converted.disks.extend(first.map(|disk| DiskSample {
        read: all.disk_read_bytes_per_second,
        write: all.disk_write_bytes_per_second,
        active: all.disk_active_percent,
        response_ms: milliseconds(all.disk_response_seconds),
        queue: all.disk_queue_length,
        temperature: all.disk_temperature_celsius,
        ..disk
    }));
    converted.disks.extend(second.map(|disk| DiskSample {
        read: all.secondary_disk_read_bytes_per_second,
        write: all.secondary_disk_write_bytes_per_second,
        active: all.secondary_disk_active_percent,
        response_ms: milliseconds(all.secondary_disk_response_seconds),
        queue: all.secondary_disk_queue_length,
        temperature: all.secondary_disk_temperature_celsius,
        ..disk
    }));
    converted.networks.extend(named(all.network_name).map(|id| {
        NetworkSample {
            id,
            receive: all.receive_bytes_per_second,
            transmit: all.send_bytes_per_second,
            total_received: all.received_bytes_since_start.unwrap_or(0),
            total_transmitted: all.sent_bytes_since_start.unwrap_or(0),
            since_start: all
                .received_bytes_since_start
                .zip(all.sent_bytes_since_start),
            link_bits_per_second: all.link_bits_per_second,
        }
    }));
    let thermals = all.gpu_thermals.unwrap_or_default();
    converted.gpus.extend(named(all.gpu_name).map(|name| {
        let same = |one: &&Thermal| one.name.as_deref() == Some(&*name);
        let thermal = thermals.iter().find(same);
        GpuSample {
            id: all.gpu_id.unwrap_or_else(|| name.clone()),
            usage: all.gpu_percent,
            engine: all.gpu_engine.filter(|engine| !engine.is_empty()),
            memory_used: all.gpu_memory_used_bytes,
            memory_total: all.gpu_memory_total_bytes,
            memory_shared: all.gpu_shared_memory_used_bytes,
            temperature: thermal.and_then(|one| one.temperature_celsius),
            fan_rpm: thermal
                .and_then(|one| one.fan_rpm)
                .map(|speed| speed as u32),
            power_percent: thermal.and_then(|one| one.power_percent),
            power: None,
            clock_mhz: all.gpu_graphics_clock_mhz,
            warning: thermal.and_then(|one| one.warning_celsius),
            maximum: thermal.and_then(|one| one.max_celsius),
            name,
        }
    }));
    converted
}

fn changed(processes: Vec<Process>) -> Changed {
    let processes = processes.into_iter().map(process);
    Changed::new(processes.map(|one| (one.name, one.key.pid)).collect())
}

fn process(process: Process) -> ProcessSample {
    // ResourceMon names programs by their file.
    let path = process.image_path.unwrap_or_default();
    let file = path
        .rsplit(['\\', '/'])
        .next()
        .filter(|file| !file.is_empty());
    let mut converted = ProcessSample {
        key: ProcessKey {
            pid: process.process_id,
            started: process.creation_ticks,
        },
        name: file.unwrap_or(&process.name).into(),
        ..Default::default()
    };
    converted.usage.cpu = process.cpu_percent;
    converted.usage.gpu = process.gpu_percent;
    converted.usage.memory = process.working_set_bytes;
    // Together, because WinMon does not tell them apart.
    converted.usage.read = process.io_bytes_per_second;
    converted
}

/// "CpuTemperature" as "cpu temperature".
fn words(metric: &str) -> String {
    let mut words = String::new();
    for letter in metric.chars().take(60) {
        if letter.is_uppercase() && !words.is_empty() {
            words.push(' ');
        }
        words.extend(letter.to_lowercase());
    }
    words
}

fn resource(metric: &str) -> &'static str {
    let subject = metric.trim_start_matches("Application");
    let subject = subject.trim_start_matches("Service");
    let known = [
        ("Memory", "memory"),
        ("Commit", "memory"),
        ("Paging", "memory"),
        ("PrimaryDisk", "disk"),
        ("SecondaryDisk", "second-disk"),
        ("Network", "network"),
        ("Gpu", "gpu"),
    ];
    let known = known.iter().find(|(start, _)| subject.starts_with(start));
    known.map_or("cpu", |(_, resource)| resource)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::{Compression, write::GzEncoder};
    use resourcemon_core::SortKey;

    use super::*;

    fn packed(text: &str) -> Vec<u8> {
        let mut file = GzEncoder::new(Vec::new(), Compression::fast());
        file.write_all(text.as_bytes()).unwrap();
        file.finish().unwrap()
    }

    const SAMPLE: &str = r#"{"Sample":{"Timestamp":"2026-12-01T16:24:TT.2919788-06:00",
        "MonotonicTimestamp":CLOCK,"TotalCpuPercent":78.5,"IsGap":GAP,"IntervalSeconds":1.01,
        "LogicalProcessorPercents":[70,80],"Unknown":{"a":[1]},
        "Processes":[
            {"ProcessId":4,"CreationTicks":9,"Name":"cam","ImagePath":"C:\\x\\cam.exe","CpuPercent":7.5,
                "WorkingSetBytes":100,"IoBytesPerSecond":5,"GpuPercent":null},
            {"ProcessId":5,"CreationTicks":9,"Name":"vmmem","ImagePath":"","CpuPercent":70}],
        "Resources":{"CpuTemperature":{"HardwareName":"A CPU","Celsius":90.875},"TotalMemoryBytes":1000,
            "CpuPerformanceLimitPercent":87,"ThermalZones":[{"Name":"TZ00","Celsius":27.9,"Unchanging":false}],
            "UsedMemoryBytes":600,"DiskName":"C:","DiskResponseSeconds":0.004,"DiskTemperatureCelsius":57,
            "GpuName":"A GPU","GpuEngine":"3D","GpuThermals":[{"Name":"A GPU","TemperatureCelsius":41.6,"FanRpm":0,"WarningCelsius":83}],
            "SecondaryDiskName":"","NetworkName":""}},"Network":null,"Stopped":[],
        "Started":[{"ProcessId":7,"CreationTicks":9,"Name":"new","ImagePath":"C:\\x\\new.exe"}]}"#;

    fn incident(version: u32, clocks: &[i64]) -> Vec<u8> {
        let samples = clocks.iter().enumerate().map(|(place, clock)| {
            let sample = SAMPLE.replace("CLOCK", &clock.to_string());
            let sample = sample.replace("GAP", if place == 1 { "true" } else { "false" });
            sample.replace("TT", &format!("{:02}", place + 10))
        });
        let samples: Vec<String> = samples.collect();
        packed(&format!(
            r#"{{"Version":{version},"Frequency":10000000,"Observations":[{}],
            "Metric":"CpuTemperature","SelectedIndex":2,"WindowsEvents":null}}"#,
            samples.join(",")
        ))
    }

    #[test]
    fn an_incident_becomes_a_recording() {
        let clocks = [50_000_000, 55_000_000, 60_000_000, 70_000_000];
        let recording = read(&incident(3, &clocks)[..]).unwrap();
        let header = &recording.header;
        assert_eq!(header.reason, "From WinMon: cpu temperature");
        assert_eq!((&*header.resource, header.moment), ("cpu", Some(1.0)));
        assert_eq!(
            (header.interval_ms, header.info.logical_processors),
            (1_010, 2)
        );
        assert_eq!(header.info.cpu_model, "A CPU");
        let times: Vec<f64> = recording.samples.iter().map(|one| one.elapsed).collect();
        assert_eq!(times, [0.0, 1.0, 2.0], "the gap is left out");
        let sample = &recording.samples[0];
        assert_eq!(sample.cpu.temperature, Some(90.875));
        assert_eq!(sample.disks[0].response_ms, Some(4.0));
        assert_eq!(sample.gpus[0].temperature, Some(41.6));
        assert_eq!(sample.gpus[0].warning, Some(83.0));
        assert_eq!(sample.gpus[0].engine.as_deref(), Some("3D"));
        assert_eq!(sample.cpu.is_limited(), Some(true));
        assert_eq!(&*sample.cpu.zones[0].name, "TZ00");
        assert!(sample.networks.is_empty());
        assert_eq!(sample.disks.len(), 1);
        assert_eq!(sample.memory.available, 400);
        let second = crate::format::utc(sample.time.unwrap());
        assert!(second.starts_with("2026-12-01T22:24:10"), "{second}");
        let app = |name: &str| {
            let mut apps = sample.apps.top.iter();
            apps.find(|app| &*app.name == name).unwrap()
        };
        assert_eq!(app("cam.exe").value(SortKey::Cpu), Some(7.5));
        assert_eq!(app("vmmem").value(SortKey::Memory), None);
        let changes = sample.changes.as_ref().unwrap();
        assert_eq!(*changes.started.named, [("new.exe".into(), 7)]);
        assert!(changes.ended.named.is_empty());
    }

    #[test]
    fn events_and_disk_traces_come_along() {
        let whole = |events: &str, trace: &str| {
            let sample = SAMPLE.replace("GAP", "false");
            let samples: Vec<String> = (0..4)
                .map(|second| {
                    let sample = sample.replace("CLOCK", &(second * 10_000_000).to_string());
                    sample.replace("TT", &format!("{:02}", second + 10))
                })
                .collect();
            let samples = samples.join(",");
            read(
                &packed(&format!(
                    r#"{{"Version":3,"Frequency":10000000,"Observations":[{samples}],"Metric":"PrimaryDiskLatency",
                "SelectedIndex":0,"WindowsEvents":{events},"DiskTrace":{trace}}}"#
                ))[..],
            )
        };
        let signature = r#"{"Kind":0,"Application":"a.exe","ApplicationVersion":"1.0","Module":"m.dll",
            "ModuleVersion":"2.0","ExceptionCode":3221225477,"Offset":255}"#;
        let event = |source: &str, id: u32, signature: &str| {
            format!(
                r#"{{"Timestamp":"2026-12-01T22:24:11Z","Provider":"{source}","EventId":{id},"Level":2,
                "Message":"Secret","ProcessId":null,"CreationTicks":null,"CrashSignature":{signature}}}"#
            )
        };
        let list = [
            event("Application Error", 1000, signature),
            event("disk", 7, "null"),
            event("Something else", 5, "null"),
        ];
        let events = |application: u8, list: &str| {
            format!(
                r#"{{"Events":[{list}],"Coverage":[{{"Log":"Application","Status":{application}}},
                {{"Log":"System","Status":0}}],"LimitReached":false}}"#
            )
        };
        let trace = |lost: u32| {
            format!(
                r#"{{"Volume":"C:","Status":0,"StartUtc":"2026-12-01T22:24:11Z","EndUtc":"2026-12-01T22:24:13Z",
                "ObservedOperations":9,"ObservedBytes":9000,"BoundaryOperations":0,"EventsLost":{lost},
                "LimitsReached":false,"Processes":[{{"ProcessId":4,"Lifetime":9,"Name":"cam.exe",
                "Operations":9,"ReadBytes":1000,"WriteBytes":8000}}]}}"#
            )
        };
        let recording = whole(&events(1, &list.join(",")), &trace(0)).unwrap();
        let found = recording.header.events.unwrap();
        let kinds: Vec<EventKind> = found.list.iter().map(|event| event.kind).collect();
        assert_eq!(kinds, [EventKind::Crash, EventKind::Disk]);
        let failure = found.list[0].failure.as_ref().unwrap();
        assert_eq!((&*failure.code, &*failure.offset), ("c0000005", "ff"));
        assert!(found.logs[0].complete && !found.logs[1].complete);
        assert!(!format!("{found:?}").contains("Secret"));
        let users = recording
            .samples
            .iter()
            .map(|sample| sample.disks[0].users.as_deref());
        let users: Vec<_> = users.collect();
        assert!(users[0].is_none() && users[3].is_none(), "not counted then");
        let cam = &users[1].unwrap()[0];
        assert_eq!(
            (&*cam.name, cam.read, cam.write),
            ("cam.exe", 500.0, 4_000.0)
        );

        let unknown = whole(&events(0, ""), &trace(1)).unwrap();
        assert!(unknown.header.events.is_none(), "nobody looked");
        let mut disks = unknown.samples.iter().flat_map(|sample| &sample.disks);
        assert!(disks.all(|disk| disk.users.is_none()), "some were lost");
    }

    #[test]
    fn too_many_observations_are_refused_before_they_take_memory() {
        let parse = |count: usize| {
            let one = r#"{"Sample":{"Timestamp":"2026-12-01T22:24:10Z","MonotonicTimestamp":0}}"#;
            let all = vec![one; count].join(",");
            serde_json::from_str::<Incident>(&format!(
                r#"{{"Version":3,"Frequency":1,"Observations":[{all}],"Metric":"Cpu","SelectedIndex":0}}"#
            ))
        };
        assert!(parse(MAX_OBSERVATIONS).is_ok());
        let error = parse(MAX_OBSERVATIONS + 1).err().unwrap().to_string();
        assert!(error.contains("at most"), "{error}");
    }

    #[test]
    fn other_and_damaged_files_are_refused() {
        let good = incident(3, &[1, 2, 20_000_000]);
        for bad in [
            b"nothing".to_vec(),
            packed("{}"),
            good[..good.len() / 2].to_vec(),
            incident(4, &[1, 2, 3]),
            // Time runs backwards.
            incident(3, &[30_000_000, 2, 1]),
        ] {
            assert!(read(&bad[..]).is_err());
        }
        assert_eq!(resource("ApplicationMemory"), "memory");
        assert_eq!(resource("SecondaryDiskLatency"), "second-disk");
        assert_eq!(resource("AppNotResponding"), "cpu");
    }
}
