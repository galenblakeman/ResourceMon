//! How the use of each resource divides among programs.

use std::{collections::HashMap, sync::Arc};

use resourcemon_core::{App, SortKey, SystemSample};

use crate::{Devices, Resource, Unit, lang::tr};

/// Averages over some samples. Everything is a percentage of a whole resource, so that resources can be compared.
#[derive(Debug, Default, PartialEq)]
pub struct Flow {
    /// The resources asked for, but all disks are one: the I/O of a program does not tell which of them it uses.
    pub resources: Vec<Resource>,
    /// What each resource is called here.
    pub names: Vec<String>,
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
        let is_disk = |one: &Resource| matches!(one, Resource::Disk(_));
        let resources = resources.iter().copied();
        let disks: Vec<Resource> = resources.clone().filter(is_disk).collect();
        let several = disks.len() > 1;
        let resources = resources.filter(|one| !disks.iter().skip(1).any(|disk| disk == one));
        let resources: Vec<Resource> = resources.collect();
        let names = resources.iter().map(|one| match one {
            Resource::Disk(_) if several => tr("Disk").into(),
            _ => devices.name(*one),
        });
        let names = names.collect();
        let mut levels = vec![(0.0, 0_u32); resources.len()];
        let mut programs: HashMap<&Arc<str>, Vec<f64>> = HashMap::new();
        let mut traffic = 0.0;
        for sample in samples {
            for (index, resource) in resources.iter().enumerate() {
                let level = if several && is_disk(resource) {
                    // The busiest one, so that an idle disk does not hide it.
                    let levels = disks.iter().filter_map(|one| devices.value(*one, sample));
                    levels.reduce(f64::max)
                } else {
                    devices.value(*resource, sample)
                };
                let network = *resource == Resource::Network;
                // A network has a rate, which is a part of the speed of its link.
                let scale = if network {
                    link_share(devices, sample)
                } else {
                    Some(1.0)
                };
                let known = network || devices.unit(*resource) == Unit::Percent;
                let level = level.zip(scale).map(|(level, scale)| level * scale);
                let Some(level) = level.filter(|level| known && level.is_finite()) else {
                    continue;
                };
                let level = level.clamp(0.0, 100.0);
                levels[index].0 += level;
                levels[index].1 += 1;
                let key = if network {
                    SortKey::Network
                } else {
                    resource.sort_key()
                };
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
                    // Limited below, for all samples together.
                    SortKey::Network => scale.unwrap_or(1.0),
                    _ => most.min(1.0),
                };
                if network {
                    traffic += all * part;
                }
                for app in apps.top.iter().filter(|app| value(app) > 0.0) {
                    let parts = programs.entry(&app.name);
                    let parts = parts.or_insert_with(|| vec![0.0; resources.len()]);
                    parts[index] += value(app) * part;
                }
            }
        }
        // Programs also have what they receive and send within this computer. Their traffic is known a second or two after
        // that of the adapter, so with a limit for each sample they would lose short downloads.
        // shortcut: a single moment still has that gap, take the samples after it too if that matters.
        let network = resources.iter().position(|one| *one == Resource::Network);
        if let Some(index) = network.filter(|_| traffic > 0.0) {
            let most = (levels[index].0 / traffic).min(1.0);
            for parts in programs.values_mut() {
                parts[index] *= most;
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
            resources,
            names,
            levels: levels.into_iter().map(mean).collect(),
            programs,
        }
    }
}

/// The percentage of a link that one byte per second is. `None` without a known speed, or if nobody tells the traffic of
/// programs, which only the background service can.
fn link_share(devices: &Devices, sample: &SystemSample) -> Option<f64> {
    let link = devices.network(sample)?.link_bits_per_second?;
    let known = link > 0 && sample.apps.knows(SortKey::Network);
    known.then_some(800.0 / link as f64)
}

#[cfg(test)]
mod tests {
    use resourcemon_core::{Apps, DiskSample, NetworkSample, ProcessSample, Usage};

    use super::*;

