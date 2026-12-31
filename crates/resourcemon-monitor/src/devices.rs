//! The six resources on the dashboard, and the devices behind them.

use std::sync::Arc;

use resourcemon_core::{
    BoardSensor, BoardSensorKind, DiskSample, GpuSample, MemoryPressure, MemorySample,
    NetworkSample, ProcessSample, SortKey, SystemInfo, SystemSample,
};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

use crate::{
    format,
    settings::{Monitoring, NO_DISK},
};
use crate::{lang::tr, tf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Percent,
    /// A percentage that is usually small, so its scale follows it.
    Share,
    Rate,
    Celsius,
    /// Turns of a fan in a minute.
    Turns,
    Watts,
    Milliseconds,
    PerSecond,
}

impl Unit {
    pub fn text(self, value: f64) -> String {
        match self {
            Self::Percent | Self::Share => format::percent(Some(value as f32)),
            Self::Rate => format::rate(Some(value)),
            Self::Celsius => format::temperature(Some(value as f32)),
            Self::Turns => format!("{value:.0} RPM"),
            Self::Watts => format::watts(Some(value as f32)),
            Self::Milliseconds => format!("{value:.1} ms"),
            Self::PerSecond => format!("{value:.0}/s"),
        }
    }

    /// A scale from zero as text.
    pub fn scale(self, top: f64) -> String {
        format!("0–{}", format::short(self.text(top)))
    }

    /// The top of the scale for values up to `peak`.
    pub fn axis_top(self, peak: f64) -> f64 {
        match self {
            Self::Percent => 100.0,
            Self::Celsius => (peak.max(100.0) / 10.0).ceil() * 10.0,
            Self::Share => round_up(peak.max(1.0)).min(100.0),
            // Quiet devices still show a scale instead of magnifying noise.
            Self::Rate => round_up(peak.max(100_000.0)),
            Self::Turns => round_up(peak.max(2_000.0)),
            Self::Watts | Self::PerSecond => round_up(peak.max(100.0)),
            Self::Milliseconds => round_up(peak.max(10.0)),
        }
    }
}

/// The next of 1, 2, 5 or 10 times a power of ten.
pub fn round_up(value: f64) -> f64 {
    let magnitude = 10_f64.powf(value.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|step| step * magnitude)
        .find(|rounded| *rounded >= value)
        .unwrap_or(value)
}

/// How many disks can be shown.
pub const DISKS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resource {
    Cpu,
    Memory,
    /// The first, second, third or fourth of those that are shown, from zero and below [`DISKS`].
    Disk(usize),
    Network,
    Gpu,
}

/// Files have its name.
impl Serialize for Resource {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.key())
    }
}

impl<'de> Deserialize<'de> for Resource {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        let found = Self::ALL.into_iter().find(|one| one.key() == name);
        found.ok_or_else(|| D::Error::custom(format!("there is no resource {name}")))
    }
}

impl Resource {
    pub const ALL: [Self; 8] = [
        Self::Cpu,
        Self::Memory,
        Self::Disk(0),
        Self::Disk(1),
        Self::Disk(2),
        Self::Disk(3),
        Self::Network,
        Self::Gpu,
    ];

    /// The name that files use.
    pub fn key(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Memory => "memory",
            Self::Disk(0) => "disk",
            Self::Disk(1) => "second-disk",
            Self::Disk(2) => "third-disk",
            Self::Disk(_) => "fourth-disk",
            Self::Network => "network",
            Self::Gpu => "gpu",
        }
    }

    /// What ranks programs by their use of it.
    pub fn sort_key(self) -> SortKey {
        match self {
            Self::Cpu => SortKey::Cpu,
            Self::Memory => SortKey::Memory,
            Self::Disk(_) | Self::Network => SortKey::Io,
            Self::Gpu => SortKey::Gpu,
        }
    }
}

/// What a volume is called.
pub fn disk_name(id: &str) -> String {
    tf!("Disk ({name})", name = id.trim_end_matches('\\'))
}

/// The devices to show, from the settings and what is connected.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Devices {
    disks: [Option<Arc<str>>; DISKS],
    /// `None` follows the busiest one.
    network: Option<Arc<str>>,
    /// `None` follows the busiest one.
    gpu: Option<Arc<str>>,
    /// Whether this system says how busy a disk is. Otherwise its throughput is shown.
    disk_activity: bool,
    /// Whether these are the readings of one process, which are small and need scales of their own.
    process: bool,
}

impl Devices {
    /// For the samples that a pop-out monitor makes.
    pub fn of_process() -> Self {
        Self {
            disks: [
                Some(tr("I/O read").into()),
                Some(tr("I/O write").into()),
                None,
                None,
            ],
            process: true,
            ..Default::default()
        }
    }

    /// A chosen device stays chosen while it is disconnected, and then has no readings.
    pub fn new(settings: &Monitoring, sample: &SystemSample) -> Self {
        let chosen = |id: &str| (!id.is_empty()).then(|| Arc::from(id));
        let first = || sample.disks.first().map(|disk| disk.id.clone());
        let disk = chosen(&settings.disk).or_else(first);
        // Neither a mounted disk image nor what starts Linux is worth a gauge of its own, unless someone chooses it.
        let worthy = |disk: &&DiskSample| !disk.read_only && !disk.starts_system();
        let mut others = sample.disks.iter().filter(worthy);
        // These are only shown when they are chosen, so that a new drive does not move the others.
        let extra = [&settings.third_disk, &settings.fourth_disk].map(|id| chosen(id));
        let second = match settings.second_disk.as_str() {
            NO_DISK => None,
            id => chosen(id).or_else(|| {
                let taken =
                    |id| Some(id) == disk.as_ref() || extra.iter().flatten().any(|one| one == id);
                let other = others.find(|other| !taken(&other.id))?;
                Some(other.id.clone())
            }),
        };
        let [third, fourth] = extra;
        let mut disks = [disk, second, third, fourth];
        for at in 1..DISKS {
            if disks[..at].contains(&disks[at]) {
                disks[at] = None;
            }
        }
        Self {
            disks,
            network: chosen(&settings.network),
            gpu: chosen(&settings.gpu),
            disk_activity: sample.disks.iter().any(|disk| disk.active.is_some())
                || sample.disks.iter().all(|disk| disk.read.is_none()),
            process: false,
        }
    }

