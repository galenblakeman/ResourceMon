//! Services of Windows or systemd and jobs of launchd, with what their processes use.

use std::collections::HashMap;

use crate::{ProcessSample, Usage, any_name};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartMode {
    Automatic,
    /// A while after Windows started.
    Delayed,
    Manual,
    Disabled,
}

impl StartMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Automatic => "automatic",
            Self::Delayed => "automatic, delayed",
            Self::Manual => "manual",
            Self::Disabled => "disabled",
        }
    }
}

pub const RUNNING: &str = "running";
pub const STOPPED: &str = "stopped";
/// Only systemd tells these two: it stopped with an error, and it did its work without a process that stays.
pub const FAILED: &str = "failed";
pub const EXITED: &str = "exited";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    pub name: String,
    pub title: String,
    /// [`RUNNING`], [`STOPPED`] or something between.
    pub state: &'static str,
    pub pid: Option<u32>,
    /// `None` if the system does not tell.
    pub start: Option<StartMode>,
    /// Whether an event starts it too, or a timer or socket of systemd.
    pub triggered: bool,
    /// Whether it can be stopped now.
    pub stoppable: bool,
}

/// The services of one process, which cannot be measured apart, or one service without a process.
#[derive(Debug, Clone, Default)]
pub struct ServiceGroup {
    pub services: Vec<Service>,
    /// Places in the list of processes: the one that runs the services, then those that it started.
    pub processes: Vec<usize>,
    /// What these processes use together. Memory is only what belongs to each alone, because shared pages would count
    /// once for every process. Where the system does not tell that, it is all memory.
    pub usage: Usage,
}

impl Service {
    pub fn startable(&self) -> bool {
        matches!(self.state, STOPPED | FAILED)
    }
}

impl ServiceGroup {
    /// Whether a text, in small letters, is in its names or a process ID.
    pub fn matches(&self, text: &str, processes: &[ProcessSample]) -> bool {
        any_name(text, |text| {
            let has = |name: &str| name.to_lowercase().contains(text);
            let mut services = self.services.iter();
            services.any(|service| has(&service.name) || has(&service.title))
                || self.processes.iter().any(|index| {
                    let process = &processes[*index];
                    has(&process.name) || process.key.pid.to_string().contains(text)
                })
        })
    }
}

/// Puts services with one process together. `workers` also counts the processes that it started, except for those that
/// run services themselves.
pub fn service_groups(
    services: &[Service],
    processes: &[ProcessSample],
    workers: bool,
) -> Vec<ServiceGroup> {
    let places = processes.iter().enumerate();
    let places: HashMap<u32, usize> = places.map(|(at, one)| (one.key.pid, at)).collect();
    let mut groups: Vec<ServiceGroup> = Vec::new();
    let mut hosts: HashMap<u32, usize> = HashMap::new();
    for service in services {
        let Some(pid) = service.pid else {
            groups.push(ServiceGroup {
                services: vec![service.clone()],
                ..Default::default()
            });
            continue;
        };
        let group = *hosts.entry(pid).or_insert_with(|| {
            groups.push(ServiceGroup {
                processes: places.get(&pid).copied().into_iter().collect(),
                ..Default::default()
            });
            groups.len() - 1
        });
        groups[group].services.push(service.clone());
    }
    if workers {
        for (at, process) in processes.iter().enumerate() {
            if hosts.contains_key(&process.key.pid) {
                continue;
            }
            let mut child = process;
            // A loop of parents is not possible, but the list comes from outside.
            for _ in 0..64 {
                let parent = child.parent.and_then(|pid| places.get(&pid));
                let parent = parent.map(|at| &processes[*at]);
                // A parent that started later only has the ID of the real one, which ended.
                let Some(parent) = parent.filter(|one| one.key.started <= child.key.started) else {
                    break;
                };
                if let Some(group) = hosts.get(&parent.key.pid) {
                    groups[*group].processes.push(at);
                    break;
                }
                child = parent;
            }
        }
    }
    let tells_private = processes.iter().any(|process| process.private.is_some());
    for group in &mut groups {
        for at in &group.processes {
            group.usage.add(&processes[*at].usage);
        }
        if !tells_private {
            continue;
        }
        let private = group
            .processes
            .iter()
            .filter_map(|at| processes[*at].private);
        group.usage.memory = private.reduce(u64::saturating_add);
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProcessKey;

    fn service(name: &str, pid: Option<u32>) -> Service {
        Service {
            name: name.into(),
            title: format!("The {name}"),
            state: if pid.is_some() { RUNNING } else { STOPPED },
            pid,
            start: None,
            triggered: false,
            stoppable: false,
        }
    }

    fn process(pid: u32, parent: u32, started: u64) -> ProcessSample {
        ProcessSample {
            key: ProcessKey { pid, started },
            name: format!("p{pid}").into(),
            parent: Some(parent),
            private: Some(u64::from(pid)),
            usage: Usage {
                memory: Some(1_000),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn workers_belong_to_the_nearest_service() {
        let services = [
            service("a", Some(10)),
            service("b", None),
            service("c", Some(10)),
            service("d", Some(20)),
            service("gone", Some(99)),
        ];
        let processes = [
            process(10, 1, 5),
            process(11, 10, 6),
            process(12, 11, 7),
            // Runs a service itself.
            process(20, 10, 6),
            process(21, 20, 7),
            // Its parent has the ID of an older process.
            process(30, 10, 4),
            // Only in damaged lists: its own parent.
            process(40, 40, 4),
        ];
        let groups = service_groups(&services, &processes, true);
        let named: Vec<_> = groups.iter().map(|group| group.services.len()).collect();
        assert_eq!(named, [2, 1, 1, 1]);
        assert_eq!(groups[0].processes, [0, 1, 2]);
        assert_eq!(groups[0].usage.memory, Some(33));
        assert_eq!(groups[1].usage.memory, None, "stopped is not zero");
        assert_eq!(groups[2].processes, [3, 4]);
        assert!(groups[3].processes.is_empty());
        let alone = service_groups(&services, &processes, false);
        assert_eq!(alone[0].usage.memory, Some(10));
        assert!(groups[0].matches("the c", &processes));
        assert!(groups[0].matches("12", &processes));
        assert!(!groups[1].matches("p1", &processes));
        let shared = processes.map(|process| ProcessSample {
            private: None,
            ..process
        });
        let groups = service_groups(&services, &shared, true);
        assert_eq!(groups[0].usage.memory, Some(3_000));
        assert_eq!(groups[1].usage.memory, None);
    }
}
