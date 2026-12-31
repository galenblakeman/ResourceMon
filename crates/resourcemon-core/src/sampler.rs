use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError, TrySendError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use crate::Snapshot;

/// Snapshots waiting for a reader. Beyond this the newest is dropped and history shows a gap.
const QUEUE: usize = 16;

/// Reads the machine. Implementations stay on the sampling thread, so they need not be `Send`.
pub trait Collector {
    /// Readings that fail are `None`; one failing source must not hide the others.
    fn collect(&mut self) -> Snapshot;

    /// How long the computer has been awake. Only needed where the clock of [`Instant`] goes on during sleep, as on Windows.
    fn awake(&self) -> Option<Duration> {
        None
    }
}

/// Readings that are late by less than this are nothing to tell.
const STALL: Duration = Duration::from_secs(3);
/// Longer than this is no freeze that anyone waits for.
// shortcut: Modern Standby and a debugger stop the program too, rarely for less than this. Ask Windows about standby if short
// ones show up as freezes.
const LONGEST_STALL: Duration = Duration::from_secs(120);

/// How late a reading was, if that is worth telling. `asleep` is the part of it for which the computer slept.
fn stalled(late: Duration, asleep: Duration) -> Option<f32> {
    let late = late.saturating_sub(asleep);
    (STALL..=LONGEST_STALL)
        .contains(&late)
        .then_some(late.as_secs_f32())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SamplerStatus {
    Running,
    /// The collector failed and its thread ended.
    Stopped,
}

/// Collects on its own thread at a steady interval, independent of whoever reads the results.
///
/// Dropping it stops the thread and waits for it.
pub struct Sampler {
    commands: Option<Sender<Duration>>,
    snapshots: Receiver<Snapshot>,
    dropped: Arc<AtomicU64>,
    thread: Option<JoinHandle<()>>,
}

impl Sampler {
    /// Starts sampling. `create` and `notify` run on the sampling thread; `notify` follows each new snapshot.
    pub fn start<C: Collector>(
        interval: Duration,
        create: impl FnOnce() -> C + Send + 'static,
        notify: impl Fn() + Send + 'static,
    ) -> io::Result<Self> {
        let (commands, receive_commands) = mpsc::channel();
        let (send, snapshots) = mpsc::sync_channel(QUEUE);
        let dropped = Arc::new(AtomicU64::new(0));
        let thread_dropped = dropped.clone();
        let thread = thread::Builder::new()
            .name("sampler".into())
            .spawn(move || {
                // Also tells the reader about a panic: this drops after `run` has closed the channel.
                let notify = NotifyOnDrop(notify);
                run(
                    create(),
                    interval,
                    receive_commands,
                    send,
                    &thread_dropped,
                    &notify.0,
                );
            })?;
        Ok(Self {
            commands: Some(commands),
            snapshots,
            dropped,
            thread: Some(thread),
        })
    }

    /// Hands every waiting snapshot to `receive`, oldest first, without blocking.
    pub fn drain(&self, mut receive: impl FnMut(Snapshot)) -> SamplerStatus {
        loop {
            match self.snapshots.try_recv() {
                Ok(snapshot) => receive(snapshot),
                Err(TryRecvError::Empty) => return SamplerStatus::Running,
                Err(TryRecvError::Disconnected) => return SamplerStatus::Stopped,
            }
        }
    }

    pub fn set_interval(&self, interval: Duration) {
        if let Some(commands) = &self.commands {
            // Fails only if the thread has ended, which `drain` reports.
            let _ = commands.send(interval);
        }
    }

    /// Snapshots discarded because nobody was reading.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        self.commands = None;
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("the sampling thread panicked");
        }
    }
}

struct NotifyOnDrop<F: Fn()>(F);

impl<F: Fn()> Drop for NotifyOnDrop<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

