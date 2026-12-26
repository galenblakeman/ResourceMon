//! What each program sent and received over the last half hour, and since the start.

use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::Duration,
};

use crate::{ProcessSample, usage::seconds};

/// Seconds that are added up into one step.
pub const TRAFFIC_STEP: f64 = 5.0;
/// Seconds that are kept in steps.
pub const TRAFFIC_SPAN: f64 = 1_800.0;
/// Programs that are counted. The names of more are not kept.
const MAX_PROGRAMS: usize = 4_096;

/// Bytes received and sent.
type Bytes = [f64; 2];

struct Step {
    /// Its number since the start of the clock.
    at: i64,
    /// How long was observed.
    seconds: f64,
    /// Only those with traffic.
    programs: HashMap<Arc<str>, Bytes>,
}

/// Adds up rates by program. Nothing is counted while nobody tells the rates.
#[derive(Default)]
pub struct Traffic {
    steps: VecDeque<Step>,
    all: HashMap<Arc<str>, Bytes>,
    last: Option<f64>,
}

fn step(elapsed: f64) -> i64 {
    (elapsed / TRAFFIC_STEP).floor() as i64
}

fn add(sum: &mut Bytes, more: Bytes) {
    sum[0] += more[0];
    sum[1] += more[1];
}

impl Traffic {
    pub fn observe(
        &mut self,
        elapsed: f64,
        processes: Option<&[ProcessSample]>,
        interval: Duration,
    ) {
        let seconds = seconds(self.last.replace(elapsed), elapsed, interval);
        let rates = processes.unwrap_or_default().iter().filter_map(|process| {
            let usage = &process.usage;
            let known = usage.received.is_some() || usage.sent.is_some();
            let bytes = [usage.received, usage.sent].map(|rate| rate.unwrap_or(0.0) * seconds);
            known.then_some((&process.name, bytes))
        });
        let mut rates = rates.peekable();
        if rates.peek().is_none() {
            return;
        }
        let at = step(elapsed);
        if self.steps.back().is_none_or(|last| last.at != at) {
            self.steps.push_back(Step {
                at,
                seconds: 0.0,
                programs: HashMap::new(),
            });
        }
        let oldest = at - (TRAFFIC_SPAN / TRAFFIC_STEP) as i64;
        while self.steps.front().is_some_and(|first| first.at <= oldest) {
            self.steps.pop_front();
        }
        let Some(present) = self.steps.back_mut() else {
            return;
        };
        present.seconds += seconds;
        for (name, bytes) in rates.filter(|(_, bytes)| *bytes != [0.0; 2]) {
            for programs in [&mut present.programs, &mut self.all] {
                if let Some(sum) = programs.get_mut(name) {
                    add(sum, bytes);
                } else if programs.len() < MAX_PROGRAMS {
                    programs.insert(name.clone(), bytes);
                }
            }
        }
    }

    /// Every program that received or sent anything since the start.
    pub fn programs(&self) -> impl Iterator<Item = &Arc<str>> {
        self.all.keys()
    }

    /// Whether anything was ever counted.
    pub fn known(&self) -> bool {
        !self.steps.is_empty()
    }

    /// The steps of these seconds before `until`, the newest first.
    fn between(&self, until: f64, seconds: f64) -> impl Iterator<Item = &Step> {
        let (from, to) = (step(until - seconds), step(until));
        let steps = self.steps.iter().rev();
        steps
            .skip_while(move |step| step.at > to)
            .take_while(move |step| step.at > from)
    }

    /// Bytes received and sent, of one program or of all. Without `seconds` it is since the start. `None` if nothing
    /// was observed then.
    pub fn total(&self, name: Option<&str>, until: f64, seconds: Option<f64>) -> Option<Bytes> {
        let sum = |programs: &HashMap<Arc<str>, Bytes>| match name {
            Some(name) => programs.get(name).copied().unwrap_or_default(),
            None => programs.values().fold([0.0; 2], |mut sum, bytes| {
                add(&mut sum, *bytes);
                sum
            }),
        };
        let mut total = [0.0; 2];
        if let Some(seconds) = seconds {
            let mut steps = self.between(until, seconds).peekable();
            steps.peek()?;
            steps.for_each(|step| add(&mut total, sum(&step.programs)));
            return Some(total);
        }
        self.steps.front()?;
        total = sum(&self.all);
        let later = self.steps.iter().rev();
        for step in later.take_while(|one| one.at > step(until)) {
            let [received, sent] = sum(&step.programs);
            total = [total[0] - received, total[1] - sent].map(|bytes| bytes.max(0.0));
        }
        Some(total)
    }

