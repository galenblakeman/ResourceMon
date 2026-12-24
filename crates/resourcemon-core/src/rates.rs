use std::{collections::HashMap, sync::Arc};

/// Turns pairs of cumulative byte counters into rates, one pair per device.
#[derive(Debug, Default)]
pub struct RateTable {
    previous: HashMap<Arc<str>, (u64, u64)>,
    current: HashMap<Arc<str>, (u64, u64)>,
    seconds: f64,
}

impl RateTable {
    /// Starts a pass. Devices missing from the last pass are forgotten, so the table cannot grow without bound.
    pub fn begin(&mut self, seconds_since_last_pass: f64) {
        std::mem::swap(&mut self.previous, &mut self.current);
        self.current.clear();
        self.seconds = seconds_since_last_pass;
    }

    /// Records this pass's counters and returns bytes per second since the last pass.
    pub fn update(&mut self, id: &Arc<str>, first: u64, second: u64) -> (Option<f64>, Option<f64>) {
        self.current.insert(id.clone(), (first, second));
        match self.previous.get(id) {
            Some(before) => (
                per_second(before.0, first, self.seconds),
                per_second(before.1, second, self.seconds),
            ),
            None => (None, None),
        }
    }
}

/// `None` when the counter went backwards, which means it wrapped or its device was reset.
fn per_second(before: u64, now: u64, seconds: f64) -> Option<f64> {
    let delta = now.checked_sub(before)?;
    (seconds > 0.0 && seconds.is_finite()).then_some(delta as f64 / seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_reading_has_no_rate() {
        let id = "disk".into();
        let mut rates = RateTable::default();
        rates.begin(1.0);
        assert_eq!(rates.update(&id, 100, 200), (None, None));
        rates.begin(2.0);
        assert_eq!(rates.update(&id, 300, 200), (Some(100.0), Some(0.0)));
    }

    #[test]
    fn counter_reset_or_wrap_is_unavailable_for_one_pass() {
        let id = "nic".into();
        let mut rates = RateTable::default();
        rates.begin(1.0);
        rates.update(&id, u64::MAX, 10);
        rates.begin(1.0);
        assert_eq!(rates.update(&id, 5, 20), (None, Some(10.0)));
        rates.begin(1.0);
        assert_eq!(rates.update(&id, 6, 20), (Some(1.0), Some(0.0)));
    }

    #[test]
    fn rejects_intervals_that_cannot_give_a_rate() {
        for seconds in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(per_second(0, 10, seconds), None);
        }
        assert!(per_second(0, u64::MAX, 1.0).unwrap().is_finite());
    }

    #[test]
    fn a_device_that_returns_starts_a_new_baseline() {
        let (id, other) = ("usb".into(), "other".into());
        let mut rates = RateTable::default();
        rates.begin(1.0);
        rates.update(&id, 100, 100);
        rates.begin(1.0);
        rates.update(&other, 0, 0);
        rates.begin(1.0);
        assert_eq!(rates.update(&id, 900, 900), (None, None));
        assert_eq!(rates.previous.len(), 1);
    }
}
