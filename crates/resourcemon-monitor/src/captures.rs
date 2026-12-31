//! Automatic captures and alerts: what the rules fire, and the incident files that come of it.

use std::{
    collections::{HashSet, VecDeque},
    fs, io,
    path::{Path, PathBuf},
    process,
    sync::{
        Arc,
        mpsc::{self, Receiver, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, SystemTime},
};

use resourcemon_core::{
    Events, Fired, History, Metric, ProbeOutcome, ProcessSample, Reading, Rule, Rules, Service,
    SystemInfo, SystemSample, service_groups,
};
use resourcemon_storage::{Header, MAX_EVENTS, Recording};

use crate::{
    devices::{Devices, Resource, disk_name},
    format,
    settings::Monitoring,
    winmon,
};
use crate::{
    lang::{self, tr},
    tf,
};

pub const EXTENSION: &str = "rmincident";
/// Seconds in an automatic incident, before what happened and after it was noticed.
const BEFORE: f64 = 30.0;
const AFTER: f64 = 15.0;
/// Automatic incidents that are kept. Those that the user saved are never deleted.
pub const KEPT: usize = 200;
const AUTOMATIC: &str = "capture-";
/// Those that someone asked to watch for. They are never deleted.
const WATCHED: &str = "watch-";
/// What the menu lists.
const NOTES: usize = 10;

/// What became of something that a rule noticed.
pub enum Outcome {
    /// Only a notification.
    Alert,
    /// Still recording what follows, or writing. The file will be there.
    Waiting(PathBuf),
    Saved(PathBuf),
    Failed(String),
}

pub struct Note {
    pub number: u64,
    pub text: String,
    pub time: Option<SystemTime>,
    pub elapsed: f64,
    pub outcome: Outcome,
}

struct Pending {
    number: u64,
    header: Header,
    path: PathBuf,
    from: f64,
    until: f64,
}

/// Lists the services of this computer, or tells that it cannot.
pub type ReadServices = fn() -> Option<Vec<Service>>;
/// Reads what the system wrote down between two times, which are given as how long ago they were.
pub type ReadEvents = fn(Duration, Duration) -> Option<Events>;

/// Lists services on a thread of its own, because Windows takes its time. It ends when this is dropped.
struct ServiceReader {
    ask: SyncSender<()>,
    answers: Receiver<Option<Vec<Service>>>,
    latest: Option<Vec<Service>>,
}

impl ServiceReader {
    fn start(read: ReadServices) -> Option<Self> {
        let (ask, asked) = mpsc::sync_channel(1);
        let (send, answers) = mpsc::sync_channel(1);
        let run = move || while asked.recv().is_ok() && send.send(read()).is_ok() {};
        let thread = thread::Builder::new().name("services".into()).spawn(run);
        thread
            .inspect_err(|error| tracing::warn!("no service is watched: {error}"))
            .ok()?;
        Some(Self {
            ask,
            answers,
            latest: None,
        })
    }

    /// The newest list there is, and asks for the next one. Reading it can take longer than one interval, and without a
    /// list the rules would start over.
    fn take(&mut self) -> Option<&[Service]> {
        if let Some(newer) = self.answers.try_iter().last() {
            self.latest = newer;
        }
        // A full queue means that it still works on the last question.
        let _ = self.ask.try_send(());
        self.latest.as_deref()
    }
}

type Writing = JoinHandle<Result<PathBuf, String>>;

#[derive(Default)]
pub struct Captures {
    rules: Rules,
    /// How to list services. Without it, rules for them never hold.
    pub read_services: Option<ReadServices>,
    pub read_events: Option<ReadEvents>,
    services: Option<ServiceReader>,
    /// What addresses answered since the last sample.
    pub answers: Vec<(String, ProbeOutcome)>,
    /// Where incidents go.
    pub folder: Option<PathBuf>,
    /// Whether someone asked for these captures, outside the app.
    pub on_request: bool,
    pending: Vec<Pending>,
    writing: Vec<(u64, Writing)>,
    /// How many incidents were written.
    pub saved: u64,
    /// Newest first.
    pub notes: VecDeque<Note>,
    count: u64,
}

impl Captures {
    pub fn new(folder: Option<&Path>, settings: &Monitoring) -> Self {
        let mut captures = Self {
            folder: folder.map(|folder| settings.incidents(folder)),
            ..Default::default()
        };
        captures.set_rules(settings);
        captures
    }

    /// Starts over with the rules from settings.
    pub fn set_rules(&mut self, settings: &Monitoring) {
        self.rules = if settings.capture {
            Rules::new(&settings.rules, settings.cooldown())
        } else {
            Rules::default()
        };
        self.services = None;
    }

    /// Checks one new sample. Returns what to announce outside the window.
    pub fn observe(
        &mut self,
        sample: &SystemSample,
        processes: Option<&[ProcessSample]>,
        info: &SystemInfo,
        devices: &Devices,
        settings: &Monitoring,
    ) -> Vec<String> {
        let answers = std::mem::take(&mut self.answers);
        if self.rules.is_empty() {
            return Vec::new();
        }
        if self.services.is_none() && self.rules.needs_services() {
            self.services = self.read_services.and_then(ServiceReader::start);
        }
        let services = self.services.as_mut().and_then(ServiceReader::take);
        let services = services.zip(processes);
        let services = services.map(|(all, processes)| service_groups(all, processes, true));
        let mut fired = self.rules.observe(&Reading {
            elapsed: sample.elapsed,
            interval: settings.interval(),
            machine: &|metric| value(metric, devices, sample),
            disks: &sample.disks,
            processes,
            logical_processors: info.logical_processors.max(1),
            services: services.as_deref(),
        });
        for (address, outcome) in answers {
            fired.extend(self.rules.answer(&address, outcome, sample.elapsed));
        }
        let mut announced = Vec::new();
        for fired in fired {
            let text = describe(&fired, devices, settings);
            self.count += 1;
            let number = self.count;
            let mut outcome = Outcome::Alert;
            if let Some(folder) = self.folder.as_ref().filter(|_| !fired.rule.alert_only) {
                let stamp = format::stamp(sample.time.unwrap_or_else(SystemTime::now));
                let prefix = if self.on_request { WATCHED } else { AUTOMATIC };
                // Another program can notice the same in the same second.
                let name = format!("{prefix}{stamp}-{}-{number}.{EXTENSION}", process::id());
                let path = folder.join(name);
                outcome = Outcome::Waiting(path.clone());
                self.pending.push(Pending {
                    number,
                    header: Header {
                        saved: sample.time,
                        // Other programs read it too.
                        reason: lang::in_english(|| describe(&fired, devices, settings)),
                        resource: resource(fired.rule.metric).key().into(),
                        disks: devices.volumes(),
                        moment: Some(fired.peak_at),
                        interval_ms: settings.interval_ms,
                        info: info.clone(),
                        events: None,
                    },
                    path,
                    from: fired.peak_at - BEFORE,
                    until: sample.elapsed + AFTER,
                });
            }
            if fired.rule.alert_only || settings.notify {
                announced.push(text.clone());
            }
            self.notes.push_front(Note {
                number,
                text,
                time: sample.time,
                elapsed: fired.peak_at,
                outcome,
            });
            self.notes.truncate(NOTES);
        }
        announced
    }

    /// Writes the captures whose time has passed, each on a thread that calls `wake` at its end.
    pub fn write(&mut self, wake: impl Fn() + Clone + Send + 'static, history: &History) {
        let Some(latest) = history.latest().map(|sample| sample.elapsed) else {
            return;
        };
        self.write_until(wake, history, latest);
        let written = self
            .writing
            .extract_if(.., |(_, thread)| thread.is_finished());
        for (number, thread) in written.collect::<Vec<_>>() {
            self.finish(number, thread);
        }
    }

    /// Waits until a capture is written, and notes how that went.
    fn finish(&mut self, number: u64, thread: Writing) {
        let ended = || Err(tr("the work ended unexpectedly").into());
        let result = thread.join().unwrap_or_else(|_| ended());
        self.saved += u64::from(result.is_ok());
        if let Some(note) = self.notes.iter_mut().find(|note| note.number == number) {
            note.outcome = result.map_or_else(Outcome::Failed, Outcome::Saved);
        }
    }

    fn write_until(
        &mut self,
        wake: impl Fn() + Clone + Send + 'static,
        history: &History,
        now: f64,
    ) {
        for mut pending in self.pending.extract_if(.., |pending| pending.until <= now) {
            let samples = history.between(pending.from, pending.until);
            let samples: Vec<SystemSample> = samples.cloned().collect();
            // A rule can last longer than history does, which then lost its peak.
            if let (Some(moment), Some(first)) = (&mut pending.header.moment, samples.first()) {
                *moment = moment.max(first.elapsed);
            }
            let wake = wake.clone();
            let kept = if self.on_request { usize::MAX } else { KEPT };
            let read = self.read_events;
            let thread = thread::spawn(move || {
                let result = save(pending.header, &pending.path, &samples, read);
                let folder = pending.path.parent().unwrap_or(Path::new(""));
                // The new incident is saved, whatever happens to old ones.
                if result.is_ok()
                    && let Err(error) = forget_old(folder, kept)
                {
                    tracing::warn!("old incidents stay: {error}");
                }
                wake();
                result
                    .map(|()| pending.path)
                    .map_err(|error| error.to_string())
            });
            self.writing.push((pending.number, thread));
        }
    }

    /// Writes what is there of every capture, and waits for it.
    pub fn close(&mut self, history: &History) {
        self.write_until(|| {}, history, f64::INFINITY);
        for (number, thread) in std::mem::take(&mut self.writing) {
            self.finish(number, thread);
        }
    }

    /// How often a rule fired.
    pub fn count(&self) -> u64 {
        self.count
    }

    /// Whether a capture is not on the disk yet.
    pub fn is_busy(&self) -> bool {
        !self.pending.is_empty() || !self.writing.is_empty()
    }

    /// Forgets captures that are still being recorded, and finishes those that are being written.
    pub fn cancel(&mut self) {
        for pending in self.pending.drain(..) {
            self.notes.retain(|note| note.number != pending.number);
        }
        for (number, thread) in std::mem::take(&mut self.writing) {
            self.finish(number, thread);
        }
    }

    /// The captured moments, for the chart.
    pub fn marks(&self) -> Vec<(f64, String)> {
        let captures = self.notes.iter();
        captures
            .filter(|note| !matches!(note.outcome, Outcome::Alert))
            .map(|note| (note.elapsed, note.text.clone()))
            .collect()
    }
}

/// The incident files in a folder, newest first.
pub fn files(folder: &Path) -> io::Result<Vec<(SystemTime, PathBuf)>> {
    let entries = match fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_none_or(|ending| ending != EXTENSION) {
            continue;
        }
        let metadata = match entry.metadata() {
            // Another program deleted it meanwhile.
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            metadata => metadata?,
        };
        if metadata.is_file() {
            files.push((metadata.modified()?, path));
        }
    }
    files.sort_unstable_by(|a, b| b.cmp(a));
    Ok(files)
}