fn run(
    mut collector: impl Collector,
    mut interval: Duration,
    commands: Receiver<Duration>,
    snapshots: SyncSender<Snapshot>,
    dropped: &AtomicU64,
    notify: &impl Fn(),
) {
    let mut due = Instant::now();
    // When the last wait began. The first reading takes longer, and nothing came before it.
    let mut waited: Option<(Instant, Option<Duration>)> = None;
    loop {
        let started = due;
        let mut snapshot = collector.collect();
        if let Some((since, before)) = waited {
            let asleep = before.zip(collector.awake()).map(|(before, now)| {
                let awake = now.saturating_sub(before);
                since.elapsed().saturating_sub(awake)
            });
            // Reading too long counts too, because a disk that does not answer holds up the reading.
            snapshot.system.stalled = stalled(due.elapsed(), asleep.unwrap_or_default());
        }
        waited = Some((Instant::now(), collector.awake()));
        match snapshots.try_send(snapshot) {
            Ok(()) => notify(),
            Err(TrySendError::Full(_)) => {
                dropped.fetch_add(1, Ordering::Relaxed);
            }
            Err(TrySendError::Disconnected(_)) => return,
        }

        // Keep to the schedule, but after a stall or sleep skip missed ticks instead of catching up.
        due = (started + interval).max(Instant::now());
        loop {
            match commands.recv_timeout(due.saturating_duration_since(Instant::now())) {
                Ok(changed) => {
                    interval = changed;
                    // A shorter one can be over already, which is no late reading.
                    due = (started + interval).max(Instant::now());
                }
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SystemInfo, SystemSample};

    const LONG: Duration = Duration::from_secs(3_600);
    const PATIENCE: Duration = Duration::from_secs(10);

    struct Fake {
        passes: u32,
        panic_on: Option<u32>,
    }

    impl Collector for Fake {
        fn collect(&mut self) -> Snapshot {
            self.passes += 1;
            assert_ne!(Some(self.passes), self.panic_on, "requested failure");
            Snapshot {
                info: Arc::new(SystemInfo::default()),
                system: SystemSample {
                    elapsed: self.passes.into(),
                    ..Default::default()
                },
                processes: None,
            }
        }
    }

    fn start(interval: Duration, panic_on: Option<u32>) -> (Sampler, Receiver<()>) {
        let (notify, notified) = mpsc::channel();
        let create = move || Fake {
            passes: 0,
            panic_on,
        };
        let sampler = Sampler::start(interval, create, move || {
            let _ = notify.send(());
        });
        (sampler.unwrap(), notified)
    }

    fn collected(sampler: &Sampler) -> Vec<f64> {
        let mut elapsed = Vec::new();
        sampler.drain(|snapshot| elapsed.push(snapshot.system.elapsed));
        elapsed
    }

    #[test]
    fn only_a_wait_without_sleep_is_a_stall() {
        let seconds = Duration::from_secs;
        assert_eq!(stalled(seconds(9), Duration::ZERO), Some(9.0));
        assert_eq!(stalled(seconds(2), Duration::ZERO), None);
        assert_eq!(stalled(seconds(28_800), seconds(28_799)), None, "a night");
        assert_eq!(stalled(seconds(600), seconds(590)), Some(10.0));
        assert_eq!(stalled(seconds(600), Duration::ZERO), None, "no freeze");
    }

    #[test]
    fn a_reading_that_takes_too_long_tells_so() {
        struct Slow(u32);
        impl Collector for Slow {
            fn collect(&mut self) -> Snapshot {
                self.0 += 1;
                if self.0 == 3 {
                    thread::sleep(STALL + Duration::from_millis(100));
                }
                Snapshot::default()
            }
        }
        let (notify, notified) = mpsc::channel();
        let sampler = Sampler::start(
            Duration::from_millis(20),
            || Slow(0),
            move || {
                let _ = notify.send(());
            },
        );
        let sampler = sampler.unwrap();
        for _ in 0..4 {
            notified.recv_timeout(PATIENCE).unwrap();
        }
        let mut stalls = Vec::new();
        sampler.drain(|snapshot| stalls.push(snapshot.system.stalled.is_some()));
        assert_eq!(stalls[..3], [false, false, true]);
    }

    #[test]
    fn delivers_snapshots_in_order() {
        let (sampler, notified) = start(Duration::from_millis(1), None);
        for _ in 0..3 {
            notified.recv_timeout(PATIENCE).unwrap();
        }
        assert_eq!(collected(&sampler)[..3], [1.0, 2.0, 3.0]);
    }

    #[test]
    fn dropping_it_interrupts_a_long_wait() {
        let (sampler, notified) = start(LONG, None);
        notified.recv_timeout(PATIENCE).unwrap();
        let started = Instant::now();
        drop(sampler);
        assert!(started.elapsed() < PATIENCE);
        // The closure was dropped, so the thread is gone.
        notified.recv_timeout(PATIENCE).unwrap();
        assert!(notified.recv_timeout(PATIENCE).is_err());
    }

    #[test]
    fn a_new_interval_applies_during_the_current_wait() {
        let (sampler, notified) = start(LONG, None);
        notified.recv_timeout(PATIENCE).unwrap();
        sampler.set_interval(Duration::from_millis(1));
        notified.recv_timeout(PATIENCE).unwrap();
        assert!(collected(&sampler).len() >= 2);
    }

    #[test]
    fn a_shorter_interval_makes_no_reading_late() {
        let (sampler, notified) = start(LONG, None);
        notified.recv_timeout(PATIENCE).unwrap();
        thread::sleep(STALL + Duration::from_millis(100));
        sampler.set_interval(Duration::from_millis(1));
        notified.recv_timeout(PATIENCE).unwrap();
        sampler.drain(|snapshot| assert_eq!(snapshot.system.stalled, None));
    }

    #[test]
    fn an_absent_reader_cannot_grow_the_queue() {
        let (sampler, _notified) = start(Duration::from_millis(1), None);
        let started = Instant::now();
        while sampler.dropped() == 0 && started.elapsed() < PATIENCE {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(sampler.dropped() > 0);
        assert!(collected(&sampler).len() >= QUEUE);
    }

    #[test]
    fn a_failed_collector_is_reported_after_its_last_snapshot() {
        let (sampler, notified) = start(Duration::from_millis(1), Some(2));
        // One notification for the snapshot and one for the end.
        notified.recv_timeout(PATIENCE).unwrap();
        notified.recv_timeout(PATIENCE).unwrap();
        let mut count = 0;
        assert_eq!(sampler.drain(|_| count += 1), SamplerStatus::Stopped);
        assert_eq!(count, 1);
    }
}
