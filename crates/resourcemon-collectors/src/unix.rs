//! GPUs, swap and, except on Linux, processes from `sysinfo`, which reads procfs, sysfs and NVML on Linux and the kernel
//! and IOKit on macOS.

#[cfg(any(target_os = "linux", test))]
use std::ffi::OsStr;
#[cfg(not(target_os = "linux"))]
use std::sync::Arc;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

#[cfg(target_os = "linux")]
use resourcemon_core::{Connection, Connections, Protocol};
use resourcemon_core::{GpuSample, ProcessKey};
#[cfg(not(target_os = "linux"))]
use resourcemon_core::{ProcessSample, Program, Usage};
#[cfg(not(target_os = "linux"))]
use sysinfo::UpdateKind;
use sysinfo::{
    Components, CpuRefreshKind, Disk, Gpus, Networks, Pid, ProcessRefreshKind, ProcessesToUpdate,
    Signal, System,
};

#[cfg(target_os = "linux")]
use crate::linux_processes::Processes;
#[cfg(target_os = "macos")]
use crate::macos_readings;
use crate::{
    DiskActivity, InterfaceCounters, PlatformSample, available,
    linux::{self, DiskTimes, ProcessorTime},
};

pub struct Platform {
    #[cfg(target_os = "linux")]
    processes: Processes,
    #[cfg(not(target_os = "linux"))]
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
    /// Those of the last pass.
    #[cfg(not(target_os = "linux"))]
    known: HashMap<ProcessKey, Known>,
    #[cfg(not(target_os = "linux"))]
    first_pass: bool,
}

#[cfg(not(target_os = "linux"))]
struct Known {
    /// `None` if its file is hidden.
    program: Option<Arc<Program>>,
    /// Processor time since it started, in milliseconds.
    used: u64,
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

/// When a process started, as in its key.
pub fn started(process: &sysinfo::Process) -> Option<u64> {
    #[cfg(target_os = "linux")]
    return crate::linux_processes::start_of(process.pid().as_u32());
    #[cfg(not(target_os = "linux"))]
    Some(process.start_time())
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
            Some(process) if started(process) == Some(key.started) => Ok(Self(system, pid)),
            _ => Err(crate::ENDED),
        }
    }

    /// Asks it to end, so that it can save its work.
    pub fn end(mut self) -> Result<(), &'static str> {
        let process = self.0.process(self.1).ok_or(crate::ENDED)?;
        let before = started(process);
        if process.kill_with(Signal::Term) == Some(true) {
            return Ok(());
        }
        // It may have ended by itself meanwhile.
        let kind = ProcessRefreshKind::nothing().without_tasks();
        self.0
            .refresh_processes_specifics(ProcessesToUpdate::Some(&[self.1]), true, kind);
        match self.0.process(self.1) {
            Some(process) if started(process) == before => Err("the system did not allow it"),
            _ => Ok(()),
        }
    }
}

impl Platform {
    pub fn new(#[cfg_attr(target_os = "linux", expect(unused))] logical_processors: usize) -> Self {
        Self {
            #[cfg(target_os = "linux")]
            processes: Processes::new(),
            #[cfg(not(target_os = "linux"))]
            logical_processors: logical_processors as f32,
            gpus: available("GPUs", Gpus::new()),
            networks: available("network interfaces", Networks::new()),
            sensors: available("temperatures", Components::new_with_refreshed_list()),
            fans: linux::processor_fans(Path::new("/sys/class/hwmon")),
            disk_times: DiskTimes::default(),
            processor_time: ProcessorTime::default(),
            #[cfg(target_os = "macos")]
            mac: Mac::new(),
            #[cfg(not(target_os = "linux"))]
            known: HashMap::new(),
            #[cfg(not(target_os = "linux"))]
            first_pass: true,
        }
    }

