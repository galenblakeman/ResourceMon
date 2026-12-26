//! Which processes started and ended between two samples.

use std::{collections::HashMap, sync::Arc};

use crate::{ProcessKey, ProcessSample};

/// Named for each sample, because history keeps thousands of them. The others are only counted.
const NAMED: usize = 10;

/// Processes by name and ID, in the order of their names.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Changed {
    pub named: Box<[(Arc<str>, u32)]>,
    pub others: usize,
}

/// What a process that ran for less time than between two samples did is not known.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Changes {
    pub started: Changed,
    pub ended: Changed,
}

/// The processes of the sample before.
#[derive(Default)]
pub struct Running(Option<HashMap<ProcessKey, Arc<str>>>);

impl Running {
    /// Takes over the processes of a new sample. `None` without a list now or before it.
    pub fn update(&mut self, processes: Option<&[ProcessSample]>) -> Option<Changes> {
        let now = processes.map(|processes| {
            let all = processes.iter();
            all.map(|process| (process.key, process.name.clone()))
                .collect()
        });
        let before = std::mem::replace(&mut self.0, now)?;
        let now = self.0.as_ref()?;
        Some(Changes {
            started: without(now, &before),
            ended: without(&before, now),
        })
    }
}

/// The processes that are not among the others.
fn without(
    processes: &HashMap<ProcessKey, Arc<str>>,
    others: &HashMap<ProcessKey, Arc<str>>,
) -> Changed {
    let new = processes
        .iter()
        .filter(|(key, _)| !others.contains_key(key));
    let mut new: Vec<_> = new.map(|(key, name)| (name.clone(), key.pid)).collect();
    new.sort();
    let others = new.len().saturating_sub(NAMED);
    new.truncate(NAMED);
    Changed {
        named: new.into(),
        others,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, started: u64) -> ProcessSample {
        ProcessSample {
            key: ProcessKey { pid, started },
            name: format!("p{pid:03}").into(),
            ..Default::default()
        }
    }

    #[test]
    fn an_id_that_is_used_again_is_an_end_and_a_start() {
        let mut running = Running::default();
        let one = |changed: &Changed| {
            assert_eq!(changed.others, 0);
            changed
                .named
                .iter()
                .map(|(_, pid)| *pid)
                .collect::<Vec<_>>()
        };
        assert_eq!(running.update(Some(&[process(1, 1), process(2, 1)])), None);
        let changes = running.update(Some(&[process(1, 1), process(2, 5), process(3, 5)]));
        let changes = changes.unwrap();
        assert_eq!(one(&changes.started), [2, 3]);
        assert_eq!(one(&changes.ended), [2]);
        let same = running.update(Some(&[process(1, 1), process(2, 5), process(3, 5)]));
        assert_eq!(
            same,
            Some(Changes::default()),
            "nothing changed, which is known"
        );
    }

    #[test]
    fn a_missing_list_says_nothing_about_the_next_one_either() {
        let mut running = Running::default();
        running.update(Some(&[process(1, 1)]));
        assert_eq!(running.update(None), None);
        assert_eq!(running.update(Some(&[process(1, 1)])), None);
        assert!(running.update(Some(&[process(1, 1)])).is_some());
    }

    #[test]
    fn many_at_once_are_counted() {
        let mut running = Running::default();
        running.update(Some(&[]));
        let all: Vec<_> = (0..200).map(|pid| process(pid, 1)).collect();
        let started = running.update(Some(&all)).unwrap().started;
        assert_eq!((started.named.len(), started.others), (NAMED, 200 - NAMED));
        assert_eq!(&*started.named[0].0, "p000");
    }
}
