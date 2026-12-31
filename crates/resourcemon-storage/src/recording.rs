//! Samples as compressed JSON: a header line, and then one line for each sample.
//!
//! The database keeps recent samples this way, and an incident file is one recording. People exchange those files, so
//! reading one trusts nothing in it.

use std::{
    collections::HashSet,
    fs::File,
    io::{self, BufRead, BufReader, BufWriter, Error, ErrorKind, Read, Write},
    path::Path,
    sync::Arc,
    time::SystemTime,
};

use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use resourcemon_core::{Events, MAX_HISTORY_SAMPLES, ProbeOutcome, SystemInfo, SystemSample};
use serde::{Deserialize, Serialize};

const FORMAT: &str = "resourcemon-recording";
const VERSION: u32 = 1;
const MAX_FILE: u64 = 64 << 20;
const MAX_CONTENT: u64 = 256 << 20;
const MAX_LINE: u64 = 1 << 20;
/// Entries of one list in a sample, such as its volumes.
const MAX_ENTRIES: usize = 4_096;
/// Numbers of all samples together. The longest history of a computer with 512 processors has half as many.
const MAX_NUMBERS: usize = 8_000_000;
const MAX_NAME: usize = 1_024;
/// Events of Windows in one file, as in WinMon.
pub const MAX_EVENTS: usize = 500;
/// Windows has two that matter here.
const MAX_LOGS: usize = 8;
/// How many disks can be shown.
const MAX_DISKS: usize = 4;

/// Replaces a file in one step, so that a crash or a power cut leaves either the old one or the new one.
pub fn replace(path: &Path, write: impl FnOnce(&File) -> io::Result<()>) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".tmp");
    let temporary = path.with_file_name(name);
    let written = File::create(&temporary)
        .and_then(|file| write(&file).and_then(|()| file.sync_all()))
        .and_then(|()| std::fs::rename(&temporary, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
}

/// What a recording is about.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Header {
    pub saved: Option<SystemTime>,
    /// Why it was saved, such as the rule that fired.
    pub reason: String,
    /// The resource and the moment to show first, in the elapsed seconds of its samples.
    pub resource: String,
    /// The volumes that were shown as the first disk, the second and so on, with nothing for none. Empty in older files.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub disks: Vec<String>,
    pub moment: Option<f64>,
    /// The time between two samples, in milliseconds.
    pub interval_ms: u32,
    pub info: SystemInfo,
    /// What the system wrote down in that time. `None` if nobody looked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub events: Option<Events>,
}

/// The first line.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct First {
    format: String,
    version: u32,
    header: Header,
}

#[derive(Debug, Default)]
pub struct Recording {
    pub header: Header,
    /// In order of their elapsed seconds, which are all different.
    pub samples: Vec<SystemSample>,
}

fn invalid(text: &str) -> Error {
    Error::new(ErrorKind::InvalidData, text)
}

impl Header {
    /// Writes a recording with this header.
    pub fn write<'a>(
        &self,
        to: impl Write,
        samples: impl IntoIterator<Item = &'a SystemSample>,
    ) -> io::Result<()> {
        let mut to = GzEncoder::new(to, Compression::default());
        let first = First {
            format: FORMAT.into(),
            version: VERSION,
            header: self.clone(),
        };
        serde_json::to_writer(&mut to, &first)?;
        to.write_all(b"\n")?;
        for sample in samples {
            serde_json::to_writer(&mut to, sample)?;
            to.write_all(b"\n")?;
        }
        to.finish()?.flush()
    }

    /// Saves an incident. The file at `path` is replaced only once the new one is complete.
    pub fn save(&self, path: &Path, samples: &[SystemSample]) -> io::Result<()> {
        replace(path, |file| self.write(BufWriter::new(file), samples))
    }

    /// Reads only what an incident file is about.
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::read(open(path)?)
    }

    pub fn read(from: impl Read) -> io::Result<Self> {
        Lines::new(from).header()
    }
}

