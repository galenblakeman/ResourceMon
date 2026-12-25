//! Processes, GPUs and swap from `sysinfo`, which reads procfs, sysfs and NVML on Linux and the kernel and
//! IOKit on macOS.

use std::collections::HashMap;

use resourcemon_core::{GpuSample, ProcessKey, ProcessSample, RateTable, Usage};
use sysinfo::{
    CpuRefreshKind, Disk, Gpus, Networks, ProcessRefreshKind, ProcessesToUpdate, System,
};

use crate::{DiskActivity, InterfaceCounters, PlatformSample, available};

pub struct Platform {
    logical_processors: f32,
    gpus: Option<Gpus>,
    networks: Option<Networks>,
    disk_times: RateTable,
    first_pass: bool,
}

impl Platform {
    pub fn new(logical_processors: usize) -> Self {
        Self {
            logical_processors: logical_processors as f32,
            gpus: available("GPUs", Gpus::new()),
            networks: available("network interfaces", Networks::new()),
            disk_times: RateTable::default(),
            first_pass: true,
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
                .without_tasks(),
        );
        PlatformSample {
            processes: (updated > 0).then(|| self.processes(system, first_pass, seconds)),
            gpus: self.gpus(),
            swap_used: Some(system.used_swap()),
            clock_mhz: clock_mhz(system),
            disks: self.disks(seconds),
            ..Default::default()
        }
    }

    fn disks(&mut self, seconds: f64) -> HashMap<String, DiskActivity> {
        // Linux only: macOS does not say how long a disk was busy.
        let text = std::fs::read_to_string("/proc/diskstats").unwrap_or_default();
        self.disk_times.begin(seconds);
        busy_milliseconds(&text)
            .filter_map(|(name, busy)| {
                let (rate, _) = self.disk_times.update(&name.into(), busy, 0);
                let active = Some((rate? / 10.0).clamp(0.0, 100.0) as f32);
                let response_ms = None;
                Some((
                    name.to_owned(),
                    DiskActivity {
                        active,
                        response_ms,
                    },
                ))
            })
            .collect()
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

    fn processes(&self, system: &System, first_pass: bool, seconds: f64) -> Vec<ProcessSample> {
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
                ProcessSample {
                    key: ProcessKey {
                        pid: process.pid().as_u32(),
                        started: process.start_time(),
                    },
                    parent: process.parent().map(|parent| parent.as_u32()),
                    name: process.name().to_string_lossy().into(),
                    usage: Usage {
                        cpu: (readable && !first_pass && cpu.is_finite())
                            .then(|| cpu.clamp(0.0, 100.0)),
                        memory: readable.then(|| process.memory()),
                        read: rate(files.read_bytes),
                        write: rate(files.written_bytes),
                        ..Default::default()
                    },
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

/// The mean current speed. macOS only knows a fixed one, which says nothing about now.
fn clock_mhz(system: &mut System) -> Option<f64> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    system.refresh_cpu_specifics(CpuRefreshKind::nothing().with_frequency());
    let speeds = || system.cpus().iter().map(|cpu| cpu.frequency());
    let running = speeds().filter(|mhz| *mhz > 0).count();
    (running > 0).then(|| speeds().sum::<u64>() as f64 / running as f64)
}

/// The kernel's name of a volume's device, such as `nvme0n1p2` or `dm-0`.
pub fn disk_key(disk: &Disk) -> Option<String> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    // Mapped devices are links to the kernel's name.
    let device = std::fs::canonicalize(disk.name()).ok()?;
    Some(device.file_name()?.to_str()?.to_owned())
}

/// Each device and how long it has been busy since the start, from `/proc/diskstats`.
fn busy_milliseconds(diskstats: &str) -> impl Iterator<Item = (&str, u64)> {
    diskstats.lines().filter_map(|line| {
        let mut fields = line.split_ascii_whitespace();
        let name = fields.nth(2)?;
        // The tenth counter after the name.
        Some((name, fields.nth(9)?.parse().ok()?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_busy_time_and_skips_short_lines() {
        let text = " 259 0 nvme0n1 1 2 3 4 5 6 7 8 9 1234 11 0 0\n   7 0 loop0 1 2\nbroken";
        let found: Vec<_> = busy_milliseconds(text).collect();
        assert_eq!(found, [("nvme0n1", 1234)]);
    }
}
