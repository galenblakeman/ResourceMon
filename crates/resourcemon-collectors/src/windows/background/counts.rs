//! Bytes per process, up to a moment that has passed.

use std::{
    collections::{HashMap, HashSet},
    hash::Hash,
};

/// Bytes that came in, and bytes that went out.
pub type Bytes<K> = HashMap<K, (u64, u64)>;

/// Windows hands events over up to a second late, some only when it is asked again. So a reading gives what happened until
/// the reading before it, which has all arrived by then. An event that is later still counts in the next one.
pub struct Counts<K> {
    /// When the last reading was, on the clock of the events.
    until: i64,
    before: Bytes<K>,
    after: Bytes<K>,
    /// Those with bytes that the last reading did not give yet.
    waiting: HashSet<K>,
}

impl<K> Default for Counts<K> {
    fn default() -> Self {
        Self {
            until: 0,
            before: HashMap::new(),
            after: HashMap::new(),
            waiting: HashSet::new(),
        }
    }
}

impl<K: Copy + Eq + Hash> Counts<K> {
    /// Leaves out new users when there are already `most`.
    pub fn add(&mut self, at: i64, user: K, (incoming, outgoing): (u64, u64), most: usize) {
        let bytes = if at <= self.until {
            &mut self.before
        } else {
            &mut self.after
        };
        if bytes.len() >= most && !bytes.contains_key(&user) {
            return;
        }
        let total = bytes.entry(user).or_default();
        total.0 = total.0.saturating_add(incoming);
        total.1 = total.1.saturating_add(outgoing);
    }

    /// Everything until the last reading, which was at the time that the last call gave.
    pub fn read(&mut self, now: i64, most: usize) -> Bytes<K> {
        let bytes = self.before.clone();
        let until = std::mem::replace(&mut self.until, now);
        let after = std::mem::take(&mut self.after);
        self.waiting = after.keys().copied().collect();
        for (user, more) in after {
            self.add(until, user, more, most);
        }
        bytes
    }

    /// Forgets users that are gone. What they did since the last reading still counts in the next.
    pub fn keep(&mut self, stays: impl Fn(&K) -> bool) {
        let waiting = &self.waiting;
        self.before
            .retain(|user, _| stays(user) || waiting.contains(user));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_event_counts_when_it_happened_and_not_when_it_came() {
        let mut counts = Counts::default();
        counts.add(5, 'a', (1, 0), 9);
        assert_eq!(counts.read(10, 9), HashMap::new());
        counts.add(12, 'a', (100, 0), 9);
        // These two came late.
        counts.add(9, 'a', (2, 0), 9);
        counts.add(10, 'b', (0, 7), 9);
        let first = HashMap::from([('a', (3, 0)), ('b', (0, 7))]);
        assert_eq!(counts.read(20, 9), first);
        let all = HashMap::from([('a', (103, 0)), ('b', (0, 7))]);
        assert_eq!(counts.read(30, 9), all);
    }

    #[test]
    fn users_are_limited_and_those_that_are_gone_count_once_more() {
        let mut counts = Counts::default();
        for user in 0..5 {
            counts.add(1, user, (1, 1), 3);
        }
        counts.read(10, 3);
        counts.add(11, 0, (5, 5), 3);
        assert_eq!(counts.read(20, 3).len(), 3);
        counts.add(21, 1, (7, 0), 3);
        counts.read(30, 3);
        // As in the service: it ended after its last bytes, and before a reading gave them.
        counts.keep(|_| false);
        assert_eq!(counts.read(40, 3), HashMap::from([(1, (8, 1))]));
        counts.keep(|_| false);
        assert_eq!(counts.read(50, 3), HashMap::new());
    }
}
