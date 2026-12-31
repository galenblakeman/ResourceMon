//! Reads this machine without administrator rights.
//!
//! `sysinfo` supplies what it measures correctly everywhere. The `platform` module supplies processes, GPUs,
//! network interfaces and page-file use, which need native calls on Windows; see `docs/adr/0003-native-windows-collectors.md`.

use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use resourcemon_core::{
    Apps, BoardSensor, Collector, Connections, CpuSample, DiskHealth, DiskSample, DiskUser, Events,
    GpuSample, Hardware, MemoryPressure, MemorySample, NetworkSample, ProbeOutcome, ProcessKey,
    ProcessSample, RateTable, Running, Service, Signature, Snapshot, Startup, SystemInfo,
    SystemSample, ThermalZone,
};
use sysinfo::{
    CpuRefreshKind, DiskRefreshKind, Disks, Pid, ProcessRefreshKind, ProcessesToUpdate, System,
    UpdateKind, Users,
};

pub mod agents;
#[cfg(target_os = "linux")]
mod autostart;
#[cfg(not(windows))]
mod linux;
#[cfg(target_os = "linux")]
mod linux_processes;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
mod macos_readings;
mod run;
#[cfg(any(target_os = "linux", test))]
mod sockets;
#[cfg(target_os = "linux")]
mod systemd;

#[cfg(windows)]
#[path = "windows/mod.rs"]
mod platform;
#[cfg(not(windows))]
#[path = "unix.rs"]
mod platform;

/// Ends all of these processes, or none if one of them must not be ended. A process that ended by itself is skipped,
/// unless all did.
///
/// Returns the first one that could not be ended, and why. If the system refuses only when it is told to end one, the
/// others are ended.
pub fn end_processes(keys: &[ProcessKey]) -> Result<(), (ProcessKey, &'static str)> {
    let mut targets = Vec::new();
    for key in keys {
        if key.pid == std::process::id() {
            return Err((*key, "it is ResourceMon itself"));
        }
        match platform::Target::open(*key) {
            Ok(target) => targets.push((*key, target)),
            Err(ENDED) => {}
            Err(reason) => return Err((*key, reason)),
        }
    }
    if let (true, Some(key)) = (targets.is_empty(), keys.first()) {
        return Err((*key, ENDED));
    }
    let mut all = Ok(());
    for (key, target) in targets {
        // `and` ends this one too after a failure, and keeps the first.
        all = all.and(target.end().map_err(|reason| (key, reason)));
    }
    all
}

/// How much a process is preferred to others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    Low,
    BelowNormal,
    Normal,
    AboveNormal,
}

/// How a process is told to run. `None` means that the system does not tell, or that it is something else.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Control {
    pub priority: Option<Priority>,
    /// Whether it runs slowly on purpose, to save power.
    pub efficiency: Option<bool>,
    /// The logical processors that it may use, and those that there are, a bit for each.
    pub processors: Option<(u64, u64)>,
}

/// What to change about a process, until it ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Suspend,
    Resume,
    Priority(Priority),
    Efficiency(bool),
    /// A bit for each logical processor.
    Processors(u64),
}

/// How a process runs now.
pub fn control(key: ProcessKey) -> Result<Control, &'static str> {
    platform::control::control(key)
}

/// Changes how a process runs. Refuses this one, and those that the system depends on.
pub fn change(key: ProcessKey, change: Change) -> Result<(), &'static str> {
    if key.pid == std::process::id() {
        return Err("it is ResourceMon itself");
    }
    platform::control::change(key, change)
}

/// Writes what a process has in memory to a file. That can contain anything that it works with, such as passwords.
/// `whole` writes all of it, and otherwise little more than what its threads do.
pub fn dump(key: ProcessKey, file: &std::fs::File, whole: bool) -> Result<(), String> {
    if key.pid == std::process::id() {
        return Err("it is ResourceMon itself".into());
    }
    platform::control::dump(key, file, whole)
}

