use std::{collections::VecDeque, time::Duration};

use crate::SystemSample;

/// Upper bound whatever the span and interval: one hour at two samples a second.
pub const MAX_HISTORY_SAMPLES: usize = 7_200;

/// Recent machine-wide samples, bounded by age and count.
#[derive(Debug, Clone)]
pub struct History {
    samples: VecDeque<Entry>,
    span: Duration,
    /// Samples from this moment on stay although they are older than the span.
    held: Option<f64>,
}

#[derive(Debug, Clone)]
struct Entry {
    sample: SystemSample,
    /// Readings are missing before this sample, so a chart must not join it to the one before.
    after_gap: bool,
}

impl History {
    pub fn new(span: Duration) -> Self {
        Self {
            samples: VecDeque::new(),
            span,
            held: None,
        }
    }

    /// Keeps samples from this moment on, such as those on a paused chart. The limit on their number still holds.
    pub fn hold(&mut self, from: Option<f64>) {
        self.held = from;
        self.trim();
    }

    /// Adds a sample. `interval` is the longest expected time since the last one.
    pub fn push(&mut self, sample: SystemSample, interval: Duration) {
        let after_gap = self.samples.back().is_some_and(|last| {
            sample.elapsed - last.sample.elapsed > interval.as_secs_f64() * 2.5
        });
        self.samples.push_back(Entry { sample, after_gap });
        self.trim();
    }

    /// Puts samples from before the first one in front of it, such as those of an earlier run. They are oldest first.
    /// Those that were put there before, with negative times, are replaced.
    pub fn restore(&mut self, samples: Vec<SystemSample>, interval: Duration) {
        let old = |entry: &Entry| entry.sample.elapsed < 0.0;
        self.samples.drain(..self.samples.partition_point(old));
        let first = self.samples.front().map(|entry| entry.sample.elapsed);
        let recent = std::mem::take(&mut self.samples);
        for sample in samples {
            if first.is_none_or(|first| sample.elapsed < first) {
                self.push(sample, interval);
            }
        }
        let mut recent = recent.into_iter();
        if let Some(entry) = recent.next() {
            self.push(entry.sample, interval);
        }
        self.samples.extend(recent);
        self.trim();
    }

    /// Changes how much is kept. Shortening drops older samples and returns their memory.
    pub fn set_span(&mut self, span: Duration) {
        let shorter = span < self.span;
        self.span = span;
        self.trim();
        if shorter {
            self.samples.shrink_to_fit();
        }
    }

