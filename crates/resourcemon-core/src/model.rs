//! Shared metric models.
//!
//! `None` always means "not available", never zero. Percentages are 0 to 100 and rates are bytes per second.

use std::{path::Path, sync::Arc, time::SystemTime};

use serde::{Deserialize, Serialize};

use crate::Apps;

/// Everything read in one pass.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub info: Arc<SystemInfo>,
    pub system: SystemSample,
    /// `None` when the process list could not be read in this pass.
    pub processes: Option<Vec<ProcessSample>>,
}

/// Facts that do not change while the application runs.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SystemInfo {
    pub os: String,
    pub architecture: String,
    pub cpu_model: String,
    pub physical_cores: Option<usize>,
    pub logical_processors: usize,
    pub base_frequency_mhz: Option<u64>,
}

/// Machine-wide readings. History keeps these, so of processes they hold only the busiest programs.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SystemSample {
    /// Monotonic seconds since collection started.
    pub elapsed: f64,
    /// When this was read, for showing. The clock can be set back, so nothing is computed from it.
    pub time: Option<SystemTime>,
    pub uptime_seconds: Option<u64>,
    pub cpu: CpuSample,
    pub memory: MemorySample,
    pub disks: Vec<DiskSample>,
    pub networks: Vec<NetworkSample>,
    /// Empty when no GPU was found on this platform.
    pub gpus: Vec<GpuSample>,
    pub apps: Apps,
    /// What the main board's monitoring chip measures. Empty when it cannot be read.
    pub board: Vec<BoardSensor>,
    /// What a chosen address answered since the last sample.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub probe: Option<crate::ProbeReading>,
    /// Processes that started and ended since the sample before. `None` if that is not known, as in recordings of
    /// versions up to 8.3.0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changes: Option<crate::Changes>,
    /// For how many seconds the readings stood still before this one, though the computer was awake. `None` if they came
    /// in time, or if that is not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stalled: Option<f32>,
    /// Programs with a window that did not answer. `None` if that is not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hung: Option<Box<[Arc<str>]>>,
}

/// Programs that do not answer, named for each sample.
const MAX_HUNG: usize = 8;

/// The programs with a window that does not answer, in the order of their names.
pub fn hung(processes: &[ProcessSample]) -> Option<Box<[Arc<str>]>> {
    let known = processes.iter().any(|process| process.hung.is_some());
    let hung = processes.iter().filter(|one| one.hung == Some(true));
    let mut names: Vec<Arc<str>> = hung.map(|process| process.name.clone()).collect();
    names.sort_unstable();
    names.dedup();
    names.truncate(MAX_HUNG);
    known.then(|| names.into())
}

/// One fan, temperature or voltage, under the name that the board's maker gives it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BoardSensor {
    pub kind: BoardSensorKind,
    pub name: Arc<str>,
    /// Degrees Celsius, turns per minute or volts.
    pub value: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoardSensorKind {
    #[default]
    Temperature,
    Fan,
    Voltage,
}

impl BoardSensorKind {
    pub const ALL: [Self; 3] = [Self::Temperature, Self::Fan, Self::Voltage];

