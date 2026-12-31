//! What each program used over a time, including programs that have ended.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, SystemTime},
};

use crate::{History, ProcessKey, ProcessSample, SortKey, SystemSample, milliseconds};

/// Programs that are counted one by one. More share [`OTHERS`].
const MAX_PROGRAMS: usize = 4_096;
pub const OTHERS: &str = "Other programs";

/// What one program used, all its processes together.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Used {
    /// Seconds of one logical processor. Like the others, `None` if it was never readable.
    pub cpu: Option<f64>,
    /// Bytes from and to files, networks and devices.
    pub io: Option<f64>,
    /// Seconds that its busiest engine worked.
    pub gpu: Option<f64>,
    /// Bytes from and to networks. `None` if nobody counted them.
    pub received: Option<f64>,
    pub sent: Option<f64>,
    /// How many processes there were. Of several hours it is the most in one, because the same can run in each.
    pub processes: u32,
    /// When it last did something, in milliseconds since 1970.
    pub last: Option<i64>,
}

impl Used {
    /// Bytes from and to networks.
    pub fn network(&self) -> Option<f64> {
        crate::model::sum([self.received, self.sent])
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct UsageTotals {
    /// How long was observed.
    pub seconds: f64,
    /// Seconds of one logical processor that the whole machine was busy.
    pub busy: f64,
    pub programs: HashMap<Arc<str>, Used>,
}

/// How long a sample stands for: the time since the one before, unless some are missing in between.
pub(crate) fn seconds(last: Option<f64>, elapsed: f64, interval: Duration) -> f64 {
    let interval = interval.as_secs_f64();
    let since = last.map(|last| elapsed - last);
    since
        .filter(|since| *since > 0.0 && *since <= interval * 2.5)
        .unwrap_or(interval)
}

/// Adds what is known.
fn join(sum: &mut Option<f64>, more: Option<f64>) {
    if let Some(more) = more {
        *sum.get_or_insert(0.0) += more;
    }
}

fn part(percent: f64) -> f64 {
    percent.clamp(0.0, 100.0) / 100.0
}

impl UsageTotals {
    /// Adds up what history kept from `from` to `to`, in elapsed seconds. It names only the busiest programs of each
    /// sample, so a program can have used more: that is in [`OTHERS`].
    pub fn recorded(
        history: &History,
        (from, to): (f64, f64),
        processors: usize,
        interval: Duration,
    ) -> Self {
        let mut totals = Self::default();
        let others: Arc<str> = OTHERS.into();
        let mut last = None;
        for sample in history.between(from, to) {
            let seconds = seconds(last.replace(sample.elapsed), sample.elapsed, interval);
            let whole = seconds * processors as f64;
            if let Some(busy) = sample.cpu.total {
                totals.seconds += seconds;
                totals.busy += part(busy.into()) * whole;
            }
            let time = sample.time.map(milliseconds);
            let rest = sample.apps.rest.iter().map(|rest| (&others, rest));
            for (name, app) in sample
                .apps
                .top
                .iter()
                .map(|app| (&app.name, app))
                .chain(rest)
            {
                let used = totals.program(name);
                let cpu = app.value(SortKey::Cpu).map(|cpu| part(cpu) * whole);
                let io = app.value(SortKey::Io).map(|io| io.max(0.0) * seconds);
                let gpu = app.value(SortKey::Gpu).map(|gpu| part(gpu) * seconds);
                join(&mut used.cpu, cpu);
                join(&mut used.io, io);
                join(&mut used.gpu, gpu);
                used.processes = used.processes.max(app.processes);
                if [cpu, io, gpu].iter().any(|one| *one > Some(0.0)) {
                    used.last = time.or(used.last);
                }
            }
        }
        totals
    }

    /// Busy seconds that belong to no program, such as those of processes that ran only between two samples.
    pub fn unattributed(&self) -> f64 {
        let known: f64 = self.programs.values().filter_map(|used| used.cpu).sum();
        (self.busy - known).max(0.0)
    }

    /// Share of the busy time in percent.
    pub fn share(&self, used: &Used) -> Option<f64> {
        let cpu = used.cpu.filter(|_| self.busy > 0.0)?;
        Some((cpu / self.busy * 100.0).min(100.0))
    }

    /// Adds what was observed at another time.
    pub fn add(&mut self, other: Self) {
        self.seconds += other.seconds;
        self.busy += other.busy;
        for (name, more) in other.programs {
            let used = self.program(&name);
            join(&mut used.cpu, more.cpu);
            join(&mut used.io, more.io);
            join(&mut used.gpu, more.gpu);
            join(&mut used.received, more.received);
            join(&mut used.sent, more.sent);
            used.processes = used.processes.max(more.processes);
            used.last = used.last.max(more.last);
        }
    }

    fn program(&mut self, name: &Arc<str>) -> &mut Used {
        if self.programs.contains_key(name) || self.programs.len() < MAX_PROGRAMS {
            self.programs.entry(name.clone()).or_default()
        } else {
            self.programs.entry(OTHERS.into()).or_default()
        }
    }
}

/// Adds up samples.
#[derive(Debug, Clone, Default)]
pub struct UsageMeter {
    /// The time of the first sample.
    pub since: Option<SystemTime>,
    pub totals: UsageTotals,
    /// The processes of the last sample, which are counted already.
    known: HashSet<ProcessKey>,
    last: Option<f64>,
}

impl UsageMeter {
    /// Adds one sample. Without a list of processes it says nothing, not even that they ended.
    pub fn observe(
        &mut self,
        system: &SystemSample,
        processes: Option<&[ProcessSample]>,
        processors: usize,
        interval: Duration,
    ) {
        let Some(processes) = processes else { return };
        self.since = self.since.or(system.time);
        let seconds = seconds(self.last.replace(system.elapsed), system.elapsed, interval);
        let whole = seconds * processors as f64;
        if let Some(busy) = system.cpu.total {
            self.totals.seconds += seconds;
            self.totals.busy += part(busy.into()) * whole;
        }
        let time = system.time.map(milliseconds);
        for process in processes {
            let used = self.totals.program(&process.name);
            if !self.known.contains(&process.key) {
                used.processes += 1;
            }
            let cpu = process.usage.cpu.map(|cpu| part(cpu.into()) * whole);
            let io = process.usage.io().map(|io| io.max(0.0) * seconds);
            let gpu = process.usage.gpu.map(|gpu| part(gpu.into()) * seconds);
            let [received, sent] = [process.usage.received, process.usage.sent]
                .map(|rate| rate.map(|rate| rate.max(0.0) * seconds));
            join(&mut used.cpu, cpu);
            join(&mut used.io, io);
            join(&mut used.gpu, gpu);
            join(&mut used.received, received);
            join(&mut used.sent, sent);
            // Storage leaves out programs that did nothing, so their traffic has to count too.
            let all = [cpu, io, gpu, received, sent];
            if all.iter().any(|one| *one > Some(0.0)) {
                used.last = time.or(used.last);
            }
        }
        self.known.clear();
        self.known
            .extend(processes.iter().map(|process| process.key));
    }

    /// Hands over the totals and begins new ones. Processes that still run are not counted again.
    pub fn take(&mut self) -> UsageTotals {
        self.since = None;
        std::mem::take(&mut self.totals)
    }

    /// Counts processes that still run once more, for another hour.
    pub fn recount(&mut self) {
        self.known.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Usage;

    const SECOND: Duration = Duration::from_secs(1);

    fn process(pid: u32, name: &str, cpu: Option<f32>) -> ProcessSample {
        ProcessSample {
            key: ProcessKey { pid, started: 1 },
            name: name.into(),
            usage: Usage {
                cpu,
                read: cpu.map(|_| 100.0),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn sample(elapsed: f64, total: Option<f32>) -> SystemSample {
        let mut sample = SystemSample {
            elapsed,
            time: Some(SystemTime::UNIX_EPOCH + Duration::from_secs_f64(elapsed)),
            ..Default::default()
        };
        sample.cpu.total = total;
        sample
    }

    #[test]
    fn adds_up_programs_and_what_belongs_to_none() {
        let mut meter = UsageMeter::default();
        let first = [process(1, "a", None), process(2, "a", None)];
        meter.observe(&sample(1.0, None), Some(&first), 4, SECOND);
        let a = meter.totals.programs["a"];
        assert_eq!((a.cpu, a.io), (None, None), "not zero");
        // Without processes nothing is known, and they do not count again afterwards.
        meter.observe(&sample(2.0, Some(90.0)), None, 4, SECOND);
        let second = [process(1, "a", Some(25.0)), process(3, "b", Some(0.0))];
        meter.observe(&sample(3.0, Some(50.0)), Some(&second), 4, SECOND);
        let totals = &meter.totals;
        // Two seconds passed since the last list of processes.
        assert_eq!((totals.seconds, totals.busy), (2.0, 4.0));
        let a = totals.programs["a"];
        assert_eq!(
            (a.cpu, a.io, a.gpu, a.processes),
            (Some(2.0), Some(200.0), None, 2)
        );
        assert_eq!(a.last, Some(3_000));
        assert_eq!((totals.unattributed(), totals.share(&a)), (2.0, Some(50.0)));

        assert_eq!(meter.take().programs.len(), 2);
        meter.observe(&sample(4.0, Some(50.0)), Some(&second), 4, SECOND);
        assert_eq!(meter.totals.programs["a"].processes, 0);
        // A computer that slept did not work for an hour.
        meter.observe(&sample(3_600.0, Some(50.0)), Some(&second), 4, SECOND);
        assert_eq!(meter.totals.seconds, 2.0);

        let mut hours = meter.take();
        meter.recount();
        meter.observe(&sample(3_601.0, Some(50.0)), Some(&second), 4, SECOND);
        assert_eq!(meter.totals.programs["a"].processes, 1);
        hours.add(meter.take());
        hours.add(hours.clone());
        assert_eq!(hours.programs["a"].processes, 1, "the same in each hour");
    }

    #[test]
    fn a_program_that_only_receives_was_active() {
        let mut meter = UsageMeter::default();
        let mut quiet = process(1, "chat", Some(0.0));
        quiet.usage.read = Some(0.0);
        quiet.usage.write = Some(0.0);
        quiet.usage.received = Some(10.0);
        meter.observe(&sample(1.0, Some(5.0)), Some(&[quiet.clone()]), 4, SECOND);
        meter.take();
        meter.observe(&sample(2.0, Some(5.0)), Some(&[quiet]), 4, SECOND);
        let used = meter.totals.programs["chat"];
        assert_eq!((used.processes, used.received), (0, Some(10.0)));
        assert!(used.last.is_some());
    }

    #[test]
    fn a_recorded_time_is_added_up_from_history() {
        let mut history = History::new(Duration::from_secs(100));
        for second in 1..=5_u32 {
            let mut one = sample(second.into(), Some(50.0));
            let programs: Vec<_> = (0..12)
                .map(|pid| {
                    process(
                        pid,
                        &format!("p{pid}"),
                        Some(if pid == 0 { 25.0 } else { 1.0 }),
                    )
                })
                .collect();
            one.apps = crate::Apps::new(&programs);
            history.push(one, SECOND);
        }
        let totals = UsageTotals::recorded(&history, (2.0, 4.0), 4, SECOND);
        assert_eq!((totals.seconds, totals.busy), (3.0, 6.0));
        let first = totals.programs["p0"];
        assert_eq!(
            (first.cpu, first.io, first.processes),
            (Some(3.0), Some(300.0), 1)
        );
        assert_eq!(first.last, Some(4_000));
        let known: f64 = totals.programs.values().filter_map(|used| used.cpu).sum();
        assert!((known - 4.32).abs() < 1e-6, "with the others: {known}");
        assert!(totals.programs[OTHERS].cpu > Some(0.0));
    }

    #[test]
    fn many_programs_do_not_grow_without_end() {
        let mut meter = UsageMeter::default();
        let many = (0..5_000).map(|pid| process(pid, &pid.to_string(), Some(0.01)));
        let many: Vec<_> = many.collect();
        meter.observe(&sample(1.0, Some(50.0)), Some(&many), 1, SECOND);
        assert_eq!(meter.totals.programs.len(), MAX_PROGRAMS + 1);
        assert_eq!(meter.totals.programs[OTHERS].processes, 904);
        assert_eq!(UsageTotals::default().share(&Used::default()), None);
    }
}
