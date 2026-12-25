//! Asks chosen addresses whether they answer, one at a time and only if the user wants it.

use std::{
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::{Duration, SystemTime},
};

use resourcemon_core::{ProbeOutcome, ProbeReading, Probes, milliseconds};

/// Between two questions, no matter how many addresses there are.
pub const EVERY: Duration = Duration::from_secs(5);
/// Answers that wait for the window, which takes them with each reading.
const QUEUE: usize = 16;

/// Asks one address and waits for its answer.
pub type Ask = fn(&str) -> ProbeOutcome;

/// The newest answer for history, with the number of its address in `targets`.
pub fn reading(heard: &[(String, ProbeOutcome)], targets: &[String]) -> Option<ProbeReading> {
    let (address, outcome) = heard.last()?;
    let place = targets.iter().position(|target| target == address)?;
    Some(ProbeReading {
        target: u8::try_from(place + 1).ok()?,
        outcome: *outcome,
    })
}

/// Stops when it is dropped. That does not wait for an answer that is still due.
pub struct Prober {
    answers: Receiver<(usize, ProbeOutcome)>,
    _stop: Sender<()>,
    targets: Vec<String>,
    /// The present minute, one entry for each address that was asked.
    minute: Vec<Probes>,
    /// What the last call of `take` heard, for rules.
    pub heard: Vec<(String, ProbeOutcome)>,
}

impl Prober {
    /// `None` without an address.
    pub fn start(
        targets: Vec<String>,
        every: Duration,
        ask: impl Fn(&str) -> ProbeOutcome + Send + 'static,
    ) -> Option<Self> {
        if targets.is_empty() {
            return None;
        }
        let (stop, stopped) = mpsc::channel();
        let (send, answers) = mpsc::sync_channel(QUEUE);
        let asked = targets.clone();
        let run = move || {
            for (index, target) in asked.iter().enumerate().cycle() {
                // A full queue means that nobody counts now, such as during sleep.
                let _ = send.try_send((index, ask(target)));
                if stopped.recv_timeout(every) != Err(RecvTimeoutError::Timeout) {
                    return;
                }
            }
        };
        let thread = thread::Builder::new().name("probe".into()).spawn(run);
        if let Err(error) = thread {
            tracing::warn!("no address is asked: {error}");
            return None;
        }
        Some(Self {
            answers,
            _stop: stop,
            targets,
            minute: Vec::new(),
            heard: Vec::new(),
        })
    }

    /// Only on Windows, because other systems do not allow it everywhere.
    pub fn new(targets: Vec<String>, ask: Ask) -> Option<Self> {
        if !cfg!(windows) {
            return None;
        }
        Self::start(targets, EVERY, ask)
    }

    /// Counts what was answered, and returns a minute once it is over.
    pub fn take(&mut self, now: SystemTime) -> Vec<Probes> {
        let now = milliseconds(now).div_euclid(60_000);
        let over = self.minute.first().is_some_and(|one| one.minute != now);
        let finished = if over { self.finish() } else { Vec::new() };
        self.heard.clear();
        for (index, outcome) in self.answers.try_iter() {
            let target = &self.targets[index];
            self.heard.push((target.clone(), outcome));
            let place = self.minute.iter().position(|one| one.target == *target);
            let place = place.unwrap_or_else(|| {
                self.minute.push(Probes {
                    minute: now,
                    target: target.clone(),
                    ..Default::default()
                });
                self.minute.len() - 1
            });
            self.minute[place].count(outcome);
        }
        finished
    }

    /// What is not saved yet.
    pub fn finish(&mut self) -> Vec<Probes> {
        std::mem::take(&mut self.minute)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn asks_in_turn_and_hands_over_whole_minutes() {
        assert!(Prober::start(Vec::new(), EVERY, |_| ProbeOutcome::Timeout).is_none());
        let targets = vec!["a".to_owned(), "b".to_owned()];
        let ask = |target: &str| match target {
            "a" => ProbeOutcome::Reply(4.0),
            _ => ProbeOutcome::Timeout,
        };
        let mut prober = Prober::start(targets, Duration::from_millis(1), ask).unwrap();
        let at = |seconds| SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
        let limit = Instant::now() + Duration::from_secs(10);
        while prober
            .minute
            .iter()
            .map(|one| one.replies + one.timeouts)
            .sum::<u32>()
            < 6
        {
            assert!(prober.take(at(60)).is_empty(), "the minute goes on");
            assert!(Instant::now() < limit);
            thread::sleep(Duration::from_millis(1));
        }
        let finished = prober.take(at(120));
        assert_eq!(finished.len(), 2);
        assert_eq!((finished[0].minute, &*finished[0].target), (1, "a"));
        assert_eq!(
            (finished[0].timeouts, finished[0].average()),
            (0, Some(4.0))
        );
        assert_eq!((finished[1].replies, finished[1].average()), (0, None));
        assert!(finished[0].replies.abs_diff(finished[1].timeouts) <= 1);
    }
}
