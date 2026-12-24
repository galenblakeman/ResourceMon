//! Native Windows readings. All unsafe code in the workspace is in this module, behind safe functions.

mod gpu;
mod networks;
mod pdh;
mod processes;

use resourcemon_core::GpuSample;
use sysinfo::System;

use crate::{InterfaceCounters, PlatformSample};

pub struct Platform {
    processes: processes::ProcessReader,
    counters: Option<Counters>,
    adapters: gpu::Adapters,
}

struct Counters {
    query: pdh::Query,
    gpu_engines: Option<pdh::Counter>,
    gpu_memory: Option<pdh::Counter>,
    page_file: Option<pdh::Counter>,
}

impl Platform {
    pub fn new(logical_processors: usize) -> Self {
        let counters = pdh::Query::open().map(|query| Counters {
            gpu_engines: query.add(r"\GPU Engine(*)\Utilization Percentage"),
            gpu_memory: query.add(r"\GPU Adapter Memory(*)\Dedicated Usage"),
            page_file: query.add(r"\Paging File(_Total)\% Usage"),
            query,
        });
        if counters.is_none() {
            tracing::warn!("performance counters unavailable: no GPU or page file use");
        }
        Self {
            processes: processes::ProcessReader::new(logical_processors),
            counters,
            adapters: gpu::Adapters::default(),
        }
    }

    pub fn networks(&mut self) -> Vec<InterfaceCounters> {
        networks::read()
    }

    pub fn collect(&mut self, system: &mut System) -> PlatformSample {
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

        let gpus: Vec<GpuSample> = self.adapters.samples(&loads);
        // The size is the same one `MemorySample::swap_total` reports.
        system.refresh_memory();
        PlatformSample {
            processes,
            gpus,
            swap_used: page_file_percent
                .map(|percent| (system.total_swap() as f64 * percent / 100.0) as u64),
        }
    }
}
