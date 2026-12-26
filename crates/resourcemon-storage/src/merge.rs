//! The history of the app together with that of the background service, which records while the app is closed too.
//!
//! Where both know something about the same time, the one that observed more of it counts. Nothing is added up twice.

use std::path::Path;

use resourcemon_core::{Trend, UsageTotals};

use crate::{
    Recording,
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
type Both<'a> = [Option<&'a Database>; 2];

/// Reads both, or only the app's own if that of the service is damaged.
fn read<T>(databases: Both<'_>, read: impl Fn(Both<'_>) -> Result<T>) -> Result<T> {
    match read(databases) {
        Err(error) if databases[1].is_some() => {
            tracing::warn!("history together with that of the background service: {error}");
            read([databases[0], None])
        }
        done => done,
    }
}

pub fn trends(databases: Both<'_>, measure: &str, from: i64) -> Result<Vec<Trend>> {
    read(databases, |databases| trends_of(databases, measure, from))
}

pub fn usage(databases: Both<'_>, from: i64, to: i64) -> Result<UsageTotals> {
    read(databases, |databases| usage_of(databases, from, to))
}

pub fn growing(databases: Both<'_>) -> Result<Growing> {
    read(databases, growing_of)
}

fn trends_of(databases: Both<'_>, measure: &str, from: i64) -> Result<Vec<Trend>> {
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

/// The samples of the app, and between them those that only the service took.
pub fn samples(own: Recording, service: Recording) -> Recording {
    if own.samples.is_empty() {
        return service;
    }
    let near = f64::from(own.header.interval_ms) / 1_000.0;
    let mut whole = own;
    let known: Vec<f64> = whole.samples.iter().map(|sample| sample.elapsed).collect();
    let missing = |elapsed: f64| {
        let next = known.partition_point(|at| *at < elapsed);
        let around = known[next.saturating_sub(1)..].iter().take(2);
        around.fold(f64::INFINITY, |least, at| least.min((at - elapsed).abs())) > near
    };
    let before = whole.samples.len();
    let added = service.samples.into_iter();
    whole
        .samples
        .extend(added.filter(|sample| missing(sample.elapsed)));
    if whole.samples.len() > before {
        whole
            .samples
            .sort_by(|a, b| a.elapsed.total_cmp(&b.elapsed));
        whole.header.interval_ms = whole.header.interval_ms.max(service.header.interval_ms);
    }
    whole
}

fn usage_of(databases: Both<'_>, from: i64, to: i64) -> Result<UsageTotals> {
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

fn growing_of(databases: Both<'_>) -> Result<Growing> {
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
    use resourcemon_core::{SystemSample, Used};

    use super::*;

    #[test]
    fn the_service_fills_only_what_the_app_missed() {
        let recording = |interval_ms, times: &[f64]| {
            let mut recording = Recording::default();
            recording.header.interval_ms = interval_ms;
            recording.samples = times
                .iter()
                .map(|elapsed| SystemSample {
                    elapsed: *elapsed,
                    ..Default::default()
                })
                .collect();
            recording
        };
        let times = |whole: &Recording| -> Vec<f64> {
            whole.samples.iter().map(|sample| sample.elapsed).collect()
        };
        let service = || recording(2_000, &[-20.5, -18.5, -10.5, -8.5, -6.5, -4.5, -2.5]);
        let whole = samples(recording(1_000, &[-11.0, -10.0, -9.0, -3.0]), service());
        let expected = [-20.5, -18.5, -11.0, -10.0, -9.0, -6.5, -4.5, -3.0];
        assert_eq!(times(&whole), expected);
        assert_eq!(whole.header.interval_ms, 2_000);
        // Nothing is missing, so the shorter interval still tells where readings are.
        let whole = samples(recording(1_000, &[-3.0, -2.0]), recording(2_000, &[-2.5]));
        assert_eq!((times(&whole).len(), whole.header.interval_ms), (2, 1_000));
        assert_eq!(times(&samples(Recording::default(), service())).len(), 7);
    }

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

        let broken = "DROP TABLE trends; CREATE TABLE trends (x); DROP TABLE hours;
            CREATE TABLE hours (x); DROP TABLE lows; CREATE TABLE lows (x);";
        let other = rusqlite::Connection::open(folder.path().join("service.db")).unwrap();
        other.execute_batch(broken).unwrap();
        assert!(service.trends("cpu", 0).is_err());
        assert_eq!(trends(both, "cpu", 0).unwrap().len(), 2, "its own stay");
        assert_eq!(usage(both, 0, 100).unwrap().busy, 1.0 + 2.0 + 4.0);
        assert!(growing(both).unwrap().is_empty());
        assert!(trends([Some(&service), None], "cpu", 0).is_err());
    }
}