impl Recording {
    /// Opens an incident file.
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::read(open(path)?)
    }

    pub fn read(from: impl Read) -> io::Result<Self> {
        let mut lines = Lines::new(from);
        let header = lines.header()?;
        let mut names = Names::default();
        let mut samples: Vec<SystemSample> = Vec::new();
        let mut numbers = 0;
        while let Some(line) = lines.next()? {
            if samples.len() == MAX_HISTORY_SAMPLES {
                return Err(invalid("the recording has too many readings"));
            }
            let mut sample: SystemSample = serde_json::from_slice(line)?;
            numbers += check(&sample)?;
            if numbers > MAX_NUMBERS {
                return Err(invalid("the recording is too large"));
            }
            let last = samples
                .last()
                .map_or(f64::NEG_INFINITY, |last| last.elapsed);
            if sample.elapsed <= last {
                return Err(invalid("the readings are not in order"));
            }
            names.share(&mut sample);
            samples.push(sample);
        }
        Ok(Self { header, samples })
    }
}

fn open(path: &Path) -> io::Result<File> {
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > MAX_FILE {
        return Err(invalid("the file is too large"));
    }
    Ok(file)
}

/// The lines of a compressed text, none of them longer than it may be.
struct Lines<R: Read> {
    from: BufReader<io::Take<GzDecoder<BufReader<io::Take<R>>>>>,
    line: Vec<u8>,
}

impl<R: Read> Lines<R> {
    fn new(from: R) -> Self {
        let content = GzDecoder::new(BufReader::new(from.take(MAX_FILE)));
        Self {
            from: BufReader::new(content.take(MAX_CONTENT)),
            line: Vec::new(),
        }
    }

    fn next(&mut self) -> io::Result<Option<&[u8]>> {
        self.line.clear();
        let read = (&mut self.from)
            .take(MAX_LINE)
            .read_until(b'\n', &mut self.line)?;
        match self.line.last() {
            None => Ok(None),
            Some(b'\n') => Ok(Some(&self.line[..read - 1])),
            Some(_) => Err(invalid("the recording is too large or incomplete")),
        }
    }

    fn header(&mut self) -> io::Result<Header> {
        let foreign = || invalid("this is not a ResourceMon recording");
        let line = self.next().map_err(|_| foreign())?.ok_or_else(foreign)?;
        let first: First = serde_json::from_slice(line).map_err(|_| foreign())?;
        if first.format != FORMAT {
            return Err(foreign());
        }
        if first.version != VERSION {
            return Err(invalid(
                "a newer version of ResourceMon made this recording",
            ));
        }
        let mut header = first.header;
        header.moment = header.moment.filter(|moment| moment.is_finite());
        header.interval_ms = header.interval_ms.clamp(100, 60_000);
        header.disks.truncate(MAX_DISKS);
        let info = &mut header.info;
        let texts = [
            &mut header.reason,
            &mut header.resource,
            &mut info.os,
            &mut info.architecture,
            &mut info.cpu_model,
        ];
        for text in texts.into_iter().chain(&mut header.disks) {
            *text = text.chars().take(MAX_NAME).collect();
        }
        if let Some(events) = &mut header.events {
            events.limit(MAX_EVENTS);
            events.logs.truncate(MAX_LOGS);
            let long = |text: &str| text.len() > MAX_NAME;
            let failures = events
                .list
                .iter()
                .filter_map(|event| event.failure.as_ref());
            let mut texts = failures.flat_map(|failure| {
                [
                    &failure.app,
                    &failure.app_version,
                    &failure.module,
                    &failure.module_version,
                    &failure.code,
                    &failure.offset,
                ]
            });
            if texts.any(|text| long(text))
                || events.list.iter().any(|event| long(&event.source))
                || events.logs.iter().any(|log| long(&log.name))
            {
                return Err(invalid("the recording has impossible events"));
            }
        }
        Ok(header)
    }
}

