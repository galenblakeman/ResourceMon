use std::{
    collections::HashSet,
    process::ExitCode,
    time::{Duration, Instant},
};

use resourcemon_collectors::{
    SystemCollector,
    background::{self, Live, Processor, Publisher, Stop, Traffic},
};
use resourcemon_core::{Collector, Sampler, Snapshot};
use resourcemon_monitor::{Devices, Monitoring, recorder::Recorder};
use resourcemon_storage::Storage;

/// How often traffic and temperature are published.
const PUBLISH: Duration = Duration::from_secs(1);
/// How often everything is read for the history. Averages do not need more, and it takes more time.
const RECORD: Duration = Duration::from_secs(5);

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
    let processor = Processor::open()
        .map_err(|error| or_note("The processor's temperature is not read", error))
        .ok();
    let folder = background::history().ok_or("there is no folder for history")?;
    let mut recorder = Recorder::new(Storage::open(&folder, None, || {}));
    let settings = Monitoring::default();
    let sampler = Sampler::start(RECORD, || Machine(SystemCollector::new().ok()), || {});
    let sampler = sampler.map_err(|error| error.to_string())?;
    loop {
        let mut live = Live {
            elapsed: began.elapsed().as_secs_f64(),
            processor: processor.as_ref().and_then(Processor::temperature),
            traffic: traffic.as_ref().and_then(Traffic::read),
            notes: notes.clone(),
        };
        live.notes.extend(recorder.storage.problem());
        publisher.set(&live);
        sampler.drain(|snapshot| {
            let devices = Devices::new(&settings, &snapshot.system);
            recorder.observe(&snapshot.system, &devices, RECORD);
            let processes = snapshot.processes.as_deref();
            recorder.count(&snapshot.system, processes, &snapshot.info, RECORD);
            if let (Some(traffic), Some(processes)) = (&traffic, processes) {
                let run: HashSet<u32> = processes.iter().map(|one| one.key.pid).collect();
                traffic.keep(|pid| run.contains(&pid));
            }
        });
        if stop.wait(PUBLISH) {
            break;
        }
    }
    drop(sampler);
    recorder.close();
    Ok(())
}
