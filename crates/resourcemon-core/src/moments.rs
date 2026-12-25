//! What the lists beside the processes held at past moments: whole lists are large, so only few and recent ones.

use std::{collections::VecDeque, sync::Arc, time::SystemTime};

use crate::{Connections, ProcessKey, ProcessSample, Program, Service, Usage};

/// Seconds between two moments. Listing services takes too long for every sample.
const STEP: f64 = 5.0;
/// Seconds that are kept.
const SPAN: f64 = 120.0;
/// Processes and connections of all moments together, which take up to 100 bytes each.
const MAX_ENTRIES: usize = 50_000;

/// What the lists tell about a process. A whole sample would take more than twice the memory.
#[derive(Debug, Clone)]
struct Kept {
    key: ProcessKey,
    parent: Option<u32>,
    name: Arc<str>,
    program: Option<Arc<Program>>,
    private: Option<u64>,
    cpu: Option<f32>,
    read: Option<f32>,
    write: Option<f32>,
}

impl From<&ProcessSample> for Kept {
    fn from(process: &ProcessSample) -> Self {
        Self {
            key: process.key,
            parent: process.parent,
            name: process.name.clone(),
            program: process.program.clone(),
            private: process.private,
            cpu: process.usage.cpu,
            read: process.usage.read.map(|rate| rate as f32),
            write: process.usage.write.map(|rate| rate as f32),
        }
    }
}

impl From<&Kept> for ProcessSample {
    fn from(kept: &Kept) -> Self {
        Self {
            key: kept.key,
            parent: kept.parent,
            name: kept.name.clone(),
            program: kept.program.clone(),
            private: kept.private,
            usage: Usage {
                cpu: kept.cpu,
                read: kept.read.map(f64::from),
                write: kept.write.map(f64::from),
                ..Default::default()
            },
            ..Default::default()
        }
    }
}

#[derive(Debug, Default)]
pub struct Moment {
    pub elapsed: f64,
    pub time: Option<SystemTime>,
    processes: Box<[Kept]>,
    /// `None` if they could not be read, as for connections.
    pub services: Option<Arc<[Service]>>,
    pub connections: Option<Connections>,
}

impl Moment {
    pub fn new(elapsed: f64, time: Option<SystemTime>, processes: &[ProcessSample]) -> Self {
        Self {
            elapsed,
            time,
            processes: processes.iter().map(Kept::from).collect(),
            ..Default::default()
        }
    }

    /// Only with what the lists of services and connections show.
    pub fn processes(&self) -> Vec<ProcessSample> {
        self.processes.iter().map(ProcessSample::from).collect()
    }

    fn entries(&self) -> usize {
        let connections = self.connections.as_ref();
        self.processes.len() + connections.map_or(0, |connections| connections.list.len())
    }
}

#[derive(Debug, Default)]
pub struct Moments(VecDeque<Moment>);

impl Moments {
    /// Whether it is time for another one.
    pub fn due(&self, elapsed: f64) -> bool {
        let latest = self.0.back();
        latest.is_none_or(|latest| elapsed - latest.elapsed >= STEP)
    }

    pub fn push(&mut self, mut moment: Moment) {
        // Services rarely change, so most moments share one list.
        if let Some(latest) = self.0.back()
            && latest.services == moment.services
        {
            moment.services.clone_from(&latest.services);
        }
        if let Some(connections) = &mut moment.connections {
            connections.list.shrink_to_fit();
        }
        let oldest = moment.elapsed - SPAN;
        self.0.push_back(moment);
        let mut entries: usize = self.0.iter().map(Moment::entries).sum();
        while let Some(first) = self.0.front()
            && (first.elapsed < oldest || entries > MAX_ENTRIES)
        {
            entries -= first.entries();
            self.0.pop_front();
        }
    }

    pub fn between(&self, from: f64, to: f64) -> impl Iterator<Item = &Moment> {
        let all = self.0.iter();
        all.filter(move |moment| (from..=to).contains(&moment.elapsed))
    }

    /// The one closest to a time, unless it is too far away to speak for it.
    pub fn nearest(&self, elapsed: f64) -> Option<&Moment> {
        let away = |moment: &Moment| (moment.elapsed - elapsed).abs();
        let nearest = self.0.iter().min_by(|a, b| away(a).total_cmp(&away(b)));
        nearest.filter(|moment| away(moment) <= STEP)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moment(elapsed: f64, processes: usize) -> Moment {
        let mut moment = Moment::new(elapsed, None, &vec![ProcessSample::default(); processes]);
        moment.services = Some([].into());
        moment
    }

    #[test]
    fn moments_are_few_recent_and_found_by_time() {
        let mut moments = Moments::default();
        assert!(moments.due(0.0) && moments.nearest(0.0).is_none());
        for second in 0..=300_u32 {
            if moments.due(second.into()) {
                moments.push(moment(second.into(), 1));
            }
        }
        assert_eq!(moments.0.len(), 25);
        assert!(!moments.due(304.0) && moments.due(305.0));
        let at = |elapsed| moments.nearest(elapsed).map(|moment| moment.elapsed);
        assert_eq!(at(202.0), Some(200.0));
        assert_eq!(at(204.0), Some(205.0));
        assert_eq!(at(174.0), None, "it is not kept any more");
        let shared = |at: usize| moments.0[at].services.as_ref().unwrap();
        assert!(Arc::ptr_eq(shared(0), shared(24)));
    }

    #[test]
    fn large_lists_leave_fewer_moments() {
        let mut moments = Moments::default();
        for step in 0..4_u32 {
            moments.push(moment(f64::from(step) * STEP, MAX_ENTRIES / 2));
        }
        assert_eq!(moments.0.len(), 2);
        moments.push(moment(20.0, MAX_ENTRIES + 1));
        assert!(moments.0.is_empty());
    }
}
