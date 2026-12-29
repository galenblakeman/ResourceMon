//! Tests that the user starts: load on the processor and graphics, and the speed of memory, drives and the network.

mod disk;
mod memory;
mod mlab;
mod network;
mod stress;
mod window;

use std::sync::{
    Arc, Mutex, MutexGuard, PoisonError,
    atomic::{AtomicBool, Ordering},
};

use eframe::egui::{ColorImage, Context};

pub use window::TestsWindow;

/// Why a test has no result, or only a part of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    Stopped,
    Failed(String),
}

#[derive(Debug, Clone, Default)]
pub struct Series {
    pub name: String,
    /// Its place in the chart palette.
    pub color: usize,
    pub dashed: bool,
    pub points: Vec<[f64; 2]>,
}

impl Series {
    pub fn new(name: impl Into<String>, color: usize, dashed: bool) -> Self {
        Self {
            name: name.into(),
            color,
            dashed,
            points: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Plot {
    pub title: &'static str,
    pub unit: &'static str,
    /// The unit of the axis across, empty for plain numbers.
    pub across: &'static str,
    pub series: Vec<Series>,
}

impl Plot {
    pub fn new(
        title: &'static str,
        unit: &'static str,
        across: &'static str,
        series: Vec<Series>,
    ) -> Self {
        Self {
            title,
            unit,
            across,
            series,
        }
    }

    /// Whether it has any points.
    pub fn some(&self) -> bool {
        self.series.iter().any(|series| !series.points.is_empty())
    }
}

/// What a test found so far.
#[derive(Debug, Clone, Default)]
pub struct Findings {
    /// What it is doing now.
    pub step: String,
    /// Names and values. What follows a line break in a value is less important.
    pub lines: Vec<(String, String)>,
    /// The highest readings, which the window has in a table.
    pub peaks: Vec<(String, String)>,
    pub plots: Vec<Plot>,
    /// What the graphics adapter draws now.
    pub picture: Option<Arc<ColorImage>>,
}

/// What a running test and the window share.
#[derive(Default)]
pub struct Progress {
    findings: Mutex<Findings>,
    stop: AtomicBool,
    ctx: Context,
}

impl Progress {
    fn new(ctx: &Context) -> Self {
        Self {
            ctx: ctx.clone(),
            ..Self::default()
        }
    }

    pub fn findings(&self) -> MutexGuard<'_, Findings> {
        self.findings.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn update(&self, change: impl FnOnce(&mut Findings)) {
        change(&mut self.findings());
        self.ctx.request_repaint();
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    pub fn check(&self) -> Result<(), End> {
        if self.stopped() {
            Err(End::Stopped)
        } else {
            Ok(())
        }
    }
}

/// Of an even number of values, the average of the middle two.
fn median(values: &[f64]) -> f64 {
    let mut values = values.to_vec();
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    match values.len() {
        0 => 0.0,
        count if count % 2 == 0 => f64::midpoint(values[middle - 1], values[middle]),
        _ => values[middle],
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, thread, time::Duration};

    use resourcemon_collectors::SystemCollector;
    use resourcemon_core::Collector;

    use super::*;

    /// Uses this computer's hardware for about a minute, and up to 145 MB of its connection:
    /// `cargo test --release -p resourcemon-desktop -- --ignored --nocapture all_tests`
    #[test]
    #[ignore = "a measurement"]
    fn all_tests_on_this_computer() {
        let mut collector = SystemCollector::new().unwrap();
        collector.collect();
        let sample = collector.collect().system;
        let show = |name: &str, progress: &Progress, ended| {
            println!("{name}: {ended:?}");
            let findings = progress.findings();
            for (name, value) in findings.lines.iter().chain(&findings.peaks) {
                println!("  {name}: {}", value.replace('\n', ", "));
            }
        };
        let progress = Progress::default();
        let ended = memory::run(&progress, sample.memory.available, memory::LENGTH);
        show("Memory", &progress, ended);
        let progress = Progress::default();
        let setup = disk::Setup {
            drive: sample.disks[0].id.to_string().into(),
            mounts: Vec::new(),
            blocks: 1_024,
            passes: 3,
        };
        show("Disk", &progress, disk::run(&progress, &setup));
        let progress = Progress::default();
        show(
            "Network",
            &progress,
            network::run(&progress, network::Provider::Cloudflare),
        );
        let (progress, feed) = (Arc::new(Progress::default()), stress::Feed::default());
        let setup = stress::Setup {
            processor: true,
            graphics: sample.gpus.first().map(|gpu| gpu.id.clone()),
            work: None,
            seconds: 26,
            limits: [None; 2],
            interval: Duration::from_secs(1),
        };
        let (shared, readings) = (progress.clone(), feed.clone());
        let test = thread::spawn(move || stress::run(&shared, &setup, &readings));
        while !test.is_finished() {
            feed.observe(&collector.collect().system);
            thread::sleep(Duration::from_secs(1));
        }
        show("CPU and GPU", &progress, test.join().unwrap());
    }

    #[test]
    fn the_median_is_in_the_middle() {
        assert_eq!(super::median(&[9.0, 1.0, 2.0]), 2.0);
        assert_eq!(super::median(&[9.0, 1.0, 2.0, 4.0]), 3.0);
    }
}
