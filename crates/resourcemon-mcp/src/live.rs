//! Collects only while someone asks: the first request starts one sampler that all of them share, and it stops after
//! a while without requests.

use std::{
    sync::{Arc, Mutex as Lock, PoisonError},
    time::Duration,
};

use resourcemon_core::{Collector, Sampler, SamplerStatus, Snapshot, UsageMeter};
use tokio::{
    sync::Mutex,
    time::{Instant, sleep},
};

const INTERVAL: Duration = Duration::from_secs(1);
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
    meter: Arc<Lock<UsageMeter>>,
}

impl Running {
    /// Takes what was collected. Returns whether collecting goes on.
    fn update(&mut self) -> bool {
        let (mut latest, mut passes) = (None, 0);
        let mut meter = self.meter.lock().unwrap_or_else(PoisonError::into_inner);
        let status = self.sampler.drain(|snapshot| {
            let processors = snapshot.info.logical_processors;
            let processes = snapshot.processes.as_deref();
            meter.observe(&snapshot.system, processes, processors, INTERVAL);
            latest = Some(snapshot);
            passes += 1;
        });
        if latest.is_some() {
            self.latest = latest;
            self.passes = self.passes.saturating_add(passes);
            self.received = Instant::now();
        }
        status == SamplerStatus::Running
    }
}

pub struct Live<F> {
    create: F,
    idle: Duration,
    running: Arc<Mutex<Option<Running>>>,
    /// Goes on when collecting starts again.
    meter: Arc<Lock<UsageMeter>>,
}

impl<C, F> Live<F>
where
    C: Collector,
    F: Fn() -> C + Clone + Send + 'static,
{
    pub fn new(create: F) -> Self {
        Self {
            create,
            idle: IDLE,
            running: Arc::default(),
            meter: Arc::default(),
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
                {
                    return Ok(latest.clone());
                }
            }
            sleep(Duration::from_millis(50)).await;
        }
        Err("The system did not answer in time. Try again.".into())
    }

    /// What programs used while this collected.
    pub fn usage(&self) -> UsageMeter {
        let meter = self.meter.lock().unwrap_or_else(PoisonError::into_inner);
        meter.clone()
    }

    fn start(&self) -> Result<Running, String> {
        let create = self.create.clone();
        let sampler = Sampler::start(INTERVAL, create, || {});
        let (running, idle) = (self.running.clone(), self.idle);
        tokio::spawn(async move {
            loop {
                sleep(INTERVAL).await;
                let mut place = running.lock().await;
                let Some(present) = &mut *place else { return };
                // Also keeps the queue of the sampler empty.
                if !present.update() || present.used.elapsed() > idle {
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
            meter: self.meter.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use resourcemon_core::{SystemInfo, SystemSample};

    use super::*;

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
        live.idle = Duration::from_millis(500);
        let (first, second) = tokio::join!(live.snapshot(), live.snapshot());
        assert!(
            first.unwrap().system.elapsed >= 2.0,
            "rates need two passes"
        );
        assert!(second.is_ok());
        assert_eq!(started.load(Ordering::SeqCst), 1);
        sleep(Duration::from_millis(2_200)).await;
        assert_eq!(ended.load(Ordering::SeqCst), 1);
        assert!(live.snapshot().await.is_ok(), "it starts again");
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
