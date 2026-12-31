//! The busiest programs of each minute, which are few enough to keep for days.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

use crate::{App, SortKey, SystemSample, apps::KEYS, milliseconds};

/// How many programs a minute keeps for each reading.
const KEPT: usize = 5;
/// Programs that one minute counts. There are only more if the clock stands still.
const MAX_PROGRAMS: usize = 4_096;
/// Everything that programs are ranked by.
const RANKED: [SortKey; KEYS.len() + 1] = {
    let mut all = [SortKey::Network; KEYS.len() + 1];
    let mut at = 0;
    while at < KEYS.len() {
        all[at] = KEYS[at];
        at += 1;
    }
    all
};

/// The busiest programs of one minute.
#[derive(Debug, Clone, Default)]
pub struct Minute {
    /// Whole minutes since 1970, in universal time.
    pub minute: i64,
    /// How much of the minute was observed.
    pub seconds: f64,
    /// What they used on average. One counts only in the samples in which it was among the busiest.
    pub programs: Vec<App>,
}

impl Minute {
    /// The programs that used most of something, the busiest first.
    pub fn busiest(&self, key: SortKey) -> Vec<(&App, f64)> {
        let mut busiest: Vec<_> = self
            .programs
            .iter()
            .filter_map(|app| Some((app, app.value(key).filter(|value| *value > 0.0)?)))
            .collect();
        busiest.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.name.cmp(&b.0.name)));
        busiest.truncate(KEPT);
        busiest
    }
}

/// What one program used, times the seconds that it used it.
#[derive(Debug, Default)]
struct Sum {
    processes: u32,
    values: [Option<f64>; RANKED.len()],
}

/// The minute that is being collected.
#[derive(Debug, Default)]
pub struct MinuteMeter {
    minute: i64,
    seconds: f64,
    /// For how long each reading was known of any program.
    known: [f64; RANKED.len()],
    programs: HashMap<Arc<str>, Sum>,
    last: Option<f64>,
}

impl MinuteMeter {
    /// Adds one sample. Returns the minute before, if this sample begins another.
    pub fn push(&mut self, sample: &SystemSample, interval: Duration) -> Option<Minute> {
        let minute = milliseconds(sample.time?).div_euclid(60_000);
        let finished = if minute == self.minute {
            None
        } else {
            self.finish()
        };
        self.minute = minute;
        let seconds =
            crate::usage::seconds(self.last.replace(sample.elapsed), sample.elapsed, interval);
        let known = RANKED.map(|key| sample.apps.knows(key));
        if !known.contains(&true) {
            return finished;
        }
        self.seconds += seconds;
        for (whole, known) in self.known.iter_mut().zip(known) {
            *whole += if known { seconds } else { 0.0 };
        }
        for app in &sample.apps.top {
            if self.programs.len() >= MAX_PROGRAMS && !self.programs.contains_key(&app.name) {
                continue;
            }
            let sum = self.programs.entry(app.name.clone()).or_default();
            sum.processes = sum.processes.max(app.processes);
            for (sum, key) in sum.values.iter_mut().zip(RANKED) {
                if let Some(value) = app.value(key) {
                    *sum.get_or_insert(0.0) += value * seconds;
                }
            }
        }
        finished
    }

    /// Ends the minute early, such as when the application closes.
    pub fn finish(&mut self) -> Option<Minute> {
        let known = std::mem::take(&mut self.known);
        let seconds = std::mem::take(&mut self.seconds);
        let programs = std::mem::take(&mut self.programs).into_iter();
        let programs = programs.map(|(name, sum)| {
            let value = |key| {
                let at = RANKED.iter().position(|ranked| *ranked == key)?;
                Some(sum.values[at]? / known[at])
            };
            App::new(name, sum.processes, value)
        });
        let mut whole = Minute {
            minute: self.minute,
            seconds,
            programs: programs.collect(),
        };
        let kept: HashSet<Arc<str>> = RANKED
            .into_iter()
            .flat_map(|key| whole.busiest(key))
            .map(|(app, _)| app.name.clone())
            .collect();
        whole.programs.retain(|app| kept.contains(&app.name));
        (!whole.programs.is_empty()).then_some(whole)
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use super::*;
    use crate::{Apps, ProcessKey, ProcessSample, Usage};

    const SECOND: Duration = Duration::from_secs(1);

    fn sample(second: u64, programs: &[(&str, f32, Option<f32>)]) -> SystemSample {
        let processes: Vec<_> = programs
            .iter()
            .zip(1..)
            .map(|((name, cpu, gpu), pid)| ProcessSample {
                key: ProcessKey { pid, started: 1 },
                name: (*name).into(),
                usage: Usage {
                    cpu: Some(*cpu),
                    gpu: *gpu,
                    ..Default::default()
                },
                ..Default::default()
            })
            .collect();
        SystemSample {
            elapsed: second as f64,
            time: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(second)),
            apps: Apps::new(&processes),
            ..Default::default()
        }
    }

    fn names(minute: &Minute, key: SortKey) -> Vec<(&str, f64)> {
        let busiest = minute.busiest(key).into_iter();
        busiest.map(|(app, value)| (&*app.name, value)).collect()
    }

    #[test]
    fn a_minute_has_the_averages_of_its_busiest_programs() {
        let mut meter = MinuteMeter::default();
        let both = [("a", 10.0, None), ("b", 4.0, None)];
        assert!(meter.push(&sample(120, &both), SECOND).is_none());
        assert!(meter.push(&sample(121, &both[1..]), SECOND).is_none());
        // Nobody could read what ran, which is not the same as nothing.
        assert!(meter.push(&sample(122, &[]), SECOND).is_none());
        let done = meter.push(&sample(180, &both), SECOND).unwrap();
        assert_eq!((done.minute, done.seconds), (2, 2.0));
        assert_eq!(names(&done, SortKey::Cpu), [("a", 5.0), ("b", 4.0)]);
        assert_eq!(done.programs[0].value(SortKey::Gpu), None, "not zero");
        assert!(names(&done, SortKey::Network).is_empty());
        assert_eq!(meter.finish().unwrap().minute, 3);
        assert!(meter.finish().is_none());
    }

    #[test]
    fn a_reading_that_comes_and_goes_is_averaged_over_when_it_was_known() {
        let mut meter = MinuteMeter::default();
        meter.push(&sample(60, &[("a", 1.0, None)]), SECOND);
        meter.push(&sample(61, &[("a", 3.0, Some(50.0))]), SECOND);
        // Asleep for half a minute, which nobody observed.
        meter.push(&sample(91, &[("a", 2.0, Some(30.0))]), SECOND);
        let done = meter.finish().unwrap();
        assert_eq!(done.seconds, 3.0);
        assert_eq!(names(&done, SortKey::Cpu), [("a", 2.0)]);
        assert_eq!(names(&done, SortKey::Gpu), [("a", 40.0)]);
    }

    #[test]
    fn only_the_busiest_of_each_reading_stay() {
        let mut meter = MinuteMeter::default();
        let many: Vec<_> = (1..=8).map(|n| (format!("p{n}"), n as f32)).collect();
        let mut many: Vec<_> = many.iter().map(|(name, n)| (&**name, *n, None)).collect();
        many.push(("game", 0.5, Some(90.0)));
        meter.push(&sample(60, &many), SECOND);
        let done = meter.finish().unwrap();
        assert_eq!(done.programs.len(), KEPT + 1);
        assert_eq!(names(&done, SortKey::Cpu)[0], ("p8", 8.0));
        assert_eq!(names(&done, SortKey::Gpu), [("game", 90.0)]);
    }
}
