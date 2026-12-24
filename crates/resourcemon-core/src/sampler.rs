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
    loop {
        let started = due;
        match snapshots.try_send(collector.collect()) {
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
                    due = started + interval;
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
