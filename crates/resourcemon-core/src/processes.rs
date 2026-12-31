use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    sync::Arc,
};

use serde::{Deserialize, Serialize};

use crate::{ProcessKey, ProcessSample, Usage, group};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SortKey {
    Name,
    Pid,
    Cpu,
    Gpu,
    Memory,
    GpuMemory,
    Io,
    Network,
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
            Self::Network => usage.network(),
            Self::Threads => usage.threads.map(f64::from),
            Self::Handles => usage.handles.map(f64::from),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum View {
    #[default]
    Individual,
    /// One row for all processes with the same name.
    Grouped,
    /// Each process below the one that started it.
    Tree,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessQuery {
    /// Matches part of a name or title, ignoring case, or part of a process ID. See [`any_name`] for several.
    pub filter: String,
    pub sort: SortKey,
    pub descending: bool,
    pub view: View,
    /// Shows only so many rows, except in a tree and in a search, and adds up the others.
    pub top: Option<usize>,
    pub windowed_only: bool,
    pub pinned_only: bool,
    /// Names of programs that come first.
    pub pinned: HashSet<Arc<str>>,
    /// Processes whose branch of the tree is hidden.
    pub closed: HashSet<ProcessKey>,
}

impl Default for ProcessQuery {
    fn default() -> Self {
        Self {
            filter: String::new(),
            sort: SortKey::Cpu,
            descending: true,
            view: View::default(),
            top: None,
            windowed_only: false,
            pinned_only: false,
            pinned: HashSet::new(),
            closed: HashSet::new(),
        }
    }
}

impl ProcessQuery {
    /// Sorts by `key`. Choosing the current key again reverses the order.
    pub fn sort_by(&mut self, key: SortKey) {
        if self.sort == key {
            self.descending = !self.descending;
        } else {
            self.set_sort(key);
        }
    }

    /// Sorts by `key` in its usual order: readings largest first, names and IDs smallest first.
    pub fn set_sort(&mut self, key: SortKey) {
        self.sort = key;
        self.descending = !matches!(key, SortKey::Name | SortKey::Pid);
    }

    fn filtered(&self) -> bool {
        !self.filter.trim().is_empty() || self.windowed_only || self.pinned_only
    }
}

/// A process, or all processes of a program.
#[derive(Debug, Clone, Default)]
pub struct Row {
    /// Indexes into the process list. Never empty.
    pub members: Vec<usize>,
    pub usage: Usage,
    /// How far down the tree it is.
    pub depth: usize,
    /// Whether its branch of the tree is open, if it has one.
    pub open: Option<bool>,
}

/// Rows in display order, and what the ones left out add up to.
#[derive(Debug, Default)]
pub struct Rows {
    pub shown: Vec<Row>,
    pub others: Option<Row>,
    /// Pinned programs that have no process, by name.
    pub ended: Vec<Arc<str>>,
}

/// Chooses and orders the rows to show.
///
/// Pinned programs come first. Unavailable readings come last in both directions, and equal rows keep PID order so
/// that they do not jump around.
pub fn arrange(processes: &[ProcessSample], query: &ProcessQuery) -> Rows {
    let filter = query.filter.trim().to_lowercase();
    let matching = processes
        .iter()
        .map(|process| matches(process, query, &filter));
    let matching: Vec<bool> = matching.collect();
    let ended = ended(processes, query, &filter);
    let single = |index: usize| Row {
        members: vec![index],
        usage: processes[index].usage.clone(),
        ..Default::default()
    };
    let mut rows: Vec<Row> = match query.view {
        View::Tree => {
            return Rows {
                shown: tree(processes, query, matching),
                others: None,
                ended,
            };
        }
        View::Individual => {
            let matching = matching.iter().enumerate();
            let matching = matching.filter(|(_, matches)| **matches);
            matching.map(|(index, _)| single(index)).collect()
        }
        View::Grouped => group(processes)
            .into_iter()
            // A program matches as a whole, so that its row always has the same total.
            .filter(|(_, members)| members.iter().any(|member| matching[*member]))
            .map(|(usage, members)| Row {
                members,
                usage,
                ..Default::default()
            })
            .collect(),
    };
    sort(&mut rows, processes, query);

    let pinned = rows.partition_point(|row| pinned(processes, query, row));
    let mut others = None;
    if let Some(top) = query.top
        && filter.is_empty()
        && rows.len() > pinned + top
    {
        let mut sum = Row::default();
        for row in rows.drain(pinned + top..) {
            sum.usage.add(&row.usage);
            sum.members.extend(row.members);
        }
        others = Some(sum);
    }
    Rows {
        shown: rows,
        others,
        ended,
    }
}

fn ended(processes: &[ProcessSample], query: &ProcessQuery, filter: &str) -> Vec<Arc<str>> {
    // An empty list says nothing about a program.
    if query.pinned.is_empty() || processes.is_empty() {
        return Vec::new();
    }
    let running: HashSet<_> = processes.iter().map(|process| &process.name).collect();
    let pinned = query.pinned.iter();
    let ended = pinned.filter(|name| !running.contains(name));
    let ended = ended.filter(|name| any_name(filter, |part| name.to_lowercase().contains(part)));
    let mut ended: Vec<_> = ended.cloned().collect();
    ended.sort();
    ended
}

fn pinned(processes: &[ProcessSample], query: &ProcessQuery, row: &Row) -> bool {
    query.pinned.contains(&processes[row.members[0]].name)
}

fn sort(rows: &mut [Row], processes: &[ProcessSample], query: &ProcessQuery) {
    let descending = query.descending;
    let first = |row: &Row| &processes[row.members[0]];
    rows.sort_unstable_by_key(|row| first(row).key.pid);
    match query.sort {
        SortKey::Pid if descending => rows.reverse(),
        SortKey::Pid => {}
        // Cached: lowercasing allocates, and a comparison sort would repeat it for each comparison.
        SortKey::Name if descending => {
            rows.sort_by_cached_key(|row| std::cmp::Reverse(first(row).title().to_lowercase()));
        }
        SortKey::Name => rows.sort_by_cached_key(|row| first(row).title().to_lowercase()),
        key => rows.sort_by(|a, b| {
            let [left, right] = [a, b].map(|row| key.value(&row.usage));
            missing_last(left, right, descending)
        }),
    }
    rows.sort_by_key(|row| !pinned(processes, query, row));
}

/// Every process below its parent, the busiest branches first.
fn tree(processes: &[ProcessSample], query: &ProcessQuery, mut wanted: Vec<bool>) -> Vec<Row> {
    let places: HashMap<u32, usize> = processes
        .iter()
        .enumerate()
        .map(|(index, process)| (process.key.pid, index))
        .collect();
    let parents: Vec<Option<usize>> = processes
        .iter()
        .enumerate()
        .map(|(index, process)| {
            let parent = *places.get(&process.parent?)?;
            // An ID that was used again belongs to a process that started later than the child.
            let older = processes[parent].key.started <= process.key.started;
            // A pinned program leaves the branch that it is in, so that it can come first.
            let [own, other] = [&process.name, &processes[parent].name];
            let apart = query.pinned.contains(own) && !query.pinned.contains(other);
            (older && parent != index && !apart).then_some(parent)
        })
        .collect();
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); processes.len()];
    let mut roots = Vec::new();
    for (index, parent) in parents.iter().enumerate() {
        match parent {
            Some(parent) => children[*parent].push(index),
            None => roots.push(index),
        }
    }

    // Parents before their children. Processes that started together can claim each other as parents, which would
    // be a circle that no root leads to, so what is left over becomes a root as well.
    let mut order = Vec::with_capacity(processes.len());
    let mut seen = vec![false; processes.len()];
    for start in roots.clone().into_iter().chain(0..processes.len()) {
        if seen[start] {
            continue;
        }
        if parents[start].is_some() {
            roots.push(start);
        }
        seen[start] = true;
        let mut waiting = vec![start];
        while let Some(index) = waiting.pop() {
            order.push(index);
            children[index].retain(|child| !std::mem::replace(&mut seen[*child], true));
            waiting.extend(&children[index]);
        }
    }

    // A branch is as busy as its busiest process, and is shown if any of its processes is wanted.
    let mut busiest: Vec<Option<f64>> = processes
        .iter()
        .map(|process| query.sort.value(&process.usage))
        .collect();
    for index in order.into_iter().rev() {
        for child in &children[index] {
            wanted[index] |= wanted[*child];
            busiest[index] = match (busiest[index], busiest[*child]) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
        }
    }
    let arrange = |indexes: &[usize]| {
        let mut rows: Vec<Row> = indexes
            .iter()
            .filter(|index| wanted[**index])
            .map(|index| Row {
                members: vec![*index],
                usage: processes[*index].usage.clone(),
                ..Default::default()
            })
            .collect();
        sort(&mut rows, processes, query);
        if !matches!(query.sort, SortKey::Name | SortKey::Pid) {
            rows.sort_by(|a, b| {
                let [left, right] = [a, b].map(|row| busiest[row.members[0]]);
                missing_last(left, right, query.descending)
            });
            rows.sort_by_key(|row| !pinned(processes, query, row));
        }
        rows
    };
    let mut rows = Vec::new();
    let mut waiting = arrange(&roots);
    waiting.reverse();
    while let Some(mut row) = waiting.pop() {
        let index = row.members[0];
        let mut below = arrange(&children[index]);
        if !below.is_empty() {
            // A search opens every branch that leads to a match.
            let open = query.filtered() || !query.closed.contains(&processes[index].key);
            row.open = Some(open);
            if open {
                below
                    .iter_mut()
                    .for_each(|child| child.depth = row.depth + 1);
                waiting.extend(below.into_iter().rev());
            }
        }
        rows.push(row);
    }
    rows
}

