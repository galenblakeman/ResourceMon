//! Native Windows readings. All unsafe code in the workspace is in this module, behind safe functions.

pub mod background;
pub mod connections;
pub mod contrast;
pub mod control;
mod drives;
mod end;
pub mod events;
pub mod focus;
pub mod fonts;
mod gpu;
pub mod graphics_load;
pub mod hardware;
mod networks;
pub mod notify;
mod pdh;
pub mod power;
pub mod probe;
mod processes;
pub mod programs;
pub mod service_control;
pub mod services;
pub mod signature;
pub mod single;
pub mod speech;
pub mod startup;
pub mod title_bar;

pub use end::Target;

use std::{collections::HashMap, sync::Arc};

use resourcemon_core::{DiskUser, GpuSample, ThermalZone};
use sysinfo::{Disk, System};

use crate::{DiskActivity, InterfaceCounters, PlatformSample};

/// Text as Windows wants it, with a zero at the end.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub struct Platform {
    processes: processes::ProcessReader,
    /// `None` to open none of their files.
    pub programs: Option<programs::Programs>,
    counters: Option<Counters>,
    adapters: gpu::Adapters,
    drives: drives::Drives,
    background: background::Reader,
    rated_mhz: Option<u32>,
    /// The programs of the last pass by process ID, for those that used a disk and ended since.
    ran: HashMap<u32, Arc<str>>,
}

/// More than any computer has.
const MAX_ZONES: usize = 16;

struct Counters {
    query: pdh::Query,
    gpu_engines: Option<pdh::Counter>,
    gpu_memory: Option<pdh::Counter>,
    gpu_shared: Option<pdh::Counter>,
    page_file: Option<pdh::Counter>,
    /// Percent of the rated speed.
    processor_performance: Option<pdh::Counter>,
    performance_limit: Option<pdh::Counter>,
    zones: Option<pdh::Counter>,
    disk_idle: Option<pdh::Counter>,
    disk_response: Option<pdh::Counter>,
    disk_queue: Option<pdh::Counter>,
    kernel: Option<pdh::Counter>,
    committed: Option<pdh::Counter>,
    commit_limit: Option<pdh::Counter>,
    paging: Option<pdh::Counter>,
    /// Three priorities, which add up.
    standby: [Option<pdh::Counter>; 3],
    modified: Option<pdh::Counter>,
    free: Option<pdh::Counter>,
    process_gpu_memory: Option<pdh::Counter>,
}

impl Platform {
    pub fn new(logical_processors: usize) -> Self {
        let counters = pdh::Query::open().map(|query| Counters {
            gpu_engines: query.add(r"\GPU Engine(*)\Utilization Percentage"),
            gpu_memory: query.add(r"\GPU Adapter Memory(*)\Dedicated Usage"),
            gpu_shared: query.add(r"\GPU Adapter Memory(*)\Shared Usage"),
            page_file: query.add(r"\Paging File(_Total)\% Usage"),
            processor_performance: query
                .add(r"\Processor Information(_Total)\% Processor Performance"),
            performance_limit: query.add(r"\Processor Information(_Total)\% Performance Limit"),
            zones: query.add(r"\Thermal Zone Information(*)\High Precision Temperature"),
            disk_idle: query.add(r"\LogicalDisk(*)\% Idle Time"),
            disk_response: query.add(r"\LogicalDisk(*)\Avg. Disk sec/Transfer"),
            disk_queue: query.add(r"\LogicalDisk(*)\Current Disk Queue Length"),
            kernel: query.add(r"\Processor Information(_Total)\% Privileged Time"),
            committed: query.add(r"\Memory\Committed Bytes"),
            commit_limit: query.add(r"\Memory\Commit Limit"),
            paging: query.add(r"\Memory\Page Reads/sec"),
            standby: [
                r"\Memory\Standby Cache Core Bytes",
                r"\Memory\Standby Cache Normal Priority Bytes",
                r"\Memory\Standby Cache Reserve Bytes",
            ]
            .map(|path| query.add(path)),
            modified: query.add(r"\Memory\Modified Page List Bytes"),
            free: query.add(r"\Memory\Free & Zero Page List Bytes"),
            process_gpu_memory: query.add(r"\GPU Process Memory(*)\Local Usage"),
            query,
        });
        if counters.is_none() {
            tracing::warn!(
                "performance counters unavailable: no GPU, page file, disk activity or processor speed"
            );
        }
        Self {
            processes: processes::ProcessReader::new(logical_processors),
            programs: Some(programs::Programs::default()),
            counters,
            adapters: gpu::Adapters::default(),
            drives: drives::Drives::default(),
            background: background::Reader::default(),
            rated_mhz: power::rated_mhz(),
            ran: HashMap::new(),
        }
    }