    pub fn span(&self) -> Duration {
        self.span
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    pub fn latest(&self) -> Option<&SystemSample> {
        self.samples.back().map(|entry| &entry.sample)
    }

    /// Every kept sample, oldest first.
    pub fn samples(&self) -> impl Iterator<Item = &SystemSample> {
        self.samples.iter().map(|entry| &entry.sample)
    }

    /// The samples taken from `from` to `to`, in elapsed seconds.
    pub fn between(&self, from: f64, to: f64) -> impl DoubleEndedIterator<Item = &SystemSample> {
        let (first, end) = self.positions(from, to);
        self.samples.range(first..end).map(|entry| &entry.sample)
    }

    /// As [`Self::between`], split where readings are missing.
    pub fn unbroken(&self, from: f64, to: f64) -> Vec<Vec<&SystemSample>> {
        let (first, end) = self.positions(from, to);
        let mut parts: Vec<Vec<&SystemSample>> = Vec::new();
        for entry in self.samples.range(first..end) {
            match parts.last_mut() {
                Some(part) if !entry.after_gap => part.push(&entry.sample),
                _ => parts.push(vec![&entry.sample]),
            }
        }
        parts
    }

    /// The usual time between two samples, which is the median.
    pub fn spacing(&self) -> Duration {
        let mut gaps: Vec<f64> = self
            .samples
            .iter()
            .zip(self.samples.iter().skip(1))
            .map(|(one, next)| next.sample.elapsed - one.sample.elapsed)
            .collect();
        gaps.sort_by(f64::total_cmp);
        let usual = gaps.get(gaps.len() / 2);
        usual
            .and_then(|gap| Duration::try_from_secs_f64(*gap).ok())
            .unwrap_or(Duration::from_secs(1))
    }

    /// How many seconds between two moments have a reading. Each sample stands for the time since the one before, or for
    /// `spacing` where some are missing in between.
    pub fn observed(
        &self,
        from: f64,
        to: f64,
        spacing: Duration,
        has: impl Fn(&SystemSample) -> bool,
    ) -> f64 {
        let (first, end) = self.positions(from, to);
        let mut last = first
            .checked_sub(1)
            .and_then(|before| Some(self.samples.get(before)?.sample.elapsed));
        let mut observed = 0.0;
        for entry in self.samples.range(first..end) {
            let elapsed = entry.sample.elapsed;
            let seconds = crate::usage::seconds(last.replace(elapsed), elapsed, spacing);
            if has(&entry.sample) {
                observed += seconds.min(elapsed - from);
            }
        }
        observed
    }

    /// The sample `steps` after the one taken closest to a moment, or before it if negative.
    pub fn step(&self, elapsed: f64, steps: isize) -> Option<&SystemSample> {
        let current = self.nearest(elapsed)?.elapsed;
        let position = self.positions(current, current).0;
        let last = self.samples.len() - 1;
        let position = position.saturating_add_signed(steps).min(last);
        self.samples.get(position).map(|entry| &entry.sample)
    }

    /// The sample taken closest to a moment.
    pub fn nearest(&self, elapsed: f64) -> Option<&SystemSample> {
        let after = self.positions(elapsed, elapsed).0;
        let around = after.saturating_sub(1)..(after + 1).min(self.samples.len());
        let samples = self.samples.range(around).map(|entry| &entry.sample);
        samples.min_by(|a, b| {
            let distance = |sample: &SystemSample| (sample.elapsed - elapsed).abs();
            distance(a).total_cmp(&distance(b))
        })
    }

    fn positions(&self, from: f64, to: f64) -> (usize, usize) {
        let first = self
            .samples
            .partition_point(|entry| entry.sample.elapsed < from);
        let end = self
            .samples
            .partition_point(|entry| entry.sample.elapsed <= to);
        (first, end.max(first))
    }

    /// Splits one metric into unbroken runs of `[elapsed, value]`, broken where readings are missing. They include
    /// one sample on each side of the time from `from` to `to`, so that a line reaches both edges of its chart.
    ///
    /// Samples closer together than `resolution` seconds are thinned to their lowest and highest, so a short spike
    /// stays visible on a long chart. Zero keeps every sample.
    pub fn runs(
        &self,
        from: f64,
        to: f64,
        resolution: f64,
        metric: impl Fn(&SystemSample) -> Option<f64>,
    ) -> Vec<Vec<[f64; 2]>> {
        let mut runs = Vec::new();
        let mut run = Thinned::new(resolution);
        let (first, end) = self.positions(from, to);
        let range = first.saturating_sub(1)..(end + 1).min(self.samples.len());
        for entry in self.samples.range(range) {
            let value = metric(&entry.sample).filter(|value| value.is_finite());
            if entry.after_gap || value.is_none() {
                runs.extend(run.take());
            }
            if let Some(value) = value {
                run.push([entry.sample.elapsed, value]);
            }
        }
        runs.extend(run.take());
        runs
    }

    fn trim(&mut self) {
        let Some(newest) = self.samples.back().map(|entry| entry.sample.elapsed) else {
            return;
        };
        let oldest = (newest - self.span.as_secs_f64()).min(self.held.unwrap_or(f64::INFINITY));
        while self.samples.len() > MAX_HISTORY_SAMPLES
            || self
                .samples
                .front()
                .is_some_and(|entry| entry.sample.elapsed < oldest)
        {
            self.samples.pop_front();
        }
    }
}

/// One unbroken run being thinned.
struct Thinned {
    resolution: f64,
    points: Vec<[f64; 2]>,
    /// The current bucket with its lowest and highest points. Buckets follow absolute time, so that points do not
    /// shift between them as the chart scrolls.
    bucket: Option<(f64, [f64; 2], [f64; 2])>,
}

impl Thinned {
    fn new(resolution: f64) -> Self {
        Self {
            resolution,
            points: Vec::new(),
            bucket: None,
        }
    }

