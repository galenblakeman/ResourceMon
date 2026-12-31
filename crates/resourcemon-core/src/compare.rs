//! What changed around a moment: ten seconds before it, during it and after it.

use std::{collections::BTreeSet, sync::Arc};

use crate::{DiskUser, History, SortKey, SystemSample};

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

/// The programs that changed most around a moment, at most `count`. One without readings before may have changed by all
/// that it used during the moment, so it is ranked by that. Its change stays unknown. The one that used most during the
/// moment is always among them.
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
        periods.change().map_or(during, f64::abs)
    };
    programs.sort_by(|(_, a), (_, b)| size(b).total_cmp(&size(a)));
    // In the middle of a long peak nothing changes, and the program behind it must not give way to noise.
    let during = |at: &usize| programs[*at].1.0[1].map_or(0.0, |mean| mean.value);
    let most = (0..programs.len())
        .rev()
        .max_by(|a, b| during(a).total_cmp(&during(b)));
    if let Some(most) = most.filter(|most| count > 0 && *most >= count) {
        let most = programs.remove(most);
        programs.insert(count - 1, most);
    }
    programs.truncate(count);
    programs
}

/// The programs to name first about a moment. These are readings of the same time, which prove no cause.
#[derive(Debug, Clone, PartialEq)]
pub struct Leaders {
    /// The one that used most during it.
    pub most: (Arc<str>, Periods),
    /// The one whose use rose most, if any did. Without a mean before the moment, it was not among the busiest then.
    pub rose: Option<(Arc<str>, Periods)>,
}

/// `None` if no program is known to have used anything during the moment.
pub fn leaders(history: &History, at: f64, key: SortKey) -> Option<Leaders> {
    let programs = compare(history, at, key, usize::MAX);
    let during = |periods: &Periods| periods.0[1].map_or(0.0, |mean| mean.value);
    let mut before = history.between(at + PERIODS[0].0, at + PERIODS[0].1);
    // At the start of a recording, nobody knows what was new.
    let known = before.any(|sample| sample.apps.knows(key));
    let rise = |periods: &Periods| match periods.0[0] {
        Some(before) => during(periods) - before.value,
        None if known => during(periods),
        None => 0.0,
    };
    let first = |size: &dyn Fn(&Periods) -> f64| {
        let some = programs.iter().filter(|(_, periods)| size(periods) > 0.0);
        some.max_by(|(_, a), (_, b)| size(a).total_cmp(&size(b)))
            .cloned()
    };
    Some(Leaders {
        most: first(&during)?,
        rose: first(&rise),
    })
}

/// Who used a disk during a moment, as means in bytes per second.
#[derive(Debug, Clone, PartialEq)]
pub struct DiskUse {
    /// The busiest first.
    pub users: Vec<DiskUser>,
    /// What the disk read and wrote altogether. More than the users did, because samples keep only the busiest programs.
    pub read: Option<f64>,
    pub write: Option<f64>,
    /// How many samples know who used it.
    pub samples: usize,
}

impl DiskUse {
    /// What programs did that no sample names.
    pub fn rest(&self) -> (Option<f64>, Option<f64>) {
        let sum = |part: fn(&DiskUser) -> f32| -> f64 {
            self.users.iter().map(|user| f64::from(part(user))).sum()
        };
        // The counts are not taken at the same instant, so the users can seem to have done more.
        (
            self.read
                .map(|read| (read - sum(|user| user.read)).max(0.0)),
            self.write
                .map(|write| (write - sum(|user| user.write)).max(0.0)),
        )
    }
}

/// `None` if no sample of that time knows who used the disk.
pub fn disk_use(history: &History, at: f64, disk: &str) -> Option<DiskUse> {
    let (from, to) = PERIODS[1];
    let samples = history.between(at + from, at + to);
    disk_use_of(samples.filter(|sample| sample.elapsed < at + to), disk)
}

