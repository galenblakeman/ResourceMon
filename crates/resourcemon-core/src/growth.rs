//! Slow growth of memory, found from the least private memory that each running process had in each hour. Peaks that are
//! given back again do not show in those. A process that ends returns its memory, so only running ones matter.

use std::{collections::HashMap, mem};

use crate::{ProcessKey, ProcessSample};

/// Whole hours that must be known, besides the first one, which holds the start, and the one that is not over yet.
pub const GROWTH_HOURS: usize = 12;
/// Less growth than this is not told.
pub const GROWTH_BYTES: u64 = 100 << 20;
/// Hours that are looked at once more on their own, for a process that was steady for days before it began to grow.
const RECENT: usize = 24;
/// Processes that are followed. More are left out.
const MAX_PROCESSES: usize = 4_096;

/// The least private memory of processes within an hour.
pub type HourlyLows = HashMap<ProcessKey, u64>;

/// How far the memory of a process rose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Growth {
    /// What the process typically held in the first third of the time, in bytes.
    pub from: u64,
    /// The same for the last third.
    pub to: u64,
    /// Hours between the middles of those thirds.
    pub hours: i64,
}

impl Growth {
    pub fn bytes(&self) -> u64 {
        self.to.saturating_sub(self.from)
    }

    /// Whether memory kept growing. `lows` are hours since 1970 with the least private memory in each, in order.
    pub fn find(lows: &[(i64, u64)]) -> Option<Self> {
        if lows.len() < GROWTH_HOURS + 2 {
            return None;
        }
        let whole = &lows[1..lows.len() - 1];
        let recent = &whole[whole.len().saturating_sub(RECENT)..];
        Self::within(whole).or_else(|| Self::within(recent))
    }

    fn within(lows: &[(i64, u64)]) -> Option<Self> {
        let third = lows.len() / 3;
        let (first, rest) = lows.split_at(third);
        let (middle, last) = rest.split_at(rest.len() - third);
        let bytes = |lows: &[(i64, u64)]| {
            let mut bytes: Vec<u64> = lows.iter().map(|low| low.1).collect();
            bytes.sort_unstable();
            bytes
        };
        let (first_bytes, middle_bytes, last_bytes) = (bytes(first), bytes(middle), bytes(last));
        let median = |sorted: &[u64]| sorted.get(sorted.len() / 2).copied();
        let from = median(&first_bytes)?;
        let between = median(&middle_bytes)?;
        let to = median(&last_bytes)?;
        let growth = to.checked_sub(from)?;
        // Both halves must take part, because one jump, such as opening a large file, is not steady growth.
        let steady = between.saturating_sub(from).min(to.saturating_sub(between)) >= growth / 4;
        // Memory that was given back on the way is a cycle.
        let kept = last_bytes.first() > first_bytes.last() && middle_bytes.first() >= Some(&from);
        if growth < GROWTH_BYTES || growth < from / 4 || !steady || !kept {
            return None;
        }
        Some(Self {
            from,
            to,
            hours: last[third / 2].0 - first[third / 2].0,
        })
    }
}

/// Finds the lows, from one look each minute.
#[derive(Debug, Default)]
pub struct LowMeter {
    /// The minute of the last look, since 1970.
    minute: Option<i64>,
    lows: HourlyLows,
}

impl LowMeter {
    /// Looks at the processes if a minute has passed. Returns an hour that is over, with the processes that still ran then.
    pub fn observe(
        &mut self,
        milliseconds: i64,
        processes: &[ProcessSample],
    ) -> Option<(i64, HourlyLows)> {
        let minute = milliseconds.div_euclid(60_000);
        if self.minute == Some(minute) {
            return None;
        }
        let over = self.minute.is_some_and(|last| hour(last) != hour(minute));
        let finished = over.then(|| self.take()).flatten();
        self.minute = Some(minute);
        let before = mem::take(&mut self.lows);
        let now = processes.iter().filter_map(|process| {
            let bytes = process.private?;
            let low = before.get(&process.key).copied().unwrap_or(bytes);
            Some((process.key, low.min(bytes)))
        });
        self.lows = now.take(MAX_PROCESSES).collect();
        finished
    }

    /// Hands over the hour that is not over yet.
    pub fn take(&mut self) -> Option<(i64, HourlyLows)> {
        let hour = hour(self.minute.take()?);
        let lows = mem::take(&mut self.lows);
        (!lows.is_empty()).then_some((hour, lows))
    }
}

fn hour(minute: i64) -> i64 {
    minute.div_euclid(60)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1 << 20;

    fn find(mebibytes: impl IntoIterator<Item = u64>) -> Option<Growth> {
        let lows = mebibytes.into_iter().zip(100..);
        let lows: Vec<_> = lows.map(|(low, hour)| (hour, low * MIB)).collect();
        Growth::find(&lows)
    }

    #[test]
    fn steady_growth_is_found() {
        // Hours 101 to 112 count. The middles of their thirds are 103 and 111.
        let growth = find((0..14).map(|hour| 200 + hour * 50)).unwrap();
        assert_eq!((growth.from, growth.to), (350 * MIB, 750 * MIB));
        assert_eq!((growth.hours, growth.bytes()), (8, 400 * MIB));
    }

    #[test]
    fn other_memory_is_left_alone() {
        assert_eq!(find([]), None);
        assert_eq!(find((0..13).map(|hour| 200 + hour * 50)), None, "too short");
        assert_eq!(find((0..14).map(|_| 5_000)), None, "steady");
        assert_eq!(find((0..14).map(|hour| 200 + hour * 5)), None, "too little");
        let large = (0..14).map(|hour| 4_000 + hour * 50);
        assert_eq!(find(large), None, "little for its size");
        let jump = (0..14).map(|hour| if hour < 7 { 200 } else { 900 });
        assert_eq!(find(jump), None, "one jump");
        let cycle = (0..60).map(|hour| 200 + hour % 12 * 50);
        assert_eq!(find(cycle), None, "given back each half day");
        assert_eq!(find((0..14).rev().map(|hour| hour * 50)), None, "falling");
    }

    #[test]
    fn growth_after_quiet_days_is_found() {
        let growth = find((0..150_u64).map(|hour| 200 + hour.saturating_sub(125) * 50)).unwrap();
        assert_eq!(growth.hours, 16);
    }

    #[test]
    fn an_hour_keeps_its_least_memory_and_forgets_what_ended() {
        let process = |pid, private| ProcessSample {
            key: ProcessKey { pid, started: 1 },
            private,
            ..Default::default()
        };
        let mut meter = LowMeter::default();
        let minute = |minute: i64| minute * 60_000;
        let first = [process(1, Some(9)), process(2, Some(5)), process(3, None)];
        assert_eq!(meter.observe(minute(0), &first), None);
        assert_eq!(
            meter.observe(minute(0) + 59_999, &[process(1, Some(1))]),
            None
        );
        assert_eq!(meter.observe(minute(1), &[process(1, Some(7))]), None);
        let next = meter.observe(minute(60), &[process(1, Some(8))]);
        let key = ProcessKey { pid: 1, started: 1 };
        assert_eq!(next, Some((0, [(key, 7)].into())));
        assert_eq!(meter.take(), Some((1, [(key, 8)].into())));
        assert_eq!(meter.take(), None);
    }
}