    /// Whether a sensor of this kind can say `value`.
    pub fn allows(self, value: f32) -> bool {
        match self {
            Self::Temperature => 0.0 < value && value < 150.0,
            Self::Fan => (0.0..=30_000.0).contains(&value),
            Self::Voltage => (0.0..=30.0).contains(&value),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CpuSample {
    /// Share of the whole machine's capacity.
    pub total: Option<f32>,
    /// The part of `total` spent in the operating system itself.
    pub kernel: Option<f32>,
    /// The part of `total` spent in programs. Windows does not tell.
    pub user: Option<f32>,
    /// One entry per logical processor, or empty when unavailable.
    pub logical: Vec<f32>,
    /// The effective speed, which rises above the rated one while boosting.
    pub clock_mhz: Option<f64>,
    /// Degrees Celsius, as the other temperatures.
    pub temperature: Option<f32>,
    /// Watts that the whole package draws.
    pub power: Option<f32>,
    /// How fast it may run now, in percent. Less than 100 while power, heat or the firmware hold it back.
    pub performance_limit: Option<f32>,
    /// Places in the computer that its firmware watches. They are not the processor itself.
    pub zones: Vec<ThermalZone>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThermalZone {
    pub name: Arc<str>,
    pub celsius: f32,
}

impl CpuSample {
    /// Whether something holds the processor back.
    pub fn is_limited(&self) -> Option<bool> {
        self.performance_limit.map(|percent| percent < 100.0)
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MemorySample {
    pub total: u64,
    pub available: u64,
    pub used: u64,
    /// Zero when no swap or page file is configured.
    pub swap_total: u64,
    pub swap_used: Option<u64>,
    /// Memory promised to programs, whether used or not, and the most that can be.
    pub committed: Option<u64>,
    pub commit_limit: Option<u64>,
    /// How often in a second the disk was read because memory that a program needed was not in place.
    pub paging: Option<f64>,
    /// Memory in reserve: files kept at hand, changed pages that must be written first, and what holds nothing.
    pub standby: Option<u64>,
    pub modified: Option<u64>,
    pub free: Option<u64>,
    /// The memory that holds compressed pages, not their size before.
    pub compressed: Option<u64>,
    /// Files that Linux and macOS keep at hand. Windows counts them as `standby` and `modified`.
    pub cached: Option<u64>,
    /// The share of the last ten seconds in which something waited for memory. Only Linux tells.
    pub pressure: Option<f32>,
    /// How macOS itself rates that.
    pub pressure_level: Option<MemoryPressure>,
}

/// How much macOS has to do to find memory for programs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryPressure {
    Normal,
    Warning,
    Critical,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DiskSample {
    /// Mount point; unique within a sample.
    pub id: Arc<str>,
    /// Display name, including the mount point.
    pub name: Arc<str>,
    pub total: u64,
    pub available: u64,
    /// Nothing can be written to it, as to most disk images.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
    pub read: Option<f64>,
    pub write: Option<f64>,
    /// Share of the time the device was busy.
    pub active: Option<f32>,
    /// The average time one request took.
    pub response_ms: Option<f64>,
    /// How many requests were waiting or being served at that moment.
    pub queue: Option<f64>,
    pub temperature: Option<f32>,
    pub health: Option<DiskHealth>,
    /// The programs that used it most, the busiest first. `None` when that is not known, and empty when nobody did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub users: Option<Box<[DiskUser]>>,
}

/// What one program reads from and writes to a disk, in bytes per second. Unlike its I/O, this is only what reached the disk.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiskUser {
    pub name: Arc<str>,
    pub read: f32,
    pub write: f32,
}

impl DiskUser {
    /// How many programs a sample keeps for a disk.
    const KEPT: usize = 5;

    /// Adds up the processes of each program.
    pub fn busiest(users: impl Iterator<Item = Self>) -> Box<[Self]> {
        let mut programs: Vec<Self> = Vec::new();
        for user in users {
            match programs.iter_mut().find(|known| known.name == user.name) {
                Some(known) => {
                    known.read += user.read;
                    known.write += user.write;
                }
                None => programs.push(user),
            }
        }
        Self::sort(&mut programs);
        programs.truncate(Self::KEPT);
        programs.into()
    }

    pub(crate) fn sort(users: &mut [Self]) {
        users.sort_by(|a, b| (b.read + b.write).total_cmp(&(a.read + a.write)));
    }
}

/// What an NVMe drive says about itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiskHealth {
    /// How much of its expected life is used. Can pass 100.
    pub used_percent: u8,
    pub spare_percent: u8,
    /// Whether it reports a problem, such as too few spare blocks.
    pub warning: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkSample {
    /// Interface name; unique within a sample.
    pub id: Arc<str>,
    pub receive: Option<f64>,
    pub transmit: Option<f64>,
    /// Since the adapter started.
    pub total_received: u64,
    pub total_transmitted: u64,
    /// Received and sent since the program that took the sample first saw the adapter.
    pub since_start: Option<(u64, u64)>,
    pub link_bits_per_second: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GpuSample {
    /// Stable adapter identity; two adapters can share a name.
    pub id: Arc<str>,
    pub name: Arc<str>,
    pub usage: Option<f32>,
    /// What the engine with that usage does, in the words of the system, such as "3D" or "VideoDecode".
    pub engine: Option<Arc<str>>,
    pub memory_used: Option<u64>,
    pub memory_total: Option<u64>,
    /// Memory of the computer that the GPU uses besides its own.
    pub memory_shared: Option<u64>,
    pub temperature: Option<f32>,
    /// `None` without a fan of its own.
    pub fan_rpm: Option<u32>,
    /// What the card draws, in percent of the most that it may. That can be exceeded for a moment.
    pub power_percent: Option<f32>,
    /// The same in watts, where the driver tells that.
    pub power: Option<f32>,
    /// How fast its 3D engine runs.
    pub clock_mhz: Option<f64>,
    /// The temperature from which the driver warns, and the highest one.
    pub warning: Option<f32>,
    pub maximum: Option<f32>,
}

/// Identifies one process lifetime. The start token stops a reused PID inheriting an earlier process's state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProcessKey {
    pub pid: u32,
    /// Opaque; units depend on the platform.
    pub started: u64,
}

#[derive(Debug, Clone, Default)]
pub struct ProcessSample {
    pub key: ProcessKey,
    /// The process that started this one. It may have ended, and its ID may have been used again since.
    pub parent: Option<u32>,
    pub name: Arc<str>,
    /// `None` until it is read, or when the system does not tell.
    pub program: Option<Arc<Program>>,
    /// Whether it has a window that the user can see.
    pub windowed: Option<bool>,
    /// Whether one of its windows has stopped answering.
    pub hung: Option<bool>,
    /// Memory that belongs to it alone and that it asked for, whether that is in use now or not.
    pub private: Option<u64>,
    pub usage: Usage,
}

impl ProcessSample {
    /// The name that people know, such as "Google Chrome" for `chrome.exe`.
    pub fn title(&self) -> &str {
        let title = self
            .program
            .as_ref()
            .and_then(|program| program.title.as_deref());
        title.unwrap_or(&self.name)
    }
}

/// The file that a process runs. Kept in memory only, because its path can contain a user name.
#[derive(Debug, Default)]
pub struct Program {
    pub path: Arc<str>,
    pub title: Option<String>,
    pub publisher: Option<String>,
    pub version: Option<String>,
    /// That of the file, which can differ from the version of the product.
    pub file_version: Option<String>,
    pub icon: Option<Icon>,
}

/// Who vouches for a program's file. A valid signature does not say that a program is harmless, and a missing one does not
/// say that it is harmful.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signature {
    /// Signed by someone whom the system trusts, with the name in their certificate, and not changed since.
    Valid(Option<String>),
    Missing,
    /// The file was changed, or the system does not trust who signed it.
    Invalid,
    Unknown,
}

#[derive(Debug)]
pub struct Icon {
    /// Its width and height.
    pub size: usize,
    /// Rows from the top, with transparency that is not multiplied into the colors.
    pub rgba: Box<[u8]>,
}

/// What a process, or several together, use.
#[derive(Debug, Clone, Default)]
pub struct Usage {
    /// Share of the whole machine's capacity, so all processes add up to at most 100.
    pub cpu: Option<f32>,
    /// Its busiest GPU engine.
    pub gpu: Option<f32>,
    /// What that engine does, as in [`GpuSample::engine`].
    pub gpu_engine: Option<Arc<str>>,
    /// Resident memory, including shared pages.
    pub memory: Option<u64>,
    pub gpu_memory: Option<u64>,
    /// Bytes per second from and to files, networks and devices.
    pub read: Option<f64>,
    pub write: Option<f64>,
    /// Bytes per second from and to networks. Only the background service can tell.
    pub received: Option<f64>,
    pub sent: Option<f64>,
    pub threads: Option<u32>,
    pub handles: Option<u32>,
}

impl Usage {
    pub fn io(&self) -> Option<f64> {
        sum([self.read, self.write])
    }

    pub fn network(&self) -> Option<f64> {
        sum([self.received, self.sent])
    }
}

impl MemorySample {
    pub fn used_percent(&self) -> Option<f32> {
        percent(self.used, self.total)
    }

    pub fn committed_percent(&self) -> Option<f32> {
        percent(self.committed?, self.commit_limit?)
    }
}

impl DiskSample {
    pub fn used_percent(&self) -> Option<f32> {
        percent(self.total.saturating_sub(self.available), self.total)
    }

    /// Whether it only starts Linux. Such a volume is small, and full enough to look like a problem.
    pub fn starts_system(&self) -> bool {
        let place = Path::new(&*self.id);
        place.starts_with("/boot") || place.starts_with("/efi")
    }

    pub fn free_gib(&self) -> Option<f64> {
        (self.total > 0).then(|| self.available as f64 / f64::from(1 << 30))
    }

    pub fn throughput(&self) -> Option<f64> {
        sum([self.read, self.write])
    }
}

impl NetworkSample {
    pub fn throughput(&self) -> Option<f64> {
        sum([self.receive, self.transmit])
    }
}

impl GpuSample {
    /// Whether it is as hot as the driver warns of. Some drivers only name the highest temperature.
    pub fn is_hot(&self) -> Option<bool> {
        Some(self.temperature? >= self.warning.or(self.maximum)?)
    }

    pub fn memory_percent(&self) -> Option<f32> {
        percent(self.memory_used?, self.memory_total?)
    }
}

impl SystemSample {
    /// The interface carrying the most traffic.
    ///
    /// Interfaces must not be added up: virtual switches, bridges and VPNs repeat the traffic of the adapter below.
    /// Such copies are read moments apart, so a small lead does not displace an earlier interface.
    pub fn busiest_network(&self) -> Option<&NetworkSample> {
        first_max(&self.networks, 1.1, |network| network.throughput())
    }

    /// The adapter with the highest load, or the first one when no load is reported.
    pub fn busiest_gpu(&self) -> Option<&GpuSample> {
        first_max(&self.gpus, 1.0, |gpu| gpu.usage.map(f64::from))
    }
}

/// The item with the highest value, or the first item when no value is available.
/// An item only displaces an earlier one when it is more than `lead` times as high.
fn first_max<T>(items: &[T], lead: f64, value: impl Fn(&T) -> Option<f64>) -> Option<&T> {
    let mut best = items.first()?;
    for item in &items[1..] {
        if value(item) > value(best).map(|best| best * lead) {
            best = item;
        }
    }
    Some(best)
}

fn percent(used: u64, total: u64) -> Option<f32> {
    (total > 0).then(|| (100.0 * used as f64 / total as f64).clamp(0.0, 100.0) as f32)
}

/// Adds the available values. `None` only when nothing is available.
pub(crate) fn sum(values: impl IntoIterator<Item = Option<f64>>) -> Option<f64> {
    values.into_iter().flatten().reduce(|a, b| a + b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gpu(id: &str, usage: Option<f32>) -> GpuSample {
        GpuSample {
            id: id.into(),
            name: id.into(),
            usage,
            memory_used: None,
            memory_total: None,
            ..Default::default()
        }
    }

    #[test]
    fn a_card_is_hot_from_the_temperature_that_its_driver_names() {
        let mut card = gpu("0", None);
        card.temperature = Some(85.0);
        assert_eq!(card.is_hot(), None, "nothing is named");
        card.maximum = Some(88.0);
        assert_eq!(card.is_hot(), Some(false));
        card.warning = Some(83.0);
        assert_eq!(card.is_hot(), Some(true));
        card.temperature = None;
        assert_eq!(card.is_hot(), None);
        let limited = |performance_limit| CpuSample {
            performance_limit,
            ..Default::default()
        };
        assert_eq!(limited(None).is_limited(), None);
        assert_eq!(limited(Some(100.0)).is_limited(), Some(false));
        assert_eq!(limited(Some(99.0)).is_limited(), Some(true));
    }

    #[test]
    fn percentages_need_a_total() {
        let memory = MemorySample {
            total: 200,
            used: 50,
            ..Default::default()
        };
        assert_eq!(memory.used_percent(), Some(25.0));
        assert_eq!(MemorySample::default().used_percent(), None);
    }

    #[test]
    fn percentages_stay_in_range() {
        assert_eq!(percent(300, 200), Some(100.0));
        assert_eq!(percent(u64::MAX, u64::MAX), Some(100.0));
    }

    #[test]
    fn sums_skip_missing_values_but_do_not_invent_zero() {
        assert_eq!(sum([Some(1.0), None, Some(2.0)]), Some(3.0));
        assert_eq!(sum([None, None]), None);
    }

    #[test]
    fn mirrored_interfaces_are_not_added_together() {
        let network = |id: &str, rate| NetworkSample {
            id: id.into(),
            receive: rate,
            transmit: Some(1.0),
            total_received: 0,
            total_transmitted: 0,
            since_start: None,
            link_bits_per_second: None,
        };
        let sample = SystemSample {
            networks: vec![
                network("idle", Some(0.0)),
                network("Ethernet", Some(500.0)),
                network("vEthernet", Some(520.0)),
            ],
            ..Default::default()
        };
        let busiest = sample.busiest_network().unwrap();
        assert_eq!(
            (&*busiest.id, busiest.throughput()),
            ("Ethernet", Some(501.0))
        );
    }

    #[test]
    fn busiest_gpu_prefers_reported_load_then_order() {
        let mut sample = SystemSample::default();
        assert!(sample.busiest_gpu().is_none());
        sample.gpus = vec![gpu("a", None), gpu("b", None)];
        assert_eq!(&*sample.busiest_gpu().unwrap().id, "a");
        sample.gpus = vec![gpu("a", None), gpu("b", Some(0.0)), gpu("c", Some(0.0))];
        assert_eq!(&*sample.busiest_gpu().unwrap().id, "b");
        sample.gpus.push(gpu("d", Some(9.0)));
        assert_eq!(&*sample.busiest_gpu().unwrap().id, "d");
    }
}