    /// What a program receives and sends in a second, and the bytes of both as in [`Self::total`]. The rates are those of
    /// its `live` processes, or without them those of the step at `until`.
    pub fn of(
        &self,
        name: &str,
        live: Option<&[ProcessSample]>,
        until: f64,
        seconds: Option<f64>,
    ) -> [Option<f64>; 4] {
        let mut rates = [None; 2];
        if let Some(processes) = live {
            for process in processes.iter().filter(|process| *process.name == *name) {
                let more = [process.usage.received, process.usage.sent];
                for (rate, more) in rates.iter_mut().zip(more) {
                    *rate = more.map_or(*rate, |more| Some(rate.unwrap_or(0.0) + more));
                }
            }
        } else if let Some(bytes) = self.total(Some(name), until, Some(TRAFFIC_STEP)) {
            let covered = self.covered(until, TRAFFIC_STEP);
            rates = bytes.map(|bytes| (covered > 0.0).then_some(bytes / covered));
        }
        let total = self.total(Some(name), until, seconds);
        let [received, sent] = [0, 1].map(|at| total.map(|total| total[at]));
        [rates[0], rates[1], received, sent]
    }

    /// How many of these seconds were observed.
    pub fn covered(&self, until: f64, seconds: f64) -> f64 {
        self.between(until, seconds).map(|step| step.seconds).sum()
    }

    /// Bytes per second in both directions for each step up to `until`, the newest last. It begins after the last
    /// time that was not observed.
    pub fn rates(&self, name: &str, until: f64, seconds: f64) -> Vec<f32> {
        let mut rates = Vec::new();
        let mut next: Option<i64> = None;
        for step in self.between(until, seconds) {
            let gap = next.map_or(0.0, |next| (next - step.at) as f64 * TRAFFIC_STEP);
            if gap > step.seconds.max(TRAFFIC_STEP) * 2.5 {
                break;
            }
            next = Some(step.at);
            let [received, sent] = step.programs.get(name).copied().unwrap_or_default();
            rates.push(((received + sent) / step.seconds.max(f64::MIN_POSITIVE)) as f32);
        }
        rates.reverse();
        rates
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Usage;

    fn process(name: &str, rate: Option<f64>) -> ProcessSample {
        ProcessSample {
            name: name.into(),
            usage: Usage {
                received: rate,
                sent: rate.map(|rate| rate * 2.0),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn traffic_adds_up_for_each_time() {
        let mut traffic = Traffic::default();
        let second = Duration::from_secs(1);
        traffic.observe(0.0, Some(&[process("a", None)]), second);
        assert!(!traffic.known(), "nobody counts");
        assert_eq!(traffic.total(Some("a"), 0.0, None), None);
        for elapsed in 0..100 {
            let processes = [process("a", Some(10.0)), process("b", Some(0.0))];
            traffic.observe(elapsed.into(), Some(&processes), second);
        }
        assert_eq!(
            traffic.total(Some("a"), 99.0, None),
            Some([1_000.0, 2_000.0])
        );
        assert_eq!(
            traffic.total(Some("a"), 99.0, Some(60.0)),
            Some([600.0, 1_200.0])
        );
        assert_eq!(
            traffic.total(None, 99.0, Some(60.0)),
            Some([600.0, 1_200.0])
        );
        assert_eq!(traffic.total(Some("b"), 99.0, Some(60.0)), Some([0.0; 2]));
        // At a past moment, what came later does not count.
        assert_eq!(traffic.total(Some("a"), 49.0, None), Some([500.0, 1_000.0]));
        assert_eq!(traffic.covered(99.0, 60.0), 60.0);
        assert_eq!(traffic.rates("a", 99.0, 60.0), [30.0; 12]);
        let then = traffic.of("a", None, 99.0, None).map(Option::unwrap);
        assert_eq!(then[..2], [10.0, 20.0]);
        assert_eq!(then[2..], traffic.total(Some("a"), 99.0, None).unwrap());
        let both = [process("a", Some(1.0)), process("a", Some(2.0))];
        let now = traffic.of("a", Some(&both), 99.0, None).map(Option::unwrap);
        assert_eq!(now[..2], [3.0, 6.0]);
        assert_eq!(traffic.of("a", Some(&[]), 99.0, None)[0], None);
    }

    #[test]
    fn old_steps_go_and_gaps_are_not_joined() {
        let mut traffic = Traffic::default();
        let interval = Duration::from_secs(5);
        for elapsed in (0..4_000)
            .step_by(5)
            .filter(|at| !(3_000..3_500).contains(at))
        {
            traffic.observe(elapsed.into(), Some(&[process("a", Some(1.0))]), interval);
        }
        assert!(traffic.steps.len() <= 360);
        assert_eq!(traffic.rates("a", 3_999.0, TRAFFIC_SPAN).len(), 100);
        assert_eq!(traffic.total(Some("a"), 3_999.0, None).unwrap()[0], 3_500.0);
        assert!(traffic.total(Some("a"), 3_400.0, Some(60.0)).is_none());
    }
}
