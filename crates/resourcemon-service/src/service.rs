use std::{
    collections::HashSet,
    process::ExitCode,
    sync::Arc,
    time::{Duration, Instant},
};

use resourcemon_collectors::{
    SystemCollector,
    background::{self, Board, Live, Options, Processor, Publisher, Requests, Stop, Traffic},
};
use resourcemon_core::{
    Collector, History, ProcessSample, Sampler, SamplerStatus, Snapshot, SystemInfo, SystemSample,
};
use resourcemon_monitor::{Devices, Monitoring, recorder::Recorder};
use resourcemon_storage::{Header, Kept, Storage};

/// How often traffic and temperature are published.
const PUBLISH: Duration = Duration::from_secs(1);
/// Time for events to get from Windows to the counters after they are asked for.
const ARRIVE: Duration = Duration::from_millis(100);
/// How often everything is read for the history, as in WinMon. Every second would take twice the processor time.
const RECORD: Duration = Duration::from_secs(2);
/// How often everything is read without a history, only to forget the processes that ended.
const FORGET: Duration = Duration::from_secs(10);
/// Samples that are saved together, about once a minute. A crash can lose as many.
const TOGETHER: usize = 30;
/// Readings in memory to keep the seconds around a peak: those before it, a freeze, the longest peak and those after it.
const AROUND: Duration = Duration::from_secs(300);

pub fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match requested(&arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, error)) => {
            eprintln!("{}.", error.trim_end().trim_end_matches('.'));
            // The app needs the whole number.
            std::process::exit(code)
        }
    }
}

/// Runs as the service, or changes it. An error comes with an exit code.
fn requested(arguments: &[String]) -> Result<(), (i32, String)> {
    match arguments {
        [word, user, ..] if word == "run" && background::is_user(user) => {
            background::run(work).map_err(|error| (1, error))
        }
        // From the installer, which has no administrator rights and does not know the user's identifier.
        [word] if word == "ask-install" => {
            background::ask(background::Change::Install).map_err(|error| (1, error))
        }
        _ => background::change(arguments),
    }
}

/// Fails only if the machine cannot be read at all. `new` runs on the sampling thread.
struct Machine(Option<SystemCollector>);

impl Collector for Machine {
    fn collect(&mut self) -> Snapshot {
        let machine = self.0.as_mut().map(Collector::collect);
        machine.unwrap_or_default()
    }

    fn awake(&self) -> Option<Duration> {
        self.0.as_ref()?.awake()
    }
}

/// Readings that are not saved yet. Storage keeps the last hour of them.
#[derive(Default)]
struct Detail {
    samples: Vec<SystemSample>,
    info: Arc<SystemInfo>,
}

impl Detail {
    fn add(&mut self, snapshot: &Snapshot, storage: &Storage) {
        self.samples.push(snapshot.system.clone());
        self.info = snapshot.info.clone();
        if self.samples.len() >= TOGETHER {
            self.save(storage);
        }
    }

    fn save(&mut self, storage: &Storage) {
        let header = Header {
            interval_ms: RECORD.as_millis() as u32,
            info: SystemInfo::clone(&self.info),
            ..Default::default()
        };
        storage.record(header, std::mem::take(&mut self.samples));
    }
}

/// What only the service can read. Each part can be missing, and a note tells why.
struct Sources {
    traffic: Option<Traffic>,
    disks: Option<Requests>,
    processor: Option<Processor>,
    board: Option<Board>,
    notes: Vec<String>,
    /// When the last reading was, in seconds. The counters are complete until then.
    last: f64,
}

impl Sources {
    /// Only what the user wants.
    fn open(options: Options) -> Self {
        let mut notes = Vec::new();
        let mut or_note = |what: &str, error: String| {
            notes.push(format!(
                "{what}: {}",
                error.trim_end().trim_end_matches('.')
            ));
        };
        Self {
            traffic: wanted(options.network, || {
                Traffic::start("ResourceMon network traffic")
            })
            .map_err(|error| or_note("Traffic is not counted", error))
            .unwrap_or_default(),
            disks: wanted(options.disks, || Requests::start("ResourceMon disk use"))
                .map_err(|error| or_note("Disk use by program is not counted", error))
                .unwrap_or_default(),
            processor: wanted(options.sensors, Processor::open)
                .map_err(|error| or_note("The processor's temperature is not read", error))
                .unwrap_or_default(),
            board: wanted(options.sensors, Board::open)
                .map_err(|error| or_note("The sensors of the main board are not read", error))
                .unwrap_or_default(),
            notes,
            last: 0.0,
        }
    }