/// Refuses readings that no collector makes and that calculations do not expect. Returns how many numbers and names
/// there are.
fn check(sample: &SystemSample) -> io::Result<usize> {
    let mut numbers: Vec<Option<f64>> = vec![
        Some(sample.elapsed),
        sample.cpu.clock_mhz,
        sample.cpu.temperature.map(f64::from),
    ];
    let mut names: Vec<&str> = Vec::new();
    let cpu = &sample.cpu;
    let more = [
        cpu.total,
        cpu.kernel,
        cpu.user,
        cpu.power,
        cpu.performance_limit,
        sample.memory.pressure,
    ];
    numbers.extend(more.map(|value| value.map(f64::from)));
    for zone in &cpu.zones {
        numbers.push(Some(f64::from(zone.celsius)));
        names.push(&zone.name);
    }
    for sensor in &sample.board {
        numbers.push(Some(f64::from(sensor.value)));
        names.push(&sensor.name);
    }
    numbers.extend(
        sample
            .cpu
            .logical
            .iter()
            .map(|value| Some(f64::from(*value))),
    );
    for disk in &sample.disks {
        numbers.extend([disk.read, disk.write, disk.response_ms, disk.queue]);
        numbers.push(disk.active.map(f64::from));
        numbers.push(disk.temperature.map(f64::from));
        names.extend([&*disk.id, &*disk.name]);
        for user in disk.users.iter().flatten() {
            numbers.extend([user.read, user.write].map(|value| Some(f64::from(value))));
            names.push(&user.name);
        }
    }
    for network in &sample.networks {
        numbers.extend([network.receive, network.transmit]);
        names.push(&network.id);
    }
    for gpu in &sample.gpus {
        numbers.push(gpu.clock_mhz);
        let all = [
            gpu.usage,
            gpu.temperature,
            gpu.power_percent,
            gpu.power,
            gpu.warning,
            gpu.maximum,
        ];
        numbers.extend(all.map(|value| value.map(f64::from)));
        names.extend([&*gpu.id, &*gpu.name]);
        names.extend(gpu.engine.as_deref());
    }
    if let Some(ProbeOutcome::Reply(milliseconds)) = sample.probe.map(|probe| probe.outcome) {
        numbers.push(Some(milliseconds));
    }
    names.extend(sample.apps.top.iter().map(|app| &*app.name));
    numbers.push(sample.stalled.map(f64::from));
    names.extend(sample.hung.iter().flatten().map(|name| &**name));
    let processes = sample.apps.cpu_processes.as_deref().unwrap_or_default();
    for process in processes {
        numbers.push(Some(f64::from(process.percent)));
        names.push(&process.name);
    }
    let changes = sample.changes.iter();
    let changed = changes.flat_map(|all| [&all.started.named, &all.ended.named]);
    let before = names.len();
    names.extend(changed.flatten().map(|(name, _)| &**name));
    let changed = names.len() - before;
    let lists = [
        changed,
        sample.hung.iter().flatten().count(),
        sample.cpu.logical.len(),
        sample.cpu.zones.len(),
        sample.board.len(),
        sample.disks.len(),
        sample
            .disks
            .iter()
            .flat_map(|disk| &disk.users)
            .map(|users| users.len())
            .sum(),
        sample.networks.len(),
        sample.gpus.len(),
        sample.apps.top.len(),
        processes.len(),
    ];
    let count = numbers.len() + names.len();
    // Earlier runs have negative elapsed seconds, but never by more than some years.
    let sane = numbers
        .into_iter()
        .flatten()
        .all(|number| number.is_finite() && number.abs() < 1e15)
        && names.iter().all(|name| name.len() <= MAX_NAME)
        && lists.iter().all(|entries| *entries <= MAX_ENTRIES);
    sane.then_some(count)
        .ok_or_else(|| invalid("the recording has impossible readings"))
}

/// Lets thousands of samples share the names that they all repeat.
#[derive(Default)]
pub struct Names(HashSet<Arc<str>>);

