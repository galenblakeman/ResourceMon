//! What is kept as one-minute averages.

use std::{
    sync::Arc,
    time::{Duration, SystemTime},
};

use resourcemon_core::{BoardSensorKind, DiskSample, SystemSample};

use crate::{
    devices::{Devices, Resource, Unit},
    format,
    lang::tr,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Level,
    Committed,
    Paging,
    Read,
    Write,
    Response,
    Temperature,
    Receive,
    Send,
    /// Whether it is held back or too hot, as 0 or 100, so that an average is the share of the time.
    Limited,
    Fan,
}

/// What is kept as one-minute averages, with the names that files use.
pub const MEASURES: [(&str, Resource, Part); 22] = [
    ("cpu_percent", Resource::Cpu, Part::Level),
    ("memory_used_percent", Resource::Memory, Part::Level),
    (
        "memory_committed_percent",
        Resource::Memory,
        Part::Committed,
    ),
    (
        "memory_paging_reads_per_second",
        Resource::Memory,
        Part::Paging,
    ),
    ("disk_active_percent", Resource::Disk, Part::Level),
    ("disk_read_bytes_per_second", Resource::Disk, Part::Read),
    ("disk_write_bytes_per_second", Resource::Disk, Part::Write),
    ("disk_response_milliseconds", Resource::Disk, Part::Response),
    (
        "secondary_disk_active_percent",
        Resource::SecondDisk,
        Part::Level,
    ),
    (
        "secondary_disk_read_bytes_per_second",
        Resource::SecondDisk,
        Part::Read,
    ),
    (
        "secondary_disk_write_bytes_per_second",
        Resource::SecondDisk,
        Part::Write,
    ),
    (
        "secondary_disk_response_milliseconds",
        Resource::SecondDisk,
        Part::Response,
    ),
    (
        "network_receive_bytes_per_second",
        Resource::Network,
        Part::Receive,
    ),
    (
        "network_send_bytes_per_second",
        Resource::Network,
        Part::Send,
    ),
    ("gpu_percent", Resource::Gpu, Part::Level),
    ("cpu_temperature_celsius", Resource::Cpu, Part::Temperature),
    ("gpu_temperature_celsius", Resource::Gpu, Part::Temperature),
    (
        "disk_temperature_celsius",
        Resource::Disk,
        Part::Temperature,
    ),
    (
        "secondary_disk_temperature_celsius",
        Resource::SecondDisk,
        Part::Temperature,
    ),
    ("cpu_limited_percent", Resource::Cpu, Part::Limited),
    ("gpu_hot_percent", Resource::Gpu, Part::Limited),
    ("cpu_fan_rpm", Resource::Cpu, Part::Fan),
];

/// The place of a measure in [`MEASURES`], from its name or that of a resource.
pub fn find(name: &str) -> Result<usize, String> {
    let name = name.trim();
    let mut measures = MEASURES.iter();
    let found = measures.position(|(key, resource, _)| *key == name || resource.key() == name);
    found.ok_or_else(|| {
        let names: Vec<&str> = MEASURES.iter().map(|(key, _, _)| *key).collect();
        format!(
            "There is no such metric. Use cpu, memory, disk, second-disk, network, gpu, {}.",
            names.join(", ")
        )
    })
}

/// The reading of one measure in a sample.
pub fn value(devices: &Devices, sample: &SystemSample, measure: usize) -> Option<f64> {
    let (_, resource, part) = MEASURES[measure];
    read(devices, sample, resource, part).1
}

