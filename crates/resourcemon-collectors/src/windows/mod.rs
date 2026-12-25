//! Native Windows readings. All unsafe code in the workspace is in this module, behind safe functions.

pub mod background;
pub mod connections;
pub mod contrast;
pub mod control;
mod drives;
mod end;
pub mod events;
pub mod focus;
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
pub mod startup;
pub mod title_bar;

pub use end::Target;

use std::collections::HashMap;

use resourcemon_core::GpuSample;
use sysinfo::{Disk, System};

use crate::{DiskActivity, InterfaceCounters, PlatformSample};

pub struct Platform {
    processes: processes::ProcessReader,
    programs: programs::Programs,
    counters: Option<Counters>,
    adapters: gpu::Adapters,
    drives: drives::Drives,
    background: background::Reader,
    rated_mhz: Option<u32>,
}

struct Counters {
    query: pdh::Query,
    gpu_engines: Option<pdh::Counter>,
    gpu_memory: Option<pdh::Counter>,
    page_file: Option<pdh::Counter>,
    /// Percent of the rated speed.
    processor_performance: Option<pdh::Counter>,
    disk_idle: Option<pdh::Counter>,
    disk_response: Option<pdh::Counter>,
    kernel: Option<pdh::Counter>,
    committed: Option<pdh::Counter>,
    commit_limit: Option<pdh::Counter>,
    process_gpu_memory: Option<pdh::Counter>,
}

impl Platform {
    pub fn new(logical_processors: usize) -> Self {
        let counters = pdh::Query::open().map(|query| Counters {
            gpu_engines: query.add(r"\GPU Engine(*)\Utilization Percentage"),
            gpu_memory: query.add(r"\GPU Adapter Memory(*)\Dedicated Usage"),
            page_file: query.add(r"\Paging File(_Total)\% Usage"),
            processor_performance: query
                .add(r"\Processor Information(_Total)\% Processor Performance"),
            disk_idle: query.add(r"\LogicalDisk(*)\% Idle Time"),
            disk_response: query.add(r"\LogicalDisk(*)\Avg. Disk sec/Transfer"),
            kernel: query.add(r"\Processor Information(_Total)\% Privileged Time"),
            committed: query.add(r"\Memory\Committed Bytes"),
            commit_limit: query.add(r"\Memory\Commit Limit"),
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
            programs: programs::Programs::default(),
            counters,
            adapters: gpu::Adapters::default(),
            drives: drives::Drives::default(),
            background: background::Reader::default(),
            rated_mhz: power::rated_mhz(),
        }
    }

    pub fn networks(&mut self) -> Vec<InterfaceCounters> {
        networks::read()
    }

    pub fn collect(&mut self, system: &mut System, _seconds: f64) -> PlatformSample {
        let mut processes = self.processes.read();
        let (temperature, traffic) = self.background.read();
        if let Some(processes) = &mut processes {
            let keys = processes.iter().map(|process| process.key);
            let programs = self.programs.find(keys);
            let windowed = programs::windowed();
            for (process, program) in processes.iter_mut().zip(programs) {
                process.program = program;
                let window = windowed.get(&process.key.pid);
                process.windowed = Some(window.is_some());
                process.hung = Some(window == Some(&true));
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
        for (volume, drive) in self.drives.read() {
            let disk = disks.entry(volume).or_default();
            (disk.temperature, disk.health) = (drive.temperature, drive.health);
        }
        let mut single = |counter: &Option<pdh::Counter>| {
            let mut only = None;
            read(counter, &mut |_, value| only = Some(value));
            only
        };
        let kernel = single(&counters.kernel).map(|value| value.clamp(0.0, 100.0) as f32);
        let committed = single(&counters.committed).map(|value| value as u64);
        let commit_limit = single(&counters.commit_limit).map(|value| value as u64);
        read(&counters.process_gpu_memory, &mut |name, value| {
            loads.add_process_memory(name, value);
        });
        for process in processes.iter_mut().flatten() {
            process.usage.gpu = loads.process_usage(process.key.pid);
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
            kernel,
            committed,
            commit_limit,
            disks,
            swap_used: page_file_percent
                .map(|percent| (system.total_swap() as f64 * percent / 100.0) as u64),
        }
    }
}

/// The name of a volume's performance counters, such as `C:`.
pub fn disk_key(disk: &Disk) -> Option<String> {
    let mount = disk.mount_point().to_str()?;
    Some(mount.trim_end_matches('\\').to_owned())
}
