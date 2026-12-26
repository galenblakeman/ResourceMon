//! Keeps the processor and one graphics adapter busy, and counts how much they do.

use std::{
    hint::black_box,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use eframe::egui::ColorImage;
use resourcemon_collectors::{GraphicsLoad, GraphicsWork, PREVIEW};
use resourcemon_core::SystemSample;
use resourcemon_monitor::format;

use super::{End, Plot, Progress, Series};
use crate::{lang::tr, tf};

/// Steps between two looks at the clock.
const STEPS: u64 = 16_384;
/// How long readings may stay away while the computer is loaded.
const FRESH: Duration = Duration::from_secs(4);

/// The newest reading, from the window that collects.
#[derive(Clone, Default)]
pub struct Feed(Arc<Mutex<Option<(Instant, Load)>>>);

#[derive(Clone, Default)]
struct Load {
    processor: Option<f32>,
    processor_temperature: Option<f32>,
    /// By adapter: how busy, and how warm.
    graphics: Vec<(Arc<str>, Option<f32>, Option<f32>)>,
}

impl Feed {
    pub fn observe(&self, sample: &SystemSample) {
        let graphics = sample.gpus.iter();
        let load = Load {
            processor: sample.cpu.total,
            processor_temperature: sample.cpu.temperature,
            graphics: graphics
                .map(|gpu| (gpu.id.clone(), gpu.usage, gpu.temperature))
                .collect(),
        };
        let mut newest = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        *newest = Some((Instant::now(), load));
    }

    fn newest(&self) -> Option<(Instant, Load)> {
        let newest = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        newest.clone()
    }
}

#[derive(Clone)]
pub struct Setup {
    pub processor: bool,
    /// The ID of an adapter.
    pub graphics: Option<Arc<str>>,
    /// `None` does all three in turn.
    pub work: Option<GraphicsWork>,
    pub seconds: u32,
    /// Degrees Celsius at which the test ends, for the processor and the graphics adapter.
    pub limits: [Option<f32>; 2],
    /// Time between two readings.
    pub interval: Duration,
}

/// When what counts begins and ends.
#[derive(Clone, Copy)]
struct Times {
    start: Instant,
    from: Instant,
    until: Instant,
}

impl Times {
    fn new(seconds: u32) -> Self {
        let start = Instant::now();
        let seconds = f64::from(seconds);
        Self {
            start,
            from: start + Duration::from_secs_f64((seconds / 3.0).min(5.0)),
            until: start + Duration::from_secs_f64(seconds),
        }
    }

    /// Each kind of work gets a third of the time that counts.
    fn work(&self, now: Instant) -> GraphicsWork {
        let done = now.saturating_duration_since(self.from).as_secs_f64();
        let part = done / (self.until - self.from).as_secs_f64();
        GraphicsWork::ALL[((part * 3.0) as usize).min(2)]
    }

    /// How many of the seconds that count this kind of work had until now.
    fn seconds(&self, now: Instant, chosen: Option<GraphicsWork>, work: GraphicsWork) -> f64 {
        let counted = now.min(self.until).saturating_duration_since(self.from);
        let counted = counted.as_secs_f64();
        match chosen {
            Some(chosen) if chosen == work => counted,
            Some(_) => 0.0,
            None => {
                let third = (self.until - self.from).as_secs_f64() / 3.0;
                (counted - third * f64::from(work as u8)).clamp(0.0, third)
            }
        }
    }
}

#[derive(Default)]
struct Counts {
    steps: AtomicU64,
    pixels: [AtomicU64; 3],
    /// Also ends the workers when the test ends by itself.
    done: AtomicBool,
}

pub fn run(progress: &Progress, setup: &Setup, feed: &Feed) -> Result<(), End> {
    #[cfg(windows)]
    let _awake = resourcemon_collectors::Awake::new();
    progress.update(|findings| findings.step = tr("Preparing").into());
    let times = Times::new(setup.seconds);
    let counts = Counts::default();
    thread::scope(|scope| {
        let graphics = setup.graphics.as_deref().map(|id| {
            let counts = &counts;
            scope.spawn(move || {
                let ended = draw(id, setup.work, times, counts, progress);
                // Without it the rest would be another test than the one that was asked for.
                if ended.is_err() {
                    counts.done.store(true, Ordering::Relaxed);
                }
                ended
            })
        });
        let ended = supervise(scope, progress, setup, feed, times, &counts);
        counts.done.store(true, Ordering::Relaxed);
        let drawn = graphics.map_or(Ok(()), |graphics| {
            graphics.join().unwrap_or_else(|_| {
                Err(End::Failed(
                    tr("The graphics test ended unexpectedly.").into(),
                ))
            })
        });
        drawn.and(ended)
    })
}

fn supervise<'scope>(
    scope: &'scope thread::Scope<'scope, '_>,
    progress: &Progress,
    setup: &Setup,
    feed: &Feed,
    times: Times,
    counts: &'scope Counts,
) -> Result<(), End> {
    let workers = thread::available_parallelism().map_or(1, usize::from);
    let workers = if setup.processor { workers } else { 0 };
    let mut started = 0;
    let mut peaks = [None::<f32>; 4];
    let mut seen = times.start;
    progress.update(|findings| findings.plots = plots(setup));
    loop {
        let now = Instant::now();
        // One after another, so that power and temperature rise slowly.
        let ramp = (now - times.start).as_secs_f64() / (times.from - times.start).as_secs_f64();
        let wanted = (ramp * workers as f64).ceil().min(workers as f64) as usize;
        for number in started..wanted {
            scope.spawn(move || burn(number as u64, times, counts));
        }
        started = started.max(wanted);
        progress.check()?;
        if now >= times.until || counts.done.load(Ordering::Relaxed) {
            progress.update(|findings| {
                findings.lines = lines(setup, times, counts);
                findings.peaks = highest(&peaks);
            });
            return Ok(());
        }
        if let Some((at, load)) = feed.newest()
            && at > seen
        {
            seen = at;
            let of = |id: &Arc<str>| load.graphics.iter().find(|(other, ..)| other == id);
            let graphics = setup.graphics.as_ref().and_then(of);
            let values = [
                load.processor,
                graphics.and_then(|(_, usage, _)| *usage),
                load.processor_temperature,
                graphics.and_then(|(.., temperature)| *temperature),
            ];
            for (peak, value) in peaks.iter_mut().zip(values) {
                *peak = [*peak, value].into_iter().flatten().reduce(f32::max);
            }
            let elapsed = (at - times.start).as_secs_f64();
            progress.update(|findings| {
                let series = findings.plots.iter_mut().flat_map(|plot| &mut plot.series);
                for (series, value) in series.zip(values) {
                    series
                        .points
                        .extend(value.map(|value| [elapsed, f64::from(value)]));
                }
                findings.step = tf!(
                    "Running, {passed} of {seconds} seconds",
                    passed = (now - times.start).as_secs(),
                    seconds = setup.seconds
                );
                {
                    findings.lines = lines(setup, times, counts);
                    findings.peaks = highest(&peaks);
                };
            });
            limits(setup.limits, [values[2], values[3]])?;
        } else if now - seen > FRESH + setup.interval {
            let text = tr("Readings stayed away for too long, so the test ended.");
            return Err(End::Failed(text.into()));
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn limits(limits: [Option<f32>; 2], now: [Option<f32>; 2]) -> Result<(), End> {
    for ((name, limit), now) in [tr("processor"), tr("graphics adapter")]
        .iter()
        .zip(limits)
        .zip(now)
    {
        let Some(limit) = limit else { continue };
        let text = match now {
            Some(now) if now < limit => continue,
            Some(now) => tf!(
                "The {name} reached {now} °C, so the test ended.",
                name,
                now = format!("{:.0}", now)
            ),
            None => tf!(
                "The temperature of the {name} is not available, so the test ended.",
                name
            ),
        };
        return Err(End::Failed(text));
    }
    Ok(())
}

/// How busy both are.
pub fn load() -> Plot {
    let pair = vec![Series::new("CPU", 0, false), Series::new("GPU", 5, false)];
    Plot::new(tr("Load"), "%", "s", pair)
}

fn plots(setup: &Setup) -> Vec<Plot> {
    let temperature = Plot::new(tr("Temperature"), "°C", "s", load().series);
    let mut plots = vec![load(), temperature];
    if setup.graphics.is_none() {
        for plot in &mut plots {
            // Kept in place, because values are matched by their order.
            plot.series[1].name.clear();
        }
    }
    plots
}

fn lines(setup: &Setup, times: Times, counts: &Counts) -> Vec<(String, String)> {
    let now = Instant::now();
    let mut lines = Vec::new();
    let counted = now.min(times.until).saturating_duration_since(times.from);
    let counted = counted.as_secs_f64();
    if setup.processor && counted >= 1.0 {
        let steps = counts.steps.load(Ordering::Relaxed) as f64;
        let score = steps / 1e6 * 60.0 / counted;
        lines.push((
            tr("CPU score").into(),
            tf!(
                "{count} million steps a minute",
                count = format::count(score as u64)
            ),
        ));
    }
    if setup.graphics.is_some() {
        for work in GraphicsWork::ALL {
            let seconds = times.seconds(now, setup.work, work);
            if seconds >= 1.0 {
                let pixels = counts.pixels[work as usize].load(Ordering::Relaxed) as f64;
                let score = pixels / 1e9 * 60.0 / seconds;
                lines.push((
                    tf!("GPU score, {name}", name = name(work)),
                    tf!(
                        "{score} billion pixels a minute",
                        score = format!("{:.1}", score)
                    ),
                ));
            }
        }
    }
    lines
}

fn highest(peaks: &[Option<f32>; 4]) -> Vec<(String, String)> {
    let mut lines = Vec::new();
    let names = ["CPU", "GPU", "CPU", "GPU"];
    for (index, (name, peak)) in names.into_iter().zip(peaks).enumerate() {
        if let Some(peak) = peak {
            let (what, unit) = if index < 2 {
                (tr("load"), "%")
            } else {
                (tr("temperature"), " °C")
            };
            lines.push((
                tf!("Highest {name} {what}", name, what),
                format!("{peak:.0}{unit}"),
            ));
        }
    }
    lines
}

pub fn name(work: GraphicsWork) -> &'static str {
    match work {
        GraphicsWork::Arithmetic => tr("Arithmetic"),
        GraphicsWork::Geometry => tr("Geometry"),
        GraphicsWork::Textures => tr("Textures"),
    }
}

/// Simple arithmetic without memory, the same as in WinMon so that scores can be compared.
fn burn(number: u64, times: Times, counts: &Counts) {
    #[cfg(windows)]
    resourcemon_collectors::go_last();
    let mut value = 0x9e37_79b9_7f4a_7c15 ^ (number + 1);
    let mut before = Instant::now();
    while !counts.done.load(Ordering::Relaxed) {
        for _ in 0..STEPS {
            value ^= value >> 12;
            value ^= value << 25;
            value ^= value >> 27;
            value = value.wrapping_mul(0x2545_f491_4f6c_dd1d);
        }
        // Otherwise the compiler would see that nobody needs it.
        black_box(value);
        let now = Instant::now();
        if before >= times.from && now <= times.until {
            counts.steps.fetch_add(STEPS, Ordering::Relaxed);
        }
        before = now;
    }
}

/// Counts what was drawn, if all of it was in the time that counts.
fn add_pixels(
    (work, pixels): (GraphicsWork, u64),
    started: Instant,
    ended: Instant,
    times: Times,
    counts: &Counts,
) {
    if started >= times.from && ended <= times.until {
        counts.pixels[work as usize].fetch_add(pixels, Ordering::Relaxed);
    }
}

fn show_picture(pixels: &[u8], progress: &Progress) {
    let size = PREVIEW.map(|side| side as usize);
    let picture = Arc::new(ColorImage::from_rgba_unmultiplied(size, pixels));
    progress.update(|findings| findings.picture = Some(picture));
}

fn draw(
    id: &str,
    chosen: Option<GraphicsWork>,
    times: Times,
    counts: &Counts,
    progress: &Progress,
) -> Result<(), End> {
    let mut load = GraphicsLoad::new(id).map_err(End::Failed)?;
    while !counts.done.load(Ordering::Relaxed) && !progress.stopped() {
        let now = Instant::now();
        let work = chosen.unwrap_or_else(|| times.work(now));
        let seconds = (now - times.start).as_secs_f32();
        if let Some(finished) = load.draw(work, seconds).map_err(End::Failed)? {
            add_pixels(finished, now, Instant::now(), times, counts);
        }
        if let Some(pixels) = load.picture() {
            show_picture(&pixels, progress);
        }
    }
    progress.update(|findings| findings.picture = None);
    Ok(())
}

#[cfg(test)]
mod tests {
    use resourcemon_core::{CpuSample, GpuSample};

    use super::*;

    fn setup(seconds: u32) -> Setup {
        Setup {
            processor: true,
            graphics: None,
            work: None,
            seconds,
            limits: [None; 2],
            interval: Duration::from_secs(1),
        }
    }

    fn sample(temperature: f32) -> SystemSample {
        SystemSample {
            cpu: CpuSample {
                total: Some(99.0),
                temperature: Some(temperature),
                ..Default::default()
            },
            gpus: vec![GpuSample {
                id: "a".into(),
                usage: Some(5.0),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn a_short_run_counts_and_keeps_peaks() {
        let (progress, feed) = (Progress::default(), Feed::default());
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(100));
                feed.observe(&sample(50.0));
            });
            run(&progress, &setup(2), &feed).unwrap();
        });
        let findings = progress.findings();
        assert!(findings.lines[0].1.ends_with("million steps a minute"));
        assert!(!findings.lines[0].1.starts_with("0 "));
        assert!(
            findings
                .peaks
                .contains(&("Highest CPU load".into(), "99%".into()))
        );
        assert_eq!(findings.plots[1].series[0].points.len(), 1);
        assert!(findings.plots[0].series[1].points.is_empty());
    }

    #[test]
    fn a_hot_processor_and_a_missing_sensor_end_it() {
        assert_eq!(limits([Some(90.0), None], [Some(89.9), None]), Ok(()));
        for now in [Some(90.0), None] {
            let ended = limits([Some(90.0), None], [now, Some(1.0)]);
            assert!(matches!(ended, Err(End::Failed(_))));
        }
        let (progress, feed) = (Progress::default(), Feed::default());
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(100));
                feed.observe(&sample(95.0));
            });
            let setup = Setup {
                limits: [Some(90.0), None],
                ..setup(60)
            };
            let ended = run(&progress, &setup, &feed);
            assert!(matches!(ended, Err(End::Failed(text)) if text.contains("95 °C")));
        });
    }

    #[test]
    fn only_what_was_drawn_in_time_counts() {
        let (times, counts) = (Times::new(30), Counts::default());
        let at = |seconds| times.start + Duration::from_secs(seconds);
        for (started, ended) in [(1, 6), (6, 7), (29, 31)] {
            let finished = (GraphicsWork::Geometry, 10);
            add_pixels(finished, at(started), at(ended), times, &counts);
        }
        let pixels = counts.pixels.map(AtomicU64::into_inner);
        let mut expected = [0; 3];
        expected[GraphicsWork::Geometry as usize] = 10;
        assert_eq!(pixels, expected);
    }

    #[test]
    fn the_picture_is_the_one_that_was_drawn() {
        let progress = Progress::default();
        let count = PREVIEW[0] * PREVIEW[1];
        show_picture(&[10, 20, 30, 255].repeat(count as usize), &progress);
        let picture = progress.findings().picture.clone().unwrap();
        assert_eq!(picture.resolution(), PREVIEW.map(|side| side as usize));
        assert_eq!(
            picture.pixels()[5],
            eframe::egui::Color32::from_rgb(10, 20, 30)
        );
    }

    #[test]
    fn a_missing_adapter_ends_the_test() {
        let (progress, counts) = (Progress::default(), Counts::default());
        let ended = draw("none", None, Times::new(1), &counts, &progress);
        assert!(matches!(ended, Err(End::Failed(_))));
        assert!(progress.findings().picture.is_none());
    }

    #[test]
    fn the_time_that_counts_is_split_between_the_kinds_of_work() {
        let times = Times::new(35);
        let at = |seconds| times.start + Duration::from_secs(seconds);
        assert_eq!(times.work(at(1)), GraphicsWork::Arithmetic);
        assert_eq!(times.work(at(16)), GraphicsWork::Geometry);
        assert_eq!(times.work(at(35)), GraphicsWork::Textures);
        let seconds = |now, work| times.seconds(at(now), None, work).round();
        assert_eq!(seconds(20, GraphicsWork::Arithmetic), 10.0);
        assert_eq!(seconds(20, GraphicsWork::Geometry), 5.0);
        assert_eq!(seconds(20, GraphicsWork::Textures), 0.0);
    }
}
