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

    /// Splits one metric into unbroken runs of `[elapsed, value]`, broken where readings are missing.
    pub fn runs(&self, metric: impl Fn(&SystemSample) -> Option<f64>) -> Vec<Vec<[f64; 2]>> {
        let mut runs = Vec::new();
        let mut run = Vec::new();
        for entry in &self.samples {
            let value = metric(&entry.sample).filter(|value| value.is_finite());
            if (entry.after_gap || value.is_none()) && !run.is_empty() {
                runs.push(std::mem::take(&mut run));
            }
            if let Some(value) = value {
                run.push([entry.sample.elapsed, value]);
            }
        }
        if !run.is_empty() {
            runs.push(run);
        }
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
        assert_eq!(history.runs(cpu)[0][0][0], 89.0);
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
            history.runs(cpu),
            vec![
                vec![[0.0, 1.0], [1.0, 2.0]],
                vec![[3.0, 3.0]],
                vec![[20.0, 4.0]]
            ]
        );
    }

    #[test]
    fn empty_history_has_no_runs() {
        assert!(History::new(SECOND).runs(cpu).is_empty());
    }
}