/// When a process started.
pub fn started(key: ProcessKey) -> Option<SystemTime> {
    let since = if cfg!(windows) {
        // Units of 100 nanoseconds since 1601.
        Duration::from_secs(key.started / 10_000_000)
            .checked_sub(Duration::from_secs(11_644_473_600))?
    } else {
        Duration::from_secs(key.started)
    };
    (key.started > 0).then(|| SystemTime::UNIX_EPOCH.checked_add(since))?
}

/// The network connections of all processes. Takes some milliseconds, so it is read only while someone looks.
/// `None` on systems where this program cannot read them.
pub fn connections() -> Option<Connections> {
    #[cfg(windows)]
    return Some(platform::connections::read());
    #[cfg(target_os = "linux")]
    return platform::connections();
    #[cfg(target_os = "macos")]
    return macos::connections();
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    None
}

/// All services of Windows or systemd, or the jobs of launchd on macOS. Takes some milliseconds, and on Linux a second at
/// first. `None` if the system does not tell.
pub fn services() -> Option<Vec<Service>> {
    #[cfg(windows)]
    return platform::services::read();
    #[cfg(target_os = "linux")]
    return systemd::read();
    #[cfg(target_os = "macos")]
    return macos::jobs();
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    None
}

/// What to do with a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceAction {
    Start,
    Stop,
    Restart,
}

/// Starts or stops a service, and waits for it: up to a minute on Windows, and three on Linux, where that includes the
/// question for a password. The system asks the user for permission if it needs that.
/// `host` is the process that runs the service now, so that nothing else is stopped if that changed. The program that
/// calls this must call [`service_helper`] first when it starts.
pub fn change_service(
    name: &str,
    action: ServiceAction,
    host: Option<ProcessKey>,
) -> Result<(), String> {
    #[cfg(windows)]
    return platform::service_control::ask(name, action, host);
    #[cfg(target_os = "linux")]
    return systemd::change(name, action, host);
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (name, action, host);
        Err("ResourceMon can do this only on Windows and Linux".into())
    }
}

/// Does the work of [`change_service`] if this program was started for that, and returns its exit code.
pub fn service_helper() -> Option<i32> {
    #[cfg(windows)]
    return platform::service_control::helper(std::env::args().skip(1));
    #[cfg(not(windows))]
    None
}

/// The service that some readings and the recording while the app is closed need.
#[cfg(windows)]
pub mod background {
    pub use super::platform::background::{
        Board, Live, NAME, Options, Processor, Publisher, Requests, Stop, Traffic, clock,
        install::{Change, State, ask, beside, change, history, is_user, options, state},
        read, run,
    };
}

/// Why it is not known what programs send and receive, for when it is not.
pub fn no_traffic() -> &'static str {
    #[cfg(windows)]
    {
        use background::{State, options, read, state};
        match state() {
            Some(State::Missing) => {
                "The traffic of programs is not counted, because the background service of ResourceMon is not \
                installed. The user can install it in the preferences of the app, or with `resourcemon background install`."
            }
            Some(State::Stopped) => {
                "The traffic of programs is not counted, because the background service of ResourceMon is stopped."
            }
            _ => match read() {
                Some(live) if live.traffic.is_some() => {
                    "The first counts of traffic are still missing. Ask again in five seconds."
                }
                Some(_) if options().is_some_and(|options| !options.network) => {
                    "The traffic of programs is not counted, because that is turned off for the background service \
                    of ResourceMon. The user can turn it on in the preferences of the app."
                }
                Some(_) => {
                    "The background service of ResourceMon cannot count the traffic of programs."
                }
                None => "The background service of ResourceMon does not answer this user.",
            },
        }
    }
    #[cfg(not(windows))]
    "ResourceMon can count the traffic of programs only on Windows."
}

/// What starts when someone signs in. Reads files, so it can take a second.
pub fn startup() -> Option<Startup> {
    #[cfg(windows)]
    return Some(platform::startup::read());
    #[cfg(target_os = "linux")]
    return Some(autostart::read());
    #[cfg(target_os = "macos")]
    return Some(macos::startup());
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    None
}

/// Crashes, shutdowns and errors that the system wrote down, from some time ago until some time ago. Takes up to some
/// seconds. `None` on systems other than Windows.
pub fn events(since: Duration, until: Duration) -> Option<Events> {
    #[cfg(windows)]
    return Some(platform::events::read(since, until));
    #[cfg(not(windows))]
    {
        let _ = (since, until);
        None
    }
}