    fn push(&mut self, point: [f64; 2]) {
        if self.resolution <= 0.0 {
            self.points.push(point);
            return;
        }
        let index = (point[0] / self.resolution).floor();
        match &mut self.bucket {
            Some((current, low, high)) if *current == index => {
                if point[1] < low[1] {
                    *low = point;
                }
                if point[1] > high[1] {
                    *high = point;
                }
            }
            _ => {
                self.flush();
                self.bucket = Some((index, point, point));
            }
        }
    }

    fn flush(&mut self) {
        let Some((_, low, high)) = self.bucket.take() else {
            return;
        };
        let (first, second) = if low[0] <= high[0] {
            (low, high)
        } else {
            (high, low)
        };
        self.points.push(first);
        if first != second {
            self.points.push(second);
        }
    }

    /// Ends the run and returns it, unless it is empty.
    fn take(&mut self) -> Option<Vec<[f64; 2]>> {
        self.flush();
        (!self.points.is_empty()).then(|| std::mem::take(&mut self.points))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn sample(elapsed: f64, cpu: Option<f32>) -> SystemSample {
        let mut sample = SystemSample {
            elapsed,
            ..Default::default()
        };
        sample.cpu.total = cpu;
        sample
    }

    fn cpu(sample: &SystemSample) -> Option<f64> {
        sample.cpu.total.map(f64::from)
    }

    #[test]
    fn drops_samples_older_than_the_span() {
        let mut history = History::new(Duration::from_secs(10));
        for second in 0..100 {
            history.push(sample(second.into(), Some(1.0)), SECOND);
        }
        assert_eq!(history.len(), 11);
        assert_eq!(history.runs(0.0, 1e9, 0.0, cpu)[0][0][0], 89.0);
    }

    #[test]
    fn count_is_bounded_even_when_the_span_is_not() {
        let mut history = History::new(Duration::from_secs(u32::MAX.into()));
        for tick in 0..MAX_HISTORY_SAMPLES + 50 {
            history.push(sample(tick as f64, None), SECOND);
        }
        assert_eq!(history.len(), MAX_HISTORY_SAMPLES);
    }

    #[test]
    fn shortening_the_span_releases_samples() {
        let mut history = History::new(Duration::from_secs(1_000));
        for second in 0..1_000 {
            history.push(sample(second.into(), None), SECOND);
        }
        history.set_span(Duration::from_secs(60));
        assert_eq!(history.len(), 61);
        assert!(history.samples.capacity() < 1_000);
    }

    #[test]
    fn missing_values_and_time_gaps_break_the_line() {
        let mut history = History::new(Duration::from_secs(100));
        for (elapsed, value) in [
            (0.0, Some(1.0)),
            (1.0, Some(2.0)),
            (2.0, None),
            (3.0, Some(3.0)),
            (20.0, Some(4.0)),
            (21.0, Some(f32::NAN)),
        ] {
            history.push(sample(elapsed, value), SECOND);
        }
        assert_eq!(
            history.runs(0.0, 1e9, 0.0, cpu),
            vec![
                vec![[0.0, 1.0], [1.0, 2.0]],
                vec![[3.0, 3.0]],
                vec![[20.0, 4.0]]
            ]
        );
    }

    #[test]
    fn thinning_keeps_spikes_and_order() {
        let mut history = History::new(Duration::from_secs(1_000));
        for second in 0..600 {
            let value = if second == 333 { 99.0 } else { 5.0 };
            history.push(sample(second.into(), Some(value)), SECOND);
        }
        let runs = history.runs(0.0, 1e9, 10.0, cpu);
        assert_eq!(runs.len(), 1);
        assert!(runs[0].len() <= 120);
        assert!(runs[0].contains(&[333.0, 99.0]));
        assert!(runs[0].is_sorted_by(|a, b| a[0] < b[0]));
    }

    #[test]
    fn a_part_of_the_history_reaches_one_sample_past_its_edges() {
        let mut history = History::new(Duration::from_secs(100));
        for second in 0..10 {
            history.push(sample(second.into(), Some(1.0)), SECOND);
        }
        let times = |from, to| -> Vec<f64> {
            let samples = history.between(from, to);
            samples.map(|sample| sample.elapsed).collect()
        };
        assert_eq!(times(3.0, 5.0), [3.0, 4.0, 5.0]);
        assert_eq!(times(5.0, 3.0), [0.0; 0]);
        let runs = history.runs(3.5, 5.5, 0.0, cpu);
        let drawn: Vec<f64> = runs[0].iter().map(|point| point[0]).collect();
        assert_eq!(drawn, [3.0, 4.0, 5.0, 6.0]);
        let nearest = |at| history.nearest(at).map(|sample| sample.elapsed);
        assert_eq!(nearest(4.4), Some(4.0));
        assert_eq!(nearest(4.6), Some(5.0));
        assert_eq!(nearest(-5.0), Some(0.0));
        assert_eq!(nearest(99.0), Some(9.0));
        assert!(History::new(SECOND).nearest(1.0).is_none());
    }

    #[test]
    fn held_samples_outlive_the_span_until_released() {
        let mut history = History::new(Duration::from_secs(10));
        for second in 0..5 {
            history.push(sample(second.into(), None), SECOND);
        }
        history.hold(Some(2.0));
        for second in 5..40 {
            history.push(sample(second.into(), None), SECOND);
        }
        assert_eq!(history.samples().next().unwrap().elapsed, 2.0);
        history.hold(None);
        assert_eq!(history.samples().next().unwrap().elapsed, 29.0);
    }

    #[test]
    fn steps_stop_at_both_ends_and_gaps_split_parts() {
        let mut history = History::new(Duration::from_secs(100));
        assert!(history.step(0.0, 1).is_none());
        for elapsed in [0.0, 1.0, 20.0, 21.0] {
            history.push(sample(elapsed, None), SECOND);
        }
        let step = |at, steps| history.step(at, steps).unwrap().elapsed;
        assert_eq!(step(1.2, 1), 20.0);
        assert_eq!(step(1.2, -1), 0.0);
        assert_eq!(step(0.0, -1), 0.0);
        assert_eq!(step(21.0, 5), 21.0);
        let parts = history.unbroken(0.0, 100.0);
        assert_eq!(parts.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2]);
    }