impl Names {
    pub fn share(&mut self, sample: &mut SystemSample) {
        let disks = sample.disks.iter_mut();
        let disks = disks.flat_map(|disk| {
            let users = disk.users.iter_mut().flatten();
            let users = users.map(|user| &mut user.name);
            [&mut disk.id, &mut disk.name].into_iter().chain(users)
        });
        let networks = sample.networks.iter_mut().map(|network| &mut network.id);
        let gpus = sample.gpus.iter_mut();
        let gpus = gpus.flat_map(|gpu| {
            let named = [&mut gpu.id, &mut gpu.name].into_iter();
            named.chain(&mut gpu.engine)
        });
        let apps = sample.apps.top.iter_mut().map(|app| &mut app.name);
        let zones = sample.cpu.zones.iter_mut().map(|zone| &mut zone.name);
        let board = sample.board.iter_mut().map(|sensor| &mut sensor.name);
        let changes = sample.changes.iter_mut();
        let changed = changes.flat_map(|all| [&mut all.started.named, &mut all.ended.named]);
        let changed = changed.flat_map(|named| named.iter_mut().map(|(name, _)| name));
        let hung = sample.hung.iter_mut().flatten();
        let processes = sample.apps.cpu_processes.iter_mut().flatten();
        let processes = processes.map(|process| &mut process.name);
        let others = zones.chain(board).chain(changed).chain(hung);
        let others = others.chain(processes);
        for name in disks.chain(networks).chain(gpus).chain(apps).chain(others) {
            match self.0.get(&**name) {
                Some(known) => *name = known.clone(),
                None => {
                    self.0.insert(name.clone());
                }
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use std::time::Duration;

    use resourcemon_core::{
        Apps, DiskSample, Event, EventKind, Failure, LogState, ProcessSample, Usage,
    };

    use super::*;

    pub fn sample(elapsed: f64) -> SystemSample {
        let mut sample = SystemSample {
            elapsed,
            time: Some(SystemTime::UNIX_EPOCH + Duration::from_secs_f64(1e6 + elapsed)),
            disks: vec![DiskSample {
                id: "C:\\".into(),
                read: Some(5.0),
                ..Default::default()
            }],
            apps: Apps::new(&[ProcessSample {
                name: "chrome.exe".into(),
                usage: Usage {
                    cpu: Some(3.5),
                    ..Default::default()
                },
                ..Default::default()
            }]),
            ..Default::default()
        };
        sample.cpu.total = Some(12.5);
        sample
    }

    fn written(samples: &[SystemSample]) -> Vec<u8> {
        let mut bytes = Vec::new();
        Header::default().write(&mut bytes, samples).unwrap();
        bytes
    }

    fn problem(bytes: &[u8]) -> String {
        Recording::read(bytes).unwrap_err().to_string()
    }

    fn compressed(text: &str) -> Vec<u8> {
        let mut to = GzEncoder::new(Vec::new(), Compression::fast());
        to.write_all(text.as_bytes()).unwrap();
        to.finish().unwrap()
    }

    #[test]
    fn answers_of_addresses_are_kept_and_checked() {
        let with = |milliseconds| {
            let mut sample = sample(1.0);
            sample.probe = Some(resourcemon_core::ProbeReading {
                target: 2,
                outcome: ProbeOutcome::Reply(milliseconds),
            });
            sample
        };
        let read = Recording::read(&*written(&[with(12.5)])).unwrap();
        assert_eq!(read.samples[0].probe, with(12.5).probe);
        assert!(problem(&written(&[with(1e300)])).contains("impossible"));
    }

    #[test]
    fn an_incident_comes_back_as_it_was_saved() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("captures").join("a.rmincident");
        let header = Header {
            reason: "CPU above 90%".into(),
            moment: Some(2.0),
            interval_ms: 1_000,
            ..Default::default()
        };
        let mut samples = [sample(1.0), sample(2.0)];
        // Without the traffic of programs, a sample looks as before it was kept.
        assert!(
            !serde_json::to_string(&samples[0].apps)
                .unwrap()
                .contains("network")
        );
        samples[1].apps = Apps::new(&[ProcessSample {
            name: "chrome.exe".into(),
            usage: Usage {
                received: Some(4e6),
                ..Default::default()
            },
            ..Default::default()
        }]);
        header.save(&path, &samples).unwrap();
        assert_eq!(Header::open(&path).unwrap().reason, "CPU above 90%");
        let read = Recording::open(&path).unwrap();
        assert_eq!(read.header.moment, Some(2.0));
        // Unavailable readings are not equal to themselves, so compare the texts.
        assert_eq!(format!("{:?}", read.samples), format!("{samples:?}"));
        let names = [0, 1].map(|index| &read.samples[index].apps.top[0].name);
        assert!(Arc::ptr_eq(names[0], names[1]));
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1
        );
    }

    #[test]
    fn events_of_windows_come_back_within_limits() {
        let event = |app: &str| Event {
            time: SystemTime::UNIX_EPOCH + Duration::from_secs(5),
            kind: EventKind::Hang,
            source: "Application Hang".into(),
            id: 1002,
            failure: Some(Failure {
                app: app.into(),
                ..Default::default()
            }),
        };
        let file = |list: Vec<Event>| {
            let logs = vec![LogState {
                name: "System".into(),
                complete: true,
                ..Default::default()
            }];
            let header = Header {
                events: Some(Events { list, logs }),
                ..Default::default()
            };
            let mut written = Vec::new();
            header.write(&mut written, []).unwrap();
            written
        };
        let read = |list| {
            Recording::read(&*file(list))
                .unwrap()
                .header
                .events
                .unwrap()
        };
        let few = read(vec![event("a.exe")]);
        assert_eq!(few.list, [event("a.exe")]);
        assert!(few.logs[0].complete && few.logs[0].name == "System");
        let many = read(vec![event("a.exe"); MAX_EVENTS + 1]);
        assert_eq!(many.list.len(), MAX_EVENTS);
        assert!(many.logs[0].limited && !many.logs[0].complete);
        let long = "x".repeat(MAX_NAME + 1);
        assert!(problem(&file(vec![event(&long)])).contains("impossible"));
        // A file from before has none.
        assert!(
            Recording::read(&*written(&[sample(1.0)]))
                .unwrap()
                .header
                .events
                .is_none()
        );
    }

    #[test]
    fn started_and_ended_processes_are_kept_and_checked() {
        use resourcemon_core::{Changed, Changes};
        let with = |name: &str| {
            let mut sample = sample(1.0);
            sample.changes = Some(Changes {
                started: Changed::new((0..12).map(|id| (name.into(), id)).collect()),
                ended: Changed::default(),
            });
            sample
        };
        let read = Recording::read(&*written(&[with("new.exe")])).unwrap();
        assert_eq!(read.samples[0].changes, with("new.exe").changes);
        let changes = read.samples[0].changes.as_ref().unwrap();
        assert_eq!(
            (changes.started.named.len(), changes.started.others),
            (10, 2)
        );
        let [first, .., last] = &*changes.started.named else {
            panic!("ten names");
        };
        assert!(std::sync::Arc::ptr_eq(&first.0, &last.0), "shared");
        let long = "x".repeat(MAX_NAME + 1);
        assert!(problem(&written(&[with(&long)])).contains("impossible"));
        // A file from before does not know it, which is not the same as that nothing changed.
        let read = Recording::read(&*written(&[sample(1.0)])).unwrap();
        assert_eq!(read.samples[0].changes, None);
    }

    #[test]
    fn single_processes_are_checked_and_share_their_names() {
        let with = |name: &str, count: usize| {
            let mut sample = sample(1.0);
            let busy = Apps::new(&[ProcessSample {
                name: name.into(),
                usage: Usage {
                    cpu: Some(5.0),
                    ..Default::default()
                },
                ..Default::default()
            }]);
            let process = busy.cpu_processes.unwrap()[0].clone();
            sample.apps.cpu_processes = Some(vec![process; count].into());
            sample
        };
        let mut later = with("busy.exe", 1);
        later.elapsed = 2.0;
        let read = Recording::read(&*written(&[with("busy.exe", 1), later])).unwrap();
        let names = [0, 1].map(|at| &read.samples[at].apps.cpu_processes.as_ref().unwrap()[0].name);
        assert!(Arc::ptr_eq(names[0], names[1]), "shared");
        let long = "x".repeat(MAX_NAME + 1);
        assert!(problem(&written(&[with(&long, 1)])).contains("impossible"));
        assert!(problem(&written(&[with("", MAX_ENTRIES + 1)])).contains("impossible"));
    }

    #[test]
    fn long_texts_of_a_computer_are_cut() {
        let mut header = Header::default();
        header.info.os = "x".repeat(5_000);
        let mut bytes = Vec::new();
        header.write(&mut bytes, []).unwrap();
        let read = Recording::read(&*bytes).unwrap();
        assert_eq!(read.header.info.os.len(), MAX_NAME);
    }

    #[test]
    fn other_files_are_refused() {
        assert!(problem(b"").contains("not a ResourceMon"));
        assert!(problem(b"hello").contains("not a ResourceMon"));
        assert!(problem(&compressed("{}\n")).contains("not a ResourceMon"));
        let newer = "{\"format\":\"resourcemon-recording\",\"version\":2}\n";
        assert!(problem(&compressed(newer)).contains("newer version"));
    }

    #[test]
    fn damaged_and_impossible_recordings_are_refused() {
        let whole = written(&[sample(1.0), sample(2.0)]);
        assert!(Recording::read(&whole[..whole.len() - 20]).is_err());
        assert!(problem(&written(&[sample(2.0), sample(1.0)])).contains("order"));
        let mut huge = sample(1.0);
        huge.disks[0].read = Some(1e300);
        assert!(problem(&written(&[huge])).contains("impossible"));
        let mut long = sample(1.0);
        long.disks[0].id = "x".repeat(5_000).into();
        assert!(problem(&written(&[long])).contains("impossible"));
    }

    #[test]
    fn a_small_file_cannot_become_a_large_text() {
        let header = "{\"format\":\"resourcemon-recording\",\"version\":1}\n";
        let bomb = compressed(&(header.to_owned() + &" ".repeat(4 << 20)));
        assert!(bomb.len() < 1 << 16);
        assert!(problem(&bomb).contains("too large"));
    }

    #[test]
    fn a_small_file_cannot_become_millions_of_devices() {
        let mut text = "{\"format\":\"resourcemon-recording\",\"version\":1}\n".to_owned();
        let disks = vec!["{}"; MAX_ENTRIES].join(",");
        for second in 0..1_000 {
            text += &format!("{{\"elapsed\":{second},\"disks\":[{disks}]}}\n");
        }
        let bomb = compressed(&text);
        assert!(bomb.len() < 1 << 20, "{}", bomb.len());
        assert!(problem(&bomb).contains("too large"));
        // The longest history of a large server fits.
        let mut large = sample(1.0);
        large.cpu.logical = vec![1.0; 512];
        assert!(check(&large).unwrap() * MAX_HISTORY_SAMPLES < MAX_NUMBERS);
    }

    #[test]
    fn the_number_of_readings_is_limited() {
        let samples: Vec<_> = (0..=MAX_HISTORY_SAMPLES)
            .map(|second| SystemSample {
                elapsed: second as f64,
                ..Default::default()
            })
            .collect();
        assert!(problem(&written(&samples)).contains("too many"));
        let read = Recording::read(&written(&samples[1..])[..]).unwrap();
        assert_eq!(read.samples.len(), MAX_HISTORY_SAMPLES);
    }
}
