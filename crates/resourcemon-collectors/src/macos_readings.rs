//! Readings that `sysinfo` leaves out on macOS: from libraries whose interface is safe, and from the system's own
//! programs. See `docs/adr/0012-readings-on-macos.md`.

use std::{
    collections::HashMap,
    path::Path,
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
    time::{Duration, Instant},
};

use resourcemon_core::{BoardSensor, BoardSensorKind, MemoryPressure, RateTable};
use systemstat::{CPULoad, DelayedMeasurement, Platform as _};

use crate::{DiskActivity, macos::output};

/// Which disk a volume is on changes only when one is connected or removed.
const VOLUMES_INTERVAL: Duration = Duration::from_secs(30);
/// A reading of the sensors costs more than all others here, and they change slowly.
const SENSOR_INTERVAL: Duration = Duration::from_millis(1_900);
/// Older ones are no longer true.
const SENSOR_AGE: Duration = Duration::from_secs(5);
/// Over less time than this, the energy that the GPU used is often counted as none.
const POWER_TIME: Duration = Duration::from_millis(200);
/// `ioreg` looks through all devices of the Mac, which costs more than the rest of a pass.
const RESPONSE_INTERVAL: f64 = 4.9;
const DISK_CLASS: &str = "IOBlockStorageDriver";

/// The time that the processors spent in programs and in the system itself.
#[derive(Default)]
pub struct ProcessorTime(Option<DelayedMeasurement<Vec<CPULoad>>>);

impl ProcessorTime {
    /// The shares since the last pass, in percent.
    pub fn shares(&mut self) -> (Option<f32>, Option<f32>) {
        let next = systemstat::System::new().cpu_load().ok();
        let last = std::mem::replace(&mut self.0, next);
        let loads = last.and_then(|last| last.done().ok()).unwrap_or_default();
        // Not the average of the library, in which the last processors count more than the first.
        (
            average(loads.iter().map(|load| load.user + load.nice)),
            average(loads.iter().map(|load| load.system + load.interrupt)),
        )
    }
}

/// The average of shares between 0 and 1, in percent.
fn average(shares: impl ExactSizeIterator<Item = f32>) -> Option<f32> {
    let count = shares.len() as f32;
    let percent = shares.sum::<f32>() / count * 100.0;
    percent.is_finite().then(|| percent.clamp(0.0, 100.0))
}

/// Files that are kept at hand and what programs gave up for now, and the memory that compressed pages take.
pub fn memory() -> (Option<u64>, Option<u64>) {
    let Ok(memory) = systemstat::System::new().memory() else {
        return (None, None);
    };
    let pages = memory.platform_memory;
    (
        pages.external.0.checked_add(pages.purgeable.0),
        Some(pages.compressor.0),
    )
}

/// How short memory is, for when the sensors do not tell: on an Intel Mac, and until their first answer.
pub fn memory_pressure() -> Option<MemoryPressure> {
    let name = "kern.memorystatus_vm_pressure_level";
    let (level, succeeded) = output("/usr/sbin/sysctl", &["-n", name])?;
    succeeded.then(|| pressure(&level)).flatten()
}

fn pressure(level: &str) -> Option<MemoryPressure> {
    match level.trim() {
        "1" => Some(MemoryPressure::Normal),
        "2" => Some(MemoryPressure::Warning),
        "4" => Some(MemoryPressure::Critical),
        _ => None,
    }
}

/// What `df` calls available.
pub fn free_space(folder: &Path) -> Option<u64> {
    let volume = rustix::fs::statfs(folder).ok()?;
    volume.f_bavail.checked_mul(volume.f_bsize.into())
}

/// How long the requests of each disk took, and how warm the one of the Mac itself is.
#[derive(Default)]
pub struct DiskTimes {
    requests: RateTable,
    /// The average milliseconds of a request, by disk, from the last time that `ioreg` was asked.
    response: HashMap<String, f64>,
    /// How often it was asked, up to twice, and the seconds since then.
    asked: u8,
    waited: f64,
    /// The folder of each volume, with the disk below it.
    volumes: HashMap<String, String>,
    /// The disk that is built in.
    own: Option<String>,
    listed: Option<Instant>,
}

