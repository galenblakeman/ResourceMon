//! What is kept as one-minute averages.

use std::{
    sync::Arc,
    time::{Duration, SystemTime},
};

use resourcemon_core::{BoardSensorKind, DiskSample, SystemSample, milliseconds};

use crate::{
    devices::{Devices, Resource, Unit},
    lang::tr,
    tf,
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
    /// The used part of the memory of a graphics card.
    Memory,
    Power,
    /// Power as a share of the most that a graphics card may draw.
    PowerShare,
}

/// What is kept as one-minute averages, with the names that files use.
pub const MEASURES: [(&str, Resource, Part); 36] = [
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
    ("disk_active_percent", Resource::Disk(0), Part::Level),
    ("disk_read_bytes_per_second", Resource::Disk(0), Part::Read),
    (
        "disk_write_bytes_per_second",
        Resource::Disk(0),
        Part::Write,
    ),
    (
        "disk_response_milliseconds",
        Resource::Disk(0),
        Part::Response,
    ),
    (
        "secondary_disk_active_percent",
        Resource::Disk(1),
        Part::Level,
    ),
    (
        "secondary_disk_read_bytes_per_second",
        Resource::Disk(1),
        Part::Read,
    ),
    (
        "secondary_disk_write_bytes_per_second",
        Resource::Disk(1),
        Part::Write,
    ),
    (
        "secondary_disk_response_milliseconds",
        Resource::Disk(1),
        Part::Response,
    ),
    ("third_disk_active_percent", Resource::Disk(2), Part::Level),
    (
        "third_disk_read_bytes_per_second",
        Resource::Disk(2),
        Part::Read,
    ),
    (
        "third_disk_write_bytes_per_second",
        Resource::Disk(2),
        Part::Write,
    ),
    (
        "third_disk_response_milliseconds",
        Resource::Disk(2),
        Part::Response,
    ),
    ("fourth_disk_active_percent", Resource::Disk(3), Part::Level),
    (
        "fourth_disk_read_bytes_per_second",
        Resource::Disk(3),
        Part::Read,
    ),
    (
        "fourth_disk_write_bytes_per_second",
        Resource::Disk(3),
        Part::Write,
    ),
    (
        "fourth_disk_response_milliseconds",
        Resource::Disk(3),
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
        Resource::Disk(0),
        Part::Temperature,
    ),
    (
        "secondary_disk_temperature_celsius",
        Resource::Disk(1),
        Part::Temperature,
    ),
    (
        "third_disk_temperature_celsius",
        Resource::Disk(2),
        Part::Temperature,
    ),
    (
        "fourth_disk_temperature_celsius",
        Resource::Disk(3),
        Part::Temperature,
    ),
    ("cpu_limited_percent", Resource::Cpu, Part::Limited),
    ("gpu_hot_percent", Resource::Gpu, Part::Limited),
    ("cpu_fan_rpm", Resource::Cpu, Part::Fan),
    ("gpu_memory_percent", Resource::Gpu, Part::Memory),
    ("cpu_power_watts", Resource::Cpu, Part::Power),
    ("gpu_power_watts", Resource::Gpu, Part::Power),
    ("gpu_power_percent", Resource::Gpu, Part::PowerShare),
];

/// What is kept of every volume by who does not know which of them are shown. The names end as those of the disks do,
/// so that `resourcemon-storage` finds the volume of a disk.
const VOLUMES: [(&str, Part); 5] = [
    ("volume_active_percent", Part::Level),
    ("volume_read_bytes_per_second", Part::Read),
    ("volume_write_bytes_per_second", Part::Write),
    ("volume_response_milliseconds", Part::Response),
    ("volume_temperature_celsius", Part::Temperature),
];