    fn read(&mut self, began: Instant) -> Live {
        if let Some(traffic) = &self.traffic {
            traffic.hand_over();
        }
        if let Some(disks) = &self.disks {
            disks.hand_over();
        }
        let now = background::clock();
        let elapsed = std::mem::replace(&mut self.last, began.elapsed().as_secs_f64());
        std::thread::sleep(ARRIVE);
        Live {
            version: Some(env!("CARGO_PKG_VERSION").into()),
            elapsed,
            traffic: self.traffic.as_mut().and_then(|traffic| traffic.read(now)),
            // After the reading, which counts them.
            traffic_lost: self.traffic.as_ref().map_or(0, Traffic::lost),
            disks: self.disks.as_mut().and_then(|disks| disks.read(now)),
            processor: self.processor.as_ref().and_then(Processor::temperature),
            power: self.processor.as_mut().and_then(Processor::power),
            board: self.board.as_mut().map(Board::read).unwrap_or_default(),
            notes: self.notes.clone(),
        }
    }

    /// Forgets the processes that ended.
    fn keep(&self, processes: &[ProcessSample]) {
        let run: HashSet<u32> = processes.iter().map(|one| one.key.pid).collect();
        if let Some(traffic) = &self.traffic {
            traffic.keep(|pid| run.contains(&pid));
        }
        if let Some(disks) = &self.disks {
            disks.keep(|pid| run.contains(&pid));
        }
    }
}

fn wanted<T, E>(on: bool, open: impl FnOnce() -> Result<T, E>) -> Result<Option<T>, E> {
    on.then(open).transpose()
}

/// The history that the service writes.
struct Record {
    recorder: Recorder,
    detail: Detail,
    settings: Monitoring,
    /// Only if the user wants the seconds around peaks.
    around: Option<History>,
    /// Whether the user wants the programs of each minute.
    minutes: bool,
}

impl Record {
    fn new(storage: Storage, options: Options) -> Self {
        Self {
            minutes: options.minutes,
            around: options.spikes.then(|| History::new(AROUND)),
            recorder: Recorder::new(storage),
            detail: Detail::default(),
            settings: Monitoring::default(),
        }
    }

    fn add(&mut self, snapshot: &Snapshot) {
        let devices = Devices::new(&self.settings, &snapshot.system);
        self.recorder
            .observe_all(&snapshot.system, &devices, RECORD);
        self.detail.add(snapshot, &self.recorder.storage);
        let processes = snapshot.processes.as_deref();
        self.recorder
            .count(&snapshot.system, processes, &snapshot.info, RECORD);
        if self.minutes {
            self.recorder.rank(&snapshot.system, RECORD);
        }
        if let Some(history) = &mut self.around {
            history.push(snapshot.system.clone(), RECORD);
            self.recorder
                .watch(history, processes, &snapshot.info, &devices, RECORD);
        }
    }

    fn close(mut self) {
        self.detail.save(&self.recorder.storage);
        if let Some(history) = &self.around {
            self.recorder.finish_spikes(history);
        }
        self.recorder.close();
    }
}

