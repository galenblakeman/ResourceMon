//! Collects only while someone asks: the first request starts one sampler that all of them share, and it stops after
//! a while without requests, unless it watches for incidents.

use std::{
    sync::{Arc, Mutex as Lock, PoisonError},
    time::Duration,
};

use resourcemon_core::{Collector, Sampler, SamplerStatus, Snapshot};
use resourcemon_monitor::recent::Recent;
use tokio::{
    sync::Mutex,
    time::{Instant, sleep},
};

pub const INTERVAL: Duration = Duration::from_secs(1);
const IDLE: Duration = Duration::from_secs(30);
/// How long a request waits for the first readings.
const WARM_UP: Duration = Duration::from_secs(5);
/// An older snapshot says nothing about now.
const STALE: Duration = Duration::from_secs(3);

struct Running {
    sampler: Sampler,
    latest: Option<Snapshot>,
    /// Rates need two passes.
    passes: u32,
    received: Instant,
    used: Instant,
    recent: Arc<Lock<Recent>>,
}

impl Running {
    /// Takes what was collected. Returns whether collecting goes on.
    fn update(&mut self) -> bool {
        let (mut latest, mut passes) = (None, 0);
        let mut recent = self.recent.lock().unwrap_or_else(PoisonError::into_inner);
        let status = self.sampler.drain(|snapshot| {
            recent.observe(&snapshot);
            latest = Some(snapshot);
            passes += 1;
        });
        if latest.is_some() {
            self.latest = latest;
            self.passes = self.passes.saturating_add(passes);
            self.received = Instant::now();
        }
        let runs = status == SamplerStatus::Running;
        if !runs {
            recent.stop_watch("readings ended");
        }
        runs
    }
}

/// Whether readings waited in the queue of the sampler. Between two questions nothing may run that empties it.
fn is_old(snapshot: &Snapshot) -> bool {
    let age = snapshot.system.time.and_then(|time| time.elapsed().ok());
    age.is_some_and(|age| age >= STALE)
}

pub struct Live<F> {
    create: F,
    /// Time between two readings. Only tests change it.
    pub interval: Duration,
    idle: Duration,
    running: Arc<Mutex<Option<Running>>>,
    /// Goes on when collecting starts again.
    recent: Arc<Lock<Recent>>,
}