/// What the computer is built from. Takes about a second. Nothing is known on systems other than Windows.
pub fn hardware() -> Hardware {
    #[cfg(windows)]
    return platform::hardware::read();
    #[cfg(not(windows))]
    Hardware::default()
}

/// Asks an address for one echo, and waits up to a second for it. A name is looked up first, which can take longer. Other
/// systems than Windows do not allow it everywhere.
pub fn probe(target: &str) -> ProbeOutcome {
    #[cfg(windows)]
    return platform::probe::ask(target);
    #[cfg(not(windows))]
    {
        let _ = target;
        ProbeOutcome::Unavailable
    }
}

/// Who signed the program that a process runs. Reads the whole file, so it takes a moment. Not known on systems other
/// than Windows.
pub fn signature(key: ProcessKey) -> Signature {
    #[cfg(windows)]
    return platform::programs::file(key)
        .map_or(Signature::Unknown, |path| platform::signature::read(&path));
    #[cfg(not(windows))]
    {
        let _ = key;
        Signature::Unknown
    }
}

/// What is private about a process. Only read when the user asks for it, and never saved, logged or passed on; see
/// `docs/adr/0006-command-lines-and-users.md`. `None` if the system does not tell.
#[derive(Clone, Default)]
pub struct Identity {
    pub command_line: Option<String>,
    pub user: Option<String>,
    /// The session of Windows that it runs in.
    pub session: Option<u32>,
    /// Whether it has the rights of an administrator. Only known on Windows.
    pub elevated: Option<bool>,
}

/// Takes a moment, so it must not run where the window is drawn.
pub fn identity(key: ProcessKey) -> Identity {
    let Ok(mut system) = System::new() else {
        return Identity::default();
    };
    let pid = Pid::from_u32(key.pid);
    let wanted = ProcessRefreshKind::nothing()
        .with_cmd(UpdateKind::Always)
        .with_user(UpdateKind::Always);
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, wanted);
    let Some(process) = system.process(pid) else {
        return Identity::default();
    };
    // The ID can belong to another process by now.
    #[cfg(windows)]
    let since = process.start_time();
    #[cfg(not(windows))]
    let since = platform::started(process).unwrap_or(0);
    let since = SystemTime::UNIX_EPOCH + Duration::from_secs(since);
    let same = started(key).is_some_and(|known| {
        let apart = known
            .duration_since(since)
            .unwrap_or_else(|error| error.duration());
        apart < Duration::from_secs(2)
    });
    if !same {
        return Identity::default();
    }
    let parts = process.cmd().iter().map(|part| {
        let part = part.to_string_lossy();
        if part.is_empty() || part.contains(char::is_whitespace) {
            format!("\"{part}\"")
        } else {
            part.into_owned()
        }
    });
    let command_line = parts.collect::<Vec<_>>().join(" ");
    #[cfg(windows)]
    let (session, elevated) = platform::programs::rights(key);
    #[cfg(not(windows))]
    let (session, elevated) = (None, None);
    let users = Users::new_with_refreshed_list().ok();
    let user = users.as_ref().zip(process.user_id());
    let user = user.and_then(|(users, id)| users.get_user_by_id(id));
    Identity {
        command_line: (!command_line.is_empty()).then_some(command_line),
        user: user.map(|user| user.name().to_owned()),
        session,
        elevated,
    }
}

pub const ENDED: &str = "it has already ended";

/// Volumes come and go and fill up slowly, so their list and capacity are read less often than their I/O.
const DISK_LIST_INTERVAL: Duration = Duration::from_secs(10);

/// What a program can write now.
fn free_space(disk: &sysinfo::Disk) -> u64 {
    // `sysinfo` counts what macOS could delete too, such as caches. That would hide that a disk is nearly full.
    #[cfg(target_os = "macos")]
    if let Some(free) = macos_readings::free_space(disk.mount_point()) {
        return free;
    }
    disk.available_space()
}

