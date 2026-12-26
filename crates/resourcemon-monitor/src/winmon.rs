//! Reads the incident files of WinMon, version 3: one line of compressed JSON.
//!
//! Such a file can come from anyone, so it is checked as strictly as one of ResourceMon.

use std::{
    fs::File,
    io::{self, Error, ErrorKind, Read},
    path::Path,
    sync::Arc,
    time::SystemTime,
};

use flate2::read::GzDecoder;
use resourcemon_core::{
    Apps, DiskSample, GpuSample, MemorySample, NetworkSample, ProcessKey, ProcessSample,
    SystemInfo, SystemSample, ThermalZone,
};
use resourcemon_storage::{Header, Recording};
use serde::Deserialize;

pub const EXTENSION: &str = "wmincident";
const VERSION: u32 = 3;
const MAX_FILE: u64 = 16 << 20;
const MAX_CONTENT: u64 = 64 << 20;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Incident {
    version: u32,
    frequency: f64,
    observations: Vec<Observation>,
    metric: String,
    selected_index: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Observation {
    sample: Sample,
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
    gpu_memory_used_bytes: Option<u64>,
    gpu_memory_total_bytes: Option<u64>,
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
    disk_free_bytes: Option<u64>,
    disk_total_bytes: Option<u64>,
    disk_temperature_celsius: Option<f32>,
    secondary_disk_name: Option<Arc<str>>,
    secondary_disk_active_percent: Option<f32>,
    secondary_disk_read_bytes_per_second: Option<f64>,
    secondary_disk_write_bytes_per_second: Option<f64>,
    secondary_disk_response_seconds: Option<f64>,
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
            samples.push(convert(sample, elapsed));
        }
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
        moment,
        interval_ms: (interval.clamp(0.1, 60.0) * 1_000.0).round() as u32,
        info,
        events: None,
    };
    // What ResourceMon would not have written itself is refused here.
    let mut checked = Vec::new();
    header.write(&mut checked, &samples)?;
    Recording::read(&checked[..])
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
        available: all.available_memory_bytes.unwrap_or(0),
        committed: all.committed_bytes,
        commit_limit: all.commit_limit_bytes,
        paging: all.paging_reads_per_second,
        standby: all.standby_bytes,
        modified: all.modified_bytes,
        free: all.free_bytes,
        compressed: all.compression_store_bytes,
        ..Default::default()
    };
    let disk = |id: Option<Arc<str>>, space: [Option<u64>; 2]| {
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
        temperature: all.disk_temperature_celsius,
        ..disk
    }));
    converted.disks.extend(second.map(|disk| DiskSample {
        read: all.secondary_disk_read_bytes_per_second,
        write: all.secondary_disk_write_bytes_per_second,
        active: all.secondary_disk_active_percent,
        response_ms: milliseconds(all.secondary_disk_response_seconds),
        temperature: all.secondary_disk_temperature_celsius,
        ..disk
    }));
    converted
        .networks
        .extend(all.network_name.map(|id| NetworkSample {
            id,
            receive: all.receive_bytes_per_second,
            transmit: all.send_bytes_per_second,
            total_received: all.received_bytes_since_start.unwrap_or(0),
            total_transmitted: all.sent_bytes_since_start.unwrap_or(0),
            link_bits_per_second: all.link_bits_per_second,
        }));
    let thermals = all.gpu_thermals.unwrap_or_default();
    converted.gpus.extend(all.gpu_name.map(|name| {
        let same = |one: &&Thermal| one.name.as_deref() == Some(&*name);
        let thermal = thermals.iter().find(same);
        GpuSample {
            id: all.gpu_id.unwrap_or_else(|| name.clone()),
            usage: all.gpu_percent,
            memory_used: all.gpu_memory_used_bytes,
            memory_total: all.gpu_memory_total_bytes,
            temperature: thermal.and_then(|one| one.temperature_celsius),
            fan_rpm: thermal
                .and_then(|one| one.fan_rpm)
                .map(|speed| speed as u32),
            power_percent: thermal.and_then(|one| one.power_percent),
            warning: thermal.and_then(|one| one.warning_celsius),
            maximum: thermal.and_then(|one| one.max_celsius),
            name,
        }
    }));
    converted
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
            "GpuName":"A GPU","GpuThermals":[{"Name":"A GPU","TemperatureCelsius":41.6,"FanRpm":0,"WarningCelsius":83}],
            "NetworkName":null}},"Network":null}"#;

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
        assert_eq!(sample.cpu.is_limited(), Some(true));
        assert_eq!(&*sample.cpu.zones[0].name, "TZ00");
        assert!(sample.networks.is_empty());
        let second = crate::format::utc(sample.time.unwrap());
        assert!(second.starts_with("2026-12-01T22:24:10"), "{second}");
        let app = |name: &str| {
            let mut apps = sample.apps.top.iter();
            apps.find(|app| &*app.name == name).unwrap()
        };
        assert_eq!(app("cam.exe").value(SortKey::Cpu), Some(7.5));
        assert_eq!(app("vmmem").value(SortKey::Memory), None);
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
