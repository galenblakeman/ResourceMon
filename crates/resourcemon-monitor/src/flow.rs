//! How the use of each resource divides among programs.

use std::{collections::HashMap, sync::Arc};

use resourcemon_core::{App, SortKey, SystemSample};

use crate::{Devices, Resource, Unit};

/// Averages over some samples. Everything is a percentage of a whole resource, so that resources can be compared.
#[derive(Debug, Default, PartialEq)]
pub struct Flow {
    /// How much of each resource was in use. `None` if no sample tells it as a percentage.
    pub levels: Vec<Option<f64>>,
    /// The part of each resource that each program had, the busiest program first. The parts of a resource add up to
    /// its level at most: the system itself and the programs that history does not keep have the rest.
    pub programs: Vec<(Arc<str>, Vec<f64>)>,
}

impl Flow {
    pub fn new<'a>(
        devices: &Devices,
        resources: &[Resource],
        samples: impl Iterator<Item = &'a SystemSample>,
    ) -> Self {
        let mut levels = vec![(0.0, 0_u32); resources.len()];
        let mut programs: HashMap<&Arc<str>, Vec<f64>> = HashMap::new();
        for sample in samples {
            for (index, resource) in resources.iter().enumerate() {
                let level = devices.value(*resource, sample);
                let percent = devices.unit(*resource) == Unit::Percent;
                let Some(level) = level.filter(|level| percent && level.is_finite()) else {
                    continue;
                };
                let level = level.clamp(0.0, 100.0);
                levels[index].0 += level;
                levels[index].1 += 1;
                let key = resource.sort_key();
                let value = |app: &App| app.value(key).unwrap_or(0.0).max(0.0);
                let apps = &sample.apps;
                let all: f64 = apps.top.iter().chain(&apps.rest).map(value).sum();
                if all <= 0.0 {
                    continue;
                }
                // Shared pages and parallel engines can make programs add up to more than the level.
                let most = level / all;
                let part = match key {
                    // An estimate: no system tells how busy a program keeps a disk, and its I/O is not only that of disks.
                    SortKey::Io => most,
                    SortKey::Memory => most.min(100.0 / sample.memory.total as f64),
                    _ => most.min(1.0),
                };
                for app in apps.top.iter().filter(|app| value(app) > 0.0) {
                    let parts = programs.entry(&app.name);
                    let parts = parts.or_insert_with(|| vec![0.0; resources.len()]);
                    parts[index] += value(app) * part;
                }
            }
        }
        let mut programs: Vec<(Arc<str>, Vec<f64>)> = programs
            .into_iter()
            .map(|(name, mut parts)| {
                for (part, (_, count)) in parts.iter_mut().zip(&levels) {
                    *part /= f64::from((*count).max(1));
                }
                (name.clone(), parts)
            })
            .collect();
        let total = |parts: &[f64]| parts.iter().sum::<f64>();
        programs.sort_unstable_by(|a, b| {
            let order = total(&b.1).total_cmp(&total(&a.1));
            order.then_with(|| a.0.cmp(&b.0))
        });
        let mean = |(sum, count): (f64, u32)| (count > 0).then(|| sum / f64::from(count));
        Self {
            levels: levels.into_iter().map(mean).collect(),
            programs,
        }
    }
}

#[cfg(test)]
mod tests {
    use resourcemon_core::{Apps, DiskSample, ProcessSample, Usage};

    use super::*;

    const RESOURCES: [Resource; 4] = [
        Resource::Cpu,
        Resource::Memory,
        Resource::Disk,
        Resource::Network,
    ];

    fn sample(cpu: f32, processes: &[(&str, f32, u64, f64)]) -> SystemSample {
        let processes = processes.iter().map(|(name, cpu, memory, read)| {
            let usage = Usage {
                cpu: Some(*cpu),
                memory: Some(*memory),
                read: Some(*read),
                ..Default::default()
            };
            ProcessSample {
                name: (*name).into(),
                usage,
                ..Default::default()
            }
        });
        let mut sample = SystemSample {
            disks: vec![DiskSample {
                id: "C:\\".into(),
                active: Some(50.0),
                ..Default::default()
            }],
            apps: Apps::new(&processes.collect::<Vec<_>>()),
            ..Default::default()
        };
        sample.cpu.total = Some(cpu);
        (sample.memory.total, sample.memory.used) = (1_000, 400);
        sample
    }

    fn flow(samples: &[SystemSample]) -> Flow {
        let devices = Devices::new(&Default::default(), &samples[0]);
        Flow::new(&devices, &RESOURCES, samples.iter())
    }

    #[test]
    fn parts_are_percentages_of_the_whole_resource() {
        let flow = flow(&[sample(
            40.0,
            &[("a", 10.0, 600, 3e6), ("b", 20.0, 200, 1e6)],
        )]);
        // A network has no percentage.
        assert_eq!(flow.levels, [Some(40.0), Some(40.0), Some(50.0), None]);
        // Processor time that no process has stays out. Memory that is counted twice shrinks to what is in use.
        let expected = [
            ("a", [10.0, 30.0, 37.5, 0.0]),
            ("b", [20.0, 10.0, 12.5, 0.0]),
        ];
        for ((name, parts), (other, values)) in flow.programs.iter().zip(expected) {
            assert_eq!(&**name, other);
            for (part, value) in parts.iter().zip(values) {
                assert!((part - value).abs() < 0.001, "{name}: {parts:?}");
            }
        }
    }

    #[test]
    fn a_program_that_ran_for_half_the_time_counts_half() {
        let flow = flow(&[
            sample(40.0, &[("a", 40.0, 0, 0.0)]),
            sample(20.0, &[("b", 10.0, 0, 0.0)]),
        ]);
        assert_eq!(flow.levels[0], Some(30.0));
        assert_eq!(flow.programs[0], ("a".into(), vec![20.0, 0.0, 0.0, 0.0]));
        assert_eq!(flow.programs[1], ("b".into(), vec![5.0, 0.0, 0.0, 0.0]));
    }

    #[test]
    fn missing_readings_are_not_zero() {
        let mut missing = sample(0.0, &[]);
        missing.cpu.total = None;
        assert_eq!(flow(std::slice::from_ref(&missing)).levels[0], None);
        let flow = flow(&[sample(40.0, &[("a", 40.0, 0, 0.0)]), missing]);
        assert_eq!(flow.levels[0], Some(40.0));
        assert_eq!(flow.programs[0].1[0], 40.0);
    }
}
