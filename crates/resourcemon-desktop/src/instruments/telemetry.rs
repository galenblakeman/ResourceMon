use resourcemon_core::{History, SystemSample};
use resourcemon_monitor::{
    devices::{Devices, Resource},
    format,
    lang::tr,
    reading::Reading,
};

pub const COLUMNS: usize = 40;

pub fn nonnegative(value: Option<f64>) -> Option<f64> {
    value.filter(|value| value.is_finite() && *value >= 0.0)
}

pub fn fraction(percent: Option<f64>) -> Option<f32> {
    nonnegative(percent).map(|value| (value / 100.0).min(1.0) as f32)
}

pub fn core(sample: &SystemSample, index: usize) -> Option<f32> {
    fraction(sample.cpu.logical.get(index).copied().map(f64::from))
}

/// Resolve the same selected devices and measures as the normal charts and gauges.
pub struct Frame<'a> {
    pub devices: &'a Devices,
    pub sample: &'a SystemSample,
    pub cpu: Option<f64>,
    pub memory: Option<f64>,
    pub gpu: Option<f64>,
    pub disk: [Option<f64>; 2],
    pub network: [Option<f64>; 2],
}

impl<'a> Frame<'a> {
    pub fn new(devices: &'a Devices, sample: &'a SystemSample) -> Self {
        let level = |resource| nonnegative(devices.value(resource, sample));
        let directions = |resource| {
            Reading::Whole(resource)
                .directions(devices, sample)
                .unwrap_or_default()
                .map(nonnegative)
        };
        Self {
            devices,
            sample,
            cpu: level(Resource::Cpu),
            memory: level(Resource::Memory),
            gpu: level(Resource::Gpu),
            disk: directions(Resource::Disk(0)),
            network: directions(Resource::Network),
        }
    }

    pub fn active(&self) -> bool {
        [self.cpu, self.gpu]
            .into_iter()
            .chain(self.disk)
            .chain(self.network)
            .flatten()
            .any(|value| value > 0.0)
    }

    pub fn summary(&self) -> String {
        let percent = |value: Option<f64>| format::percent(value.map(|value| value as f32));
        format!(
            "{}  {}\n{}  {}\n{}  {}\n{}  {} / {}\n{}  {} / {}",
            tr("CPU"),
            percent(self.cpu),
            tr("Memory"),
            percent(self.memory),
            tr("GPU"),
            percent(self.gpu),
            self.devices.name(Resource::Disk(0)),
            format::rate(self.disk[0]),
            format::rate(self.disk[1]),
            tr("Network"),
            format::rate(self.network[0]),
            format::rate(self.network[1]),
        )
    }
}

/// One actual sample per time bucket. Empty buckets stay empty, and all renderers share the same time axis.
/// While a new session warms up, use the occupied part of the selected range.
pub struct Timeline<'a> {
    bounds: [f64; 2],
    samples: [Option<&'a SystemSample>; COLUMNS],
    count: usize,
    gap: f64,
}

impl<'a> Timeline<'a> {
    pub fn new(history: &'a History, until: Option<f64>, span: f64, interval: f64) -> Self {
        let end = until
            .or_else(|| history.latest().map(|sample| sample.elapsed))
            .unwrap_or(0.0);
        let start = end - span;
        let first = history
            .between(start, end)
            .next()
            .map_or(start, |sample| sample.elapsed);
        let start = first.max(start).min(end - interval);
        let count = (((end - start) / interval).ceil() as usize).clamp(1, COLUMNS);
        let step = (end - start) / count as f64;
        let mut samples = [None; COLUMNS];
        for (index, column) in samples[..count].iter_mut().enumerate() {
            let from = start + step * index as f64;
            let to = if index + 1 == count {
                end
            } else {
                start + step * (index + 1) as f64
            };
            *column = history
                .between(from, to)
                .rev()
                .find(|sample| index + 1 == count || sample.elapsed < to);
        }
        Self {
            bounds: [start, end],
            samples,
            count,
            gap: 2.5 * interval.max(step),
        }
    }

    pub fn range(&self) -> [f64; 2] {
        self.bounds
    }

    pub fn columns(&self) -> &[Option<&'a SystemSample>] {
        &self.samples[..self.count]
    }

    pub fn position(&self, elapsed: f64) -> f32 {
        ((elapsed - self.bounds[0]) / (self.bounds[1] - self.bounds[0])).clamp(0.0, 1.0) as f32
    }

    pub fn connected(&self, older: &SystemSample, newer: &SystemSample) -> bool {
        newer.elapsed - older.elapsed <= self.gap
    }

    pub fn nearest(&self, at: f64) -> Option<&'a SystemSample> {
        self.columns()
            .iter()
            .flatten()
            .copied()
            .min_by(|a, b| (a.elapsed - at).abs().total_cmp(&(b.elapsed - at).abs()))
            .filter(|sample| (sample.elapsed - at).abs() <= self.gap / 2.5)
    }

    pub fn step(&self, at: f64, direction: i8) -> Option<&'a SystemSample> {
        let mut samples = self.columns().iter().flatten().copied();
        if direction < 0 {
            samples.rfind(|sample| sample.elapsed < at)
        } else {
            samples.find(|sample| sample.elapsed > at)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn normalization_keeps_missing_and_zero_distinct() {
        assert_eq!(fraction(None), None);
        assert_eq!(fraction(Some(f64::NAN)), None);
        assert_eq!(fraction(Some(f64::INFINITY)), None);
        assert_eq!(fraction(Some(-0.1)), None);
        assert_eq!(fraction(Some(0.0)), Some(0.0));
        assert_eq!(fraction(Some(50.0)), Some(0.5));
        assert_eq!(fraction(Some(110.0)), Some(1.0));
    }

    #[test]
    fn timeline_bounds_geometry_and_leaves_sample_gaps() {
        let mut history = History::new(Duration::from_secs(120));
        for elapsed in (0..=120).filter(|elapsed| !(20..90).contains(elapsed)) {
            history.push(
                SystemSample {
                    elapsed: f64::from(elapsed),
                    ..Default::default()
                },
                Duration::from_secs(1),
            );
        }
        let timeline = Timeline::new(&history, None, 120.0, 1.0);
        assert_eq!(timeline.columns().len(), COLUMNS);
        assert!(timeline.columns().iter().any(Option::is_none));
        assert!(timeline.nearest(50.0).is_none());
        assert_eq!(timeline.position(60.0), 0.5);
        assert_eq!(timeline.nearest(120.0).unwrap().elapsed, 120.0);
        assert_eq!(timeline.step(120.0, -1).unwrap().elapsed, 116.0);
    }

    #[test]
    fn frame_maps_invalid_values_and_missing_devices_without_inventing_activity() {
        let sample = SystemSample {
            cpu: resourcemon_core::CpuSample {
                total: Some(f32::NAN),
                logical: vec![0.0, 82.0, -1.0],
                ..Default::default()
            },
            ..Default::default()
        };
        let devices = Devices::new(&Default::default(), &sample);
        let frame = Frame::new(&devices, &sample);
        assert_eq!(frame.cpu, None);
        assert_eq!(frame.memory, None);
        assert_eq!(frame.gpu, None);
        assert_eq!(frame.disk, [None; 2]);
        assert_eq!(core(&sample, 0), Some(0.0));
        assert_eq!(core(&sample, 1), Some(0.82));
        assert_eq!(core(&sample, 2), None);
        assert!(!frame.active());
    }
}