    pub fn collect(&mut self, system: &mut System, seconds: f64) -> PlatformSample {
        system.refresh_memory();
        let read = |file: &str| std::fs::read_to_string(file).unwrap_or_default();
        let stat = read("/proc/stat");
        #[cfg(target_os = "linux")]
        let processes = self.processes.read(&stat, seconds);
        #[cfg(not(target_os = "linux"))]
        let processes = self.processes(system, seconds);
        let (user, kernel) = self.processor_time.shares(&stat, seconds);
        let memory = read("/proc/meminfo");
        let sample = PlatformSample {
            processes,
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

    #[cfg(not(target_os = "linux"))]
    fn processes(&mut self, system: &mut System, seconds: f64) -> Option<Vec<ProcessSample>> {
        let first_pass = std::mem::take(&mut self.first_pass);
        let updated = system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .with_disk_usage()
                .with_exe(UpdateKind::Always)
                .without_tasks(),
        );
        if updated == 0 {
            return None;
        }
        let mut before = std::mem::take(&mut self.known);
        let processes = system
            .processes()
            .values()
            .map(|process| {
                // macOS refuses to describe other users' processes, which sysinfo reports as all zero.
                let readable = !cfg!(target_os = "macos") || process.memory() > 0;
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
                let known = before.remove(&key).filter(|_| readable);
                // The share that sysinfo gives stays as it was while a process uses nothing.
                let used = process.accumulated_cpu_time();
                let cpu = known.as_ref().and_then(|known| {
                    processor_share([known.used, used], seconds, self.logical_processors)
                });
                // A process can go on as another program, and sysinfo keeps the name of the first one.
                let file = process.exe();
                let path = file.map(|file| file.to_string_lossy());
                let program = known
                    .and_then(|known| known.program)
                    .filter(|program| Some(&*program.path) == path.as_deref())
                    .or_else(|| {
                        Some(Arc::new(Program {
                            path: path?.into(),
                            ..Default::default()
                        }))
                    });
                let kept = Known {
                    program: program.clone(),
                    used,
                };
                self.known.insert(key, kept);
                ProcessSample {
                    key,
                    program,
                    parent: process.parent().map(|parent| parent.as_u32()),
                    name: file
                        .and_then(Path::file_name)
                        .unwrap_or(process.name())
                        .to_string_lossy()
                        .into(),
                    usage: Usage {
                        cpu,
                        memory: readable.then(|| process.memory()),
                        read: rate(files.read_bytes),
                        write: rate(files.written_bytes),
                        ..Default::default()
                    },
                    ..Default::default()
                }
            })
            .collect();
        Some(processes)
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

/// In percent of all processors, from the processor time of a process before and now, in milliseconds.
#[cfg(any(not(target_os = "linux"), test))]
fn processor_share([before, now]: [u64; 2], seconds: f64, processors: f32) -> Option<f32> {
    let used = now.checked_sub(before)? as f64 / 1_000.0;
    let share = 100.0 * used / (seconds * f64::from(processors));
    share.is_finite().then(|| share.min(100.0) as f32)
}

/// The kernel of Linux cuts names after 15 bytes. The file has the rest, unless it is hidden or runs a script.
#[cfg(any(target_os = "linux", test))]
pub fn whole_name<'a>(name: &'a OsStr, file: Option<&'a Path>) -> &'a OsStr {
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

/// Reads who has which socket. Other users' processes keep theirs to themselves, so some have no owner.
#[cfg(target_os = "linux")]
pub fn connections() -> Option<Connections> {
    let read = |file: &str, protocol| {
        let text = match std::fs::read_to_string(format!("/proc/net/{file}")) {
            // IPv6 is switched off, so there are none.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            read => read.ok()?,
        };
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
    fn a_process_that_uses_no_processor_time_has_no_share_of_it() {
        assert_eq!(processor_share([500, 1_500], 1.0, 4.0), Some(25.0));
        assert_eq!(processor_share([1_500, 1_500], 1.0, 4.0), Some(0.0));
        assert_eq!(processor_share([0, 9_000], 1.0, 4.0), Some(100.0));
        assert_eq!(processor_share([1_500, 500], 1.0, 4.0), None);
        assert_eq!(processor_share([500, 1_500], 0.0, 4.0), None);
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