/// Whether a rule of the app saved this file.
pub fn is_automatic(path: &Path) -> bool {
    let name = path.file_name().and_then(|name| name.to_str());
    name.is_some_and(|name| name.starts_with(AUTOMATIC))
}

fn forget_old(folder: &Path, kept: usize) -> io::Result<()> {
    let files = files(folder)?.into_iter();
    let mut result = Ok(());
    for (_, path) in files.filter(|(_, path)| is_automatic(path)).skip(kept) {
        // One that cannot be deleted does not keep the others.
        match fs::remove_file(path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => result = Err(error),
            _ => {}
        }
    }
    result
}

/// One file in the list of saved incidents.
#[derive(Clone)]
pub struct Incident {
    pub path: PathBuf,
    pub time: SystemTime,
    pub reason: String,
}

/// Saves an incident of this computer that happened just now, with what the system wrote down in that time.
pub fn save(
    mut header: Header,
    path: &Path,
    samples: &[SystemSample],
    read: Option<ReadEvents>,
) -> io::Result<()> {
    let time = |sample: Option<&SystemSample>| sample.and_then(|sample| sample.time);
    let times = time(samples.first()).zip(time(samples.last()));
    if let Some((read, (first, last))) = read.zip(times) {
        let ago = |time: SystemTime| time.elapsed().unwrap_or_default();
        header.events = read(ago(first), ago(last));
    }
    if let Some(events) = &mut header.events {
        events.limit(MAX_EVENTS);
    }
    header.save(path, samples)
}