/// What the native half of a pass returns.
#[derive(Default)]
struct PlatformSample {
    processes: Option<Vec<ProcessSample>>,
    gpus: Vec<GpuSample>,
    swap_used: Option<u64>,
    clock_mhz: Option<f64>,
    temperature: Option<f32>,
    power: Option<f32>,
    performance_limit: Option<f32>,
    zones: Vec<ThermalZone>,
    board: Vec<BoardSensor>,
    kernel: Option<f32>,
    user: Option<f32>,
    committed: Option<u64>,
    commit_limit: Option<u64>,
    paging: Option<f64>,
    standby: Option<u64>,
    modified: Option<u64>,
    free: Option<u64>,
    compressed: Option<u64>,
    cached: Option<u64>,
    pressure: Option<f32>,
    pressure_level: Option<MemoryPressure>,
    /// By the name `disk_key` returns.
    disks: HashMap<String, DiskActivity>,
}

#[derive(Default)]
struct DiskActivity {
    users: Option<Box<[DiskUser]>>,
    active: Option<f32>,
    response_ms: Option<f64>,
    queue: Option<f64>,
    temperature: Option<f32>,
    health: Option<DiskHealth>,
}

/// One network interface as the platform counts it.
struct InterfaceCounters {
    name: String,
    received: u64,
    transmitted: u64,
    link_bits_per_second: Option<u64>,
}

/// What a graphics adapter is made to do in a test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphicsWork {
    Arithmetic,
    Geometry,
    Textures,
}

impl GraphicsWork {
    pub const ALL: [Self; 3] = [Self::Arithmetic, Self::Geometry, Self::Textures];
}

/// Width and height of the small picture that shows what a test of graphics draws.
pub const PREVIEW: [u32; 2] = [512, 288];

#[cfg(windows)]
pub use platform::focus::{bring_to_front, color_titles, place, work_area};
#[cfg(windows)]
pub use platform::fonts::system_font;
#[cfg(windows)]
pub use platform::graphics_load::GraphicsLoad;
#[cfg(windows)]
pub use platform::single::Single;
#[cfg(windows)]
pub use platform::speech::Voice;

/// Only Windows has one.
#[cfg(not(windows))]
pub struct GraphicsLoad(());

#[cfg(not(windows))]
impl GraphicsLoad {
    pub fn new(_id: &str) -> Result<Self, String> {
        Err("Graphics can only be tested on Windows.".into())
    }

    pub fn draw(
        &mut self,
        _work: GraphicsWork,
        _seconds: f32,
    ) -> Result<Option<(GraphicsWork, u64)>, String> {
        Ok(None)
    }

    pub fn picture(&mut self) -> Option<Vec<u8>> {
        None
    }
}

#[cfg(windows)]
pub use platform::notify::notify;
#[cfg(windows)]
pub use platform::power::{Awake, go_last};
#[cfg(windows)]
pub use platform::startup::{start_itself, starts_itself};
#[cfg(windows)]
pub use platform::title_bar::{TitleBar, TitleButton, TitleRow};

/// The colors a person chose for the high-contrast mode of Windows, as red, green and blue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContrastColors {
    pub window: [u8; 3],
    pub text: [u8; 3],
    pub control: [u8; 3],
    pub control_text: [u8; 3],
    pub selected: [u8; 3],
    pub selected_text: [u8; 3],
    pub disabled: [u8; 3],
    pub link: [u8; 3],
}

/// `None` unless Windows is in high-contrast mode.
pub fn high_contrast() -> Option<ContrastColors> {
    #[cfg(windows)]
    return platform::contrast::colors();
    #[cfg(not(windows))]
    None
}

/// The build number of Windows, or `None` elsewhere.
pub fn windows_build() -> Option<u32> {
    cfg!(windows)
        .then(System::kernel_version)?
        .ok()?
        .parse()
        .ok()
}