/// As [`disk_use`], for any samples.
pub fn disk_use_of<'a>(
    samples: impl Iterator<Item = &'a SystemSample>,
    disk: &str,
) -> Option<DiskUse> {
    let mut disks = Vec::new();
    for sample in samples {
        let found = sample.disks.iter().find(|one| &*one.id == disk);
        disks.extend(found.and_then(|disk| Some((disk, disk.users.as_deref()?))));
    }
    if disks.is_empty() {
        return None;
    }
    let count = disks.len();
    let mean = |part: fn(&crate::DiskSample) -> Option<f64>| {
        let known: Vec<f64> = disks.iter().filter_map(|(disk, _)| part(disk)).collect();
        (!known.is_empty()).then(|| known.iter().sum::<f64>() / known.len() as f64)
    };
    let mut users: Vec<DiskUser> = Vec::new();
    for user in disks.iter().flat_map(|(_, users)| users.iter()) {
        let (read, write) = (user.read / count as f32, user.write / count as f32);
        match users.iter_mut().find(|known| known.name == user.name) {
            Some(known) => {
                known.read += read;
                known.write += write;
            }
            None => users.push(DiskUser {
                name: user.name.clone(),
                read,
                write,
            }),
        }
    }
    DiskUser::sort(&mut users);
    Some(DiskUse {
        users,
        read: mean(|disk| disk.read),
        write: mean(|disk| disk.write),
        samples: count,
    })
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
    fn who_used_a_disk_is_averaged_over_the_samples_that_know_it() {
        let mut history = History::new(Duration::from_secs(100));
        for second in 0..12_u32 {
            let user = |name: &str, read, write| DiskUser {
                name: name.into(),
                read,
                write,
            };
            let mut users = vec![user("copy", 100.0, 0.0), user("copy", 0.0, 100.0)];
            if second >= 6 {
                users.push(user("late", 1_000.0, 0.0));
            }
            let disk = crate::DiskSample {
                id: "C:".into(),
                read: (second != 4).then_some(1_200.0),
                write: (second > 50).then_some(80.0),
                users: (second != 5).then(|| DiskUser::busiest(users.into_iter())),
                ..Default::default()
            };
            let sample = SystemSample {
                elapsed: second.into(),
                disks: vec![disk],
                ..Default::default()
            };
            history.push(sample, Duration::from_secs(1));
        }
        // From 1 until before 11, without 5: "late" is in five of nine.
        let found = disk_use(&history, 6.0, "C:").unwrap();
        assert_eq!(found.samples, 9);
        let names: Vec<&str> = found.users.iter().map(|user| &*user.name).collect();
        assert_eq!(names, ["late", "copy"]);
        assert!((found.users[0].read - 5_000.0 / 9.0).abs() < 0.1);
        let rest = found.rest();
        assert_eq!(found.read, Some(1_200.0), "one second has no reading");
        assert!((rest.0.unwrap() - (1_200.0 - 100.0 - 5_000.0 / 9.0)).abs() < 0.1);
        assert_eq!((found.write, rest.1), (None, None), "not zero");
        let less = DiskUse {
            read: Some(1.0),
            ..found
        };
        assert_eq!(less.rest().0, Some(0.0), "never below zero");
        assert_eq!(disk_use(&history, 6.0, "D:"), None);
        assert_eq!(disk_use(&history, 90.0, "C:"), None);
    }

    #[test]
    fn the_largest_and_the_one_that_rose_most_are_named() {
        let named = |history: &History, at| {
            let found = leaders(history, at, SortKey::Cpu)?;
            Some((found.most.0, found.rose.map(|(name, _)| name)))
        };
        let history = history();
        // "busy" goes from 10 to 50 and "late" appears with 5, but "steady" uses 60 all the time.
        assert_eq!(
            named(&history, 20.0),
            Some(("steady".into(), Some("busy".into())))
        );
        assert_eq!(
            named(&history, 0.0),
            Some(("steady".into(), None)),
            "nobody knows what was before"
        );
        assert_eq!(named(&history, 35.0), Some(("steady".into(), None)));
        assert_eq!(leaders(&history, 20.0, SortKey::Memory), None);
        // One that was not there before.
        let found = leaders(&review(20..30, |_| 1.0), 25.0, SortKey::Cpu).unwrap();
        let rose = found.rose.unwrap();
        assert_eq!((&*found.most.0, &*rose.0), ("renderer", "renderer"));
        assert_eq!(rose.1.0[0], None);
    }

    #[test]
    fn programs_are_ranked_by_their_change() {
        let programs = compare(&history(), 20.0, SortKey::Cpu, 10);
        let names: Vec<&str> = programs.iter().map(|(name, _)| &**name).collect();
        assert_eq!(names, ["busy", "late", "steady"]);
        assert_eq!(programs[1].1.0[1].map(|mean| mean.samples), Some(5));
        assert_eq!(programs[1].1.change(), None);
        assert_eq!(compare(&history(), 20.0, SortKey::Cpu, 1).len(), 1);
        assert!(compare(&history(), 20.0, SortKey::Memory, 9).is_empty());
    }

    /// The machine of the review of 8.6.0: `renderer` uses 80% during a peak, and five others go from 1% to 2%.
    fn review(peak: std::ops::Range<u32>, small: impl Fn(u32) -> f32) -> History {
        let mut history = History::new(Duration::from_secs(100));
        for second in 0..40_u32 {
            let process = |name: String, cpu: f32| ProcessSample {
                name: name.as_str().into(),
                usage: Usage {
                    cpu: Some(cpu),
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut processes: Vec<_> = (0..5)
                .map(|index| process(format!("background{index}"), small(second)))
                .collect();
            if peak.contains(&second) {
                processes.push(process("renderer".into(), 80.0));
            }
            let sample = SystemSample {
                elapsed: second.into(),
                apps: Apps::new(&processes),
                ..Default::default()
            };
            history.push(sample, Duration::from_secs(1));
        }
        history
    }

    #[test]
    fn a_major_program_is_kept_in_the_middle_of_a_long_peak() {
        let history = review(0..40, |second| if second < 20 { 1.0 } else { 1.5 });
        let programs = compare(&history, 20.0, SortKey::Cpu, 5);
        let (name, periods) = &programs[4];
        assert_eq!((&**name, programs.len()), ("renderer", 5));
        assert_eq!(periods.change(), Some(0.0));
        assert!(compare(&history, 20.0, SortKey::Cpu, 0).is_empty());
    }

    #[test]
    fn a_major_program_without_a_baseline_is_not_pushed_out_by_small_changes() {
        let peak = 15..25;
        let small = |second| if (15..25).contains(&second) { 2.0 } else { 1.0 };
        let programs = compare(&review(peak, small), 20.0, SortKey::Cpu, 5);
        let (name, periods) = &programs[0];
        assert_eq!((&**name, programs.len()), ("renderer", 5));
        assert_eq!(periods.0[1].map(|mean| mean.value), Some(80.0));
        assert_eq!((periods.0[0], periods.change()), (None, None));
        assert_eq!(programs[1].1.change(), Some(1.0));
    }
}