/// Opens an incident of ResourceMon or of WinMon.
pub fn open(path: &Path) -> io::Result<Recording> {
    if path
        .extension()
        .is_some_and(|ending| ending.eq_ignore_ascii_case(winmon::EXTENSION))
    {
        return winmon::open(path);
    }
    Recording::open(path)
}

/// Saves an incident of WinMon as one of ResourceMon. The original stays, and nothing is replaced.
pub fn import(file: &Path, folder: &Path) -> Result<PathBuf, String> {
    let recording = winmon::open(file).map_err(|error| {
        tf!(
            "{file} could not be opened: {error}.",
            file = file.display(),
            error
        )
    })?;
    let name = file.file_stem().unwrap_or_default().to_string_lossy();
    let path = folder.join(format!("{name}.{EXTENSION}"));
    if path.exists() {
        return Err(tf!("{file} exists already.", file = path.display()));
    }
    let saved = recording.header.save(&path, &recording.samples);
    saved.map_err(|error| {
        tf!(
            "{file} could not be saved: {error}.",
            file = path.display(),
            error
        )
    })?;
    Ok(path)
}

/// What the newest incident files are about, `most` of them. Files that cannot be read are left out.
pub fn list(folder: &Path, most: usize) -> Result<Vec<Incident>, String> {
    let files = files(folder).map_err(|error| error.to_string())?;
    Ok(about(files.into_iter().take(most)))
}

/// All incident files in a folder, and what those of the newest are about that are not `known`, newest first.
pub fn look(
    folder: &Path,
    known: &HashSet<PathBuf>,
) -> Result<(HashSet<PathBuf>, Vec<Incident>), String> {
    let files = files(folder).map_err(|error| error.to_string())?;
    let all = files.iter().map(|(_, path)| path.clone()).collect();
    let newest = files.into_iter().take(KEPT);
    Ok((all, about(newest.filter(|(_, path)| !known.contains(path)))))
}