impl DiskTimes {
    /// By the folder of the volume. `warmth` is the temperature of the built-in disk.
    pub fn activity(&mut self, seconds: f64, warmth: Option<f32>) -> HashMap<String, DiskActivity> {
        let list = |more: &[&str]| {
            let arguments = [&["-r", "-w0", "-c", DISK_CLASS], more].concat();
            Some(output("/usr/sbin/ioreg", &arguments)?.0)
        };
        if self
            .listed
            .is_none_or(|listed| listed.elapsed() >= VOLUMES_INTERVAL)
        {
            self.listed = Some(Instant::now());
            let tree = list(&["-l"]).unwrap_or_default();
            let mounts = output("/sbin/mount", &[]).unwrap_or_default().0;
            self.volumes = volumes(&tree, &mounts);
            self.own = own_disk(&tree).map(str::to_owned);
        }
        // Without what is below the disks, this has a tenth of the size.
        if let Some(waited) = self.due(seconds) {
            self.response = self.response(&list(&["-d1"]).unwrap_or_default(), waited);
        }
        let volumes = self.volumes.iter();
        volumes
            .map(|(folder, disk)| {
                let activity = DiskActivity {
                    response_ms: self.response.get(disk).copied(),
                    temperature: warmth.filter(|_| self.own.as_ref() == Some(disk)),
                    ..Default::default()
                };
                (folder.clone(), activity)
            })
            .collect()
    }

    /// The seconds since `ioreg` was asked, if it is time to ask again. The first two passes both ask, as it takes two
    /// answers to tell anything, and the command line has no more passes.
    fn due(&mut self, seconds: f64) -> Option<f64> {
        self.waited += seconds;
        if self.asked == 2 && self.waited < RESPONSE_INTERVAL {
            return None;
        }
        self.asked = (self.asked + 1).min(2);
        Some(std::mem::take(&mut self.waited))
    }

    /// The average milliseconds of a request since the last answer, by disk. One without a request has nothing to time.
    fn response(&mut self, ioreg: &str, seconds: f64) -> HashMap<String, f64> {
        self.requests.begin(seconds);
        counters(ioreg)
            .filter_map(|(disk, requests, nanoseconds)| {
                let (requests, nanoseconds) =
                    self.requests.update(&disk.into(), requests, nanoseconds);
                let requests = requests.filter(|requests| *requests > 0.0)?;
                Some((disk.to_owned(), nanoseconds? / requests / 1e6))
            })
            .collect()
    }
}

/// The ID in the first line of an entry of `ioreg`, if it is a disk's.
fn disk_id(line: &str) -> Option<&str> {
    let (_, rest) = line.split_once(&format!("<class {DISK_CLASS}, id "))?;
    Some(rest.split_once(',')?.0)
}

/// Each disk with its finished requests and the nanoseconds that they took together.
fn counters(ioreg: &str) -> impl Iterator<Item = (&str, u64, u64)> {
    let mut disk = None;
    ioreg.lines().filter_map(move |line| {
        disk = disk_id(line).or(disk);
        let (_, statistics) = line.split_once("\"Statistics\" = {")?;
        let number = |name: &str| {
            let (_, rest) = statistics.split_once(&format!("\"{name}\"="))?;
            let end = rest.find([',', '}'])?;
            rest[..end].parse::<u64>().ok()
        };
        let both = |name: &str| {
            number(&format!("{name} (Read)"))?.checked_add(number(&format!("{name} (Write)"))?)
        };
        Some((disk.take()?, both("Operations")?, both("Total Time")?))
    })
}

/// The only disk that Apple made. With several, a sensor does not tell which one it is about.
fn own_disk(ioreg: &str) -> Option<&str> {
    let mut disk = None;
    let mut own = ioreg.lines().filter_map(|line| {
        disk = disk_id(line).or(disk);
        line.contains("+-o APPLE SSD ").then_some(disk).flatten()
    });
    own.next().filter(|_| own.next().is_none())
}

/// The sensor in the built-in disk of Apple silicon.
pub fn is_disk_sensor(label: &str) -> bool {
    label.starts_with("NAND")
}

