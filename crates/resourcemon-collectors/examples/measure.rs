//! Prints one real snapshot and what a pass costs: `cargo run --release --example measure -- [passes]`.

use std::{
    thread,
    time::{Duration, Instant},
};

use resourcemon_collectors::SystemCollector;
use resourcemon_core::{Collector, ProcessQuery, arrange};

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

    println!("{:#?}\n{:#?}", snapshot.info, snapshot.system);
    let processes = snapshot.processes.unwrap_or_default();
    println!("{} processes, busiest:", processes.len());
    for row in arrange(&processes, &ProcessQuery::default())
        .into_iter()
        .take(12)
    {
        println!("{:?}", processes[row]);
    }
    Ok(())
}
