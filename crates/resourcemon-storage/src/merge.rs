//! The history of the app together with that of the background service, which records while the app is closed too.
//!
//! Where both know something about the same time, the one that observed more of it counts. Nothing is added up twice.

use std::path::Path;

use resourcemon_core::{Trend, UsageTotals};

use crate::{
    database::{Database, MAX_TRENDS},
    storage::Growing,
};

/// The history that the service saved, if there is any. It is only an addition, so a failure is not one of the app.
pub fn beside(folder: Option<&Path>) -> Option<Database> {
    let path = folder?.join("history.db");
    if !path.exists() {
        return None;
    }
    let database = Database::open_to_read(&path);
    database
        .inspect_err(|error| tracing::warn!("background history: {error}"))
        .ok()
}

type Result<T> = std::result::Result<T, rusqlite::Error>;

pub fn trends(databases: [Option<&Database>; 2], measure: &str, from: i64) -> Result<Vec<Trend>> {
    let mut all = Vec::new();
    for database in databases.into_iter().flatten() {
        all.extend(database.trends(measure, from)?);
    }
    all.sort_by(|a, b| {
        let longest = b.seconds.total_cmp(&a.seconds);
        a.minute.cmp(&b.minute).then(longest)
    });
    all.dedup_by_key(|trend| trend.minute);
    let extra = all.len().saturating_sub(MAX_TRENDS as usize);
    all.drain(..extra);
    Ok(all)
}

pub fn usage(databases: [Option<&Database>; 2], from: i64, to: i64) -> Result<UsageTotals> {
    let mut hours = Vec::new();
    for (place, database) in databases.iter().enumerate() {
        let Some(database) = database else { continue };
        let known = database.hours(from, to)?;
        hours.extend(
            known
                .into_iter()
                .map(|(hour, seconds)| (hour, seconds, place)),
        );
    }
    hours.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
    hours.dedup_by_key(|(hour, ..)| *hour);
    let mut totals = UsageTotals::default();
    // One question for each stretch of hours from the same place.
    for stretch in hours.chunk_by(|a, b| a.2 == b.2) {
        let (Some(first), Some(last)) = (stretch.first(), stretch.last()) else {
            continue;
        };
        if let Some(database) = databases[first.2] {
            totals.add(database.usage(first.0, last.0 + 1)?);
        }
    }
    Ok(totals)
}

pub fn growing(databases: [Option<&Database>; 2]) -> Result<Growing> {
    let mut all = Growing::new();
    for database in databases.into_iter().flatten() {
        all.extend(database.growing()?);
    }
    all.sort_by_key(|(key, growth)| (std::cmp::Reverse(growth.bytes()), key.pid));
    let mut known = std::collections::HashSet::new();
    all.retain(|(key, _)| known.insert(*key));
    Ok(all)
}

#[cfg(test)]
mod tests {
    use resourcemon_core::Used;

    use super::*;

    #[test]
    fn the_one_that_observed_more_counts() {
        let folder = tempfile::tempdir().unwrap();
        let open = |name| Database::open(&folder.path().join(name)).unwrap().0;
        let (mut own, mut service) = (open("own.db"), open("service.db"));
        let usage_of = |seconds, cpu| UsageTotals {
            seconds,
            busy: cpu,
            programs: [(
                "a".into(),
                Used {
                    cpu,
                    processes: 1,
                    ..Default::default()
                },
            )]
            .into(),
        };
        let trend = |minute, average, seconds| {
            let trend = Trend {
                minute,
                device: "".into(),
                average,
                least: average,
                most: average,
                peak: 0,
                seconds,
            };
            ("cpu", trend)
        };
        own.save_usage(10, &usage_of(600.0, 1.0)).unwrap();
        own.save_usage(11, &usage_of(3_600.0, 2.0)).unwrap();
        own.save_usage(13, &usage_of(5.0, 4.0)).unwrap();
        for (hour, seconds, cpu) in [(9, 60.0, 8.0), (10, 3_600.0, 16.0), (11, 60.0, 32.0)] {
            service.save_usage(hour, &usage_of(seconds, cpu)).unwrap();
        }
        own.save_trends(&[trend(1, 10.0, 60.0), trend(2, 20.0, 5.0)])
            .unwrap();
        service
            .save_trends(&[trend(2, 21.0, 60.0), trend(3, 30.0, 60.0)])
            .unwrap();

        let both = [Some(&own), Some(&service)];
        let found = usage(both, 0, 100).unwrap();
        assert_eq!(found.busy, 8.0 + 16.0 + 2.0 + 4.0);
        assert_eq!(found.programs["a"].cpu, found.busy);
        assert_eq!(found.seconds, 60.0 + 3_600.0 + 3_600.0 + 5.0);
        assert_eq!(usage(both, 10, 11).unwrap().busy, 16.0);
        let found = trends(both, "cpu", 0).unwrap();
        let found: Vec<_> = found.iter().map(|one| (one.minute, one.average)).collect();
        assert_eq!(found, [(1, 10.0), (2, 21.0), (3, 30.0)]);
        assert_eq!(trends([None, Some(&service)], "cpu", 0).unwrap().len(), 2);
        assert_eq!(usage([None, None], 0, 100).unwrap(), UsageTotals::default());
        assert!(growing(both).unwrap().is_empty());
        assert!(
            beside(Some(folder.path())).is_none(),
            "nothing is saved there"
        );
    }
}