    pub fn shown(&self) -> impl Iterator<Item = Resource> {
        Resource::ALL.into_iter().filter(|resource| match resource {
            Resource::Disk(at) => *at == 0 || self.disks[*at].is_some(),
            _ => true,
        })
    }

    /// Whether lists of what there is have it. The third and the fourth disk are only there once they are chosen.
    pub fn offers(&self, resource: Resource) -> bool {
        !matches!(resource, Resource::Disk(at) if at > 1 && self.disks[at].is_none())
    }

    /// The volumes of the disks in their order, with nothing for one that is not shown.
    pub fn volumes(&self) -> Vec<String> {
        let disks = self.disks.iter();
        disks
            .map(|id| id.as_deref().unwrap_or_default().into())
            .collect()
    }

    pub fn name(&self, resource: Resource) -> String {
        match resource {
            Resource::Cpu => "CPU".into(),
            Resource::Memory => tr("Memory").into(),
            Resource::Disk(at) => match &self.disks[at] {
                Some(id) if self.process => id.to_string(),
                Some(id) => disk_name(id),
                None => tr("Disk").into(),
            },
            Resource::Network => tr("Network").into(),
            Resource::Gpu => "GPU".into(),
        }
    }

    pub fn unit(&self, resource: Resource) -> Unit {
        match resource {
            Resource::Cpu | Resource::Gpu if self.process => Unit::Share,
            Resource::Network => Unit::Rate,
            Resource::Disk(_) if !self.disk_activity => Unit::Rate,
            _ => Unit::Percent,
        }
    }