fn about(files: impl Iterator<Item = (SystemTime, PathBuf)>) -> Vec<Incident> {
    let incidents = files.filter_map(|(time, path)| {
        let header = Header::open(&path)
            .inspect_err(|error| tracing::warn!("{}: {error}", path.display()))
            .ok()?;
        Some(Incident {
            path,
            time: header.saved.unwrap_or(time),
            reason: header.reason,
        })
    });
    let mut incidents: Vec<Incident> = incidents.collect();
    // Copied files have the wrong date, and what is inside is right.
    incidents.sort_by_key(|incident| std::cmp::Reverse(incident.time));
    incidents
}

/// What an incident is about, its readings, and the devices to show.
pub fn review(recording: Recording) -> (Header, History, Devices) {
    let (header, samples) = (recording.header, recording.samples);
    let length = match (samples.first(), samples.last()) {
        (Some(first), Some(last)) => last.elapsed - first.elapsed,
        _ => 0.0,
    };
    // A little more, so that rounding does not drop the first one.
    let span = Duration::try_from_secs_f64(length + 1.0).unwrap_or(Duration::MAX);
    let mut history = History::new(span);
    history.restore(samples, Duration::from_millis(header.interval_ms.into()));
    let devices = match history.latest() {
        Some(last) => Devices::new(&Monitoring::with_volumes(&header.disks), last),
        None => Devices::default(),
    };
    (header, history, devices)
}

/// The resource to show first for what a rule noticed.
pub fn resource(metric: Metric) -> Resource {
    let (metric, disk) = metric.of_disk();
    match metric {
        Metric::Memory
        | Metric::Committed
        | Metric::Paging
        | Metric::ProgramMemory
        | Metric::ServiceMemory => Resource::Memory,
        Metric::Disk | Metric::DiskResponse | Metric::DiskSpace | Metric::DiskTemperature => {
            Resource::Disk(disk)
        }
        Metric::AnyDiskSpace => Resource::Disk(0),
        Metric::Network
        | Metric::ProgramNetwork
        | Metric::ServiceNetwork
        | Metric::ProbeSlow
        | Metric::ProbeTimeout => Resource::Network,
        Metric::Gpu | Metric::GpuTemperature | Metric::GpuHot => Resource::Gpu,
        _ => Resource::Cpu,
    }
}

/// The machine's value for a metric, in the unit of its limit.
pub fn value(metric: Metric, devices: &Devices, sample: &SystemSample) -> Option<f64> {
    let disk = devices.disk(resource(metric), sample);
    match metric.of_disk().0 {
        Metric::Cpu => sample.cpu.total.map(f64::from),
        Metric::Memory => sample.memory.used_percent().map(f64::from),
        Metric::Committed => sample.memory.committed_percent().map(f64::from),
        Metric::Paging => sample.memory.paging,
        Metric::Disk => disk?.active.map(f64::from),
        Metric::DiskResponse => disk?.response_ms,
        Metric::DiskSpace => disk?.free_gib(),
        Metric::Network => {
            let network = devices.network(sample)?;
            Some(network.receive?.max(network.transmit?) * 8.0 / 1e6)
        }
        Metric::Gpu => devices.gpu(sample)?.usage.map(f64::from),
        Metric::CpuTemperature => sample.cpu.temperature.map(f64::from),
        Metric::GpuTemperature => devices.gpu(sample)?.temperature.map(f64::from),
        Metric::DiskTemperature => disk?.temperature.map(f64::from),
        Metric::CpuLimited => sample.cpu.is_limited().map(f64::from),
        Metric::GpuHot => devices.gpu(sample)?.is_hot().map(f64::from),
        _ => None,
    }
}

/// Whether this system tells what a rule watches. The table in `docs/architecture/metrics.md` says the same.
pub fn is_measured(metric: Metric) -> bool {
    let (metric, _) = metric.of_disk();
    let everywhere = matches!(
        metric,
        Metric::Cpu
            | Metric::Memory
            | Metric::Network
            | Metric::Gpu
            | Metric::DiskSpace
            | Metric::AnyDiskSpace
            | Metric::AnyProgram
            | Metric::ProgramCpu
            | Metric::ProgramMemory
            | Metric::ProgramExit
    );
    let on_linux = matches!(
        metric,
        Metric::Disk | Metric::DiskResponse | Metric::CpuTemperature
    );
    // Only Apple silicon tells temperatures.
    let on_mac = metric == Metric::DiskResponse
        || cfg!(target_arch = "aarch64")
            && matches!(
                metric,
                Metric::CpuTemperature | Metric::GpuTemperature | Metric::DiskTemperature
            );
    everywhere
        || cfg!(windows)
        || cfg!(target_os = "linux") && on_linux
        || cfg!(target_os = "macos") && on_mac
}

/// The number that Preferences gives to an address. Incident files and other programs get only this, because an address
/// can tell where someone works.
pub fn number_of(address: &str, settings: &Monitoring) -> Option<usize> {
    let mut known = settings.probe_targets.iter();
    let place = known.position(|target| target.eq_ignore_ascii_case(address));
    place.map(|at| at + 1)
}

/// The number of the address of a rule.
pub fn address(rule: &Rule, settings: &Monitoring) -> Option<usize> {
    number_of(&rule.program, settings).filter(|_| rule.metric.is_probe())
}

