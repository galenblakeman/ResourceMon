//! Processes, GPUs and swap from `sysinfo`, which reads procfs, sysfs and NVML on Linux and the kernel and
//! IOKit on macOS.

use std::{
    collections::HashMap,
    ffi::OsStr,
    path::{Path, PathBuf},
    sync::Arc,
};

#[cfg(target_os = "linux")]
use resourcemon_core::{Connection, Connections, Protocol};
use resourcemon_core::{GpuSample, ProcessKey, ProcessSample, Program, Usage};
use sysinfo::{
    Components, CpuRefreshKind, Disk, Gpus, Networks, Pid, ProcessRefreshKind, ProcessesToUpdate,
    Signal, System, UpdateKind,
};

#[cfg(target_os = "macos")]
use crate::macos_readings;
use crate::{
    DiskActivity, InterfaceCounters, PlatformSample, available,
    linux::{self, DiskTimes, ProcessorTime},
};

pub struct Platform {
    logical_processors: f32,
    gpus: Option<Gpus>,
    networks: Option<Networks>,
    sensors: Option<Components>,
    /// The fans of the processor, with their files.
    fans: Vec<(String, PathBuf)>,
    disk_times: DiskTimes,
    processor_time: ProcessorTime,
    #[cfg(target_os = "macos")]
    mac: Mac,
    /// Those of the last pass. `None` for one whose file is hidden.
    programs: HashMap<ProcessKey, Option<Arc<Program>>>,
    first_pass: bool,
    /// The bytes in a page of memory. `None` on macOS.
    page: Option<u64>,
}

/// Not written for these systems.
pub mod control {
    use resourcemon_core::ProcessKey;

    use crate::{Change, Control};

    const MISSING: &str = "ResourceMon can do this only on Windows";

    pub fn control(_: ProcessKey) -> Result<Control, &'static str> {
        Err(MISSING)
    }

    pub fn change(_: ProcessKey, _: Change) -> Result<(), &'static str> {
        Err(MISSING)
    }

    pub fn dump(_: ProcessKey, _: &std::fs::File, _: bool) -> Result<(), String> {
        Err(MISSING.into())
    }
}

/// What macOS tells in its own ways.
#[cfg(target_os = "macos")]
struct Mac {
    processor_time: macos_readings::ProcessorTime,
    disk_times: macos_readings::DiskTimes,
    sensors: macos_readings::SensorReader,
}

#[cfg(target_os = "macos")]
impl Mac {
    fn new() -> Self {
        Self {
            processor_time: Default::default(),
            disk_times: Default::default(),
            sensors: macos_readings::SensorReader::start(),
        }
    }

    fn add(
        &mut self,
        mut sample: PlatformSample,
        seconds: f64,
        disk_temperature: Option<f32>,
    ) -> PlatformSample {
        let (user, kernel) = self.processor_time.shares();
        let (cached, compressed) = macos_readings::memory();
        let sensors = self.sensors.read();
        // Apple silicon has one, which is the only one that the sensors are about.
        if let [gpu] = &mut sample.gpus[..] {
            gpu.power = sensors.gpu_power;
            gpu.memory_shared = sensors.gpu_memory;
            gpu.temperature = sensors.gpu_temperature;
        }
        PlatformSample {
            user,
            kernel,
            cached,
            compressed,
            pressure_level: sensors.pressure.or_else(macos_readings::memory_pressure),
            board: sensors.fans,
            temperature: sensors.cpu_temperature,
            clock_mhz: sensors.cpu_clock_mhz,
            disks: self.disk_times.activity(seconds, disk_temperature),
            ..sample
        }
    }
}

/// A process that may be ended.
pub struct Target(System, Pid);

impl Target {
    /// Refuses this system's first process and another one with the same ID.
    pub fn open(key: ProcessKey) -> Result<Self, &'static str> {
        if key.pid <= 1 {
            return Err("the system depends on it");
        }
        let mut system = System::new().map_err(|_| "it could not be checked")?;
        let pid = Pid::from_u32(key.pid);
        let kind = ProcessRefreshKind::nothing().without_tasks();
        system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, kind);
        match system.process(pid) {
            Some(process) if process.start_time() == key.started => Ok(Self(system, pid)),
            _ => Err(crate::ENDED),
        }
    }

    /// Asks it to end, so that it can save its work.
    pub fn end(mut self) -> Result<(), &'static str> {
        let process = self.0.process(self.1).ok_or(crate::ENDED)?;
        let started = process.start_time();
        if process.kill_with(Signal::Term) == Some(true) {
            return Ok(());
        }
        // It may have ended by itself meanwhile.
        let kind = ProcessRefreshKind::nothing().without_tasks();
        self.0
            .refresh_processes_specifics(ProcessesToUpdate::Some(&[self.1]), true, kind);
        match self.0.process(self.1) {
            Some(process) if process.start_time() == started => Err("the system did not allow it"),
            _ => Ok(()),
        }
    }
}