/// The folder of each volume with the disk that has it, from the tree of `ioreg` and the list of `mount`.
fn volumes(ioreg: &str, mounts: &str) -> HashMap<String, String> {
    let mut disk = None;
    let devices = ioreg.lines().filter_map(|line| {
        disk = disk_id(line).or(disk);
        let (_, name) = line.split_once("\"BSD Name\" = \"")?;
        Some((name.strip_suffix('"')?, disk?))
    });
    let devices: HashMap<_, _> = devices.collect();
    let volumes = mounts.lines().filter_map(|line| {
        let (device, rest) = line.strip_prefix("/dev/")?.split_once(" on ")?;
        let (folder, _) = rest.rsplit_once(" (")?;
        Some((folder.to_owned(), (*devices.get(device)?).to_owned()))
    });
    volumes.collect()
}

/// What only a Mac with Apple silicon tells.
#[derive(Debug, Clone, Default)]
pub struct Sensors {
    pub fans: Vec<BoardSensor>,
    pub gpu_power: Option<f32>,
    pub gpu_memory: Option<u64>,
    /// The average of the sensors in the cores, in degrees Celsius, as in MacMon.
    pub cpu_temperature: Option<f32>,
    pub cpu_clock_mhz: Option<f64>,
    pub pressure: Option<MemoryPressure>,
    pub gpu_temperature: Option<f32>,
}

/// Reads the sensors on a thread of its own, because opening them takes half a second.
pub struct SensorReader {
    ask: SyncSender<()>,
    answers: Receiver<Sensors>,
    asked: Option<Instant>,
    latest: Option<(Instant, Sensors)>,
}

impl SensorReader {
    pub fn start() -> Self {
        let (ask, asked) = mpsc::sync_channel(1);
        let (answer, answers) = mpsc::sync_channel(1);
        let read = move || {
            let mut sampler = match macmon::Sampler::new() {
                Ok(sampler) => sampler,
                Err(error) => return tracing::info!("no sensors: {error}"),
            };
            let mut last = Instant::now();
            // Ends with the reader, which drops the other ends.
            while asked.recv().is_ok() {
                let since = last.elapsed();
                last = Instant::now();
                let sensors = match sampler.get_metrics_now() {
                    Ok(metrics) => sensors(&metrics, since),
                    Err(error) => {
                        tracing::debug!("the sensors gave no answer: {error}");
                        Sensors::default()
                    }
                };
                if answer.send(sensors).is_err() {
                    break;
                }
            }
        };
        let started = thread::Builder::new().name("sensors".into()).spawn(read);
        if let Err(error) = started {
            tracing::warn!("the sensors are not read: {error}");
        }
        Self {
            ask,
            answers,
            asked: None,
            latest: None,
        }
    }

    /// The answer to the last question, without waiting for it. Asks again when it is time.
    pub fn read(&mut self) -> Sensors {
        if let Ok(sensors) = self.answers.try_recv() {
            self.latest = Some((Instant::now(), sensors));
        }
        if self
            .asked
            .is_none_or(|asked| asked.elapsed() >= SENSOR_INTERVAL)
        {
            self.asked = Some(Instant::now());
            // Full while it still works on the last question.
            let _ = self.ask.try_send(());
        }
        let latest = self.latest.as_ref();
        let latest = latest.filter(|(read, _)| read.elapsed() < SENSOR_AGE);
        latest
            .map(|(_, sensors)| sensors.clone())
            .unwrap_or_default()
    }
}

/// The mean speed of the cores while they worked, as in MacMon. One that worked longer counts more, and a resting one
/// has no speed.
fn clock_mhz<'a>(cores: impl Iterator<Item = &'a macmon::CpuCoreMetrics>) -> Option<f64> {
    let cores = cores.filter(|core| core.freq_mhz > 0 && core.active_ratio > 0.0);
    let (speed, time) = cores.fold((0.0, 0.0), |(speed, time), core| {
        let active = f64::from(core.active_ratio);
        (speed + f64::from(core.freq_mhz) * active, time + active)
    });
    (time > 0.0).then_some(speed / time)
}

