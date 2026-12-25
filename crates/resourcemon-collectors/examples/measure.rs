//! Prints one real snapshot and what a pass costs: `cargo run --release --example measure -- [passes]`.

use std::{
    thread,
    time::{Duration, Instant},
};

use resourcemon_collectors::SystemCollector;
use resourcemon_core::{Collector, ProcessQuery, Program, arrange};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let passes = std::env::args()
        .nth(1)
        .map_or(Ok(20), |count| count.parse())?;
    let started = Instant::now();
    let mut collector = SystemCollector::new()?;
    println!("open: {:.1?}", started.elapsed());
    let started = Instant::now();
    let mut snapshot = collector.collect();
    println!("first pass: {:.1?}", started.elapsed());

    let mut times = Vec::new();
    for _ in 0..passes {
        thread::sleep(Duration::from_secs(1));
        let started = Instant::now();
        snapshot = collector.collect();
        times.push(started.elapsed());
    }
    times.sort_unstable();
    if let [first, .., last] = times[..] {
        let median = times[times.len() / 2];
        println!("{passes} passes: median {median:.1?}, range {first:.1?} to {last:.1?}");
    }

    let time = |name: &str, read: &dyn Fn() -> bool| {
        let started = Instant::now();
        let mut available = false;
        for _ in 0..5 {
            available = read();
        }
        let each = started.elapsed() / 5;
        println!("{name}: {each:.1?} each, available: {available}");
    };
    time("connections", &|| {
        resourcemon_collectors::connections().is_some()
    });
    time("services", &|| resourcemon_collectors::services().is_some());
    time("startup apps", &|| {
        resourcemon_collectors::startup().is_some()
    });

    time("events of 30 days", &|| {
        let days = Duration::from_secs(30 * 86_400);
        resourcemon_collectors::events(days, Duration::ZERO).is_some()
    });

    println!("{:#?}\n{:#?}", snapshot.info, snapshot.system);
    let processes = snapshot.processes.unwrap_or_default();
    println!("{} processes, busiest:", processes.len());
    for row in arrange(&processes, &ProcessQuery::default())
        .shown
        .iter()
        .take(12)
    {
        let process = &processes[row.members[0]];
        let (pid, title, windowed) = (process.key.pid, process.title(), process.windowed);
        println!("{pid} {title}, windowed: {windowed:?}, {:?}", process.usage);
    }
    let known = |test: fn(&Program) -> bool| {
        let programs = processes.iter().flat_map(|process| &process.program);
        programs.filter(|program| test(program)).count()
    };
    println!(
        "programs: {} with a file, {} with a title, {} with an icon",
        known(|_| true),
        known(|program| program.title.is_some()),
        known(|program| program.icon.is_some())
    );
    Ok(())
}