impl Platform {
    pub fn new(logical_processors: usize) -> Self {
        Self {
            logical_processors: logical_processors as f32,
            gpus: available("GPUs", Gpus::new()),
            networks: available("network interfaces", Networks::new()),
            sensors: available("temperatures", Components::new_with_refreshed_list()),
            fans: linux::processor_fans(Path::new("/sys/class/hwmon")),
            disk_times: DiskTimes::default(),
            processor_time: ProcessorTime::default(),
            #[cfg(target_os = "macos")]
            mac: Mac::new(),
            programs: HashMap::new(),
            first_pass: true,
            page: page_size(),
        }
    }

    pub fn collect(&mut self, system: &mut System, seconds: f64) -> PlatformSample {
        let first_pass = std::mem::take(&mut self.first_pass);
        let updated = system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .with_disk_usage()
                .with_exe(UpdateKind::OnlyIfNotSet)
                .without_tasks(),
        );
        system.refresh_memory();
        let read = |file: &str| std::fs::read_to_string(file).unwrap_or_default();
        let (user, kernel) = self.processor_time.shares(&read("/proc/stat"), seconds);
        let memory = read("/proc/meminfo");
        let sample = PlatformSample {
            processes: (updated > 0).then(|| self.processes(system, first_pass, seconds)),
            gpus: self.gpus(),
            swap_used: Some(system.used_swap()),
            clock_mhz: clock_mhz(system),
            temperature: self.warmest(is_processor),
            power: None,
            performance_limit: None,
            zones: Vec::new(),
            board: linux::read_fans(&self.fans),
            user,
            kernel,
            cached: linux::cached(&memory),
            compressed: linux::compressed(&memory, Path::new("/sys/block")),
            pressure: linux::pressure(&read("/proc/pressure/memory")),
            disks: self.disks(seconds),
            ..Default::default()
        };
        #[cfg(target_os = "macos")]
        let sample = {
            let disk = self.warmest(macos_readings::is_disk_sensor);
            self.mac.add(sample, seconds, disk)
        };
        sample
    }

    /// The highest temperature of the sensors with such a name.
    fn warmest(&mut self, wanted: impl Fn(&str) -> bool) -> Option<f32> {
        let sensors = self.sensors.iter_mut().flat_map(|list| list.iter_mut());
        let sensors = sensors.filter(|sensor| wanted(sensor.label()));
        let readings = sensors.filter_map(|sensor| {
            sensor.refresh();
            sensor.temperature()
        });
        let real = |celsius: &f32| 0.0 < *celsius && *celsius < 150.0;
        readings.filter(real).reduce(f32::max)
    }

    fn disks(&mut self, seconds: f64) -> HashMap<String, DiskActivity> {
        // Linux only: macOS does not say how long a disk was busy, and `Mac` adds what it says.
        let text = std::fs::read_to_string("/proc/diskstats").unwrap_or_default();
        let activity = self.disk_times.activity(&text, seconds);
        activity.map(|(name, one)| (name.to_owned(), one)).collect()
    }

    pub fn networks(&mut self) -> Vec<InterfaceCounters> {
        let Some(networks) = &mut self.networks else {
            return Vec::new();
        };
        networks.refresh(true);
        networks
            .iter()
            .map(|(name, data)| InterfaceCounters {
                name: name.to_string_lossy().into(),
                received: data.total_received(),
                transmitted: data.total_transmitted(),
                link_bits_per_second: data
                    .receive_link_speed()
                    .max(data.transmit_link_speed())
                    // Virtual adapters report zero.
                    .filter(|speed| *speed > 0),
            })
            // Traffic to this machine itself is not network throughput.
            .filter(|interface| !matches!(interface.name.as_str(), "lo" | "lo0"))
            .collect()
    }

    fn processes(&mut self, system: &System, first_pass: bool, seconds: f64) -> Vec<ProcessSample> {
        let mut before = std::mem::take(&mut self.programs);
        system
            .processes()
            .values()
            .map(|process| {
                // macOS refuses to describe other users' processes, which sysinfo reports as all zero.
                // Linux really has processes without resident memory: kernel threads.
                let readable = !cfg!(target_os = "macos") || process.memory() > 0;
                let cpu = process.cpu_usage() / self.logical_processors;
                // Starting a program reads files, so one without any is another user's, whose use is hidden.
                let files = process.disk_usage();
                let counted = files.total_read_bytes > 0 || files.total_written_bytes > 0;
                let rate = |bytes: u64| {
                    (counted && !first_pass && seconds > 0.0).then_some(bytes as f64 / seconds)
                };
                let key = ProcessKey {
                    pid: process.pid().as_u32(),
                    started: process.start_time(),
                };
                let known = before.remove(&key);
                // The first reading of a process has no time before it to compare with, and sysinfo gives zero.
                let compared = known.is_some();
                let program = known.flatten().or_else(|| {
                    Some(Arc::new(Program {
                        path: process.exe()?.to_string_lossy().into(),
                        ..Default::default()
                    }))
                });
                self.programs.insert(key, program.clone());
                ProcessSample {
                    key,
                    program,
                    parent: process.parent().map(|parent| parent.as_u32()),
                    name: whole_name(process.name(), process.exe())
                        .to_string_lossy()
                        .into(),
                    private: self.page.and_then(|page| private(key.pid, page)),
                    usage: Usage {
                        cpu: (readable && compared && cpu.is_finite())
                            .then(|| cpu.clamp(0.0, 100.0)),
                        memory: readable.then(|| process.memory()),
                        read: rate(files.read_bytes),
                        write: rate(files.written_bytes),
                        ..Default::default()
                    },
                    ..Default::default()
                }
            })
            .collect()
    }

    fn gpus(&mut self) -> Vec<GpuSample> {
        let Some(gpus) = &mut self.gpus else {
            return Vec::new();
        };
        gpus.refresh(true);
        gpus.iter()
            .map(|gpu| {
                let mut sample = GpuSample {
                    id: gpu.pci().to_string().into(),
                    name: gpu.model().or(gpu.vendor()).unwrap_or("GPU").into(),
                    usage: gpu
                        .usage()
                        .filter(|usage| usage.is_finite())
                        .map(|usage| usage.clamp(0.0, 100.0)),
                    memory_used: gpu.used_memory(),
                    memory_total: gpu.total_memory().filter(|total| *total > 0),
                    ..Default::default()
                };
                let device = Path::new("/sys/bus/pci/devices").join(&*sample.id);
                linux::read_card(&device, &mut sample);
                sample
            })
            .collect()
    }
}