fn work(stop: &Stop) -> Result<(), String> {
    let arguments: Vec<String> = std::env::args().skip(2).collect();
    let user = arguments.first().cloned().unwrap_or_default();
    let options = Options::read(arguments.iter().skip(1).map(String::as_str));
    let began = Instant::now();
    let mut publisher = None;
    let mut sources = Sources::open(options);
    let folder = background::history().ok_or("there is no folder for history")?;
    let mut record = options.record.then(|| {
        let storage = Storage::open(&folder, None, || {});
        storage.keep(Kept {
            trends: options.trend_days,
            usage: options.usage_days,
            // None at all deletes those from before it was turned off.
            spikes: if options.spikes {
                options.trend_days
            } else {
                0
            },
            minutes: if options.minutes {
                options.trend_days
            } else {
                0
            },
            ..Default::default()
        });
        Record::new(storage, options)
    });
    let every = if options.record { RECORD } else { FORGET };
    let new = || {
        Machine(
            SystemCollector::new()
                .ok()
                .map(SystemCollector::without_programs),
        )
    };
    let sampler = Sampler::start(every, new, || {});
    let sampler = sampler.map_err(|error| error.to_string())?;
    let ended = publish_until(stop, PUBLISH, || {
        let mut live = sources.read(began);
        let problem = record.as_ref();
        let problem = problem.and_then(|record| record.recorder.storage.problem());
        live.notes.extend(problem);
        // Another program can hold the name of the pipe. The history goes on, and the pipe follows when the name is free.
        publisher = publisher.take().or_else(|| Publisher::start(&user).ok());
        if let Some(publisher) = &publisher {
            publisher.set(&live);
        }
        sampler.drain(|snapshot| {
            if let Some(record) = &mut record {
                record.add(&snapshot);
            }
            if let Some(processes) = &snapshot.processes {
                sources.keep(processes);
            }
        })
    });
    drop(sampler);
    if let Some(record) = record {
        record.close();
    }
    ended
}