/// Collects from the current machine. Create it on the thread that will use it: opening counters is slow.
pub struct SystemCollector {
    info: Arc<SystemInfo>,
    system: System,
    /// Apart from `system`, because listing processes on Linux also reads the processors, but only all together, and
    /// `sysinfo` then skips a reading of each one for 200 ms.
    processors: System,
    disks: Option<Disks>,
    platform: platform::Platform,
    /// The names in samples, which history would otherwise repeat thousands of times.
    names: HashSet<Arc<str>>,
    running: Running,
    disk_rates: RateTable,
    network_rates: RateTable,
    started: Instant,
    last_pass: Option<Instant>,
    disks_listed: Option<Instant>,
}

impl SystemCollector {
    /// Fails only when this operating system is not supported at all.
    pub fn new() -> Result<Self, sysinfo::Error> {
        let mut processors = System::new()?;
        processors.refresh_cpu_specifics(CpuRefreshKind::nothing().with_frequency().with_usage());
        let info = Arc::new(system_info(&processors));
        Ok(Self {
            platform: platform::Platform::new(info.logical_processors),
            info,
            system: System::new()?,
            processors,
            disks: available("disks", Disks::new()),
            names: HashSet::new(),
            running: Running::default(),
            disk_rates: RateTable::default(),
            network_rates: RateTable::default(),
            started: Instant::now(),
            last_pass: None,
            disks_listed: None,
        })
    }

    /// For the background service, which has more rights than the programs that it sees. It needs only their names, so it
    /// opens none of their files, which can be anywhere, also on another computer.
    #[cfg(windows)]
    pub fn without_programs(mut self) -> Self {
        self.platform.programs = None;
        self
    }

    fn cpu(&mut self, first_pass: bool, platform: &PlatformSample) -> CpuSample {
        let clock_mhz = platform.clock_mhz;
        self.processors.refresh_cpu_usage();
        if first_pass {
            // Usage is a difference between two readings, so the first pass has none.
            return CpuSample {
                clock_mhz,
                ..Default::default()
            };
        }
        let percent = |value: f32| value.clamp(0.0, 100.0);
        // Without its counters sysinfo says 0% or 100% on Windows. Ours come from the same place and tell.
        let known = !cfg!(windows) || platform.kernel.is_some();
        let processors = self.processors.cpus().iter().filter(|_| known);
        CpuSample {
            total: Some(self.processors.global_cpu_usage())
                .filter(|value| known && value.is_finite())
                .map(percent),
            logical: processors.map(|cpu| percent(cpu.usage())).collect(),
            clock_mhz,
            temperature: platform.temperature,
            power: platform.power,
            performance_limit: platform.performance_limit,
            zones: platform.zones.clone(),
            kernel: platform.kernel,
            user: platform.user,
        }
    }

    fn memory(&mut self, platform: &PlatformSample) -> MemorySample {
        self.system.refresh_memory();
        let (total, used) = (self.system.total_memory(), self.system.used_memory());
        MemorySample {
            total,
            available: if cfg!(target_os = "macos") {
                // sysinfo counts memory in active use as available there.
                total.saturating_sub(used)
            } else {
                self.system.available_memory()
            },
            used,
            swap_total: self.system.total_swap(),
            swap_used: platform.swap_used,
            committed: platform.committed,
            commit_limit: platform.commit_limit,
            paging: platform.paging,
            standby: platform.standby,
            modified: platform.modified,
            free: platform.free,
            compressed: platform.compressed,
            cached: platform.cached,
            pressure: platform.pressure,
            pressure_level: platform.pressure_level,
        }
    }

