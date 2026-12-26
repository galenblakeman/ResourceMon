use std::{
    collections::HashSet,
    process::ExitCode,
    sync::Arc,
    time::{Duration, Instant},
};

use resourcemon_collectors::{
    SystemCollector,
    background::{self, Board, Live, Processor, Publisher, Requests, Stop, Traffic},
};
use resourcemon_core::{Collector, Sampler, Snapshot, SystemInfo, SystemSample};
use resourcemon_monitor::{Devices, Monitoring, recorder::Recorder};
use resourcemon_storage::{Header, Storage};

/// How often traffic and temperature are published.
const PUBLISH: Duration = Duration::from_secs(1);
/// How often everything is read for the history, as in WinMon. Every second would take twice the processor time.
const RECORD: Duration = Duration::from_secs(2);
/// Samples that are saved together, about once a minute. A crash can lose as many.
const TOGETHER: usize = 30;

pub fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let done = match &arguments[..] {
        [word, user] if word == "run" && background::is_user(user) => {
            background::run(work).map_err(|error| (1, error))
        }
        _ => background::change(&arguments),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, error)) => {
            eprintln!("{}.", error.trim_end().trim_end_matches('.'));
            // The app needs the whole number.
            std::process::exit(code)
        }
    }
}

/// Fails only if the machine cannot be read at all. `new` runs on the sampling thread.
struct Machine(Option<SystemCollector>);

impl Collector for Machine {
    fn collect(&mut self) -> Snapshot {
        let machine = self.0.as_mut().map(Collector::collect);
        machine.unwrap_or_default()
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

fn work(stop: &Stop) -> Result<(), String> {
    let user = std::env::args().nth(2).unwrap_or_default();
    let began = Instant::now();
    let publisher = Publisher::start(&user)?;
    let mut notes = Vec::new();
    let mut or_note = |what: &str, error: String| {
        notes.push(format!(
            "{what}: {}",
            error.trim_end().trim_end_matches('.')
        ));
    };
    let traffic = Traffic::start("ResourceMon network traffic")
        .map_err(|error| or_note("Traffic is not counted", error))
        .ok();
    let mut disks = Requests::start("ResourceMon disk use")
        .map_err(|error| or_note("Disk use by program is not counted", error))
        .ok();
    let mut processor = Processor::open()
        .map_err(|error| or_note("The processor's temperature is not read", error))
        .ok();
    let mut board = Board::open()
        .map_err(|error| or_note("The sensors of the main board are not read", error))
        .ok();
    let folder = background::history().ok_or("there is no folder for history")?;
    let mut recorder = Recorder::new(Storage::open(&folder, None, || {}));
    let mut detail = Detail::default();
    let settings = Monitoring::default();
    let sampler = Sampler::start(RECORD, || Machine(SystemCollector::new().ok()), || {});
    let sampler = sampler.map_err(|error| error.to_string())?;
    loop {
        let mut live = Live {
            version: Some(env!("CARGO_PKG_VERSION").into()),
            elapsed: began.elapsed().as_secs_f64(),
            processor: processor.as_ref().and_then(Processor::temperature),
            power: processor.as_mut().and_then(Processor::power),
            board: board.as_mut().map(Board::read).unwrap_or_default(),
            traffic: traffic.as_ref().and_then(Traffic::read),
            disks: disks.as_mut().and_then(Requests::read),
            notes: notes.clone(),
        };
        live.notes.extend(recorder.storage.problem());
        publisher.set(&live);
        sampler.drain(|snapshot| {
            let devices = Devices::new(&settings, &snapshot.system);
            recorder.observe(&snapshot.system, &devices, RECORD);
            detail.add(&snapshot, &recorder.storage);
            let processes = snapshot.processes.as_deref();
            recorder.count(&snapshot.system, processes, &snapshot.info, RECORD);
            if let Some(processes) = processes {
                let run: HashSet<u32> = processes.iter().map(|one| one.key.pid).collect();
                if let Some(traffic) = &traffic {
                    traffic.keep(|pid| run.contains(&pid));
                }
                if let Some(disks) = &disks {
                    disks.keep(|pid| run.contains(&pid));
                }
            }
        });
        if stop.wait(PUBLISH) {
            break;
        }
    }
    drop(sampler);
    detail.save(&recorder.storage);
    recorder.close();
    Ok(())
}