impl<C, F> Live<F>
where
    C: Collector,
    F: Fn() -> C + Clone + Send + 'static,
{
    pub fn new(create: F) -> Self {
        Self {
            create,
            interval: INTERVAL,
            idle: IDLE,
            running: Arc::default(),
            recent: Arc::new(Lock::new(Recent::new(INTERVAL))),
        }
    }

    /// The readings of the last second.
    pub async fn snapshot(&self) -> Result<Snapshot, String> {
        let started = Instant::now();
        while started.elapsed() < WARM_UP {
            {
                let mut place = self.running.lock().await;
                let running = match &mut *place {
                    Some(running) => running,
                    none => none.insert(self.start()?),
                };
                running.used = Instant::now();
                if !running.update() {
                    *place = None;
                    return Err("Readings are not available on this system.".into());
                }
                if let Some(latest) = &running.latest
                    && running.passes > 1
                    && running.received.elapsed() < STALE
                    && !is_old(latest)
                {
                    return Ok(latest.clone());
                }
            }
            sleep(Duration::from_millis(50)).await;
        }
        Err("The system did not answer in time. Try again.".into())
    }

    /// Works with what was collected so far, also by an earlier sampler.
    pub fn recent<T>(&self, work: impl FnOnce(&mut Recent) -> T) -> T {
        work(&mut self.recent.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Collects for some seconds, and shows every reading to `each`, with its elapsed seconds in the recent history. The
    /// one that is there at first is about the time before, so it does not count.
    pub async fn collect(
        &self,
        seconds: u32,
        mut each: impl FnMut(f64, &Snapshot),
    ) -> Result<(Snapshot, (f64, f64)), String> {
        let mut latest = self.snapshot().await?;
        let elapsed = || self.recent(|recent| recent.history.latest().map_or(0.0, |s| s.elapsed));
        let from = elapsed();
        loop {
            let to = elapsed();
            // A little less, because a reading can come early.
            if to - from >= f64::from(seconds) - 0.1 {
                return Ok((latest, (from.next_up(), to)));
            }
            sleep(self.interval / 4).await;
            let snapshot = self.snapshot().await?;
            if snapshot.system.elapsed != latest.system.elapsed {
                each(elapsed(), &snapshot);
                latest = snapshot;
            }
        }
    }

    fn start(&self) -> Result<Running, String> {
        let create = self.create.clone();
        let sampler = Sampler::start(self.interval, create, || {});
        let (running, interval, idle) = (self.running.clone(), self.interval, self.idle);
        tokio::spawn(async move {
            loop {
                sleep(interval).await;
                let mut place = running.lock().await;
                let Some(present) = &mut *place else { return };
                // Also keeps the queue of the sampler empty.
                let runs = present.update();
                let recent = present.recent.lock();
                let watching = recent.unwrap_or_else(PoisonError::into_inner).is_watching();
                if !runs || (present.used.elapsed() > idle && !watching) {
                    *place = None;
                    return;
                }
            }
        });
        Ok(Running {
            sampler: sampler.map_err(|error| error.to_string())?,
            latest: None,
            passes: 0,
            received: Instant::now(),
            used: Instant::now(),
            recent: self.recent.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use resourcemon_core::{SystemInfo, SystemSample};
    use resourcemon_monitor::{
        Monitoring,
        recent::{self, Sources, Watch},
    };

    use super::*;

    /// The scripted collectors need no whole second between two readings.
    const FAST: Duration = Duration::from_millis(250);

    /// Waits until one collector ended, at most for `longest`.
    async fn one_ended(ended: &AtomicU32, longest: Duration) {
        let started = Instant::now();
        while ended.load(Ordering::SeqCst) == 0 && started.elapsed() < longest {
            sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(ended.load(Ordering::SeqCst), 1);
    }

    struct Counted(u32, Arc<AtomicU32>);

    impl Collector for Counted {
        fn collect(&mut self) -> Snapshot {
            self.0 += 1;
            Snapshot {
                info: Arc::new(SystemInfo::default()),
                system: SystemSample {
                    elapsed: self.0.into(),
                    ..Default::default()
                },
                processes: None,
            }
        }
    }

    impl Drop for Counted {
        fn drop(&mut self) {
            self.1.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[tokio::test]
    async fn requests_share_a_sampler_that_stops_when_idle() {
        let (started, ended) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
        let counts = (started.clone(), ended.clone());
        let mut live = Live::new(move || {
            counts.0.fetch_add(1, Ordering::SeqCst);
            Counted(0, counts.1.clone())
        });
        (live.interval, live.idle) = (FAST, FAST / 2);
        let (first, second) = tokio::join!(live.snapshot(), live.snapshot());
        assert!(
            first.unwrap().system.elapsed >= 2.0,
            "rates need two passes"
        );
        assert!(second.is_ok());
        assert_eq!(started.load(Ordering::SeqCst), 1);
        one_ended(&ended, Duration::from_millis(2_200)).await;
        // It starts again, and its seconds go on in the history.
        let mut seen = Vec::new();
        let each = |elapsed, _: &Snapshot| seen.push(elapsed);
        let (_, (from, to)) = live.collect(1, each).await.unwrap();
        assert!(from > 2.0, "{from}");
        assert!(from < seen[0], "what was there at first is from before");
        assert_eq!(seen[seen.len() - 1], to);
    }

    #[tokio::test]
    async fn readings_that_waited_are_not_the_present() {
        struct Waited(u32);
        impl Collector for Waited {
            fn collect(&mut self) -> Snapshot {
                self.0 += 1;
                let mut snapshot = Snapshot::default();
                snapshot.system.elapsed = self.0.into();
                let age = Duration::from_secs(if self.0 < 4 { 60 } else { 0 });
                snapshot.system.time = Some(std::time::SystemTime::now() - age);
                snapshot
            }
        }
        let mut live = Live::new(|| Waited(0));
        live.interval = FAST;
        assert_eq!(live.snapshot().await.unwrap().system.elapsed, 4.0);
    }

    #[tokio::test]
    async fn a_watch_goes_on_without_requests() {
        let ended = Arc::new(AtomicU32::new(0));
        let count = ended.clone();
        let mut live = Live::new(move || Counted(0, count.clone()));
        (live.interval, live.idle) = (FAST, FAST * 3 / 2);
        live.snapshot().await.unwrap();
        let rule = recent::rule("cpu", Some(90.0), 1, "", &[]).unwrap();
        let folder = std::env::temp_dir().join("resourcemon-no-such-folder");
        let watch = Watch::new(
            folder,
            &Monitoring::default(),
            rule,
            INTERVAL * 60,
            1,
            Sources {
                services: || None,
                events: |_, _| None,
                ask: |_| resourcemon_core::ProbeOutcome::Unavailable,
            },
        )
        .unwrap();
        live.recent(|recent| recent.start_watch(watch)).unwrap();
        sleep(FAST * 7 / 2).await;
        assert_eq!(ended.load(Ordering::SeqCst), 0);
        live.recent(|recent| recent.stop_watch("stopped"));
        one_ended(&ended, Duration::from_millis(1_500)).await;
    }

    #[tokio::test]
    async fn a_failing_collector_is_an_error() {
        struct Failing;
        impl Collector for Failing {
            fn collect(&mut self) -> Snapshot {
                panic!("expected in this test")
            }
        }
        let live = Live::new(|| Failing);
        assert!(live.snapshot().await.is_err());
    }
}
