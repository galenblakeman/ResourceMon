//! Programs: all processes with one name, added up.

use std::{collections::HashMap, sync::Arc};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{ProcessKey, ProcessSample, SortKey, Usage};

/// How many programs a sample keeps for each reading. The rest are added up.
const KEPT: usize = 8;

/// The readings that history keeps for programs, besides the network.
pub(crate) const KEYS: [SortKey; 5] = [
    SortKey::Cpu,
    SortKey::Gpu,
    SortKey::Memory,
    SortKey::GpuMemory,
    SortKey::Io,
];

/// One program in one sample. Small, because history keeps thousands of them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct App {
    pub name: Arc<str>,
    pub processes: u32,
    /// In the order of [`KEYS`]. Not a number means unavailable.
    #[serde(with = "values")]
    values: [f32; KEYS.len()],
    /// Received and sent. Not one of the values, so that versions before and after this one read each other's recordings.
    #[serde(skip_serializing_if = "Option::is_none")]
    network: Option<f32>,
}

/// The busiest programs of one sample, and what all others add up to.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Apps {
    pub top: Box<[App]>,
    pub rest: Option<App>,
    /// Individual CPU readings, independent of the grouped totals. Older samples have none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_processes: Option<Box<[CpuProcess]>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CpuProcess {
    pub name: Arc<str>,
    pub key: ProcessKey,
    pub percent: f32,
}

/// JSON has no "not a number", so unavailable readings are null there.
mod values {
    use super::{Deserialize, Deserializer, KEYS, Serialize, Serializer};

    type Values = [f32; KEYS.len()];

    pub fn serialize<S: Serializer>(values: &Values, to: S) -> Result<S::Ok, S::Error> {
        values
            .map(|value| value.is_finite().then_some(value))
            .serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Values, D::Error> {
        let values = <[Option<f32>; KEYS.len()]>::deserialize(from)?;
        Ok(values.map(|value| value.unwrap_or(f32::NAN)))
    }
}

impl App {
    /// One with these readings. `None` is one that is unavailable.
    pub fn new(name: Arc<str>, processes: u32, value: impl Fn(SortKey) -> Option<f64>) -> Self {
        Self {
            name,
            processes,
            values: KEYS.map(|key| value(key).map_or(f32::NAN, |value| value as f32)),
            network: value(SortKey::Network).map(|value| value as f32),
        }
    }

    pub fn value(&self, key: SortKey) -> Option<f64> {
        let value = match key {
            SortKey::Network => self.network?,
            _ => self.values[KEYS.iter().position(|kept| *kept == key)?],
        };
        Some(f64::from(value)).filter(|value| value.is_finite())
    }
}

impl Usage {
    /// Adds another process of the same program. GPU engines run in parallel, so the busiest process counts there.
    pub fn add(&mut self, other: &Self) {
        fn join<T>(a: &mut Option<T>, b: Option<T>, add: impl Fn(T, T) -> T)
        where
            T: Copy,
        {
            *a = match (*a, b) {
                (Some(a), Some(b)) => Some(add(a, b)),
                (a, b) => a.or(b),
            };
        }
        join(&mut self.cpu, other.cpu, |a, b| a + b);
        if other.gpu_engine.is_some() && (self.gpu_engine.is_none() || other.gpu > self.gpu) {
            self.gpu_engine.clone_from(&other.gpu_engine);
        }
        join(&mut self.gpu, other.gpu, f32::max);
        join(&mut self.memory, other.memory, u64::saturating_add);
        join(&mut self.gpu_memory, other.gpu_memory, u64::saturating_add);
        join(&mut self.read, other.read, |a, b| a + b);
        join(&mut self.write, other.write, |a, b| a + b);
        join(&mut self.received, other.received, |a, b| a + b);
        join(&mut self.sent, other.sent, |a, b| a + b);
        join(&mut self.threads, other.threads, u32::saturating_add);
        join(&mut self.handles, other.handles, u32::saturating_add);
    }
}

/// Adds up the processes of each program, in the order in which the programs first appear.
pub fn group(processes: &[ProcessSample]) -> Vec<(Usage, Vec<usize>)> {
    let mut places: HashMap<&str, usize> = HashMap::new();
    let mut groups: Vec<(Usage, Vec<usize>)> = Vec::new();
    for (index, process) in processes.iter().enumerate() {
        let place = *places.entry(&process.name).or_insert_with(|| {
            groups.push(Default::default());
            groups.len() - 1
        });
        groups[place].0.add(&process.usage);
        groups[place].1.push(index);
    }
    groups
}

impl Apps {
    /// Whether it is known what programs used. Without a list of processes it is not.
    pub fn knows(&self, key: SortKey) -> bool {
        let mut apps = self.top.iter().chain(&self.rest);
        apps.any(|app| app.value(key).is_some())
    }