/// A process and everything it started, itself last.
pub fn descendants(processes: &[ProcessSample], key: ProcessKey) -> Vec<ProcessKey> {
    let query = ProcessQuery {
        view: View::Tree,
        ..Default::default()
    };
    let rows = arrange(processes, &query).shown;
    let Some(start) = rows
        .iter()
        .position(|row| processes[row.members[0]].key == key)
    else {
        return Vec::new();
    };
    let below = rows[start + 1..].iter();
    let below = below.take_while(|row| row.depth > rows[start].depth);
    let mut keys: Vec<ProcessKey> = below.map(|row| processes[row.members[0]].key).collect();
    keys.reverse();
    keys.push(key);
    keys
}

fn matches(process: &ProcessSample, query: &ProcessQuery, filter: &str) -> bool {
    if query.windowed_only && process.windowed != Some(true) {
        return false;
    }
    if query.pinned_only && !query.pinned.contains(&process.name) {
        return false;
    }
    matches_name_or_pid(process, filter)
}

/// Whether a search is empty or one of its names matches. Commas and bars separate several names.
pub fn any_name(search: &str, matches: impl Fn(&str) -> bool) -> bool {
    let names = search.split([',', '|']).map(str::trim);
    search.trim().is_empty() || names.filter(|name| !name.is_empty()).any(matches)
}

