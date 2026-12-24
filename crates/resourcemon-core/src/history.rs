use std::{collections::VecDeque, time::Duration};

use crate::SystemSample;

/// Upper bound whatever the span and interval: one hour at two samples a second.
pub const MAX_HISTORY_SAMPLES: usize = 7_200;

/// Recent machine-wide samples, bounded by age and count.
#[derive(Debug)]
pub struct History {
    samples: VecDeque<Entry>,
    span: Duration,
}

#[derive(Debug)]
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
        }
    }

    /// Adds a sample. `interval` is the longest expected time since the last one.
    pub fn push(&mut self, sample: SystemSample, interval: Duration) {
        let after_gap = self.samples.back().is_some_and(|last| {
            sample.elapsed - last.sample.elapsed > interval.as_secs_f64() * 2.5
        });
        self.samples.push_back(Entry { sample, after_gap });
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

    /// Splits one metric into unbroken runs of `[elapsed, value]`, broken where readings are missing.
    ///
    /// Samples closer together than `resolution` seconds are thinned to their lowest and highest, so a short spike
    /// stays visible on a long chart. Zero keeps every sample.
    pub fn runs(
        &self,
        resolution: f64,
        metric: impl Fn(&SystemSample) -> Option<f64>,
    ) -> Vec<Vec<[f64; 2]>> {
        let mut runs = Vec::new();
        let mut run = Thinned::new(resolution);
        for entry in &self.samples {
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
        let oldest = newest - self.span.as_secs_f64();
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
        assert_eq!(history.runs(0.0, cpu)[0][0][0], 89.0);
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
            history.runs(0.0, cpu),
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
        let runs = history.runs(10.0, cpu);
        assert_eq!(runs.len(), 1);
        assert!(runs[0].len() <= 120);
        assert!(runs[0].contains(&[333.0, 99.0]));
        assert!(runs[0].is_sorted_by(|a, b| a[0] < b[0]));
    }

    #[test]
    fn empty_history_has_no_runs() {
        assert!(History::new(SECOND).runs(0.0, cpu).is_empty());
    }
}
