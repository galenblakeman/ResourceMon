//! What changed around a moment: ten seconds before it, during it and after it.

use std::{collections::BTreeSet, sync::Arc};

use crate::{History, SortKey, SystemSample};

/// Seconds from the moment. The start belongs to a period, and the end to the next one.
const PERIODS: [(f64, f64); 3] = [(-15.0, -5.0), (-5.0, 5.0), (5.0, 15.0)];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mean {
    pub value: f64,
    /// How many samples had a reading.
    pub samples: usize,
}

/// The means before, during and after a moment. `None` without any reading.
#[derive(Debug, Clone, PartialEq)]
pub struct Periods(pub [Option<Mean>; 3]);

impl Periods {
    pub fn new(history: &History, at: f64, metric: impl Fn(&SystemSample) -> Option<f64>) -> Self {
        Self(PERIODS.map(|(from, to)| {
            let samples = history.between(at + from, at + to);
            let samples = samples.filter(|sample| sample.elapsed < at + to);
            let (mut sum, mut count) = (0.0, 0);
            for value in samples
                .filter_map(&metric)
                .filter(|value| value.is_finite())
            {
                sum += value;
                count += 1;
            }
            (count > 0).then_some(Mean {
                value: sum / count as f64,
                samples: count,
            })
        }))
    }

    /// How much more was used during the moment than before it.
    pub fn change(&self) -> Option<f64> {
        Some(self.0[1]?.value - self.0[0]?.value)
    }
}

/// The programs that changed most around a moment, at most `count`. Those without readings before come last.
///
/// Samples only keep their busiest programs, so a mean covers the samples in which the program was among them.
pub fn compare(history: &History, at: f64, key: SortKey, count: usize) -> Vec<(Arc<str>, Periods)> {
    let samples = history.between(at + PERIODS[0].0, at + PERIODS[2].1);
    let names: BTreeSet<&Arc<str>> = samples
        .flat_map(|sample| sample.apps.top.iter().map(|app| &app.name))
        .collect();
    let mut programs: Vec<(Arc<str>, Periods)> = names
        .into_iter()
        .map(|name| {
            let value = |sample: &SystemSample| {
                let mut apps = sample.apps.top.iter();
                apps.find(|app| app.name == *name)?.value(key)
            };
            (name.clone(), Periods::new(history, at, value))
        })
        .filter(|(_, periods)| periods.0.iter().any(Option::is_some))
        .collect();
    let size = |periods: &Periods| {
        let during = periods.0[1].map_or(0.0, |mean| mean.value);
        match periods.change() {
            Some(change) => (1, change.abs()),
            None => (0, during),
        }
    };
    programs.sort_by(|(_, a), (_, b)| {
        let (a, b) = (size(a), size(b));
        b.0.cmp(&a.0).then(b.1.total_cmp(&a.1))
    });
    programs.truncate(count);
    programs
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::{Apps, ProcessSample, Usage};

    fn history() -> History {
        let mut history = History::new(Duration::from_secs(100));
        for second in 0..40_u32 {
            let process = |name: &str, cpu: f32| ProcessSample {
                name: name.into(),
                usage: Usage {
                    cpu: Some(cpu),
                    ..Default::default()
                },
                ..Default::default()
            };
            let busy = if (15..25).contains(&second) {
                50.0
            } else {
                10.0
            };
            let mut processes = vec![process("busy", busy), process("steady", 60.0)];
            if second >= 20 {
                processes.push(process("late", 5.0));
            }
            let mut sample = SystemSample {
                elapsed: second.into(),
                apps: Apps::new(&processes),
                ..Default::default()
            };
            sample.cpu.total = Some(busy);
            history.push(sample, Duration::from_secs(1));
        }
        history
    }

    #[test]
    fn periods_have_their_start_and_not_their_end() {
        let history = history();
        let cpu = |sample: &SystemSample| sample.cpu.total.map(f64::from);
        let periods = Periods::new(&history, 20.0, cpu);
        let mean = |value| Some(Mean { value, samples: 10 });
        assert_eq!(periods.0, [mean(10.0), mean(50.0), mean(10.0)]);
        assert_eq!(periods.change(), Some(40.0));
        let early = Periods::new(&history, 0.0, cpu);
        assert_eq!((early.0[0], early.change()), (None, None));
    }

    #[test]
    fn programs_are_ranked_by_their_change() {
        let programs = compare(&history(), 20.0, SortKey::Cpu, 10);
        let names: Vec<&str> = programs.iter().map(|(name, _)| &**name).collect();
        assert_eq!(names, ["busy", "steady", "late"]);
        assert_eq!(programs[2].1.0[1].map(|mean| mean.samples), Some(5));
        assert_eq!(compare(&history(), 20.0, SortKey::Cpu, 1).len(), 1);
        assert!(compare(&history(), 20.0, SortKey::Memory, 9).is_empty());
    }
}