    #[test]
    fn restored_samples_come_first_and_after_a_gap() {
        let mut history = History::new(Duration::from_secs(100));
        history.push(sample(1.0, Some(3.0)), SECOND);
        history.push(sample(2.0, Some(4.0)), SECOND);
        let earlier = [-200.0, -9.0, -8.0, 5.0].map(|at| sample(at, Some(1.0)));
        history.restore(earlier.into(), SECOND);
        let times: Vec<f64> = history.samples().map(|sample| sample.elapsed).collect();
        assert_eq!(times, [-9.0, -8.0, 1.0, 2.0]);
        let parts = history.unbroken(-100.0, 100.0);
        assert_eq!(parts.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2]);
        let again = [-9.0, -8.0, -7.0].map(|at| sample(at, Some(1.0)));
        history.restore(again.into(), SECOND);
        let times: Vec<f64> = history.samples().map(|sample| sample.elapsed).collect();
        assert_eq!(times, [-9.0, -8.0, -7.0, 1.0, 2.0]);
        let mut empty = History::new(Duration::from_secs(100));
        empty.restore(vec![sample(-1.0, None)], SECOND);
        assert_eq!(empty.len(), 1);
    }

    #[test]
    fn empty_history_has_no_runs() {
        assert!(History::new(SECOND).runs(0.0, 1e9, 0.0, cpu).is_empty());
    }

    #[test]
    fn only_time_with_readings_is_observed() {
        let mut history = History::new(Duration::from_secs(1_000));
        assert_eq!(history.observed(0.0, 10.0, SECOND, |_| true), 0.0);
        for elapsed in [0.0, 2.0, 4.0, 6.0, 100.0, 102.0] {
            let sample = SystemSample {
                elapsed,
                ..Default::default()
            };
            history.push(sample, SECOND);
        }
        let spacing = history.spacing();
        assert_eq!(spacing, 2 * SECOND);
        let observed = |from, to| history.observed(from, to, spacing, |_| true);
        assert_eq!(observed(1.0, 6.0), 5.0);
        // The first one after the gap stands for no more than the others.
        assert_eq!(observed(50.0, 110.0), 4.0);
        assert_eq!(observed(10.0, 90.0), 0.0);
        assert_eq!(observed(f64::NEG_INFINITY, f64::INFINITY), 12.0);
        let some = |sample: &SystemSample| sample.elapsed != 4.0;
        assert_eq!(history.observed(1.0, 6.0, spacing, some), 3.0);
    }
}