    const RESOURCES: [Resource; 4] = [
        Resource::Cpu,
        Resource::Memory,
        Resource::Disk(0),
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
        // There is no network here.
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
    fn a_network_is_a_part_of_its_link() {
        let with = |programs: &[(&str, f64, f64)]| {
            let processes = programs.iter().map(|(name, received, sent)| ProcessSample {
                name: (*name).into(),
                usage: Usage {
                    received: Some(*received),
                    sent: Some(*sent),
                    ..Default::default()
                },
                ..Default::default()
            });
            let mut one = sample(0.0, &[]);
            one.apps = Apps::new(&processes.collect::<Vec<_>>());
            one.networks = vec![NetworkSample {
                receive: Some(30e6),
                transmit: Some(10e6),
                link_bits_per_second: Some(1_000_000_000),
                ..Default::default()
            }];
            one
        };
        let close = |flow: &Flow, name: &str, value: f64| {
            let (_, parts) = flow
                .programs
                .iter()
                .find(|(one, _)| &**one == name)
                .unwrap();
            assert!((parts[3] - value).abs() < 0.001, "{name}: {parts:?}");
        };
        // The busier direction is 240 of 1,000 Mbit/s. Both directions of programs add up to no more than that.
        let busy = flow(&[with(&[("a", 25e6, 5e6), ("b", 5e6, 5e6)])]);
        assert!((busy.levels[3].unwrap() - 24.0).abs() < 0.001);
        close(&busy, "a", 18.0);
        close(&busy, "b", 6.0);
        // What no program has stays out.
        close(&flow(&[with(&[("a", 10e6, 0.0)])]), "a", 8.0);
        // A short download, which the service tells after the adapter is quiet again.
        let before = with(&[("b", 1.0, 0.0)]);
        let mut after = with(&[("a", 30e6, 0.0)]);
        (after.networks[0].receive, after.networks[0].transmit) = (Some(0.0), Some(0.0));
        let short = flow(&[before, after]);
        assert!((short.levels[3].unwrap() - 12.0).abs() < 0.001);
        close(&short, "a", 12.0);
        // Not zero without a speed or without the service.
        let mut unknown = with(&[("a", 1e6, 0.0)]);
        unknown.networks[0].link_bits_per_second = None;
        assert_eq!(flow(&[unknown]).levels[3], None);
        let mut alone = with(&[]);
        alone.apps = sample(0.0, &[("a", 1.0, 1, 1.0)]).apps;
        assert_eq!(flow(&[alone]).levels[3], None);
    }

    #[test]
    fn several_disks_are_one_as_busy_as_the_busiest() {
        let disk = |id: &str, active| DiskSample {
            id: id.into(),
            active,
            ..Default::default()
        };
        let with = |first, second| {
            let mut one = sample(0.0, &[("a", 0.0, 0, 3e6), ("b", 0.0, 0, 1e6)]);
            one.disks = vec![disk("C:\\", first), disk("D:\\", second)];
            one
        };
        let samples = [
            with(Some(10.0), Some(80.0)),
            with(Some(40.0), Some(20.0)),
            with(Some(30.0), None),
            with(None, None),
        ];
        let devices = Devices::new(&Default::default(), &samples[0]);
        let flow = |resources: &[Resource]| Flow::new(&devices, resources, samples.iter());
        let both = flow(&[Resource::Cpu, Resource::Disk(0), Resource::Disk(1)]);
        assert_eq!(both.resources, [Resource::Cpu, Resource::Disk(0)]);
        assert_eq!(both.names, ["CPU", "Disk"]);
        assert_eq!(both.levels[1], Some(50.0));
        assert!((both.programs[0].1[1] - 37.5).abs() < 0.001);
        // One alone keeps its name and level.
        let second = flow(&[Resource::Disk(1)]);
        assert_eq!(second.names, ["Disk (D:)"]);
        assert_eq!(second.levels, [Some(50.0)]);
        // More than two are one as well, also without the first.
        let settings = crate::settings::Monitoring {
            third_disk: "F:\\".into(),
            ..Default::default()
        };
        let mut busy = with(Some(10.0), Some(20.0));
        busy.disks.push(disk("F:\\", Some(90.0)));
        let devices = Devices::new(&settings, &busy);
        for first in [0, 1] {
            let disks: Vec<_> = (first..3).map(Resource::Disk).collect();
            let flow = Flow::new(&devices, &disks, [&busy].into_iter());
            assert_eq!(flow.resources, [Resource::Disk(first)]);
            assert_eq!(flow.levels, [Some(90.0)]);
        }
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