/// The kernel of Linux cuts names after 15 bytes. The file has the rest, unless it is hidden or runs a script.
fn whole_name<'a>(name: &'a OsStr, file: Option<&'a Path>) -> &'a OsStr {
    let start = name.as_encoded_bytes();
    file.and_then(Path::file_name)
        .filter(|file| start.len() == 15 && file.as_encoded_bytes().starts_with(start))
        .unwrap_or(name)
}

/// Names that Linux drivers for AMD, Intel and ARM give the sensor of the whole processor.
/// Not "PMU tdie" of Macs: on an M2 Pro it stayed at 27 °C while the cores rose to 37 °C.
fn is_processor(label: &str) -> bool {
    let label = label.to_lowercase();
    let known = ["tctl", "package id", "cpu_thermal", "cpu-thermal"];
    known.iter().any(|name| label.contains(name))
}

/// The mean current speed. `sysinfo` only knows a fixed one on macOS, which says nothing about now.
fn clock_mhz(system: &mut System) -> Option<f64> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    system.refresh_cpu_specifics(CpuRefreshKind::nothing().with_frequency());
    let speeds = || system.cpus().iter().map(|cpu| cpu.frequency());
    let running = speeds().filter(|mhz| *mhz > 0).count();
    (running > 0).then(|| speeds().sum::<u64>() as f64 / running as f64)
}

/// The kernel's name of a volume's device, such as `nvme0n1p2` or `dm-0`. On macOS the folder of the volume, because
/// `sysinfo` does not tell the device.
pub fn disk_key(disk: &Disk) -> Option<String> {
    if !cfg!(target_os = "linux") {
        return Some(disk.mount_point().to_str()?.to_owned());
    }
    // Mapped devices are links to the kernel's name.
    let device = std::fs::canonicalize(disk.name()).ok()?;
    Some(device.file_name()?.to_str()?.to_owned())
}