    pub fn new(processes: &[ProcessSample]) -> Self {
        let groups = group(processes);
        let mut kept = vec![false; groups.len()];
        let mut order: Vec<usize> = Vec::with_capacity(groups.len());
        for key in KEYS.into_iter().chain([SortKey::Network]) {
            let value = |index: &usize| key.value(&groups[*index].0).unwrap_or(0.0);
            order.clear();
            order.extend((0..groups.len()).filter(|index| value(index) > 0.0));
            if order.len() > KEPT {
                order.select_nth_unstable_by(KEPT, |a, b| value(b).total_cmp(&value(a)));
                order.truncate(KEPT);
            }
            for index in &order {
                kept[*index] = true;
            }
        }
        let app = |usage: &Usage, name: Arc<str>, processes: usize| App {
            name,
            processes: processes as u32,
            values: KEYS.map(|key| key.value(usage).map_or(f32::NAN, |value| value as f32)),
            network: usage.network().map(|value| value as f32),
        };
        let mut top = Vec::new();
        let mut rest = (Usage::default(), 0);
        for ((usage, members), kept) in groups.iter().zip(kept) {
            if kept {
                top.push(app(
                    usage,
                    processes[members[0]].name.clone(),
                    members.len(),
                ));
            } else {
                rest.0.add(usage);
                rest.1 += members.len();
            }
        }
        let mut cpu = Vec::with_capacity(KEPT + 1);
        let mut has_cpu = false;
        for process in processes {
            let Some(percent) = process.usage.cpu.filter(|percent| percent.is_finite()) else {
                continue;
            };
            has_cpu = true;
            if percent > 0.0 {
                let index = cpu.partition_point(|(_, before)| *before >= percent);
                if index < KEPT {
                    cpu.insert(index, (process, percent));
                    cpu.truncate(KEPT);
                }
            }
        }
        let cpu_processes = has_cpu.then(|| {
            cpu.into_iter()
                .map(|(process, percent)| CpuProcess {
                    name: process.name.clone(),
                    key: process.key,
                    percent,
                })
                .collect()
        });
        Self {
            top: top.into(),
            rest: (rest.1 > 0).then(|| app(&rest.0, "".into(), rest.1)),
            cpu_processes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProcessKey;

    fn process(pid: u32, name: &str, cpu: f32, gpu: Option<f32>) -> ProcessSample {
        ProcessSample {
            key: ProcessKey { pid, started: 1 },
            name: name.into(),
            usage: Usage {
                cpu: Some(cpu),
                gpu,
                memory: Some(100),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn processes_of_one_program_add_up() {
        let mut processes = [
            process(1, "a", 1.0, Some(5.0)),
            process(2, "b", 2.0, None),
            process(3, "a", 3.0, Some(4.0)),
        ];
        processes[0].usage.gpu_engine = Some("3D".into());
        processes[2].usage.gpu_engine = Some("Copy".into());
        let groups = group(&processes);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].1, [0, 2]);
        assert_eq!(groups[0].0.cpu, Some(4.0));
        assert_eq!(groups[0].0.gpu, Some(5.0));
        assert_eq!(groups[0].0.gpu_engine.as_deref(), Some("3D"));
        assert_eq!(groups[0].0.memory, Some(200));
        assert_eq!(groups[1].0.gpu, None);
    }

    #[test]
    fn only_the_busiest_programs_are_kept_and_nothing_is_lost() {
        let processes: Vec<_> = (0..200)
            .map(|pid| process(pid, &format!("p{pid}"), pid as f32 * 0.01, None))
            .collect();
        let apps = Apps::new(&processes);
        assert!(apps.top.len() <= KEPT * KEYS.len());
        assert!(apps.top.iter().any(|app| &*app.name == "p199"));
        let rest = apps.rest.as_ref().unwrap();
        assert_eq!(rest.processes as usize + apps.top.len(), 200);
        let total: f64 = apps
            .top
            .iter()
            .chain([rest])
            .filter_map(|app| app.value(SortKey::Cpu))
            .sum();
        assert!((total - 199.0).abs() < 0.01);
        assert_eq!(rest.value(SortKey::Gpu), None);
        assert!(Apps::new(&[]).rest.is_none());
    }

    #[test]
    fn programs_that_are_busy_only_on_the_network_are_kept() {
        let mut processes: Vec<_> = (0..200)
            .map(|pid| process(pid, &format!("p{pid}"), pid as f32 * 0.01, None))
            .collect();
        assert!(!Apps::new(&processes).knows(SortKey::Network));
        (processes[0].usage.received, processes[0].usage.sent) = (Some(3e6), Some(1e6));
        let apps = Apps::new(&processes);
        let app = apps.top.iter().find(|app| &*app.name == "p0").unwrap();
        assert_eq!(app.value(SortKey::Network), Some(4e6));
        assert_eq!(app.value(SortKey::Gpu), None);
    }
}