    pub fn networks(&mut self) -> Vec<InterfaceCounters> {
        networks::read()
    }

    pub fn collect(&mut self, system: &mut System, _seconds: f64) -> PlatformSample {
        let mut processes = self.processes.read();
        let (sensors, traffic, disk_rates) = self.background.read();
        let background::Sensors {
            temperature,
            power,
            board,
        } = sensors;
        if let Some(processes) = &mut processes {
            if let Some(programs) = &mut self.programs {
                let keys = processes.iter().map(|process| process.key);
                let programs = programs.find(keys);
                let windowed = programs::windowed();
                for (process, program) in processes.iter_mut().zip(programs) {
                    process.program = program;
                    let window = windowed.get(&process.key.pid);
                    process.windowed = Some(window.is_some());
                    process.hung = Some(window == Some(&true));
                }
            }
            for process in processes {
                let traffic = traffic.map(|all| all.get(&process.key.pid).copied());
                let traffic = traffic.map(Option::unwrap_or_default);
                process.usage.received = traffic.map(|(received, _)| received);
                process.usage.sent = traffic.map(|(_, sent)| sent);
            }
        }
        let Some(counters) = &mut self.counters else {
            return PlatformSample {
                processes,
                temperature,
                power,
                board,
                ..Default::default()
            };
        };
        let collected = counters.query.collect();
        let mut read = |counter: &Option<pdh::Counter>, visit: &mut dyn FnMut(&str, f64)| {
            collected
                && counter
                    .as_ref()
                    .is_some_and(|counter| counters.query.read(counter, visit))
        };

        let mut loads = gpu::Loads::default();
        read(&counters.gpu_engines, &mut |name, value| {
            loads.add_engine(name, value);
        });
        read(&counters.gpu_memory, &mut |name, value| {
            loads.add_memory(name, value);
        });
        read(&counters.gpu_shared, &mut |name, value| {
            loads.add_shared(name, value);
        });
        let mut page_file_percent = None;
        read(&counters.page_file, &mut |_, value| {
            page_file_percent = Some(value);
        });
        // The same measure as Task Manager's: it does not stop at the rated speed.
        let mut clock_mhz = None;
        read(&counters.processor_performance, &mut |_, value| {
            clock_mhz = self
                .rated_mhz
                .filter(|_| value > 0.0)
                .map(|rated| f64::from(rated) * value / 100.0);
        });
        let mut disks: HashMap<String, DiskActivity> = HashMap::new();
        read(&counters.disk_idle, &mut |name, value| {
            let disk = disks.entry(name.to_owned()).or_default();
            disk.active = Some((100.0 - value).clamp(0.0, 100.0) as f32);
        });
        read(&counters.disk_response, &mut |name, value| {
            let disk = disks.entry(name.to_owned()).or_default();
            disk.response_ms = Some(value.max(0.0) * 1_000.0);
        });
        read(&counters.disk_queue, &mut |name, value| {
            let disk = disks.entry(name.to_owned()).or_default();
            disk.queue = Some(value.max(0.0));
        });
        for (volume, drive) in self.drives.read() {
            let disk = disks.entry(volume).or_default();
            (disk.temperature, disk.health) = (drive.temperature, drive.health);
        }
        if let Some(rates) = disk_rates {
            let present = processes.iter().flatten();
            let present: HashMap<u32, Arc<str>> = present
                .map(|process| (process.key.pid, process.name.clone()))
                .collect();
            for (letter, users) in rates {
                let users = users.iter().filter_map(|(pid, (read, write))| {
                    let name = present.get(pid).or_else(|| self.ran.get(pid))?;
                    Some(DiskUser {
                        name: name.clone(),
                        read: *read as f32,
                        write: *write as f32,
                    })
                });
                let disk = disks.entry(format!("{letter}:")).or_default();
                disk.users = Some(DiskUser::busiest(users));
            }
            self.ran = present;
        }
        let mut single = |counter: &Option<pdh::Counter>| {
            let mut only = None;
            read(counter, &mut |_, value| only = Some(value));
            only
        };
        let kernel = single(&counters.kernel).map(|value| value.clamp(0.0, 100.0) as f32);
        let committed = single(&counters.committed).map(|value| value as u64);
        let commit_limit = single(&counters.commit_limit).map(|value| value as u64);
        let paging = single(&counters.paging).map(|value| value.max(0.0));
        let standby = counters.standby.each_ref().map(&mut single);
        let standby = standby.into_iter().sum::<Option<f64>>();
        let modified = single(&counters.modified).map(|value| value as u64);
        let free = single(&counters.free).map(|value| value as u64);
        let mut all = processes.iter().flatten();
        let compressed = all.find(|process| &*process.name == "Memory Compression");
        let compressed = compressed.and_then(|process| process.usage.memory);
        // Nothing real is at zero percent.
        let performance_limit = single(&counters.performance_limit)
            .filter(|percent| *percent > 0.0)
            .map(|percent| percent.min(100.0) as f32);
        let mut zones = Vec::new();
        read(&counters.zones, &mut |name, tenths| {
            zones.extend(zone(name, tenths).filter(|_| zones.len() < MAX_ZONES));
        });
        read(&counters.process_gpu_memory, &mut |name, value| {
            loads.add_process_memory(name, value);
        });
        for process in processes.iter_mut().flatten() {
            process.usage.gpu = loads.process_usage(process.key.pid);
            process.usage.gpu_engine = loads.process_engine(process.key.pid);
            process.usage.gpu_memory = loads.process_memory(process.key.pid);
        }

        let gpus: Vec<GpuSample> = self.adapters.samples(&loads);
        // The size is the same one `MemorySample::swap_total` reports.
        system.refresh_memory();
        PlatformSample {
            processes,
            gpus,
            clock_mhz,
            temperature,
            power,
            performance_limit,
            zones,
            board,
            kernel,
            // Only Linux tells these.
            user: None,
            cached: None,
            pressure: None,
            // Only macOS tells this.
            pressure_level: None,
            committed,
            commit_limit,
            paging,
            standby: standby.map(|value| value as u64),
            modified,
            free,
            compressed,
            disks,
            swap_used: page_file_percent
                .map(|percent| (system.total_swap() as f64 * percent / 100.0) as u64),
        }
    }
}

/// From tenths of a kelvin. A zone without a sensor says something impossible.
fn zone(name: &str, tenths: f64) -> Option<ThermalZone> {
    let celsius = (tenths / 10.0 - 273.15) as f32;
    (1.0..=150.0).contains(&celsius).then(|| ThermalZone {
        name: name.trim_start_matches(r"\_TZ.").into(),
        celsius,
    })
}

/// The name of a volume's performance counters, such as `C:`.
pub fn disk_key(disk: &Disk) -> Option<String> {
    let mount = disk.mount_point().to_str()?;
    Some(mount.trim_end_matches('\\').to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_without_a_sensor_are_left_out() {
        let known = zone(r"\_TZ.TZ00", 3_010.5).unwrap();
        assert_eq!((&*known.name, known.celsius.round()), ("TZ00", 28.0));
        assert_eq!(zone("TZ01", 0.0), None);
        assert_eq!(zone("TZ02", f64::NAN), None);
        assert_eq!(zone("TZ03", 9_999.0), None);
    }
}