    pub fn disk<'a>(&self, resource: Resource, sample: &'a SystemSample) -> Option<&'a DiskSample> {
        let Resource::Disk(at) = resource else {
            return None;
        };
        let id = self.disks[at].as_ref()?;
        sample.disks.iter().find(|disk| disk.id == *id)
    }

    pub fn network<'a>(&self, sample: &'a SystemSample) -> Option<&'a NetworkSample> {
        match &self.network {
            Some(id) => sample.networks.iter().find(|network| network.id == *id),
            None => sample.busiest_network(),
        }
    }

    pub fn gpu<'a>(&self, sample: &'a SystemSample) -> Option<&'a GpuSample> {
        match &self.gpu {
            Some(id) => sample.gpus.iter().find(|gpu| gpu.id == *id),
            None => sample.busiest_gpu(),
        }
    }

    /// The level to draw. A network has the busier of its two directions.
    pub fn value(&self, resource: Resource, sample: &SystemSample) -> Option<f64> {
        match resource {
            Resource::Cpu => sample.cpu.total.map(f64::from),
            Resource::Memory => sample.memory.used_percent().map(f64::from),
            Resource::Disk(_) => {
                let disk = self.disk(resource, sample)?;
                if self.disk_activity {
                    disk.active.map(f64::from)
                } else {
                    disk.throughput()
                }
            }
            Resource::Network => {
                let network = self.network(sample)?;
                match (network.receive, network.transmit) {
                    (Some(receive), Some(transmit)) => Some(receive.max(transmit)),
                    (receive, transmit) => receive.or(transmit),
                }
            }
            Resource::Gpu => self.gpu(sample)?.usage.map(f64::from),
        }
    }

    /// The current value as text.
    pub fn text(&self, resource: Resource, sample: &SystemSample) -> String {
        if resource == Resource::Network {
            let receive = self.network(sample).and_then(|network| network.receive);
            return format!("↓{}", format::rate(receive));
        }
        let value = self.value(resource, sample);
        value.map_or(format::MISSING.into(), |value| {
            self.unit(resource).text(value)
        })
    }

    /// The line below the value.
    pub fn detail(&self, resource: Resource, sample: &SystemSample) -> String {
        match resource {
            Resource::Cpu => {
                with_temperature(format::clock(sample.cpu.clock_mhz), sample.cpu.temperature)
            }
            Resource::Memory => format::part(
                known(&sample.memory, sample.memory.used),
                known(&sample.memory, sample.memory.total),
            ),
            Resource::Disk(_) => {
                let disk = self.disk(resource, sample);
                let rate = format::rate(disk.and_then(DiskSample::throughput));
                with_temperature(rate, disk.and_then(|disk| disk.temperature))
            }
            Resource::Network => {
                let transmit = self.network(sample).and_then(|network| network.transmit);
                format!("↑{}", format::rate(transmit))
            }
            Resource::Gpu => {
                let gpu = self.gpu(sample);
                let text = gpu.and_then(|gpu| gpu.clock_mhz).map_or_else(
                    || {
                        format::part(
                            gpu.and_then(|gpu| gpu.memory_used),
                            gpu.and_then(|gpu| gpu.memory_total),
                        )
                    },
                    format::gpu_clock,
                );
                with_temperature(text, gpu.and_then(|gpu| gpu.temperature))
            }
        }
    }

    /// The three rows below a gauge: those of WinMon, and on Linux and macOS those of LnxMon and MacMon, which are
    /// nearly the same. What the system does not tell gives way to something related, or is a dash.
    pub fn rows(
        &self,
        resource: Resource,
        sample: &SystemSample,
        processes: Option<&[ProcessSample]>,
    ) -> [Row; 3] {
        if cfg!(windows) {
            let rows = self.windows_rows(resource, sample, processes);
            rows.map(|(name, value)| Row::new(name, value))
        } else {
            self.unix_rows(resource, sample, processes, cfg!(target_os = "macos"))
        }
    }

    fn unix_rows(
        &self,
        resource: Resource,
        sample: &SystemSample,
        processes: Option<&[ProcessSample]>,
        mac: bool,
    ) -> [Row; 3] {
        match resource {
            Resource::Cpu => {
                let (name, value) = fan_or_processes(sample, processes, mac);
                [
                    Row::new(name, value).help(fans(sample)),
                    Row::new(tr("User"), format::percent(sample.cpu.user)).help(tr(
                        "Processor time in programs, also in those with low priority",
                    )),
                    Row::new(tr("System"), format::percent(sample.cpu.kernel))
                        .help(tr("Processor time in the kernel and for interrupts")),
                ]
            }
            Resource::Memory => {
                let memory = &sample.memory;
                let compressed = Row::new(tr("Compressed"), format::bytes(memory.compressed));
                let [pressure, compressed] = if mac {
                    let level = memory.pressure_level.map(pressure_name);
                    let level = level.unwrap_or(format::MISSING);
                    [
                        Row::new(tr("Pressure"), level.into())
                            .help(tr("How macOS rates the demand for memory")),
                        compressed.help(tr("Memory that compressed pages take")),
                    ]
                } else {
                    [
                        Row::new(tr("Pressure"), format::percent(memory.pressure)).help(tr(
                            "The share of the last 10 seconds in which something waited for memory",
                        )),
                        compressed.help(tr("Memory that zswap and zram take")),
                    ]
                };
                [
                    pressure,
                    compressed,
                    Row::new(tr("Cached"), format::bytes(memory.cached)),
                ]
            }
            Resource::Disk(_) => {
                let disk = self.disk(resource, sample);
                let read = format::rate(disk.and_then(|disk| disk.read));
                let write = format::rate(disk.and_then(|disk| disk.write));
                let both = format::rate(disk.and_then(DiskSample::throughput));
                let parts = format!("{}: {read}\n{}: {write}", tr("Read"), tr("Write"));
                [
                    Row::new(tr("I/O"), both).help(parts),
                    Row::new(tr("Latency"), latency(disk, mac)).help(tr(
                        "The average time of the requests that finished since the last reading",
                    )),
                    Row::new(
                        tr("Free"),
                        format::bytes(space(disk).map(|disk| disk.available)),
                    ),
                ]
            }
            Resource::Network => {
                let network = self.network(sample);
                let link = network.and_then(|network| network.link_bits_per_second);
                let received = network.and_then(|network| Some(network.since_start?.0));
                let name = network.map_or(format::MISSING.into(), |network| network.id.to_string());
                [
                    Row::new(tr("Session"), format::bytes(received))
                        .help(tr("Received since ResourceMon first saw this interface")),
                    Row::new(tr("Link"), format::link_speed(link)),
                    Row::new(tr("Interface"), name),
                ]
            }
            Resource::Gpu => {
                let gpu = self.gpu(sample);
                let watts = gpu.and_then(|gpu| gpu.power);
                let power = if mac {
                    // Apple's draw little, so one decimal place would often be zero.
                    let text = watts.map(|watts| format!("{watts:.2} W"));
                    Row::new(tr("Power"), text.unwrap_or(format::MISSING.into()))
                        .help(tr("Estimated from the energy used since the last reading"))
                } else {
                    Row::new(tr("Power"), format::watts(watts))
                };
                let own = gpu.is_some_and(|gpu| gpu.memory_used.or(gpu.memory_total).is_some());
                let shared = gpu.and_then(|gpu| gpu.memory_shared);
                let memory = if own || (shared.is_none() && !mac) {
                    let used = gpu.and_then(|gpu| gpu.memory_used);
                    Row::new(tr("VRAM"), format::bytes(used))
                } else {
                    Row::new(tr("Shared"), format::bytes(shared))
                };
                match gpu.and_then(|gpu| gpu.fan_rpm) {
                    Some(rpm) => [Row::new(tr("Fan"), format!("{rpm} RPM")), power, memory],
                    None => {
                        let name = gpu.map_or(format::MISSING.into(), |gpu| gpu.name.to_string());
                        [power, memory, Row::new("GPU", name)]
                    }
                }
            }
        }
    }

    fn windows_rows(
        &self,
        resource: Resource,
        sample: &SystemSample,
        processes: Option<&[ProcessSample]>,
    ) -> [(&'static str, String); 3] {
        match resource {
            Resource::Cpu => [
                fan_or_processes(sample, processes, false),
                if sample.cpu.power.is_some() {
                    (tr("Power"), format::watts(sample.cpu.power))
                } else {
                    let all = processes.into_iter().flatten();
                    let threads = all.filter_map(|process| process.usage.threads);
                    let threads = threads.map(u64::from).reduce(|sum, more| sum + more);
                    (tr("Threads"), count(threads))
                },
                (tr("Kernel"), format::percent(sample.cpu.kernel)),
            ],
            Resource::Memory => {
                let memory = &sample.memory;
                let share = |part: Option<u64>, whole: Option<u64>| {
                    let (part, whole) = (part?, whole.filter(|whole| *whole > 0)?);
                    Some((part as f64 / whole as f64 * 100.0) as f32)
                };
                let paging = memory.paging.map(|reads| format!("{reads:.0}/s"));
                [
                    if memory.committed.is_some() {
                        let committed = share(memory.committed, memory.commit_limit);
                        (tr("Commit"), format::percent(committed))
                    } else {
                        let swap = share(memory.swap_used, Some(memory.swap_total));
                        (tr("Swap"), format::percent(swap))
                    },
                    match (memory.standby, memory.modified) {
                        (None, _) => {
                            let available = known(memory, memory.available);
                            (tr("Available"), format::bytes(available))
                        }
                        (Some(standby), modified) => {
                            let cached = standby.saturating_add(modified.unwrap_or(0));
                            (tr("Cached"), format::bytes(Some(cached)))
                        }
                    },
                    (tr("Paging"), paging.unwrap_or(format::MISSING.into())),
                ]
            }
            Resource::Disk(_) => {
                let disk = self.disk(resource, sample);
                let queue = disk.and_then(|disk| disk.queue);
                let text = |number: Option<String>| number.unwrap_or(format::MISSING.into());
                [
                    (tr("Latency"), latency(disk, false)),
                    (tr("Queue"), text(queue.map(|queue| format!("{queue:.0}")))),
                    (
                        tr("Free"),
                        format::bytes(space(disk).map(|disk| disk.available)),
                    ),
                ]
            }
            Resource::Network => {
                let network = self.network(sample);
                let link = network.and_then(|network| network.link_bits_per_second);
                let received = network.and_then(|network| Some(network.since_start?.0));
                let name = network.map_or(format::MISSING.into(), |network| network.id.to_string());
                [
                    (tr("Session"), format::bytes(received)),
                    (tr("Link"), format::link_speed(link)),
                    (tr("Adapter"), name),
                ]
            }
            Resource::Gpu => {
                let gpu = self.gpu(sample);
                let (used, total) = (
                    gpu.and_then(|gpu| gpu.memory_used),
                    gpu.and_then(|gpu| gpu.memory_total),
                );
                let memory = (tr("VRAM"), format::part(used, total));
                let shared = gpu.and_then(|gpu| gpu.memory_shared);
                let shared = (tr("Shared"), format::bytes(shared));
                match gpu.and_then(|gpu| gpu.fan_rpm) {
                    Some(rpm) => [(tr("Fan"), format!("{rpm} RPM")), memory, shared],
                    None => {
                        let power = gpu.and_then(|gpu| gpu.power_percent);
                        [memory, shared, (tr("Power"), format::percent(power))]
                    }
                }
            }
        }
    }

    /// Everything known about a resource.
    pub fn details(&self, resource: Resource, info: &SystemInfo, sample: &SystemSample) -> Details {
        let missing = || vec![(tr("Device"), tr("Not connected").into())];
        match resource {
            Resource::Cpu => cpu_details(info, sample),
            Resource::Memory => memory_details(&sample.memory),
            Resource::Disk(_) => {
                let disk = self.disk(resource, sample);
                disk.map_or_else(missing, disk_details)
            }
            Resource::Network => {
                let network = self.network(sample);
                network.map_or_else(missing, network_details)
            }
            Resource::Gpu => {
                let missing = || vec![(tr("Adapter"), tr("No supported GPU found").into())];
                self.gpu(sample).map_or_else(missing, gpu_details)
            }
        }
    }
}

