//! Bytes that each process receives and sends, counted from the network events of Windows.

use std::sync::{Mutex, PoisonError};

use windows::core::GUID;

use super::{
    counts::{Bytes, Counts},
    trace::{Count, Event, Session, Source},
};

/// `Microsoft-Windows-Kernel-Network`.
const PROVIDER: GUID = GUID::from_u128(0x7dd42a49_5329_4832_8dfd_43d979153a88);
const IPV4_AND_IPV6: u64 = 0x10 | 0x20;
const MAX_PROCESSES: usize = 8_192;

/// Received and sent, by process ID.
type Totals = Mutex<Counts<u32>>;

pub struct Traffic(Session<Totals>);

impl Traffic {
    /// Needs administrator rights.
    pub fn start(name: &str) -> Result<Self, String> {
        let source = Source::Provider(PROVIDER, IPV4_AND_IPV6);
        Session::start(name, &source, Totals::default()).map(Self)
    }

    /// Asks for what is not counted yet.
    pub fn hand_over(&self) -> bool {
        self.0.hand_over()
    }

    /// Bytes from the start until the last reading. `now` comes from `clock`. `None` once the counting has ended, which
    /// another administrator can cause.
    pub fn read(&self, now: i64) -> Option<Bytes<u32>> {
        let totals = &self.0.counts;
        let mut totals = totals.lock().unwrap_or_else(PoisonError::into_inner);
        self.0.runs().then(|| totals.read(now, MAX_PROCESSES))
    }

    /// Forgets processes that have ended.
    pub fn keep(&self, runs: impl Fn(u32) -> bool) {
        let totals = &self.0.counts;
        let mut totals = totals.lock().unwrap_or_else(PoisonError::into_inner);
        totals.keep(|pid| runs(*pid));
    }
}

impl Count for Totals {
    /// The events for TCP and UDP, version 4 and 6, all begin with the process ID and the number of bytes.
    fn count(&self, event: &Event<'_>) {
        if event.provider != PROVIDER {
            return;
        }
        let sent = match event.id {
            10 | 26 | 42 | 58 => true,
            11 | 27 | 43 | 59 => false,
            _ => return,
        };
        let (Some(pid), Some(bytes)) = (event.u32(0), event.u32(4)) else {
            return;
        };
        let mut totals = self.lock().unwrap_or_else(PoisonError::into_inner);
        let bytes = u64::from(bytes);
        let bytes = if sent { (0, bytes) } else { (bytes, 0) };
        totals.add(event.at, pid, bytes, MAX_PROCESSES);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{super::clock, *};

    #[test]
    fn events_are_added_to_their_process() {
        let totals = Totals::default();
        let data = |pid: u32, bytes: u32| {
            let mut data = pid.to_le_bytes().to_vec();
            data.extend(bytes.to_le_bytes());
            data.extend([9; 12]);
            data
        };
        for (id, pid, bytes) in [
            (10, 4, 100),
            (58, 4, 1),
            (11, 4, 7),
            (43, 8, 5),
            (12, 4, 900),
        ] {
            totals.count(&Event::new(PROVIDER, id, 0, &data(pid, bytes)));
        }
        totals.count(&Event::new(PROVIDER, 10, 0, &[1, 2, 3, 4, 5]));
        totals.count(&Event::new(GUID::zeroed(), 10, 0, &data(4, 100)));
        let expected = HashMap::from([(4, (7, 101)), (8, (5, 0))]);
        assert_eq!(totals.lock().unwrap().read(1, 9), expected);
    }

    #[test]
    fn counting_works_or_says_why_not() {
        // Administrators get numbers, everyone else an error.
        match Traffic::start("ResourceMon test") {
            Ok(traffic) => assert!(traffic.hand_over() && traffic.read(clock()).is_some()),
            Err(error) => assert!(!error.is_empty()),
        }
    }
}
