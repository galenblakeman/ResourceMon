//! Native Windows readings. All unsafe code in the workspace is in this module, behind safe functions.

mod gpu;
mod networks;
mod pdh;
mod power;
mod processes;

use std::collections::HashMap;

use resourcemon_core::GpuSample;
use sysinfo::{Disk, System};

use crate::{InterfaceCounters, PlatformSample};

pub struct Platform {
    processes: processes::ProcessReader,
    counters: Option<Counters>,
    adapters: gpu::Adapters,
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
            query,
        });
        if counters.is_none() {
            tracing::warn!(
                "performance counters unavailable: no GPU, page file, disk activity or processor speed"
            );
        }
        Self {
            processes: processes::ProcessReader::new(logical_processors),
            counters,
            adapters: gpu::Adapters::default(),
            rated_mhz: power::rated_mhz(),
        }
    }

    pub fn networks(&mut self) -> Vec<InterfaceCounters> {
        networks::read()
    }

    pub fn collect(&mut self, system: &mut System, _seconds: f64) -> PlatformSample {
        let processes = self.processes.read();
        let Some(counters) = &mut self.counters else {
            return PlatformSample {
                processes,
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
        let mut disks_active = HashMap::new();
        read(&counters.disk_idle, &mut |name, value| {
            disks_active.insert(name.to_owned(), (100.0 - value).clamp(0.0, 100.0) as f32);
        });

        let gpus: Vec<GpuSample> = self.adapters.samples(&loads);
        // The size is the same one `MemorySample::swap_total` reports.
        system.refresh_memory();
        PlatformSample {
            processes,
            gpus,
            clock_mhz,
            disks_active,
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