/// Whether a process matches a trimmed, lowercase name or PID search.
pub fn matches_name_or_pid(process: &ProcessSample, filter: &str) -> bool {
    any_name(filter, |filter| {
        process.name.to_lowercase().contains(filter)
            || process.title().to_lowercase().contains(filter)
            || (filter.bytes().all(|byte| byte.is_ascii_digit())
                && process.key.pid.to_string().contains(filter))
    })
}

/// Orders readings so that unavailable ones come last in both directions.
pub fn missing_last(a: Option<f64>, b: Option<f64>, descending: bool) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) if descending => b.total_cmp(&a),
        (Some(a), Some(b)) => a.total_cmp(&b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProcessKey;

    #[test]
    fn pinned_programs_without_a_process_are_told() {
        let processes = [process(1, "a.exe", None, None)];
        let mut query = ProcessQuery {
            pinned: ["a.exe", "c.exe", "b.exe"].map(Arc::from).into(),
            ..Default::default()
        };
        for view in [View::Individual, View::Grouped, View::Tree] {
            query.view = view;
            let ended = arrange(&processes, &query).ended;
            assert_eq!(ended, ["b.exe".into(), "c.exe".into()]);
        }
        assert!(arrange(&[], &query).ended.is_empty(), "not known");
        query.filter = "B.".into();
        assert_eq!(arrange(&processes, &query).ended, ["b.exe".into()]);
    }

    #[test]
    fn a_search_can_have_several_names() {
        let processes = [
            process(31, "render.exe", None, None),
            process(42, "chat.exe", None, None),
            process(53, "other.exe", None, None),
        ];
        for (search, found) in [
            ("", vec![31, 42, 53]),
            ("Render", vec![31]),
            ("render,chat", vec![31, 42]),
            (" render | 53 ", vec![31, 53]),
            // Still being typed.
            ("chat, ", vec![42]),
            ("none,nothing", vec![]),
        ] {
            let query = ProcessQuery {
                filter: search.into(),
                view: View::Individual,
                sort: SortKey::Pid,
                descending: false,
                ..Default::default()
            };
            let shown = arrange(&processes, &query).shown;
            let shown: Vec<u32> = shown
                .iter()
                .map(|row| processes[row.members[0]].key.pid)
                .collect();
            assert_eq!(shown, found, "{search:?}");
        }
    }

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
            ..Default::default()
        };
        shown(&processes, &query)
    }

    fn shown(processes: &[ProcessSample], query: &ProcessQuery) -> Vec<u32> {
        let rows = arrange(processes, query).shown.into_iter();
        rows.map(|row| processes[row.members[0]].key.pid).collect()
    }

    /// 1 started 2 and 3, and 3 started 4. The parent of 5 has ended and its ID was used again by 9.
    fn family() -> Vec<ProcessSample> {
        let process = |pid, started, parent, cpu| ProcessSample {
            key: ProcessKey { pid, started },
            parent: Some(parent),
            name: format!("p{pid}").into(),
            usage: Usage {
                cpu: Some(cpu),
                ..Default::default()
            },
            ..Default::default()
        };
        vec![
            process(1, 1, 0, 0.0),
            process(2, 2, 1, 5.0),
            process(3, 3, 1, 1.0),
            process(4, 4, 3, 50.0),
            process(5, 5, 9, 20.0),
            process(9, 9, 1, 0.5),
        ]
    }

    #[test]
    fn a_tree_puts_the_busiest_branches_first() {
        let family = family();
        let mut query = ProcessQuery {
            view: View::Tree,
            ..Default::default()
        };
        assert_eq!(shown(&family, &query), [1, 3, 4, 2, 9, 5]);
        let rows = arrange(&family, &query).shown;
        let depths: Vec<usize> = rows.iter().map(|row| row.depth).collect();
        assert_eq!(depths, [0, 1, 2, 1, 1, 0]);
        assert_eq!((rows[1].open, rows[2].open), (Some(true), None));

        query.closed.insert(family[2].key);
        assert_eq!(shown(&family, &query), [1, 3, 2, 9, 5]);
        // A search shows the way to a match, even through a closed branch.
        query.filter = "p4".into();
        assert_eq!(shown(&family, &query), [1, 3, 4]);
    }

    #[test]
    fn processes_that_claim_each_other_are_still_shown() {
        let mut circle = family();
        circle[0].parent = Some(2);
        circle[1].key.started = 1;
        let query = ProcessQuery {
            view: View::Tree,
            ..Default::default()
        };
        let mut pids = shown(&circle, &query);
        pids.sort_unstable();
        assert_eq!(pids, [1, 2, 3, 4, 5, 9]);
    }

    #[test]
    fn descendants_come_before_the_process_that_started_them() {
        let family = family();
        let pids = |index: usize| -> Vec<u32> {
            let keys = descendants(&family, family[index].key);
            keys.into_iter().map(|key| key.pid).collect()
        };
        assert_eq!(pids(2), [4, 3]);
        assert_eq!(pids(4), [5]);
        assert_eq!(pids(0).last(), Some(&1));
        assert_eq!(pids(0).len(), 5);
        let unknown = ProcessKey { pid: 1, started: 7 };
        assert!(descendants(&family, unknown).is_empty());
    }

    #[test]
    fn the_top_rows_leave_a_sum_of_the_others_and_all_pinned_ones() {
        let family = family();
        let query = ProcessQuery {
            top: Some(2),
            pinned: HashSet::from(["p1".into()]),
            ..Default::default()
        };
        assert_eq!(shown(&family, &query), [1, 4, 5]);
        let others = arrange(&family, &query).others.unwrap();
        assert_eq!(others.members.len(), 3);
        assert_eq!(others.usage.cpu, Some(6.5));
        let searched = ProcessQuery {
            filter: "p".into(),
            ..query.clone()
        };
        assert_eq!(shown(&family, &searched).len(), 6);
        let pinned = ProcessQuery {
            pinned_only: true,
            ..query
        };
        assert_eq!(shown(&family, &pinned), [1]);
    }

    #[test]
    fn a_pinned_branch_comes_first_in_the_tree() {
        let family = family();
        let mut query = ProcessQuery {
            view: View::Tree,
            pinned: HashSet::from(["p3".into()]),
            ..Default::default()
        };
        let rows = arrange(&family, &query).shown;
        let first: Vec<_> = rows[..3].iter().map(|row| row.depth).collect();
        assert_eq!(first, [0, 1, 0]);
        assert_eq!(shown(&family, &query)[..2], [3, 4]);
        assert_eq!(rows.len(), family.len());
        query.sort = SortKey::Name;
        assert_eq!(shown(&family, &query)[..2], [3, 4]);
    }

    #[test]
    fn a_program_keeps_all_its_processes_in_a_search() {
        let mut processes = fixture();
        processes[1].name = "alpha".into();
        let query = ProcessQuery {
            filter: "21".into(),
            view: View::Grouped,
            ..Default::default()
        };
        let rows = arrange(&processes, &query).shown;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].members, [1, 2]);
        assert_eq!(rows[0].usage.cpu, Some(50.0));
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
        query.set_sort(SortKey::Memory);
        assert!(query.descending);
    }

    #[test]
    fn invalid_numbers_do_not_break_sorting() {
        let processes = [
            process(1, "a", Some(f32::NAN), None),
            process(2, "b", Some(1.0), None),
        ];
        assert_eq!(shown(&processes, &ProcessQuery::default()).len(), 2);
    }
}