/// What belongs to a process alone, without the files and the memory that it can share. Linux tells it of every process.
fn private(pid: u32, page: u64) -> Option<u64> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/statm")).ok()?;
    private_pages(&text)?.checked_mul(page)
}

/// From `/proc/<pid>/statm`: the pages in memory without those that are shared.
fn private_pages(statm: &str) -> Option<u64> {
    let mut fields = statm.split_ascii_whitespace().skip(1);
    let resident: u64 = fields.next()?.parse().ok()?;
    Some(resident.saturating_sub(fields.next()?.parse().ok()?))
}

/// From what the kernel tells each program when it starts.
fn page_size() -> Option<u64> {
    /// `AT_PAGESZ` in the kernel's headers.
    const PAGE_SIZE: usize = 6;
    const WORD: usize = size_of::<usize>();
    let bytes = std::fs::read("/proc/self/auxv").ok()?;
    let (words, _) = bytes.as_chunks::<WORD>();
    let (pairs, _) = words.as_chunks::<2>();
    let mut pairs = pairs.iter().map(|pair| pair.map(usize::from_ne_bytes));
    let [_, size] = pairs.find(|[kind, _]| *kind == PAGE_SIZE)?;
    Some(size as u64).filter(|size| size.is_power_of_two())
}

/// Reads who has which socket. Other users' processes keep theirs to themselves, so some have no owner.
#[cfg(target_os = "linux")]
pub fn connections() -> Option<Connections> {
    let read = |file: &str, protocol| {
        let text = std::fs::read_to_string(format!("/proc/net/{file}")).ok()?;
        Some(crate::sockets::parse(&text, protocol).collect::<Vec<_>>())
    };
    let ipv4 = [read("tcp", Protocol::Tcp), read("udp", Protocol::Udp)];
    let ipv6 = [read("tcp6", Protocol::Tcp), read("udp6", Protocol::Udp)];
    let owners = socket_owners()?;
    Some(Connections {
        ipv4: ipv4.iter().all(Option::is_some),
        ipv6: ipv6.iter().all(Option::is_some),
        own_only: false,
        list: ipv4
            .into_iter()
            .chain(ipv6)
            .flatten()
            .flatten()
            .map(|(number, connection)| Connection {
                pid: owners.get(&number).copied(),
                ..connection
            })
            .collect(),
    })
}

/// The process of each socket, by the socket's number.
#[cfg(target_os = "linux")]
fn socket_owners() -> Option<HashMap<u64, u32>> {
    let mut owners = HashMap::new();
    for process in std::fs::read_dir("/proc").ok()?.flatten() {
        let name = process.file_name();
        let Some(pid) = name.to_str().and_then(|name| name.parse().ok()) else {
            continue;
        };
        for number in sockets_of(&process.path()) {
            owners.entry(number).or_insert(pid);
        }
    }
    Some(owners)
}

/// None for the process of another user.
#[cfg(target_os = "linux")]
fn sockets_of(process: &Path) -> impl Iterator<Item = u64> + use<> {
    use std::os::unix::ffi::OsStrExt;
    let files = std::fs::read_dir(process.join("fd")).into_iter();
    files.flatten().flatten().filter_map(|file| {
        let link = std::fs::read_link(file.path()).ok()?;
        crate::sockets::number(link.as_os_str().as_bytes())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_memory_leaves_out_what_is_shared() {
        assert_eq!(private_pages("6706 4290 2804 16 0 1500 0"), Some(1_486));
        assert_eq!(private_pages("0 0 0 0 0 0 0"), Some(0), "a kernel thread");
        assert_eq!(private_pages("10 5 7"), Some(0), "read while it changed");
        assert_eq!(private_pages("10 5"), None);
        if cfg!(target_os = "linux") {
            let page = page_size().unwrap();
            assert!((4_096..=65_536).contains(&page));
            assert!(private(std::process::id(), page).unwrap() > 0);
        }
    }

    #[test]
    fn cut_names_are_completed_from_the_file() {
        let name = |name, file| whole_name(OsStr::new(name), Some(Path::new(file)));
        let app = "/usr/bin/resourcemon-desktop";
        assert_eq!(name("resourcemon-des", app), "resourcemon-desktop");
        assert_eq!(name("resourcemon", app), "resourcemon", "it was not cut");
        let script = "networkd-dispat";
        assert_eq!(name(script, "/usr/bin/python3.12"), script);
        assert_eq!(whole_name(OsStr::new(script), None), script);
    }
}