/// One of the readings below a gauge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub name: &'static str,
    pub value: String,
    /// What it means, where the name does not say it all. Empty otherwise.
    pub help: String,
}

impl Row {
    pub(crate) fn new(name: &'static str, value: String) -> Self {
        let help = String::new();
        Self { name, value, help }
    }

    fn help(mut self, help: impl Into<String>) -> Self {
        self.help = help.into();
        self
    }
}

fn count(number: Option<u64>) -> String {
    number.map_or(format::MISSING.into(), format::count)
}

fn latency(disk: Option<&DiskSample>, mac: bool) -> String {
    // The disks of a Mac answer in a fraction of a millisecond.
    let places = if mac { 2 } else { 1 };
    let response = disk.and_then(|disk| disk.response_ms);
    response.map_or(format::MISSING.into(), |ms| format!("{ms:.places$} ms"))
}

fn pressure_name(level: MemoryPressure) -> &'static str {
    match level {
        MemoryPressure::Normal => tr("Normal"),
        MemoryPressure::Warning => tr("Warning"),
        MemoryPressure::Critical => tr("Critical"),
    }
}

/// Each fan with its speed, where there are several.
fn fans(sample: &SystemSample) -> String {
    let fans = board(sample, BoardSensorKind::Fan);
    if fans.len() > 1 {
        fans.join("\n")
    } else {
        String::new()
    }
}

/// The speed of the processor's fan, or how many processes there are where that is not known.
fn fan_or_processes(
    sample: &SystemSample,
    processes: Option<&[ProcessSample]>,
    mac: bool,
) -> (&'static str, String) {
    let fans = sample.board.iter();
    let mut fans = fans
        .filter(|one| one.kind == BoardSensorKind::Fan)
        .map(|fan| fan.value);
    let speed = if mac {
        // They cool all of the Mac, and stand still while it is cool.
        fans.reduce(f32::max)
    } else {
        // A connector without a fan reads zero.
        fans.find(|speed| *speed > 0.0)
    };
    match speed {
        Some(speed) => (tr("Fan"), format!("{speed:.0} RPM")),
        None => (
            tr("Processes"),
            count(processes.map(|all| all.len() as u64)),
        ),
    }
}