/// The place of a measure in [`MEASURES`], from its name or that of a resource.
pub fn find(name: &str) -> Result<usize, String> {
    let name = name.trim();
    let mut measures = MEASURES.iter();
    let found = measures.position(|(key, resource, _)| *key == name || resource.key() == name);
    found.ok_or_else(|| {
        let names: Vec<&str> = MEASURES.iter().map(|(key, _, _)| *key).collect();
        let resources = Resource::ALL.map(Resource::key);
        format!(
            "There is no such metric. Use {}, {}.",
            resources.join(", "),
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

/// The readings of every volume, shown or not.
pub fn volumes(
    sample: &SystemSample,
) -> impl Iterator<Item = (&'static str, Arc<str>, Option<f64>)> + '_ {
    let disks = sample.disks.iter();
    disks.flat_map(|disk| VOLUMES.map(|(key, part)| (key, disk.id.clone(), of_disk(disk, part))))
}

fn of_disk(disk: &DiskSample, part: Part) -> Option<f64> {
    match part {
        Part::Read => disk.read,
        Part::Write => disk.write,
        Part::Response => disk.response_ms,
        Part::Temperature => disk.temperature.map(f64::from),
        _ => disk.active.map(f64::from),
    }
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
                Part::Power => cpu.power,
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
        Resource::Disk(_) => {
            let disk = devices.disk(resource, sample);
            let value = disk.and_then(|disk| of_disk(disk, part));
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
                Part::Memory => gpu.memory_percent(),
                Part::Power => gpu.power,
                Part::PowerShare => gpu.power_percent,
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
        Part::Level if matches!(resource, Resource::Disk(_)) => {
            tf!("{disk} activity", disk = device)
        }
        Part::Level => device,
        Part::Committed => tr("Committed memory").into(),
        Part::Paging => tr("Paging reads").into(),
        Part::Read => tf!("{disk} read", disk = device),
        Part::Write => tf!("{disk} write", disk = device),
        Part::Response => tf!("{disk} response time", disk = device),
        Part::Temperature => match resource {
            Resource::Cpu => tr("CPU temperature").into(),
            Resource::Gpu => tr("GPU temperature").into(),
            _ => tf!("{disk} temperature", disk = device),
        },
        Part::Receive => tr("Network receive").into(),
        Part::Send => tr("Network send").into(),
        Part::Memory => tr("GPU memory").into(),
        Part::Power if resource == Resource::Gpu => tr("GPU power").into(),
        Part::Power => tr("CPU power").into(),
        Part::PowerShare => tr("GPU power of its limit").into(),
        Part::Limited if resource == Resource::Gpu => tr("GPU at its temperature limit").into(),
        Part::Limited => tr("CPU held back").into(),
        Part::Fan => tr("CPU fan").into(),
    }
}

pub fn unit(part: Part) -> Unit {
    match part {
        Part::Level | Part::Committed | Part::Limited | Part::Memory | Part::PowerShare => {
            Unit::Percent
        }
        Part::Fan => Unit::Turns,
        Part::Response => Unit::Milliseconds,
        Part::Paging => Unit::PerSecond,
        Part::Temperature => Unit::Celsius,
        Part::Power => Unit::Watts,
        Part::Read | Part::Write | Part::Receive | Part::Send => Unit::Rate,
    }
}

pub fn text(part: Part, value: f64) -> String {
    unit(part).text(value)
}

/// Seconds from `now` until a time, so negative before.
pub fn seconds_since(time: SystemTime, now: SystemTime) -> f64 {
    (milliseconds(time) - milliseconds(now)) as f64 / 1_000.0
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
    use super::*;

    #[test]
    fn every_measure_can_be_asked_for_at_once() {
        let folder = tempfile::tempdir().unwrap();
        let storage = resourcemon_storage::Storage::open(folder.path(), None, || {});
        let waiting = MEASURES.map(|(key, ..)| (key, storage.trends(key, 0)));
        for (key, trends) in waiting {
            let answer = trends.recv_timeout(std::time::Duration::from_secs(20));
            assert_eq!(answer, Ok(Vec::new()), "{key}");
        }
    }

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
        for (name, ..) in MEASURES {
            assert_eq!(read(&sample, name), None, "unknown is not zero");
        }
        sample.cpu.power = Some(65.0);
        sample.cpu.performance_limit = Some(80.0);
        sample.gpus.push(resourcemon_core::GpuSample {
            temperature: Some(60.0),
            maximum: Some(88.0),
            memory_used: Some(2 << 30),
            memory_total: Some(8 << 30),
            power: Some(120.0),
            power_percent: Some(40.0),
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
        assert_eq!(read(&sample, "gpu_memory_percent"), Some(25.0));
        assert_eq!(read(&sample, "cpu_power_watts"), Some(65.0));
        assert_eq!(read(&sample, "gpu_power_watts"), Some(120.0));
        assert_eq!(read(&sample, "gpu_power_percent"), Some(40.0));
    }

    #[test]
    fn times_before_and_after_1970_are_converted() {
        for at in [-1_500, 0, 1_700_000_000_123] {
            assert_eq!(milliseconds(time(at)), at);
        }
    }
}
