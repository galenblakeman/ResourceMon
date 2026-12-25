//! Whether chosen addresses answer, counted by the minute.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Addresses that are asked in turn.
pub const MAX_TARGETS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeOutcome {
    /// After so many milliseconds.
    Reply(f64),
    Timeout,
    /// The name is not known, or there is no way to the address.
    Unavailable,
}

/// What one address answered, as history keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ProbeReading {
    /// Its place in the settings, from 1. The address itself is not among the readings.
    pub target: u8,
    pub outcome: ProbeOutcome,
}

/// What one address answered during a minute since 1970, or in total.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Probes {
    pub minute: i64,
    pub target: String,
    pub replies: u32,
    pub timeouts: u32,
    pub unavailable: u32,
    /// The milliseconds of all replies together.
    pub total: f64,
    pub slowest: Option<f64>,
}

impl Probes {
    pub fn count(&mut self, outcome: ProbeOutcome) {
        match outcome {
            ProbeOutcome::Reply(milliseconds) => {
                self.replies += 1;
                self.total += milliseconds;
                self.slowest = Some(self.slowest.unwrap_or(0.0).max(milliseconds));
            }
            ProbeOutcome::Timeout => self.timeouts += 1,
            ProbeOutcome::Unavailable => self.unavailable += 1,
        }
    }

    pub fn average(&self) -> Option<f64> {
        (self.replies > 0).then(|| self.total / f64::from(self.replies))
    }

    /// Adds up the minutes of each address, those in `order` first.
    pub fn sum<'a>(minutes: impl IntoIterator<Item = &'a Self>, order: &[String]) -> Vec<Self> {
        let mut sums: BTreeMap<(usize, &str), Self> = BTreeMap::new();
        for one in minutes {
            let place = order.iter().position(|target| *target == one.target);
            let key = (place.unwrap_or(usize::MAX), &*one.target);
            let sum = sums.entry(key).or_insert_with(|| Self {
                target: one.target.clone(),
                ..Default::default()
            });
            sum.replies = sum.replies.saturating_add(one.replies);
            sum.timeouts = sum.timeouts.saturating_add(one.timeouts);
            sum.unavailable = sum.unavailable.saturating_add(one.unavailable);
            sum.total += one.total;
            sum.slowest = sum.slowest.into_iter().chain(one.slowest).reduce(f64::max);
        }
        sums.into_values().collect()
    }
}

/// A host name or an IP address, and nothing that could be anything else.
pub fn is_target(text: &str) -> bool {
    let label = |label: &str| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    text.parse::<std::net::IpAddr>().is_ok()
        || (text.len() <= 253
            && text.split('.').all(label)
            // Otherwise a mistyped address, such as 1.1.1, would be taken for something else.
            && text.bytes().any(|b| b.is_ascii_alphabetic()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_every_outcome_apart() {
        let mut minute = Probes::default();
        assert_eq!(minute.average(), None);
        for outcome in [
            ProbeOutcome::Reply(10.0),
            ProbeOutcome::Reply(30.0),
            ProbeOutcome::Timeout,
            ProbeOutcome::Unavailable,
        ] {
            minute.count(outcome);
        }
        assert_eq!(
            (minute.replies, minute.timeouts, minute.unavailable),
            (2, 1, 1)
        );
        assert_eq!((minute.average(), minute.slowest), (Some(20.0), Some(30.0)));
    }

    #[test]
    fn sums_keep_the_order_of_the_settings() {
        let of = |target: &str, slowest: Option<f64>| Probes {
            target: target.into(),
            replies: u32::from(slowest.is_some()),
            timeouts: u32::from(slowest.is_none()),
            total: slowest.unwrap_or(0.0),
            slowest,
            ..Default::default()
        };
        let minutes = [
            of("a", Some(5.0)),
            of("old", None),
            of("b", None),
            of("a", None),
        ];
        let sums = Probes::sum(&minutes, &["b".into(), "a".into()]);
        let targets: Vec<&str> = sums.iter().map(|sum| &*sum.target).collect();
        assert_eq!(targets, ["b", "a", "old"]);
        assert_eq!(
            (sums[1].replies, sums[1].timeouts, sums[1].slowest),
            (1, 1, Some(5.0))
        );
        assert_eq!(sums[0].average(), None);
    }

    #[test]
    fn only_host_names_and_addresses_are_targets() {
        for good in [
            "8.8.8.8",
            "::1",
            "router",
            "one.example-host.com",
            "3com.com",
        ] {
            assert!(is_target(good), "{good}");
        }
        for bad in [
            "",
            "1.1.1",
            "a b",
            "http://a.com",
            "a..b",
            "-a",
            "a.com:80",
            "a/b",
            "ä.de",
        ] {
            assert!(!is_target(bad), "{bad}");
        }
        assert!(!is_target(&"a.".repeat(200)));
    }
}
