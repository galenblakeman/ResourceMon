//! What one gauge can show: a resource, or another reading of its device.

use resourcemon_core::{History, ProcessSample, SystemSample};

use crate::{
    devices::{Devices, Resource, Row, Unit},
    format,
    lang::tr,
    measures::{self, MEASURES, Part},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reading {
    /// Its level, with the texts and the rows of that resource.
    Whole(Resource),
    /// One of [`MEASURES`].
    Measure(usize),
}

impl Reading {
    /// The resources, and all measures but their levels and the shares of the time, which have no current value to look at.
    /// Windows never tells the watts of a graphics card, only the share of its limit.
    pub fn all() -> impl Iterator<Item = Self> {
        let measures = (0..MEASURES.len()).map(Self::Measure);
        let others = measures.filter(|reading| match (reading.part(), reading.resource()) {
            (Part::Level | Part::Limited, _) => false,
            (Part::Power, Resource::Gpu) => !cfg!(windows),
            _ => true,
        });
        Resource::ALL.into_iter().map(Self::Whole).chain(others)
    }

    pub fn find(key: &str) -> Option<Self> {
        Self::all().find(|reading| reading.key() == key)
    }

    /// The name that settings use.
    pub fn key(self) -> &'static str {
        match self {
            Self::Whole(resource) => resource.key(),
            Self::Measure(at) => MEASURES[at].0,
        }
    }

    pub fn resource(self) -> Resource {
        match self {
            Self::Whole(resource) => resource,
            Self::Measure(at) => MEASURES[at].1,
        }
    }

    pub fn part(self) -> Part {
        match self {
            Self::Whole(_) => Part::Level,
            Self::Measure(at) => MEASURES[at].2,
        }
    }

    pub fn name(self, devices: &Devices) -> String {
        match self {
            Self::Whole(resource) => devices.name(resource),
            Self::Measure(_) => measures::name(devices, self.resource(), self.part()),
        }
    }

    pub fn unit(self, devices: &Devices) -> Unit {
        match self {
            Self::Whole(resource) => devices.unit(resource),
            Self::Measure(_) => measures::unit(self.part()),
        }
    }

    pub fn value(self, devices: &Devices, sample: &SystemSample) -> Option<f64> {
        match self {
            Self::Whole(resource) => devices.value(resource, sample),
            Self::Measure(at) => measures::value(devices, sample, at),
        }
    }

    pub fn text(self, devices: &Devices, sample: &SystemSample) -> String {
        match self {
            Self::Whole(resource) => devices.text(resource, sample),
            Self::Measure(_) => self.written(devices, self.value(devices, sample)),
        }
    }

    fn written(self, devices: &Devices, value: Option<f64>) -> String {
        let unit = self.unit(devices);
        value.map_or(format::MISSING.into(), |value| unit.text(value))
    }

    /// The line below the value: the amount behind a share, or whose reading it is.
    pub fn detail(self, devices: &Devices, sample: &SystemSample) -> String {
        let gpu = devices.gpu(sample);
        match (self.part(), self.resource()) {
            (Part::Level, resource) => devices.detail(resource, sample),
            (Part::Committed, _) => {
                format::part(sample.memory.committed, sample.memory.commit_limit)
            }
            (Part::Memory, _) => format::part(
                gpu.and_then(|gpu| gpu.memory_used),
                gpu.and_then(|gpu| gpu.memory_total),
            ),
            (_, Resource::Cpu) => format::clock(sample.cpu.clock_mhz),
            (_, Resource::Memory) => String::new(),
            (_, resource @ Resource::Disk(_)) => {
                let disk = devices.disk(resource, sample);
                disk.map_or(String::new(), |disk| disk.name.to_string())
            }
            (_, Resource::Network) => {
                let network = devices.network(sample);
                network.map_or(String::new(), |network| network.id.to_string())
            }
            (_, Resource::Gpu) => gpu.map_or(String::new(), |gpu| gpu.name.to_string()),
        }
    }

    /// A network gauge draws the larger direction. Put that rate first with its arrow.
    pub fn gauge_text(self, devices: &Devices, sample: &SystemSample) -> (String, String) {
        if self == Self::Whole(Resource::Network) {
            let [receive, send] = self.directions(devices, sample).unwrap_or_default();
            let receive_text = format!("↓{}", format::rate(receive));
            let send_text = format!("↑{}", format::rate(send));
            if send.is_some_and(|send| receive.is_none_or(|receive| send > receive)) {
                return (send_text, receive_text);
            }
            return (receive_text, send_text);
        }
        (self.text(devices, sample), self.detail(devices, sample))
    }

    /// The peak has the same measure and unit as the current value.
    pub fn peak_text(self, devices: &Devices, sample: &SystemSample) -> String {
        if self == Self::Whole(Resource::Network) {
            self.gauge_text(devices, sample).0
        } else {
            self.written(devices, self.value(devices, sample))
        }
    }

    /// How close it is to too much, in percent. A temperature has the level of a warning, 85%, where its capture rule
    /// begins, and that of a critical one, 95%, ten degrees above. Rates and power are never too much: a graphics card
    /// may draw all that it is allowed to.
    pub fn strain(self, devices: &Devices, sample: &SystemSample) -> Option<f64> {
        let value = self.value(devices, sample)?;
        match self.unit(devices) {
            _ if self.part() == Part::PowerShare => None,
            Unit::Percent | Unit::Share => Some(value),
            Unit::Celsius => {
                let limit = match self.resource() {
                    Resource::Cpu => 90.0,
                    Resource::Gpu => 85.0,
                    _ => 70.0,
                };
                Some(value - limit + 85.0)
            }
            _ => None,
        }
    }

    /// What goes in and what comes out, for a network or a disk as a whole.
    pub fn directions(self, devices: &Devices, sample: &SystemSample) -> Option<[Option<f64>; 2]> {
        let Self::Whole(resource) = self else {
            return None;
        };
        match resource {
            Resource::Network => {
                let network = devices.network(sample);
                Some([
                    network.and_then(|network| network.receive),
                    network.and_then(|network| network.transmit),
                ])
            }
            Resource::Disk(_) => {
                let disk = devices.disk(resource, sample);
                Some([
                    disk.and_then(|disk| disk.read),
                    disk.and_then(|disk| disk.write),
                ])
            }
            _ => None,
        }
    }

    /// The three rows below a gauge: those of the resource, or what the reading was in the last `seconds`.
    pub fn rows(
        self,
        devices: &Devices,
        sample: &SystemSample,
        processes: Option<&[ProcessSample]>,
        history: &History,
        seconds: f64,
    ) -> [Row; 3] {
        if let Self::Whole(resource) = self {
            return devices.rows(resource, sample, processes);
        }
        let now = history.latest().map_or(0.0, |sample| sample.elapsed);
        let values = history
            .between(now - seconds, now)
            .filter_map(|sample| self.value(devices, sample));
        let (mut count, mut sum) = (0_u32, 0.0);
        let (mut lowest, mut highest) = (f64::INFINITY, f64::NEG_INFINITY);
        for value in values.filter(|value| value.is_finite()) {
            count += 1;
            sum += value;
            lowest = lowest.min(value);
            highest = highest.max(value);
        }
        let text = |value: f64| self.written(devices, (count > 0).then_some(value));
        [
            Row::new(tr("Lowest"), text(lowest)),
            Row::new(tr("Average"), text(sum / f64::from(count.max(1)))),
            Row::new(tr("Highest"), text(highest)),
        ]
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use resourcemon_core::NetworkSample;

    use super::*;

    fn at(elapsed: f64, temperature: Option<f32>) -> SystemSample {
        let mut sample = SystemSample {
            elapsed,
            ..Default::default()
        };
        sample.cpu.temperature = temperature;
        sample.cpu.total = Some(96.0);
        sample
    }

    #[test]
    fn a_reading_is_found_by_the_name_that_settings_use() {
        for reading in Reading::all() {
            assert_eq!(Reading::find(reading.key()), Some(reading));
        }
        for key in ["", "cpu_percent", "cpu_limited_percent", "gpu_hot_percent"] {
            assert_eq!(Reading::find(key), None, "{key}");
        }
    }

    #[test]
    fn a_hot_processor_is_a_strain_and_a_fast_network_is_not() {
        let devices = Devices::default();
        let strain =
            |key, sample: SystemSample| Reading::find(key).unwrap().strain(&devices, &sample);
        let temperature = "cpu_temperature_celsius";
        assert_eq!(strain(temperature, at(0.0, Some(90.0))), Some(85.0));
        assert_eq!(strain(temperature, at(0.0, Some(100.0))), Some(95.0));
        assert_eq!(strain(temperature, at(0.0, None)), None);
        assert_eq!(strain("cpu", at(0.0, None)), Some(96.0));
        let mut busy = at(0.0, None);
        busy.networks.push(NetworkSample {
            id: "1".into(),
            receive: Some(9e9),
            transmit: None,
            ..Default::default()
        });
        let network = Reading::find("network_receive_bytes_per_second").unwrap();
        assert_eq!(network.value(&devices, &busy), Some(9e9));
        assert_eq!(network.strain(&devices, &busy), None);
    }

    #[test]
    fn gauges_use_the_drawn_measure_for_both_current_and_peak_labels() {
        let mut sample = at(0.0, Some(104.0));
        sample.networks.push(NetworkSample {
            id: "1".into(),
            receive: Some(100_000.0),
            transmit: Some(2_000_000.0),
            ..Default::default()
        });
        let devices = Devices::default();
        let network = Reading::Whole(Resource::Network);
        let (headline, detail) = network.gauge_text(&devices, &sample);
        assert_eq!(network.value(&devices, &sample), Some(2_000_000.0));
        assert_eq!(headline, format!("↑{}", format::rate(Some(2_000_000.0))));
        assert_eq!(detail, format!("↓{}", format::rate(Some(100_000.0))));
        assert_eq!(network.peak_text(&devices, &sample), headline);
        assert_eq!(
            Reading::Whole(Resource::Cpu).peak_text(&devices, &sample),
            "96.0%"
        );
        let temperature = Reading::find("cpu_temperature_celsius").unwrap();
        assert_eq!(temperature.unit(&devices).axis_top(104.0), 110.0);
    }

    #[test]
    fn the_rows_tell_what_a_reading_was_and_leave_out_missing_ones() {
        let devices = Devices::default();
        let reading = Reading::find("cpu_temperature_celsius").unwrap();
        let mut history = History::new(Duration::from_secs(60));
        let rows = |history: &History| {
            let sample = history.latest().cloned().unwrap_or_default();
            let rows = reading.rows(&devices, &sample, None, history, 10.0);
            rows.map(|row| row.value)
        };
        assert_eq!(rows(&history), ["–"; 3]);
        for (elapsed, value) in [
            (0.0, Some(99.0)),
            (20.0, Some(50.0)),
            (21.0, None),
            (22.0, Some(70.0)),
        ] {
            history.push(at(elapsed, value), Duration::from_secs(20));
        }
        assert_eq!(rows(&history), ["50 °C", "60 °C", "70 °C"]);
    }
}