/// The readings of one sample to average, with their devices.
pub fn readings<'a>(
    devices: &'a Devices,
    sample: &'a SystemSample,
) -> impl Iterator<Item = (&'static str, Arc<str>, Option<f64>)> + 'a {
    MEASURES.into_iter().map(|(key, resource, part)| {
        let (device, value) = read(devices, sample, resource, part);
        (key, device.unwrap_or_default(), value)
    })
}

fn share(is_so: bool) -> f32 {
    if is_so { 100.0 } else { 0.0 }
}

fn read(
    devices: &Devices,
    sample: &SystemSample,
    resource: Resource,
    part: Part,
) -> (Option<Arc<str>>, Option<f64>) {
    match resource {
        Resource::Cpu => {
            let cpu = &sample.cpu;
            let value = match part {
                Part::Temperature => cpu.temperature,
                Part::Limited => cpu.is_limited().map(share),
                Part::Fan => {
                    let mut board = sample.board.iter();
                    let fan = board.find(|one| {
                        one.kind == BoardSensorKind::Fan && one.name.starts_with("CPU")
                    });
                    fan.map(|fan| fan.value)
                }
                _ => cpu.total,
            };
            (None, value.map(f64::from))
        }
        Resource::Memory => {
            let memory = &sample.memory;
            let value = match part {
                Part::Committed => memory.committed_percent().map(f64::from),
                Part::Paging => memory.paging,
                _ => memory.used_percent().map(f64::from),
            };
            (None, value)
        }
        Resource::Disk | Resource::SecondDisk => {
            let disk = devices.disk(resource, sample);
            let value = disk.and_then(|disk: &DiskSample| match part {
                Part::Read => disk.read,
                Part::Write => disk.write,
                Part::Response => disk.response_ms,
                Part::Temperature => disk.temperature.map(f64::from),
                _ => disk.active.map(f64::from),
            });
            (disk.map(|disk| disk.id.clone()), value)
        }
        Resource::Network => {
            let network = devices.network(sample);
            let value = network.and_then(|network| match part {
                Part::Send => network.transmit,
                _ => network.receive,
            });
            (network.map(|network| network.id.clone()), value)
        }
        Resource::Gpu => {
            let gpu = devices.gpu(sample);
            let value = gpu.and_then(|gpu| match part {
                Part::Temperature => gpu.temperature,
                Part::Limited => gpu.is_hot().map(share),
                _ => gpu.usage,
            });
            let value = value.map(f64::from);
            (gpu.map(|gpu| gpu.name.clone()), value)
        }
    }
}

/// What a measure is called in lists.
pub fn name(devices: &Devices, resource: Resource, part: Part) -> String {
    let device = devices.name(resource);
    match part {
        Part::Level if matches!(resource, Resource::Disk | Resource::SecondDisk) => {
            format!("{device} activity")
        }
        Part::Level => device,
        Part::Committed => "Committed memory".into(),
        Part::Paging => "Paging reads".into(),
        Part::Read => format!("{device} read"),
        Part::Write => format!("{device} write"),
        Part::Response => format!("{device} response time"),
        Part::Temperature => format!("{device} temperature"),
        Part::Receive => "Network receive".into(),
        Part::Send => "Network send".into(),
        Part::Limited if resource == Resource::Gpu => tr("GPU at its temperature limit").into(),
        Part::Limited => tr("CPU held back").into(),
        Part::Fan => tr("CPU fan").into(),
    }
}

pub fn text(part: Part, value: f64) -> String {
    match part {
        Part::Level | Part::Committed | Part::Limited => Unit::Percent.text(value),
        Part::Fan => format!("{value:.0} RPM"),
        Part::Response => format!("{value:.1} ms"),
        Part::Paging => format!("{value:.0}/s"),
        Part::Temperature => format::temperature(Some(value as f32)),
        _ => Unit::Rate.text(value),
    }
}

/// A time from milliseconds since 1970.
pub fn time(milliseconds: i64) -> SystemTime {
    let away = Duration::from_millis(milliseconds.unsigned_abs());
    let time = if milliseconds < 0 {
        SystemTime::UNIX_EPOCH.checked_sub(away)
    } else {
        SystemTime::UNIX_EPOCH.checked_add(away)
    };
    time.unwrap_or(SystemTime::UNIX_EPOCH)
}

#[cfg(test)]
mod tests {
    use resourcemon_core::milliseconds;

    use super::*;

    #[test]
    fn names_of_measures_are_different() {
        let devices = Devices::default();
        let sample = SystemSample::default();
        let mut keys: Vec<_> = readings(&devices, &sample).map(|(key, ..)| key).collect();
        assert!(readings(&devices, &sample).all(|(.., value)| value.is_none()));
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), MEASURES.len());
    }

    #[test]
    fn limits_are_shares_of_the_time_and_fans_have_a_speed() {
        let read =
            |sample: &SystemSample, name| value(&Devices::default(), sample, find(name).unwrap());
        let mut sample = SystemSample::default();
        for name in ["cpu_limited_percent", "gpu_hot_percent", "cpu_fan_rpm"] {
            assert_eq!(read(&sample, name), None, "unknown is not zero");
        }
        sample.cpu.performance_limit = Some(80.0);
        sample.gpus.push(resourcemon_core::GpuSample {
            temperature: Some(60.0),
            maximum: Some(88.0),
            ..Default::default()
        });
        let fan = |name: &str, value| resourcemon_core::BoardSensor {
            kind: BoardSensorKind::Fan,
            name: name.into(),
            value,
        };
        sample.board = vec![fan("Pump Fan", 9.0), fan("CPU Fan", 1_240.0)];
        assert_eq!(read(&sample, "cpu_limited_percent"), Some(100.0));
        assert_eq!(read(&sample, "gpu_hot_percent"), Some(0.0));
        assert_eq!(read(&sample, "cpu_fan_rpm"), Some(1_240.0));
        assert_eq!(text(Part::Fan, 1_240.4), "1240 RPM");
    }

    #[test]
    fn times_before_and_after_1970_are_converted() {
        for at in [-1_500, 0, 1_700_000_000_123] {
            assert_eq!(milliseconds(time(at)), at);
        }
    }
}
