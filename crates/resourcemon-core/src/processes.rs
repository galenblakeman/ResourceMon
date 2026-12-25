use std::cmp::Ordering;

use crate::{ProcessSample, Usage};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Pid,
    Cpu,
    Gpu,
    Memory,
    GpuMemory,
    Io,
    Threads,
    Handles,
}

impl SortKey {
    /// The reading to sort by. A name and an ID are not readings.
    pub fn value(self, usage: &Usage) -> Option<f64> {
        match self {
            Self::Name | Self::Pid => None,
            Self::Cpu => usage.cpu.map(f64::from),
            Self::Gpu => usage.gpu.map(f64::from),
            Self::Memory => usage.memory.map(|bytes| bytes as f64),
            Self::GpuMemory => usage.gpu_memory.map(|bytes| bytes as f64),
            Self::Io => usage.io(),
            Self::Threads => usage.threads.map(f64::from),
            Self::Handles => usage.handles.map(f64::from),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessQuery {
    /// Matches part of a name, ignoring case, or part of a process ID.
    pub filter: String,
    pub sort: SortKey,
    pub descending: bool,
}

impl Default for ProcessQuery {
    fn default() -> Self {
        Self {
            filter: String::new(),
            sort: SortKey::Cpu,
            descending: true,
        }
    }
}

impl ProcessQuery {
    /// Sorts by `key`. Choosing the current key again reverses the order.
    pub fn sort_by(&mut self, key: SortKey) {
        self.descending = if self.sort == key {
            !self.descending
        } else {
            // Readings are most useful largest first, names and IDs smallest first.
            !matches!(key, SortKey::Name | SortKey::Pid)
        };
        self.sort = key;
    }
}

/// Returns the indexes of matching processes in display order.
///
/// Unavailable readings come last in both directions, and equal rows keep PID order so they do not jump around.
pub fn arrange(processes: &[ProcessSample], query: &ProcessQuery) -> Vec<usize> {
    let filter = query.filter.trim().to_lowercase();
    let mut rows: Vec<usize> = processes
        .iter()
        .enumerate()
        .filter(|(_, process)| matches(process, &filter))
        .map(|(index, _)| index)
        .collect();

    let descending = query.descending;
    let by_pid = |a: &usize, b: &usize| processes[*a].key.pid.cmp(&processes[*b].key.pid);
    match query.sort {
        SortKey::Pid => rows.sort_unstable_by(|a, b| directed(by_pid(a, b), descending)),
        SortKey::Name => {
            rows.sort_unstable_by(by_pid);
            // Cached: lowercasing allocates, and a comparison sort would repeat it for each comparison.
            if descending {
                rows.sort_by_cached_key(|row| {
                    std::cmp::Reverse(processes[*row].name.to_lowercase())
                });
            } else {
                rows.sort_by_cached_key(|row| processes[*row].name.to_lowercase());
            }
        }
        key => rows.sort_unstable_by(|a, b| {
            let [left, right] = [a, b].map(|row| key.value(&processes[*row].usage));
            missing_last(left, right, descending).then_with(|| by_pid(a, b))
        }),
    }
    rows
}

fn matches(process: &ProcessSample, filter: &str) -> bool {
    filter.is_empty()
        || process.name.to_lowercase().contains(filter)
        || (filter.bytes().all(|byte| byte.is_ascii_digit())
            && process.key.pid.to_string().contains(filter))
}

fn directed(order: Ordering, descending: bool) -> Ordering {
    if descending { order.reverse() } else { order }
}

fn missing_last(a: Option<f64>, b: Option<f64>, descending: bool) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => directed(a.total_cmp(&b), descending),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProcessKey;

    fn process(pid: u32, name: &str, cpu: Option<f32>, memory: Option<u64>) -> ProcessSample {
        ProcessSample {
            key: ProcessKey { pid, started: 1 },
            name: name.into(),
            usage: Usage {
                cpu,
                memory,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn fixture() -> Vec<ProcessSample> {
        vec![
            process(30, "beta", Some(5.0), Some(10)),
            process(10, "Alpha", None, Some(30)),
            process(21, "alpha", Some(50.0), None),
            process(4, "Éclair", Some(5.0), Some(20)),
        ]
    }

    fn pids(filter: &str, sort: SortKey, descending: bool) -> Vec<u32> {
        let processes = fixture();
        let query = ProcessQuery {
            filter: filter.into(),
            sort,
            descending,
        };
        arrange(&processes, &query)
            .into_iter()
            .map(|row| processes[row].key.pid)
            .collect()
    }

    #[test]
    fn sorts_each_column_both_ways_with_missing_values_last() {
        assert_eq!(pids("", SortKey::Cpu, true), [21, 4, 30, 10]);
        assert_eq!(pids("", SortKey::Cpu, false), [4, 30, 21, 10]);
        assert_eq!(pids("", SortKey::Memory, true), [10, 4, 30, 21]);
        assert_eq!(pids("", SortKey::Memory, false), [30, 4, 10, 21]);
        assert_eq!(pids("", SortKey::Pid, false), [4, 10, 21, 30]);
        assert_eq!(pids("", SortKey::Pid, true), [30, 21, 10, 4]);
        assert_eq!(pids("", SortKey::Name, false), [10, 21, 30, 4]);
        assert_eq!(pids("", SortKey::Name, true), [4, 30, 10, 21]);
    }

    #[test]
    fn filters_by_name_or_pid() {
        assert_eq!(pids(" ALPHA ", SortKey::Pid, false), [10, 21]);
        assert_eq!(pids("éCL", SortKey::Pid, false), [4]);
        assert_eq!(pids("1", SortKey::Pid, false), [10, 21]);
        assert!(pids("nothing", SortKey::Pid, false).is_empty());
    }

    #[test]
    fn choosing_a_column_again_reverses_it() {
        let mut query = ProcessQuery::default();
        query.sort_by(SortKey::Cpu);
        assert!(!query.descending);
        query.sort_by(SortKey::Name);
        assert!(!query.descending);
        query.sort_by(SortKey::Memory);
        assert!(query.descending);
    }

    #[test]
    fn invalid_numbers_do_not_break_sorting() {
        let processes = [
            process(1, "a", Some(f32::NAN), None),
            process(2, "b", Some(1.0), None),
        ];
        assert_eq!(arrange(&processes, &ProcessQuery::default()).len(), 2);
    }
}
