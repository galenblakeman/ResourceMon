//! Processes, GPUs and swap from `sysinfo`, which reads procfs, sysfs and NVML on Linux and the kernel and
//! IOKit on macOS.

use resourcemon_core::{GpuSample, ProcessKey, ProcessSample};
use sysinfo::{Gpus, Networks, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::{InterfaceCounters, PlatformSample, available};

pub struct Platform {
    logical_processors: f32,
    gpus: Option<Gpus>,
    networks: Option<Networks>,
    first_pass: bool,
}

impl Platform {
    pub fn new(logical_processors: usize) -> Self {
        Self {
            logical_processors: logical_processors as f32,
            gpus: available("GPUs", Gpus::new()),
            networks: available("network interfaces", Networks::new()),
            first_pass: true,
        }
    }

    pub fn collect(&mut self, system: &mut System) -> PlatformSample {
        let first_pass = std::mem::take(&mut self.first_pass);
        let updated = system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .without_tasks(),
        );
        PlatformSample {
            processes: (updated > 0).then(|| self.processes(system, first_pass)),
            gpus: self.gpus(),
            swap_used: Some(system.used_swap()),
        }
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

    fn processes(&self, system: &System, first_pass: bool) -> Vec<ProcessSample> {
        system
            .processes()
            .values()
            .map(|process| {
                // macOS refuses to describe other users' processes, which sysinfo reports as all zero.
                // Linux really has processes without resident memory: kernel threads.
                let readable = !cfg!(target_os = "macos") || process.memory() > 0;
                let cpu = process.cpu_usage() / self.logical_processors;
                ProcessSample {
                    key: ProcessKey {
                        pid: process.pid().as_u32(),
                        started: process.start_time(),
                    },
                    name: process.name().to_string_lossy().into(),
                    cpu: (readable && !first_pass && cpu.is_finite())
                        .then(|| cpu.clamp(0.0, 100.0)),
                    memory: readable.then(|| process.memory()),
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
            .map(|gpu| GpuSample {
                id: gpu.pci().to_string().into(),
                name: gpu.model().or(gpu.vendor()).unwrap_or("GPU").into(),
                usage: gpu
                    .usage()
                    .filter(|usage| usage.is_finite())
                    .map(|usage| usage.clamp(0.0, 100.0)),
                memory_used: gpu.used_memory(),
                memory_total: gpu.total_memory().filter(|total| *total > 0),
            })
            .collect()
    }
}