/// `since` is the time that the power is about.
fn sensors(metrics: &macmon::Metrics, since: Duration) -> Sensors {
    let kind = BoardSensorKind::Fan;
    let fans = metrics.fans.iter().enumerate().take(16);
    let fans = fans.filter(|(_, fan)| kind.allows(fan.rpm as f32));
    Sensors {
        fans: fans
            .map(|(index, fan)| BoardSensor {
                kind,
                name: format!("Fan {}", index + 1).into(),
                value: fan.rpm as f32,
            })
            .collect(),
        gpu_power: Some(metrics.gpu_power)
            .filter(|watts| since >= POWER_TIME && (0.0..=10_000.0).contains(watts)),
        gpu_memory: metrics.gpu_mem_in_use,
        // The library leaves out what cannot be, such as the few degrees of a GPU without power.
        cpu_temperature: metrics.temp.cpu_temp_avg,
        cpu_clock_mhz: clock_mhz(metrics.cpu_tiers.iter().flat_map(|tier| &tier.cores)),
        gpu_temperature: metrics.temp.gpu_temp_avg,
        pressure: match metrics.memory.pressure_level {
            Some(0) => Some(MemoryPressure::Normal),
            Some(1) => Some(MemoryPressure::Warning),
            Some(2) => Some(MemoryPressure::Critical),
            _ => None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processor_time_is_the_average_of_all_processors() {
        assert_eq!(average([1.0, 0.5, 0.0, 0.5].into_iter()), Some(50.0));
        assert_eq!(average([].into_iter()), None);
        assert_eq!(average([f32::NAN].into_iter()), None, "no time passed");
        let mut time = ProcessorTime::default();
        assert_eq!(time.shares(), (None, None), "it needs two passes");
    }

    #[test]
    fn the_clock_is_that_of_the_cores_that_work() {
        let core = |freq_mhz, active_ratio| macmon::CpuCoreMetrics {
            freq_mhz,
            active_ratio,
            ..Default::default()
        };
        let cores = [core(1_000, 0.75), core(3_000, 0.25), core(600, 0.0)];
        assert_eq!(clock_mhz(cores.iter()), Some(1_500.0));
        assert_eq!(clock_mhz([core(0, 0.5)].iter()), None, "not told");
        assert_eq!(clock_mhz([].iter()), None);
    }

    #[test]
    fn power_over_no_time_is_unknown() {
        let metrics = macmon::Metrics {
            gpu_power: 1.5,
            ..Default::default()
        };
        assert_eq!(sensors(&metrics, Duration::ZERO).gpu_power, None);
        assert_eq!(sensors(&metrics, POWER_TIME).gpu_power, Some(1.5));
    }

    #[test]
    fn pressure_has_three_levels() {
        assert_eq!(pressure("1\n"), Some(MemoryPressure::Normal));
        assert_eq!(pressure("2\n"), Some(MemoryPressure::Warning));
        assert_eq!(pressure("4\n"), Some(MemoryPressure::Critical));
        for unknown in ["", "0", "3", "none"] {
            assert_eq!(pressure(unknown), None, "{unknown}");
        }
    }

    #[test]
    fn the_sensors_tell_the_pressure() {
        let told = |pressure_level| {
            let mut metrics = macmon::Metrics::default();
            metrics.memory.pressure_level = pressure_level;
            sensors(&metrics, Duration::ZERO).pressure
        };
        assert_eq!(told(Some(0)), Some(MemoryPressure::Normal));
        assert_eq!(told(Some(1)), Some(MemoryPressure::Warning));
        assert_eq!(told(Some(2)), Some(MemoryPressure::Critical));
        assert_eq!(told(Some(3)), None);
        assert_eq!(told(None), None);
    }

    #[test]
    fn memory_is_that_of_vm_stat() {
        let (text, _) = output("/usr/bin/vm_stat", &[]).expect("vm_stat");
        let (_, size) = text.split_once("page size of ").expect("a size");
        let size: u64 = size.split(' ').next().unwrap().parse().expect("a number");
        let bytes = |name: &str| {
            let line = text.lines().find_map(|line| line.strip_prefix(name));
            let pages = line.expect(name).trim().trim_end_matches('.');
            pages.parse::<u64>().expect("a number") * size
        };
        let (cached, compressed) = memory();
        // Other programs use memory in the meantime.
        let near = |one: Option<u64>, other| one.expect("known").abs_diff(other) < 512 << 20;
        let files = bytes("File-backed pages:") + bytes("Pages purgeable:");
        assert!(near(cached, files), "{cached:?} and {files}");
        let compressor = bytes("Pages occupied by compressor:");
        assert!(
            near(compressed, compressor),
            "{compressed:?} and {compressor}"
        );
    }

    #[test]
    fn disks_are_asked_twice_and_then_every_five_seconds() {
        let mut times = DiskTimes::default();
        assert_eq!(times.due(0.0), Some(0.0));
        assert_eq!(times.due(1.0), Some(1.0));
        for _ in 0..4 {
            assert_eq!(times.due(1.0), None);
        }
        assert_eq!(times.due(1.0), Some(5.0), "over all that time");
        assert_eq!(times.due(1.0), None);
        assert_eq!(times.due(10.0), Some(11.0), "slow passes always ask");
    }

    fn disk(id: &str, statistics: &str) -> String {
        format!(
            "+-o IOBlockStorageDriver  <class IOBlockStorageDriver, id {id}, registered, busy 0 (6 ms), retain 8>\n    {{\n      \
            \"IOClass\" = \"IOBlockStorageDriver\"\n      \"Statistics\" = {{{statistics}}}\n    }}\n"
        )
    }

    #[test]
    fn a_disk_tells_how_long_requests_took() {
        let statistics = |reads, writes, read_time, write_time| {
            format!(
                "\"Operations (Write)\"={writes},\"Latency Time (Write)\"=7,\"Total Time (Read)\"={read_time},\
                \"Total Time (Write)\"={write_time},\"Operations (Read)\"={reads}"
            )
        };
        let mut times = DiskTimes::default();
        let first = disk("0x1", &statistics(10, 20, 1_000_000, 0)) + &disk("0x2", "\"Errors\"=0");
        assert!(
            times.response(&first, 0.0).is_empty(),
            "it needs two passes"
        );
        let second = disk("0x1", &statistics(12, 22, 2_000_000, 1_000_000));
        let response = times.response(&second, 2.0);
        assert_eq!(response.len(), 1);
        assert!((response["0x1"] - 0.5).abs() < 1e-9, "{response:?}");
        assert!(times.response(&second, 1.0).is_empty(), "no request");
    }

    #[test]
    fn only_the_built_in_disk_has_the_sensor() {
        let own = disk("0x1", "") + "  +-o APPLE SSD AP0512Z Media  <class IOMedia, id 0x5>\n";
        let other = disk("0x2", "") + "  +-o Samsung T7 Media  <class IOMedia, id 0x6>\n";
        assert_eq!(own_disk(&(other.clone() + &own)), Some("0x1"));
        assert_eq!(own_disk(&other), None);
        assert_eq!(own_disk(&(own.clone() + &own)), None, "which of them?");
        assert!(is_disk_sensor("NAND CH0 temp") && !is_disk_sensor("PMU tdie1"));
    }

    #[test]
    fn free_space_is_that_of_df() {
        let (text, _) = output("/bin/df", &["-k", "/"]).expect("df");
        let line = text.lines().nth(1).expect("a volume");
        let kibibytes = line.split_whitespace().nth(3).and_then(|n| n.parse().ok());
        let expected: u64 = kibibytes.expect("a number");
        let free = free_space(Path::new("/")).expect("free space") / 1024;
        // Other programs write in the meantime.
        assert!(free.abs_diff(expected) < 1 << 20, "{free} and {expected}");
        assert_eq!(free_space(Path::new("/no such volume")), None);
    }

    #[test]
    fn volumes_are_found_below_their_disks() {
        let tree = disk("0x1", "")
            + "    |   \"BSD Name\" = \"disk0\"\n      | |   \"BSD Name\" = \"disk3s1s1\"\n"
            + &disk("0x2", "")
            + "        \"BSD Name\" = \"disk9s1\"\n";
        let mounts = "/dev/disk3s1s1 on / (apfs, sealed, local)\ndevfs on /dev (devfs, local)\n\
            /dev/disk9s1 on /Volumes/On a (test) (hfs, local)\n/dev/disk8s1 on /Volumes/Other (apfs)\n";
        let volumes = volumes(&tree, mounts);
        assert_eq!(volumes.len(), 2);
        assert_eq!(volumes["/"], "0x1");
        assert_eq!(volumes["/Volumes/On a (test)"], "0x2");
    }
}