/// What a rule watches, for lists.
pub fn name(metric: Metric, devices: &Devices) -> String {
    let (metric, disk) = metric.of_disk();
    let disk = || match devices.name(Resource::Disk(disk)) {
        name if name == tr("Disk") => {
            let names = [
                tr("Disk"),
                tr("Second disk"),
                tr("Third disk"),
                tr("Fourth disk"),
            ];
            names[disk].into()
        }
        name => name,
    };
    match metric {
        Metric::Cpu => "CPU".into(),
        Metric::Memory => tr("Memory").into(),
        Metric::Committed => tr("Committed memory").into(),
        Metric::Paging => tr("Paging reads").into(),
        Metric::Disk => tf!("{disk} activity", disk = disk()),
        Metric::DiskResponse => tf!("{disk} response time", disk = disk()),
        Metric::DiskSpace => tf!("{disk} free space", disk = disk()),
        Metric::AnyDiskSpace => tr("Any disk, free space").into(),
        Metric::CpuTemperature => tr("CPU temperature").into(),
        Metric::GpuTemperature => tr("GPU temperature").into(),
        Metric::DiskTemperature => tf!("{disk} temperature", disk = disk()),
        Metric::CpuLimited => tr("CPU held back").into(),
        Metric::GpuHot => tr("GPU at its temperature limit").into(),
        Metric::Network => tr("Network, busier direction").into(),
        Metric::Gpu => "GPU".into(),
        Metric::AnyProgram => tr("Any one program, CPU").into(),
        Metric::NotResponding => tr("Any app not responding").into(),
        Metric::ProgramCpu | Metric::ServiceCpu => "CPU".into(),
        Metric::ProgramMemory | Metric::ServiceMemory => tr("Memory").into(),
        Metric::ProgramNetwork | Metric::ServiceNetwork => tr("Network").into(),
        Metric::ServiceStop => tr("Service stop").into(),
        Metric::ProbeSlow => tr("Slow answers").into(),
        Metric::ProbeTimeout => tr("No answer").into(),
        _ => tr("Program exit").into(),
    }
}

/// The unit of a limit.
pub fn unit(metric: Metric) -> &'static str {
    match metric.of_disk().0 {
        Metric::DiskResponse | Metric::ProbeSlow => " ms",
        Metric::Paging => "/s",
        Metric::Network | Metric::ProgramNetwork | Metric::ServiceNetwork => " Mbit/s",
        Metric::AnyProgram | Metric::ProgramCpu | Metric::ServiceCpu => tr("% of one processor"),
        Metric::ProgramMemory | Metric::ServiceMemory => " MiB",
        Metric::DiskSpace | Metric::AnyDiskSpace => " GiB",
        Metric::CpuTemperature | Metric::GpuTemperature | Metric::DiskTemperature => " °C",
        Metric::NotResponding
        | Metric::ProgramExit
        | Metric::ServiceStop
        | Metric::ProbeTimeout
        | Metric::CpuLimited
        | Metric::GpuHot => "",
        _ => "%",
    }
}