    fn disks(
        &mut self,
        now: Instant,
        seconds: f64,
        activity: &HashMap<String, DiskActivity>,
    ) -> Vec<DiskSample> {
        let Some(disks) = &mut self.disks else {
            return Vec::new();
        };
        if self
            .disks_listed
            .is_none_or(|listed| now - listed >= DISK_LIST_INTERVAL)
        {
            self.disks_listed = Some(now);
            disks.refresh_specifics(
                true,
                DiskRefreshKind::nothing().with_storage().with_io_usage(),
            );
        } else {
            for disk in disks.iter_mut() {
                disk.refresh_specifics(DiskRefreshKind::nothing().with_io_usage());
            }
        }

        self.disk_rates.begin(seconds);
        let names = &mut self.names;
        let mut devices = HashSet::new();
        disks
            .iter()
            // Linux names a device once per mount, so bind mounts and subvolumes would count its I/O repeatedly.
            .filter(|disk| !cfg!(target_os = "linux") || devices.insert(disk.name()))
            .filter(|disk| disk.total_space() > 0)
            // macOS keeps these beside "/" on one disk, and each reports the activity and capacity of all of it.
            .filter(|disk| !disk.mount_point().starts_with("/System/Volumes"))
            .map(|disk| {
                let mount = disk.mount_point().to_string_lossy();
                // shortcut: volumes of two users with the same name share it, so only the first can be chosen. Number
                // them if somebody has that.
                let id = shared(names, &without_user(&mount));
                let usage = disk.usage();
                let activity = platform::disk_key(disk).and_then(|key| activity.get(&key));
                // Mounting reads a volume, so one that never counted a byte has no counters: a network or virtual one.
                let (read, write) = match (usage.total_read_bytes, usage.total_written_bytes) {
                    (0, 0) => (None, None),
                    // By the real place, so that these two at least do not mix their counters.
                    (read, written) => self.disk_rates.update(&mount.into(), read, written),
                };
                DiskSample {
                    name: shared(names, &disk_name(disk.name(), &id)),
                    id,
                    total: disk.total_space(),
                    available: free_space(disk),
                    // The startup disk of a Mac only looks read-only: what is written goes to a volume beside it, which is
                    // left out above and shares its space.
                    read_only: disk.is_read_only()
                        && !(cfg!(target_os = "macos") && disk.mount_point() == Path::new("/")),
                    read,
                    write,
                    active: activity.and_then(|activity| activity.active),
                    response_ms: activity.and_then(|activity| activity.response_ms),
                    queue: activity.and_then(|activity| activity.queue),
                    temperature: activity.and_then(|activity| activity.temperature),
                    health: activity.and_then(|activity| activity.health),
                    users: activity.and_then(|activity| activity.users.clone()),
                }
            })
            .collect()
    }

    fn networks(&mut self, seconds: f64) -> Vec<NetworkSample> {
        self.network_rates.begin(seconds);
        let mut samples: Vec<_> = self
            .platform
            .networks()
            .into_iter()
            .map(|interface| {
                let id = shared(&mut self.names, &interface.name);
                let (receive, transmit) =
                    self.network_rates
                        .update(&id, interface.received, interface.transmitted);
                NetworkSample {
                    since_start: self.network_rates.since_first(&id),
                    id,
                    receive,
                    transmit,
                    total_received: interface.received,
                    total_transmitted: interface.transmitted,
                    link_bits_per_second: interface.link_bits_per_second,
                }
            })
            .collect();
        // Platforms list interfaces in any order; without this, rows would change places.
        samples.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        samples
    }
}

impl Collector for SystemCollector {
    fn collect(&mut self) -> Snapshot {
        let now = Instant::now();
        let seconds = self
            .last_pass
            .map_or(0.0, |last| (now - last).as_secs_f64());
        let first_pass = self.last_pass.replace(now).is_none();

        let mut platform = self.platform.collect(&mut self.system, seconds);
        for sensor in &mut platform.board {
            sensor.name = shared(&mut self.names, &sensor.name);
        }
        let cpu = self.cpu(first_pass, &platform);
        Snapshot {
            info: self.info.clone(),
            system: SystemSample {
                elapsed: (now - self.started).as_secs_f64(),
                time: Some(SystemTime::now()),
                uptime_seconds: System::uptime().ok(),
                cpu,
                memory: self.memory(&platform),
                disks: self.disks(now, seconds, &platform.disks),
                networks: self.networks(seconds),
                gpus: platform.gpus,
                board: platform.board,
                probe: None,
                changes: self.running.update(platform.processes.as_deref()),
                // The sampling thread knows when this reading was due.
                stalled: None,
                hung: platform
                    .processes
                    .as_deref()
                    .and_then(resourcemon_core::hung),
                apps: platform
                    .processes
                    .as_deref()
                    .map(Apps::new)
                    .unwrap_or_default(),
            },
            processes: platform.processes,
        }
    }