/// Names with their values.
type Details = Vec<(&'static str, String)>;

fn cpu_details(info: &SystemInfo, sample: &SystemSample) -> Details {
    let number = |value: Option<usize>| value.map_or(format::MISSING.into(), |n| n.to_string());
    let mut details = vec![
        (tr("Model"), info.cpu_model.clone()),
        (tr("Cores"), number(info.physical_cores)),
        (
            tr("Logical processors"),
            info.logical_processors.to_string(),
        ),
        (tr("Clock"), format::clock(sample.cpu.clock_mhz)),
        (tr("Kernel time"), format::percent(sample.cpu.kernel)),
        (tr("Uptime"), format::uptime(sample.uptime_seconds)),
    ];
    if sample.cpu.temperature.is_some() {
        details.push((
            tr("Temperature"),
            format::temperature(sample.cpu.temperature),
        ));
    }
    if sample.cpu.power.is_some() {
        details.push((tr("Package power"), format::watts(sample.cpu.power)));
    }
    if let Some(percent) = sample.cpu.performance_limit {
        let state = if percent < 100.0 {
            tf!("Held back to {percent}%", percent = format!("{percent:.0}"))
        } else {
            tr("None").into()
        };
        details.push((tr("Performance limit"), state));
    }
    if !sample.cpu.zones.is_empty() {
        let zones = sample
            .cpu
            .zones
            .iter()
            .map(|zone| format!("{} {}", zone.name, format::temperature(Some(zone.celsius))));
        details.push((tr("System zones"), zones.collect::<Vec<_>>().join(", ")));
    }
    for (title, kind) in [
        (tr("Motherboard"), BoardSensorKind::Temperature),
        (tr("Fans"), BoardSensorKind::Fan),
        (tr("Voltages"), BoardSensorKind::Voltage),
    ] {
        let sensors = board(sample, kind);
        if !sensors.is_empty() {
            details.push((title, sensors.join(", ")));
        }
    }
    details
}

/// An amount of memory, unless none could be read. Then the total is zero.
fn known(memory: &MemorySample, bytes: u64) -> Option<u64> {
    (memory.total > 0).then_some(bytes)
}

fn memory_details(memory: &MemorySample) -> Details {
    let name = if cfg!(windows) {
        tr("Page file")
    } else {
        tr("Swap")
    };
    let swap = match memory.swap_total {
        0 => tr("Not configured").into(),
        total => format::part(memory.swap_used, Some(total)),
    };
    let mut details = vec![
        (tr("Used"), format::bytes(known(memory, memory.used))),
        (
            tr("Available"),
            format::bytes(known(memory, memory.available)),
        ),
        (tr("Total"), format::bytes(known(memory, memory.total))),
        (name, swap),
    ];
    if memory.committed.is_some() {
        let committed = format::part(memory.committed, memory.commit_limit);
        details.push((tr("Committed"), committed));
    }
    if let Some(reads) = memory.paging {
        details.push((tr("Paging reads"), format!("{reads:.0}/s")));
    }
    for (name, bytes) in [
        (tr("Standby"), memory.standby),
        (tr("Modified"), memory.modified),
        (tr("Free and zero"), memory.free),
        (tr("Compression store"), memory.compressed),
    ] {
        if bytes.is_some() {
            details.push((name, format::bytes(bytes)));
        }
    }
    details
}

/// Only one whose size is known. An incident of WinMon can have others.
fn space(disk: Option<&DiskSample>) -> Option<&DiskSample> {
    disk.filter(|disk| disk.total > 0)
}

fn disk_details(disk: &DiskSample) -> Details {
    let mut details = vec![
        (tr("Volume"), disk.name.to_string()),
        (tr("Read"), format::rate(disk.read)),
        (tr("Write"), format::rate(disk.write)),
        (
            tr("Free"),
            format::bytes(space(Some(disk)).map(|disk| disk.available)),
        ),
        (
            tr("Capacity"),
            format::bytes(space(Some(disk)).map(|disk| disk.total)),
        ),
    ];
    if let Some(response) = disk.response_ms {
        details.push((tr("Response time"), format!("{response:.1} ms")));
    }
    if disk.temperature.is_some() {
        details.push((tr("Temperature"), format::temperature(disk.temperature)));
    }
    if let Some(health) = disk.health {
        let state = if health.warning {
            tr("Reports a problem")
        } else {
            tr("Good")
        };
        details.push((tr("Health"), state.into()));
        details.push((tr("Life used"), format!("{}%", health.used_percent)));
        details.push((tr("Spare blocks"), format!("{}%", health.spare_percent)));
    }
    details
}

fn network_details(network: &NetworkSample) -> Details {
    let mut details = vec![
        (tr("Adapter"), network.id.to_string()),
        (tr("Receive"), format::rate(network.receive)),
        (tr("Send"), format::rate(network.transmit)),
        (tr("Link"), format::link_speed(network.link_bits_per_second)),
        (tr("Received"), format::bytes(Some(network.total_received))),
        (tr("Sent"), format::bytes(Some(network.total_transmitted))),
    ];
    if let Some((received, sent)) = network.since_start {
        let [received, sent] = [received, sent].map(|bytes| format::bytes(Some(bytes)));
        let name = tr("Received / sent since start");
        details.push((name, format!("{received} / {sent}")));
    }
    details
}

fn gpu_details(gpu: &GpuSample) -> Details {
    let mut details = vec![(tr("Adapter"), gpu.name.to_string())];
    if gpu.usage.is_none() {
        details.push((tr("Utilization"), tr("Not reported").into()));
    }
    if let Some(engine) = &gpu.engine {
        details.push((tr("Busiest engine"), engine.to_string()));
    }
    if let Some(mhz) = gpu.clock_mhz {
        details.push((tr("Clock"), format::gpu_clock(mhz)));
    }
    // macOS shares memory between the GPU and the system, and reports neither.
    if gpu.memory_used.is_some() || gpu.memory_total.is_some() {
        let memory = format::part(gpu.memory_used, gpu.memory_total);
        details.push((tr("Memory"), memory));
    }
    if gpu.temperature.is_some() {
        details.push((tr("Temperature"), format::temperature(gpu.temperature)));
    }
    if let Some(fan) = gpu.fan_rpm {
        details.push((tr("Fan"), format!("{fan} RPM")));
    }
    if let Some(percent) = gpu.power_percent {
        let percent = format!("{percent:.0}");
        details.push((tr("Power"), tf!("{percent}% of the limit", percent)));
    } else if gpu.power.is_some() {
        details.push((tr("Power"), format::watts(gpu.power)));
    }
    for (name, celsius) in [
        (tr("Warns from"), gpu.warning),
        (tr("Highest temperature"), gpu.maximum),
    ] {
        if celsius.is_some() {
            details.push((name, format::temperature(celsius)));
        }
    }
    details
}

impl Devices {
    /// Degrees Celsius of what a resource stands for.
    pub fn temperature(&self, resource: Resource, sample: &SystemSample) -> Option<f32> {
        match resource {
            Resource::Cpu => sample.cpu.temperature,
            Resource::Gpu => self.gpu(sample)?.temperature,
            Resource::Disk(_) => self.disk(resource, sample)?.temperature,
            Resource::Memory | Resource::Network => None,
        }
    }
}

/// The sensors of one kind on the main board, with their names.
pub fn board(sample: &SystemSample, kind: BoardSensorKind) -> Vec<String> {
    let sensors = sample.board.iter().filter(|sensor| sensor.kind == kind);
    let sensors = sensors.map(|sensor: &BoardSensor| {
        let value = match kind {
            BoardSensorKind::Temperature => format::temperature(Some(sensor.value)),
            BoardSensorKind::Fan => format!("{:.0} RPM", sensor.value),
            BoardSensorKind::Voltage => format!("{:.2} V", sensor.value),
        };
        format!("{} {value}", sensor.name)
    });
    sensors.collect()
}

fn with_temperature(text: String, celsius: Option<f32>) -> String {
    match celsius {
        // The GPU of a Mac tells neither its clock nor memory of its own.
        Some(_) if text == format::MISSING => format::temperature(celsius),
        Some(_) => format!("{text} · {}", format::temperature(celsius)),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use resourcemon_core::DiskHealth;

    use super::*;

    fn disk(id: &str, active: Option<f32>, read: Option<f64>) -> DiskSample {
        DiskSample {
            id: id.into(),
            name: id.into(),
            total: 1,
            available: 1,
            read,
            write: Some(1.0),
            active,
            response_ms: None,
            ..Default::default()
        }
    }

    fn sample(disks: Vec<DiskSample>) -> SystemSample {
        SystemSample {
            disks,
            ..Default::default()
        }
    }

    fn names(details: &[(&'static str, String)]) -> Vec<&'static str> {
        details.iter().map(|(name, _)| *name).collect()
    }

    fn value<'a>(details: &'a [(&'static str, String)], name: &str) -> &'a str {
        let found = details.iter().find(|(known, _)| *known == name);
        &found.unwrap_or_else(|| panic!("no {name}")).1
    }

    #[test]
    fn details_leave_out_what_is_not_known() {
        let sample = SystemSample {
            disks: vec![disk("C:", None, None)],
            networks: vec![NetworkSample::default()],
            gpus: vec![GpuSample::default()],
            ..Default::default()
        };
        let devices = Devices::new(&Monitoring::default(), &sample);
        let info = SystemInfo::default();
        let details = |resource| devices.details(resource, &info, &sample);
        assert_eq!(details(Resource::Cpu).len(), 6);
        let memory = details(Resource::Memory);
        assert_eq!(memory.len(), 4);
        assert_eq!(memory[3].1, "Not configured");
        assert_eq!(details(Resource::Disk(0)).len(), 5);
        assert_eq!(details(Resource::Network).len(), 6);
        assert_eq!(
            value(&details(Resource::Gpu), "Utilization"),
            "Not reported"
        );

        let nothing = SystemSample::default();
        let devices = Devices::default();
        let details = |resource| devices.details(resource, &info, &nothing);
        for resource in [Resource::Disk(0), Resource::Disk(1), Resource::Network] {
            assert_eq!(value(&details(resource), "Device"), "Not connected");
        }
        let gpu = details(Resource::Gpu);
        assert_eq!(value(&gpu, "Adapter"), "No supported GPU found");
    }

    #[test]
    fn details_tell_everything_that_is_known() {
        let mut disk = disk("C:", Some(1.0), Some(1.0));
        disk.response_ms = Some(1.25);
        disk.temperature = Some(40.0);
        disk.health = Some(DiskHealth {
            used_percent: 3,
            spare_percent: 97,
            warning: true,
        });
        let sensor = |kind, name: &str, value| BoardSensor {
            kind,
            name: name.into(),
            value,
        };
        let mut sample = SystemSample {
            disks: vec![disk],
            gpus: vec![GpuSample {
                usage: Some(1.0),
                memory_used: Some(1 << 30),
                memory_total: Some(2 << 30),
                temperature: Some(60.0),
                fan_rpm: Some(900),
                power_percent: Some(49.6),
                clock_mhz: Some(1_860.4),
                engine: Some("3D".into()),
                warning: Some(83.0),
                maximum: Some(88.0),
                ..Default::default()
            }],
            memory: MemorySample {
                swap_total: 2 << 30,
                swap_used: Some(1 << 30),
                committed: Some(1 << 30),
                commit_limit: Some(4 << 30),
                paging: Some(12.4),
                standby: Some(1),
                modified: Some(1),
                free: Some(1),
                compressed: Some(1),
                ..Default::default()
            },
            board: vec![
                sensor(BoardSensorKind::Fan, "CPU Fan", 1_240.0),
                sensor(BoardSensorKind::Voltage, "+12V", 12.096),
            ],
            ..Default::default()
        };
        sample.cpu.temperature = Some(64.0);
        sample.cpu.power = Some(88.0);
        sample.cpu.performance_limit = Some(80.0);
        sample.cpu.zones = vec![resourcemon_core::ThermalZone {
            name: "TZ0".into(),
            celsius: 30.0,
        }];
        let devices = Devices::new(&Monitoring::default(), &sample);
        let info = SystemInfo::default();

        let cpu = devices.details(Resource::Cpu, &info, &sample);
        assert_eq!(value(&cpu, "Performance limit"), "Held back to 80%");
        assert!(value(&cpu, "System zones").starts_with("TZ0 "));
        assert_eq!(value(&cpu, "Fans"), "CPU Fan 1240 RPM");
        assert_eq!(value(&cpu, "Voltages"), "+12V 12.10 V");
        assert!(names(&cpu).contains(&"Temperature") && names(&cpu).contains(&"Package power"));
        assert!(
            !names(&cpu).contains(&"Motherboard"),
            "it has no sensor for that"
        );
        sample.cpu.performance_limit = Some(100.0);
        let cpu = devices.details(Resource::Cpu, &info, &sample);
        assert_eq!(value(&cpu, "Performance limit"), "None");

        let memory = devices.details(Resource::Memory, &info, &sample);
        assert_eq!(value(&memory, "Paging reads"), "12/s");
        assert_eq!(memory.len(), 10);
        assert!(memory[3].1.contains("1.0") && memory[3].1.contains("2.0"));

        let disk = devices.details(Resource::Disk(0), &info, &sample);
        assert_eq!(value(&disk, "Health"), "Reports a problem");
        assert_eq!(value(&disk, "Life used"), "3%");
        assert_eq!(value(&disk, "Spare blocks"), "97%");
        assert!(names(&disk).contains(&"Response time"));

        assert!(
            devices
                .detail(Resource::Gpu, &sample)
                .starts_with("1860 MHz · ")
        );
        let gpu = devices.details(Resource::Gpu, &info, &sample);
        assert_eq!(value(&gpu, "Clock"), "1860 MHz");
        assert_eq!(value(&gpu, "Busiest engine"), "3D");
        assert_eq!(value(&gpu, "Fan"), "900 RPM");
        assert_eq!(value(&gpu, "Power"), "50% of the limit");
        assert_eq!(gpu.len(), 9);
        assert!(
            !names(&gpu).contains(&"Utilization"),
            "only when it is missing"
        );
    }

    #[test]
    fn disks_are_chosen_or_the_first_two() {
        let sample = sample(vec![
            disk("C:\\", Some(5.0), Some(1.0)),
            disk("D:\\", Some(6.0), Some(1.0)),
        ]);
        let mut settings = Monitoring::default();
        let names = |settings: &Monitoring| {
            let devices = Devices::new(settings, &sample);
            [Resource::Disk(0), Resource::Disk(1)].map(|disk| {
                devices
                    .shown()
                    .any(|r| r == disk)
                    .then(|| devices.name(disk))
            })
        };
        assert_eq!(
            names(&settings),
            [Some("Disk (C:)".into()), Some("Disk (D:)".into())]
        );
        settings.disk = "D:\\".into();
        assert_eq!(
            names(&settings),
            [Some("Disk (D:)".into()), Some("Disk (C:)".into())]
        );
        settings.second_disk = "D:\\".into();
        assert_eq!(names(&settings)[1], None, "one volume is not shown twice");
        settings.second_disk = NO_DISK.into();
        assert_eq!(names(&settings)[1], None);
        settings.disk = "E:\\".into();
        let devices = Devices::new(&settings, &sample);
        assert_eq!(devices.name(Resource::Disk(0)), "Disk (E:)");
        assert_eq!(devices.value(Resource::Disk(0), &sample), None);
    }

    #[test]
    fn more_disks_are_shown_only_when_they_are_chosen() {
        let ids = ["C:\\", "D:\\", "F:\\", "G:\\", "J:\\"];
        let sample = sample(ids.map(|id| disk(id, Some(5.0), Some(1.0))).into());
        let mut settings = Monitoring::default();
        let volumes = |settings: &Monitoring| Devices::new(settings, &sample).volumes();
        assert_eq!(volumes(&settings), ["C:\\", "D:\\", "", ""]);
        settings.fourth_disk = "G:\\".into();
        assert_eq!(volumes(&settings), ["C:\\", "D:\\", "", "G:\\"]);
        settings.third_disk = "D:\\".into();
        let four = ["C:\\", "F:\\", "D:\\", "G:\\"];
        assert_eq!(volumes(&settings), four, "the next one is another");
        settings.fourth_disk = "D:\\".into();
        assert_eq!(volumes(&settings)[3], "", "one volume is not shown twice");

        settings.fourth_disk = "K:\\".into();
        let devices = Devices::new(&settings, &sample);
        assert_eq!(devices.shown().count(), 8);
        assert_eq!(devices.name(Resource::Disk(3)), "Disk (K:)");
        assert_eq!(devices.value(Resource::Disk(3), &sample), None);
        assert!(!Devices::default().offers(Resource::Disk(2)));
        // An incident shows the disks that were chosen where it was saved.
        let there = Monitoring::with_volumes(&devices.volumes());
        assert_eq!(Devices::new(&there, &sample).disks, devices.disks);
        let one = Monitoring::with_volumes(&["D:\\".into(), String::new()]);
        assert_eq!(volumes(&one), ["D:\\", "", "", ""]);
        assert_eq!(
            volumes(&Monitoring::with_volumes(&[])),
            ["C:\\", "D:\\", "", ""]
        );
    }

    #[test]
    fn resources_have_their_names_in_files() {
        for resource in Resource::ALL {
            let text = serde_json::to_string(&resource).unwrap();
            assert_eq!(text, format!("\"{}\"", resource.key()));
            assert_eq!(serde_json::from_str::<Resource>(&text).unwrap(), resource);
        }
        assert!(serde_json::from_str::<Resource>("\"fifth-disk\"").is_err());
    }

    #[test]
    fn disk_images_and_boot_volumes_are_only_the_second_disk_when_chosen() {
        let read_only = |id| DiskSample {
            read_only: true,
            ..disk(id, None, None)
        };
        // The first volume stays the first one, even if it is read-only.
        let mut sample = sample(vec![read_only("/"), read_only("/Volumes/Install")]);
        let mut settings = Monitoring::default();
        let second = |settings: &Monitoring, sample: &SystemSample| {
            let devices = Devices::new(settings, sample);
            assert_eq!(devices.name(Resource::Disk(0)), "Disk (/)");
            devices.disks[1].clone()
        };
        assert_eq!(second(&settings, &sample), None);
        settings.second_disk = "/Volumes/Install".into();
        assert_eq!(
            second(&settings, &sample).as_deref(),
            Some("/Volumes/Install")
        );
        settings.second_disk.clear();
        sample.disks.push(disk("/boot/efi", None, None));
        assert_eq!(second(&settings, &sample), None);
        sample.disks.push(disk("/Volumes/Backup", None, None));
        assert_eq!(
            second(&settings, &sample).as_deref(),
            Some("/Volumes/Backup")
        );
    }

    #[test]
    fn disks_without_activity_show_their_throughput() {
        let settings = Monitoring::default();
        let known = sample(vec![disk("/", Some(5.0), Some(1.0))]);
        let devices = Devices::new(&settings, &known);
        assert!(devices.unit(Resource::Disk(0)) == Unit::Percent);
        assert_eq!(devices.value(Resource::Disk(0), &known), Some(5.0));

        let unknown = sample(vec![disk("/", None, Some(1.0))]);
        let devices = Devices::new(&settings, &unknown);
        assert!(devices.unit(Resource::Disk(0)) == Unit::Rate);
        assert_eq!(devices.value(Resource::Disk(0), &unknown), Some(2.0));
    }

    #[test]
    fn the_main_board_shows_only_what_it_has() {
        let sensor = |kind, name: &str, value| BoardSensor {
            kind,
            name: name.into(),
            value,
        };
        let mut sample = sample(Vec::new());
        let titles = |sample: &SystemSample| {
            let devices = Devices::new(&Monitoring::default(), sample);
            let details = devices.details(Resource::Cpu, &SystemInfo::default(), sample);
            let last = details.into_iter().skip(6);
            last.map(|(title, text)| format!("{title}: {text}"))
                .collect::<Vec<_>>()
        };
        assert!(titles(&sample).is_empty());
        sample.board = vec![
            sensor(BoardSensorKind::Fan, "CPU Fan", 1_240.4),
            sensor(BoardSensorKind::Voltage, "+12V", 12.096),
            sensor(BoardSensorKind::Fan, "Pump Fan", 0.0),
        ];
        assert_eq!(
            titles(&sample),
            [
                "Fans: CPU Fan 1240 RPM, Pump Fan 0 RPM",
                "Voltages: +12V 12.10 V"
            ]
        );
    }

    #[test]
    fn linux_has_the_rows_of_lnxmon() {
        let mut one = disk("/", Some(1.0), Some(2e6));
        one.write = Some(0.0);
        one.response_ms = Some(0.5);
        one.available = 3 << 30;
        let mut sample = sample(vec![one]);
        sample.cpu.user = Some(12.5);
        sample.cpu.kernel = Some(3.5);
        sample.memory.pressure = Some(1.5);
        sample.memory.compressed = Some(1 << 30);
        sample.memory.cached = Some(6 << 30);
        sample.networks = vec![NetworkSample {
            id: "enp5s0".into(),
            since_start: Some((1 << 20, 5)),
            link_bits_per_second: Some(1_000_000_000),
            ..Default::default()
        }];
        sample.gpus = vec![GpuSample {
            name: "Radeon".into(),
            memory_shared: Some(1 << 30),
            power: Some(13.0),
            ..Default::default()
        }];
        let rows = |sample: &SystemSample, resource| {
            let devices = Devices::new(&Monitoring::default(), sample);
            let rows = devices.unix_rows(resource, sample, Some(&[]), false);
            rows.map(|row| format!("{}: {}", row.name, row.value))
        };
        for (resource, expected) in [
            (
                Resource::Cpu,
                ["Processes: 0", "User: 12.5%", "System: 3.5%"],
            ),
            (
                Resource::Memory,
                ["Pressure: 1.5%", "Compressed: 1.0 GiB", "Cached: 6.0 GiB"],
            ),
            (
                Resource::Disk(0),
                ["I/O: 2.0 MB/s", "Latency: 0.5 ms", "Free: 3.0 GiB"],
            ),
            (
                Resource::Network,
                ["Session: 1.0 MiB", "Link: 1.0 Gbps", "Interface: enp5s0"],
            ),
            (
                Resource::Gpu,
                ["Power: 13 W", "Shared: 1.0 GiB", "GPU: Radeon"],
            ),
        ] {
            assert_eq!(rows(&sample, resource), expected);
        }

        // A card with a fan and memory of its own.
        sample.gpus[0].fan_rpm = Some(900);
        sample.gpus[0].memory_used = Some(2 << 30);
        let gpu = ["Fan: 900 RPM", "Power: 13 W", "VRAM: 2.0 GiB"];
        assert_eq!(rows(&sample, Resource::Gpu), gpu);
        sample.board = vec![BoardSensor {
            kind: BoardSensorKind::Fan,
            name: "CPU Fan".into(),
            value: 1_240.0,
        }];
        assert_eq!(rows(&sample, Resource::Cpu)[0], "Fan: 1240 RPM");

        for resource in Resource::ALL {
            let nothing = SystemSample::default();
            for mac in [false, true] {
                for row in Devices::default().unix_rows(resource, &nothing, None, mac) {
                    assert_eq!(row.value, format::MISSING, "{}", row.name);
                }
            }
            for (name, value) in Devices::default().windows_rows(resource, &nothing, None) {
                assert_eq!(value, format::MISSING, "{name}");
            }
        }
    }

    #[test]
    fn memory_that_was_not_read_is_not_zero() {
        let nothing = SystemSample::default();
        let detail = Devices::default().detail(Resource::Memory, &nothing);
        assert_eq!(detail, format::MISSING);
        for (name, value) in &memory_details(&nothing.memory)[..3] {
            assert_eq!(value, format::MISSING, "{name}");
        }
    }

    #[test]
    fn a_temperature_stands_alone_without_another_reading() {
        let mut sample = sample(Vec::new());
        sample.gpus = vec![GpuSample {
            temperature: Some(36.0),
            ..Default::default()
        }];
        sample.cpu.temperature = Some(38.0);
        sample.cpu.clock_mhz = None;
        let devices = Devices::new(&Monitoring::default(), &sample);
        assert_eq!(devices.detail(Resource::Gpu, &sample), "36 °C");
        assert_eq!(devices.detail(Resource::Cpu, &sample), "38 °C");
        sample.gpus[0].temperature = None;
        assert_eq!(devices.detail(Resource::Gpu, &sample), format::MISSING);
    }

    #[test]
    fn a_mac_has_the_rows_of_macmon() {
        let mut sample = sample(Vec::new());
        sample.memory.pressure_level = Some(MemoryPressure::Warning);
        sample.memory.compressed = Some(1 << 30);
        sample.memory.cached = Some(2 << 30);
        sample.gpus = vec![GpuSample {
            name: "Apple M2 Pro".into(),
            memory_shared: Some(1 << 30),
            power: Some(0.061),
            ..Default::default()
        }];
        let rows = |sample: &SystemSample, resource| {
            let devices = Devices::new(&Monitoring::default(), sample);
            let rows = devices.unix_rows(resource, sample, Some(&[]), true);
            rows.map(|row| format!("{}: {}", row.name, row.value))
        };
        let memory = [
            "Pressure: Warning",
            "Compressed: 1.0 GiB",
            "Cached: 2.0 GiB",
        ];
        assert_eq!(rows(&sample, Resource::Memory), memory);
        let gpu = ["Power: 0.06 W", "Shared: 1.0 GiB", "GPU: Apple M2 Pro"];
        assert_eq!(rows(&sample, Resource::Gpu), gpu);
        assert_eq!(
            rows(&sample, Resource::Cpu)[0],
            "Processes: 0",
            "without a fan"
        );
        let fan = |name: &str, value| BoardSensor {
            kind: BoardSensorKind::Fan,
            name: name.into(),
            value,
        };
        sample.board = vec![fan("Fan 1", 0.0), fan("Fan 2", 0.0)];
        assert_eq!(rows(&sample, Resource::Cpu)[0], "Fan: 0 RPM", "they rest");
        sample.board[1].value = 2_200.0;
        assert_eq!(rows(&sample, Resource::Cpu)[0], "Fan: 2200 RPM");
        assert_eq!(fans(&sample), "Fan 1 0 RPM\nFan 2 2200 RPM");
    }
}