pub(crate) fn describe(fired: &Fired, devices: &Devices, settings: &Monitoring) -> String {
    let rule = &fired.rule;
    let unit = unit(rule.metric);
    let program = fired.program.clone().unwrap_or_else(|| Arc::from(""));
    let seconds = rule.seconds;
    match rule.metric {
        Metric::NotResponding => tf!(
            "{program} did not respond for {seconds} s",
            program,
            seconds
        ),
        Metric::ProgramExit => tf!("{program} has not run for {seconds} s", program, seconds),
        Metric::ServiceStop => tf!(
            "The service {service} has been stopped for {seconds} s",
            service = program,
            seconds
        ),
        Metric::ProbeSlow | Metric::ProbeTimeout => {
            let number = address(rule, settings).unwrap_or_default();
            let address = tf!("Address {number}", number);
            if rule.metric == Metric::ProbeTimeout {
                tf!(
                    "{address} did not answer {count} times in a row",
                    address,
                    count = seconds
                )
            } else {
                tf!(
                    "{address} took longer than {limit} ms {count} times in a row, at most {peak} ms",
                    address,
                    limit = rule.limit,
                    count = seconds,
                    peak = format!("{:.0}", fired.peak)
                )
            }
        }
        Metric::CpuLimited | Metric::GpuHot => {
            let name = name(rule.metric, devices);
            tf!("{name} for {seconds} s", name, seconds)
        }
        metric if metric.is_space() => {
            let name = match &fired.program {
                Some(volume) => tf!("{disk} free space", disk = disk_name(volume)),
                None => name(metric, devices),
            };
            tf!(
                "{name} is below {limit}{unit}: {peak}{unit}",
                name,
                limit = rule.limit,
                unit,
                peak = format!("{:.1}", fired.peak)
            )
        }
        metric => {
            let name = match metric {
                Metric::ProgramMemory | Metric::ServiceMemory => tf!("{program} memory", program),
                Metric::ProgramNetwork | Metric::ServiceNetwork => {
                    tf!("{program} network", program)
                }
                Metric::AnyProgram | Metric::ProgramCpu | Metric::ServiceCpu => {
                    format!("{program} CPU")
                }
                metric => name(metric, devices),
            };
            let peak = fired.peak;
            let short = match metric {
                Metric::AnyProgram | Metric::ProgramCpu | Metric::ServiceCpu => "%",
                _ => unit,
            };
            tf!(
                "{name} above {limit}{unit} for {seconds} s, peak {peak}{short}",
                name,
                limit = rule.limit,
                unit,
                seconds,
                peak = format!("{:.1}", peak),
                short
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use resourcemon_core::Rule;

    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn settings(rules: Vec<Rule>) -> Monitoring {
        Monitoring {
            capture: true,
            rules,
            ..Default::default()
        }
    }

    fn sample(second: u32, cpu: f32) -> SystemSample {
        let mut sample = SystemSample {
            elapsed: second.into(),
            time: Some(SystemTime::now()),
            ..Default::default()
        };
        sample.cpu.total = Some(cpu);
        sample
    }

    #[test]
    fn each_metric_has_its_reading_in_the_unit_of_its_limit() {
        let disk = |id: &str, active, response| resourcemon_core::DiskSample {
            id: id.into(),
            total: 4 << 30,
            available: 3 << 30,
            active: Some(active),
            response_ms: Some(response),
            temperature: Some(active + 30.0),
            ..Default::default()
        };
        let mut sample = sample(1, 25.0);
        sample.cpu.temperature = Some(64.0);
        sample.cpu.performance_limit = Some(80.0);
        sample.memory.total = 200;
        sample.memory.used = 50;
        sample.memory.committed = Some(30);
        sample.memory.commit_limit = Some(40);
        sample.memory.paging = Some(7.0);
        sample.disks = vec![disk("C:", 10.0, 1.5), disk("D:", 20.0, 2.5)];
        sample.networks = vec![resourcemon_core::NetworkSample {
            receive: Some(1e6),
            transmit: Some(2e6),
            ..Default::default()
        }];
        sample.gpus = vec![resourcemon_core::GpuSample {
            usage: Some(35.0),
            temperature: Some(90.0),
            warning: Some(85.0),
            ..Default::default()
        }];
        let devices = Devices::new(&Monitoring::default(), &sample);
        let nothing = SystemSample::default();
        for (metric, expected) in [
            (Metric::Cpu, 25.0),
            (Metric::Memory, 25.0),
            (Metric::Committed, 75.0),
            (Metric::Paging, 7.0),
            (Metric::Disk, 10.0),
            (Metric::SecondDisk, 20.0),
            (Metric::DiskResponse, 1.5),
            (Metric::SecondDiskResponse, 2.5),
            (Metric::DiskSpace, 3.0),
            (Metric::SecondDiskSpace, 3.0),
            (Metric::Network, 16.0),
            (Metric::Gpu, 35.0),
            (Metric::CpuTemperature, 64.0),
            (Metric::GpuTemperature, 90.0),
            (Metric::DiskTemperature, 40.0),
            (Metric::SecondDiskTemperature, 50.0),
            (Metric::CpuLimited, 1.0),
            (Metric::GpuHot, 1.0),
        ] {
            assert_eq!(
                value(metric, &devices, &sample),
                Some(expected),
                "{metric:?}"
            );
            let missing = value(metric, &devices, &nothing);
            if metric != Metric::Memory {
                assert_eq!(missing, None, "{metric:?} is unavailable, not zero");
            }
        }
        assert_eq!(value(Metric::ProgramCpu, &devices, &sample), None);
        sample.disks[0].total = 0;
        assert_eq!(value(Metric::DiskSpace, &devices, &sample), None);
    }

    #[test]
    fn a_busy_time_is_saved_with_what_came_before_and_after() {
        let folder = tempfile::tempdir().unwrap();
        let settings = settings(Rule::defaults());
        let mut captures = Captures::new(Some(folder.path()), &settings);
        captures.read_events = Some(|since, until| {
            let seconds = (since - until).as_secs_f64();
            assert!((seconds - 54.0).abs() < 0.5, "from 30 to 84: {seconds}");
            Some(Events::default())
        });
        let start = SystemTime::now() - 1_000 * SECOND;
        let devices = Devices::default();
        let mut history = History::new(Duration::from_secs(600));
        for second in 0..120 {
            let cpu = if (60..70).contains(&second) {
                99.0
            } else {
                5.0
            };
            let mut sample = sample(second, cpu);
            sample.time = start.checked_add(SECOND * second);
            let info = SystemInfo::default();
            let announced = captures.observe(&sample, None, &info, &devices, &settings);
            assert!(announced.is_empty(), "notifications are off");
            history.push(sample, SECOND);
            captures.write(|| {}, &history);
        }
        while captures
            .writing
            .iter()
            .any(|(_, thread)| !thread.is_finished())
        {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(captures.marks().len(), 1);
        let incidents = list(captures.folder.as_ref().unwrap(), KEPT).unwrap();
        assert_eq!(incidents.len(), 1);
        assert!(incidents[0].reason.starts_with("CPU above 90% for 10 s"));
        // Whoever knows a file reads only the others.
        let folder = captures.folder.as_ref().unwrap();
        let (all, new) = look(folder, &HashSet::new()).unwrap();
        assert_eq!((all.len(), new.len()), (1, 1));
        assert!(is_automatic(&new[0].path));
        let (all, new) = look(folder, &all).unwrap();
        assert_eq!((all.len(), new.len()), (1, 0));
        let recording = Recording::open(&incidents[0].path).unwrap();
        assert_eq!(recording.header.moment, Some(60.0));
        assert!(recording.header.events.is_some());
        assert_eq!(recording.samples[0].elapsed, 30.0);
        assert_eq!(recording.samples.last().unwrap().elapsed, 84.0);
    }

    #[test]
    fn closing_saves_what_is_there() {
        let folder = tempfile::tempdir().unwrap();
        let mut rule = Rule::new(Metric::Cpu, 50.0, 1);
        rule.on = true;
        let settings = settings(vec![rule]);
        let mut captures = Captures::new(Some(folder.path()), &settings);
        let mut history = History::new(SECOND);
        let sample = sample(0, 60.0);
        let info = SystemInfo::default();
        captures.observe(&sample, None, &info, &Devices::default(), &settings);
        history.push(sample, SECOND);
        captures.close(&history);
        assert_eq!(
            list(&folder.path().join("captures"), KEPT).unwrap().len(),
            1
        );
    }

    #[test]
    fn the_moment_of_a_long_rule_is_in_its_file() {
        let folder = tempfile::tempdir().unwrap();
        let mut rule = Rule::new(Metric::Cpu, 50.0, 30);
        rule.on = true;
        let settings = settings(vec![rule]);
        let mut captures = Captures::new(Some(folder.path()), &settings);
        let mut history = History::new(20 * SECOND);
        let info = SystemInfo::default();
        for second in 0..40 {
            let sample = sample(second, 60.0);
            captures.observe(&sample, None, &info, &Devices::default(), &settings);
            history.push(sample, SECOND);
        }
        captures.close(&history);
        let incidents = list(captures.folder.as_ref().unwrap(), KEPT).unwrap();
        let recording = Recording::open(&incidents[0].path).unwrap();
        let first = recording.samples[0].elapsed;
        assert_eq!((first, recording.header.moment), (19.0, Some(19.0)));
    }

    #[test]
    fn a_processor_that_is_held_back_is_announced() {
        let mut rule = Rule::new(Metric::CpuLimited, 1.0, 1);
        (rule.on, rule.alert_only) = (true, true);
        let settings = settings(vec![rule]);
        let mut captures = Captures::new(Some(Path::new("unused")), &settings);
        let info = SystemInfo::default();
        let mut announce = |second, percent| {
            let mut sample = sample(second, 5.0);
            sample.cpu.performance_limit = percent;
            captures.observe(&sample, None, &info, &Devices::default(), &settings)
        };
        assert!(announce(0, None).is_empty());
        assert!(announce(10, Some(100.0)).is_empty());
        let announced = announce(20, Some(80.0));
        assert!(
            format!("{announced:?}").contains("CPU held back for 1 s"),
            "{announced:?}"
        );
    }

    #[test]
    fn an_address_is_only_a_number_outside_the_preferences() {
        let mut rule = Rule::new(Metric::ProbeTimeout, 1.0, 2);
        (rule.on, rule.program) = (true, "intranet.example.com".into());
        let mut settings = settings(vec![rule]);
        settings.probe_targets = vec!["1.1.1.1".into(), "intranet.example.com".into()];
        let mut captures = Captures::new(Some(Path::new("unused")), &settings);
        let (info, devices) = (SystemInfo::default(), Devices::default());
        for second in 0..2 {
            let answer = ("intranet.example.com".to_owned(), ProbeOutcome::Timeout);
            captures.answers.push(answer);
            captures.observe(&sample(second, 5.0), None, &info, &devices, &settings);
        }
        let expected = "Address 2 did not answer 2 times in a row";
        assert_eq!(captures.notes[0].text, expected);
        assert_eq!(captures.pending[0].header.reason, expected);
        assert_eq!(captures.pending[0].header.resource, "network");
    }

    #[test]
    fn a_service_that_stops_is_announced() {
        use std::sync::atomic::{AtomicBool, Ordering};
        static STOPS: AtomicBool = AtomicBool::new(false);
        fn read() -> Option<Vec<Service>> {
            let stopped = STOPS.load(Ordering::Relaxed);
            // Longer than a few samples take.
            thread::sleep(Duration::from_millis(40));
            Some(vec![Service {
                name: "Spooler".into(),
                title: String::new(),
                state: if stopped { "stopped" } else { "running" },
                pid: None,
                start: None,
                triggered: false,
                stoppable: true,
            }])
        }
        let mut rule = Rule::new(Metric::ServiceStop, 1.0, 10);
        (rule.on, rule.program) = (true, "spooler".into());
        let settings = settings(vec![rule]);
        let mut captures = Captures::new(None, &settings);
        captures.read_services = Some(read);
        let (info, devices) = (SystemInfo::default(), Devices::default());
        for second in 0..200 {
            STOPS.store(second > 20, Ordering::Relaxed);
            let sample = sample(second, 5.0);
            let announced = captures.observe(&sample, Some(&[]), &info, &devices, &settings);
            if let Some(text) = announced.first() {
                assert!(second > 20);
                assert_eq!(text, "The service spooler has been stopped for 10 s");
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("nothing was announced");
    }

    #[test]
    fn alerts_are_announced_and_save_nothing() {
        let mut rule = Rule::new(Metric::Cpu, 50.0, 1);
        (rule.on, rule.alert_only) = (true, true);
        let settings = settings(vec![rule]);
        let mut captures = Captures::new(Some(Path::new("unused")), &settings);
        let info = SystemInfo::default();
        let devices = Devices::default();
        let announced = captures.observe(&sample(0, 60.0), None, &info, &devices, &settings);
        assert_eq!(announced, ["CPU above 50% for 1 s, peak 60.0%"]);
        assert!(captures.pending.is_empty() && captures.marks().is_empty());
        assert!(matches!(captures.notes[0].outcome, Outcome::Alert));
    }

    #[test]
    fn only_old_automatic_captures_are_deleted() {
        let folder = tempfile::tempdir().unwrap();
        let names = ["capture-1", "capture-2", "capture-3", "mine"];
        for name in names {
            fs::write(folder.path().join(format!("{name}.{EXTENSION}")), "").unwrap();
        }
        fs::write(folder.path().join("capture-notes.txt"), "").unwrap();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let (_, second) = files(folder.path()).unwrap().swap_remove(2);
            // Another program holds one of the old ones, which keeps no other.
            let held = fs::File::options().read(true).share_mode(1).open(&second);
            assert!(forget_old(folder.path(), 0).is_err());
            assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 3);
            drop(held);
            for name in names {
                fs::write(folder.path().join(format!("{name}.{EXTENSION}")), "").unwrap();
            }
        }
        forget_old(folder.path(), 1).unwrap();
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 3);
        assert_eq!(files(folder.path()).unwrap().len(), 2);
        assert!(files(&folder.path().join("none")).unwrap().is_empty());
        // None of them is a real recording.
        assert!(list(folder.path(), KEPT).unwrap().is_empty());
        for number in 0..3 {
            let path = folder.path().join(format!("{number}.{EXTENSION}"));
            Header::default().save(&path, &[]).unwrap();
        }
        assert_eq!(list(folder.path(), KEPT).unwrap().len(), 3);
    }

    #[test]
    fn each_kind_of_rule_tells_what_happened() {
        let mut settings = settings(Vec::new());
        settings.probe_targets = vec!["1.1.1.1".into(), "example.com".into()];
        let app = Some("app.exe");
        for (metric, limit, program, peak, expected) in [
            (
                Metric::NotResponding,
                1.0,
                app,
                1.0,
                "app.exe did not respond for 5 s",
            ),
            (
                Metric::ProgramExit,
                1.0,
                app,
                1.0,
                "app.exe has not run for 5 s",
            ),
            (
                Metric::ProbeSlow,
                200.0,
                Some("example.com"),
                250.4,
                "Address 2 took longer than 200 ms 5 times in a row, at most 250 ms",
            ),
            (
                Metric::DiskSpace,
                10.0,
                None,
                3.52,
                "Disk free space is below 10 GiB: 3.5 GiB",
            ),
            (
                Metric::AnyDiskSpace,
                10.0,
                Some("D:\\"),
                3.52,
                "Disk (D:) free space is below 10 GiB: 3.5 GiB",
            ),
            (
                Metric::ProgramMemory,
                100.0,
                app,
                120.0,
                "app.exe memory above 100 MiB for 5 s, peak 120.0 MiB",
            ),
            (
                Metric::ServiceNetwork,
                10.0,
                app,
                12.0,
                "app.exe network above 10 Mbit/s for 5 s, peak 12.0 Mbit/s",
            ),
            (
                Metric::ProgramCpu,
                50.0,
                app,
                60.0,
                "app.exe CPU above 50% of one processor for 5 s, peak 60.0%",
            ),
        ] {
            let mut rule = Rule::new(metric, limit, 5);
            rule.program = program.unwrap_or_default().into();
            let fired = Fired {
                rule,
                program: program.map(Arc::from),
                peak,
                peak_at: 0.0,
            };
            assert_eq!(describe(&fired, &Devices::default(), &settings), expected);
        }
    }
}