    #[cfg(windows)]
    fn awake(&self) -> Option<Duration> {
        platform::power::awake()
    }
}

fn system_info(system: &System) -> SystemInfo {
    let cpu = system.cpus().first();
    SystemInfo {
        os: System::long_os_version()
            .or_else(|_| System::name())
            .unwrap_or_else(|_| std::env::consts::OS.into()),
        architecture: System::cpu_arch(),
        cpu_model: cpu.map_or_else(String::new, |cpu| cpu.brand().trim().into()),
        physical_cores: System::physical_core_count().ok(),
        logical_processors: system.cpus().len().max(1),
        base_frequency_mhz: rated_mhz(system),
    }
}

/// On Linux `sysinfo` only knows the speed of the moment, and only some drivers, such as Intel's, tell the rated one.
fn rated_mhz(system: &System) -> Option<u64> {
    let mhz = if cfg!(target_os = "linux") {
        let file = "/sys/devices/system/cpu/cpu0/cpufreq/base_frequency";
        let khz: u64 = std::fs::read_to_string(file).ok()?.trim().parse().ok()?;
        khz / 1_000
    } else {
        system.cpus().first()?.frequency()
    };
    (mhz > 0).then_some(mhz)
}

fn available<T>(what: &str, result: Result<T, sysinfo::Error>) -> Option<T> {
    result
        .inspect_err(|error| tracing::warn!("{what} unavailable: {error}"))
        .ok()
}

/// One copy of a name for all samples. Forgets all of them when there are far more than a machine has devices.
fn shared(names: &mut HashSet<Arc<str>>, name: &str) -> Arc<str> {
    if let Some(name) = names.get(name) {
        return name.clone();
    }
    if names.len() >= 512 {
        names.clear();
    }
    let name: Arc<str> = name.into();
    names.insert(name.clone());
    name
}

/// The ID of a volume is where it is mounted. That can name a user, who must not be in answers and saved files.
fn without_user(mount: &str) -> String {
    // What is directly in the first two is a volume, and in the others a user.
    let folders = [
        ("/run/media/", false),
        ("/media/", false),
        ("/home/", true),
        ("/Users/", true),
    ];
    for (folder, users) in folders {
        if let Some(rest) = mount.strip_prefix(folder) {
            return match rest.split_once('/') {
                Some((_, rest)) => format!("{folder}~/{rest}"),
                None if users => format!("{folder}~"),
                None => mount.into(),
            };
        }
    }
    mount.into()
}

/// Where the volume with this ID is mounted. Can take a moment.
pub fn mount_point(id: &str) -> PathBuf {
    if !id.contains('~') {
        return id.into();
    }
    let disks = available("disks", Disks::new_with_refreshed_list());
    let mut places = disks.iter().flat_map(|disks| disks.iter());
    let place = places.find(|disk| without_user(&disk.mount_point().to_string_lossy()) == id);
    place.map_or_else(|| id.into(), |disk| disk.mount_point().into())
}

/// Windows labels volumes; elsewhere the mount point is the name people recognize.
fn disk_name(label: &OsStr, mount: &Arc<str>) -> Arc<str> {
    if !cfg!(windows) {
        return mount.clone();
    }
    let mount = mount.trim_end_matches('\\');
    match label.to_string_lossy() {
        label if label.is_empty() => mount.into(),
        label => format!("{label} ({mount})").into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mount_point_names_no_user() {
        for (mount, id) in [
            ("/media/ann/Stick", "/media/~/Stick"),
            ("/run/media/ann/My Stick/a", "/run/media/~/My Stick/a"),
            ("/home/ann", "/home/~"),
            ("/home/ann/data", "/home/~/data"),
            ("/media/cdrom", "/media/cdrom"),
            ("/home", "/home"),
            ("/", "/"),
            ("C:\\", "C:\\"),
        ] {
            assert_eq!(without_user(mount), id);
        }
        assert_eq!(mount_point("/mnt/data"), PathBuf::from("/mnt/data"));
        // One that is gone by now.
        assert_eq!(
            mount_point("/media/~/none here"),
            PathBuf::from("/media/~/none here")
        );
    }
}