/// Publishes at once and then again after each wait, until the service should stop or there are no more readings.
fn publish_until(
    stop: &Stop,
    every: Duration,
    mut publish: impl FnMut() -> SamplerStatus,
) -> Result<(), String> {
    let mut status = publish();
    while status == SamplerStatus::Running && !stop.wait(every) {
        status = publish();
    }
    match status {
        SamplerStatus::Running => Ok(()),
        // Windows then starts the service again.
        SamplerStatus::Stopped => Err("readings ended unexpectedly".into()),
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use resourcemon_core::{Apps, DiskSample};
    use resourcemon_storage::Reader;

    use super::*;

    #[test]
    fn publishing_ends_when_asked_or_without_readings() {
        let (sender, stop) = Stop::channel();
        let mut left = 3;
        let ended = publish_until(&stop, Duration::ZERO, || {
            left -= 1;
            match left {
                0 => SamplerStatus::Stopped,
                _ => SamplerStatus::Running,
            }
        });
        assert_eq!((left, ended.is_err()), (0, true), "Windows starts it again");
        drop(sender);
        let mut count = 0;
        let ended = publish_until(&stop, Duration::from_secs(60), || {
            count += 1;
            SamplerStatus::Running
        });
        assert_eq!((count, ended), (1, Ok(())));
    }

    #[test]
    fn samples_are_saved_together_and_the_rest_at_the_end() {
        let folder = tempfile::tempdir().unwrap();
        let mut record = Record::new(
            Storage::open(folder.path(), None, || {}),
            Options::default(),
        );
        let now = SystemTime::now();
        let count = TOGETHER + 2;
        for number in 0..count {
            let ago = RECORD * (count - number) as u32;
            let mut snapshot = Snapshot::default();
            snapshot.system.elapsed = number as f64 * RECORD.as_secs_f64();
            snapshot.system.time = Some(now - ago);
            snapshot.system.cpu.total = Some(number as f32);
            record.add(&snapshot);
        }
        assert_eq!(record.detail.samples.len(), 2, "these wait");
        record.close();
        let reader = Reader::open(folder.path(), None).unwrap().unwrap();
        let saved = reader.restore(now - Duration::from_secs(600), now).unwrap();
        assert_eq!(saved.header.interval_ms, 2_000);
        let cpu: Vec<_> = saved.samples.iter().map(|one| one.cpu.total).collect();
        let expected: Vec<_> = (0..count).map(|number| Some(number as f32)).collect();
        assert_eq!(cpu, expected);
    }

    #[test]
    fn a_freeze_and_the_programs_of_minutes_are_kept_only_if_the_user_wants_that() {
        for wanted in [true, false] {
            let folder = tempfile::tempdir().unwrap();
            let storage = Storage::open(folder.path(), None, || {});
            let options = Options {
                spikes: wanted,
                minutes: wanted,
                ..Options::default()
            };
            let mut record = Record::new(storage, options);
            let start = SystemTime::now() - Duration::from_secs(600);
            for second in (0..=60_u32).chain(90..150).step_by(2) {
                let mut snapshot = Snapshot::default();
                snapshot.system.elapsed = second.into();
                snapshot.system.time = Some(start + Duration::from_secs(second.into()));
                snapshot.system.stalled = (second == 91).then_some(28.0);
                let mut process = ProcessSample {
                    name: "a.exe".into(),
                    ..Default::default()
                };
                process.usage.cpu = Some(5.0);
                snapshot.system.apps = Apps::new(&[process]);
                record.add(&snapshot);
            }
            record.close();
            let reader = Reader::open(folder.path(), None).unwrap().unwrap();
            let peaks = reader.peaks().unwrap();
            let reasons: Vec<_> = peaks.iter().map(|peak| &*peak.reason).collect();
            let expected: &[&str] = if wanted {
                &["No readings for 28 s"]
            } else {
                &[]
            };
            assert_eq!(reasons, expected);
            let minutes = reader.minutes(0, i64::MAX).unwrap();
            assert_eq!(!minutes.is_empty(), wanted);
        }
    }

    #[test]
    fn every_volume_is_recorded_for_the_disks_of_the_user() {
        let folder = tempfile::tempdir().unwrap();
        let mut record = Record::new(
            Storage::open(folder.path(), None, || {}),
            Options::default(),
        );
        let mut snapshot = Snapshot::default();
        snapshot.system.time = Some(SystemTime::now());
        let ids = ["C:\\", "D:\\", "F:\\"].into_iter();
        snapshot.system.disks = ids
            .map(|id| DiskSample {
                id: id.into(),
                active: Some(5.0),
                ..Default::default()
            })
            .collect();
        record.add(&snapshot);
        record.close();

        // The app showed F: as the third disk a minute before.
        let own = tempfile::tempdir().unwrap();
        let mut recorder = Recorder::new(Storage::open(own.path(), None, || {}));
        let settings = Monitoring {
            third_disk: "F:\\".into(),
            ..Default::default()
        };
        snapshot.system.time = Some(SystemTime::now() - Duration::from_secs(60));
        let devices = Devices::new(&settings, &snapshot.system);
        recorder.observe(&snapshot.system, &devices, RECORD);
        recorder.close();
        let reader = Reader::open(own.path(), Some(folder.path()));
        let reader = reader.unwrap().unwrap();
        let found = reader.trends("third_disk_active_percent", 0).unwrap();
        let devices: Vec<_> = found.iter().map(|one| &*one.device).collect();
        assert_eq!(devices, ["F:\\", "F:\\"]);
    }

    /// Only requests that are refused, never a word of a change together with a real user.
    #[test]
    fn a_request_without_a_real_user_is_refused() {
        for words in [
            &[][..],
            &["run", "BU"],
            &["install", "BU"],
            &["format", "S-1-5-18"],
        ] {
            let words: Vec<String> = words.iter().map(|word| word.to_string()).collect();
            let (code, error) = requested(&words).unwrap_err();
            assert_eq!(code, 87, "{words:?}");
            assert!(!error.is_empty());
        }
    }

    #[test]
    fn a_machine_that_cannot_be_read_gives_empty_readings() {
        let snapshot = Machine(None).collect();
        assert!(snapshot.processes.is_none());
        assert_eq!(snapshot.system.cpu.total, None);
    }

    #[test]
    fn what_is_turned_off_is_not_opened_and_is_no_problem() {
        let off = Options::read(["no-network", "no-disks", "no-sensors"]);
        let sources = Sources::open(off);
        assert!(sources.traffic.is_none() && sources.disks.is_none());
        assert!(sources.processor.is_none() && sources.board.is_none());
        assert!(sources.notes.is_empty(), "{:?}", sources.notes);
    }

    #[test]
    fn without_sources_only_the_notes_are_published() {
        let mut sources = Sources {
            traffic: None,
            disks: None,
            processor: None,
            board: None,
            notes: vec!["no driver".into()],
            last: 0.0,
        };
        sources.keep(&[]);
        let live = sources.read(Instant::now());
        assert_eq!(live.version.as_deref(), Some(env!("CARGO_PKG_VERSION")));
        assert_eq!(live.notes, ["no driver"]);
        assert!(live.processor.is_none() && live.traffic.is_none() && live.disks.is_none());
    }
}
