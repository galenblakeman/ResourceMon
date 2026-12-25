//! The tables and every statement. Values always reach SQLite as parameters.

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use resourcemon_core::Trend;
use rusqlite::{Connection, ErrorCode, OpenFlags, params};

const VERSION: i32 = 1;
/// The file never grows beyond this many pages of 4 KiB, which is 256 MiB.
const MAX_PAGES: u32 = 65_536;
/// Minutes that one query returns: seven days.
pub const MAX_TRENDS: u32 = 7 * 24 * 60;

type Result<T> = std::result::Result<T, rusqlite::Error>;

pub struct Database {
    connection: Connection,
}

/// What there is in a database.
#[derive(Debug, Default, PartialEq)]
pub struct Bounds {
    /// The time of the newest sample, in milliseconds since 1970.
    pub newest: Option<i64>,
    /// The first and the last minute with averages.
    pub minutes: Option<(i64, i64)>,
}

/// Why a database cannot be used.
#[derive(Debug)]
pub enum Unusable {
    /// It is damaged or not a database, and can be set aside.
    Damaged,
    Other(String),
}

impl From<rusqlite::Error> for Unusable {
    fn from(error: rusqlite::Error) -> Self {
        match error.sqlite_error_code() {
            Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => Self::Damaged,
            _ => Self::Other(error.to_string()),
        }
    }
}

impl Database {
    /// Opens the database, and creates it if there is none. A damaged one is set aside and replaced. Then the second
    /// value tells where it went.
    pub fn open(path: &Path) -> std::result::Result<(Self, Option<PathBuf>), String> {
        let text = |error: Unusable| match error {
            Unusable::Damaged => "the file is damaged".into(),
            Unusable::Other(error) => error,
        };
        match Self::connect(path) {
            Err(Unusable::Damaged) => {
                let aside = path.with_extension("invalid.db");
                set_aside(path, &aside).map_err(|error| error.to_string())?;
                Ok((Self::connect(path).map_err(text)?, Some(aside)))
            }
            other => Ok((other.map_err(text)?, None)),
        }
    }

    fn connect(path: &Path) -> std::result::Result<Self, Unusable> {
        // Not the default, which also takes addresses instead of names.
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let connection = Connection::open_with_flags(path, flags)?;
        connection.busy_timeout(Duration::from_secs(5))?;
        // With a write-ahead log, others can read while this writes.
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        connection.pragma_update(None, "journal_size_limit", 4 << 20)?;
        connection.pragma_update(None, "max_page_count", MAX_PAGES)?;
        // In KiB.
        connection.pragma_update(None, "cache_size", -512)?;
        let version: i32 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        match version {
            0 => connection.execute_batch(&format!(
                "BEGIN;
                CREATE TABLE recordings (
                    id INTEGER PRIMARY KEY,
                    last INTEGER NOT NULL,
                    data BLOB NOT NULL
                );
                CREATE INDEX recordings_by_time ON recordings (last);
                CREATE TABLE trends (
                    minute INTEGER NOT NULL,
                    measure TEXT NOT NULL,
                    device TEXT NOT NULL,
                    average REAL NOT NULL,
                    least REAL NOT NULL,
                    most REAL NOT NULL,
                    peak INTEGER NOT NULL,
                    seconds REAL NOT NULL,
                    PRIMARY KEY (minute, measure, device)
                ) WITHOUT ROWID;
                PRAGMA user_version = {VERSION};
                COMMIT;"
            ))?,
            VERSION => {}
            _ => {
                let newer = "a newer version of ResourceMon made the file";
                return Err(Unusable::Other(newer.into()));
            }
        }
        // Finds damage that would otherwise show up at some later reading.
        let sound: String = connection.pragma_query_value(None, "quick_check", |row| row.get(0))?;
        if sound != "ok" {
            return Err(Unusable::Damaged);
        }
        Ok(Self { connection })
    }

    /// Opens the database beside the program that writes it, without changing it.
    pub fn open_to_read(path: &Path) -> std::result::Result<Self, String> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let open = || -> Result<(Self, i32)> {
            let connection = Connection::open_with_flags(path, flags)?;
            connection.busy_timeout(Duration::from_secs(5))?;
            connection.pragma_update(None, "cache_size", -512)?;
            let version = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
            Ok((Self { connection }, version))
        };
        match open().map_err(|error| error.to_string())? {
            (database, VERSION) => Ok(database),
            (_, version) => Err(format!("it has version {version}, not {VERSION}")),
        }
    }

    pub fn bounds(&self) -> Result<Bounds> {
        let newest = "SELECT max(last) FROM recordings";
        let newest = self.connection.query_row(newest, [], |row| row.get(0))?;
        let minutes = "SELECT min(minute), max(minute) FROM trends";
        let minutes = self.connection.query_row(minutes, [], |row| {
            let (first, last): (Option<i64>, Option<i64>) = (row.get(0)?, row.get(1)?);
            Ok(first.zip(last))
        })?;
        Ok(Bounds { newest, minutes })
    }

    /// Keeps a compressed recording whose newest sample was taken at `last`, in milliseconds.
    pub fn save_recording(&self, last: i64, data: &[u8]) -> Result<()> {
        let sql = "INSERT INTO recordings (last, data) VALUES (?1, ?2)";
        self.connection.execute(sql, params![last, data])?;
        Ok(())
    }

    /// The recordings with samples after `since`, in the order they were saved, one at a time.
    pub fn recordings(&self, since: i64, mut each: impl FnMut(&[u8])) -> Result<()> {
        let sql = "SELECT data FROM recordings WHERE last >= ?1 ORDER BY id LIMIT 1000";
        let mut query = self.connection.prepare(sql)?;
        let mut rows = query.query([since])?;
        while let Some(row) = rows.next()? {
            each(row.get_ref(0)?.as_blob()?);
        }
        Ok(())
    }

    /// Adds minutes, all or none. A minute that is there already, from before a restart, is combined.
    pub fn save_trends(&mut self, trends: &[(&'static str, Trend)]) -> Result<()> {
        let transaction = self.connection.transaction()?;
        {
            let mut insert = transaction.prepare(
                "INSERT INTO trends VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                ON CONFLICT DO UPDATE SET
                    average = (average * seconds + excluded.average * excluded.seconds)
                        / (seconds + excluded.seconds),
                    least = min(least, excluded.least),
                    peak = iif(excluded.most > most, excluded.peak, peak),
                    most = max(most, excluded.most),
                    seconds = min(60, seconds + excluded.seconds)",
            )?;
            for (measure, trend) in trends {
                insert.execute(params![
                    trend.minute,
                    measure,
                    &*trend.device,
                    trend.average,
                    trend.least,
                    trend.most,
                    trend.peak,
                    trend.seconds.clamp(0.001, 60.0),
                ])?;
            }
        }
        transaction.commit()
    }

    /// One measure from minute `from` on, oldest first. When its device changed within a minute, the one that was
    /// observed longer is returned.
    pub fn trends(&self, measure: &str, from: i64) -> Result<Vec<Trend>> {
        // SQLite takes the other columns from the row with the maximum.
        let mut query = self.connection.prepare(
            "SELECT minute, device, average, least, most, peak, max(seconds) FROM trends
            WHERE minute >= ?1 AND measure = ?2 GROUP BY minute ORDER BY minute DESC LIMIT ?3",
        )?;
        let mut device: std::sync::Arc<str> = "".into();
        let rows = query.query_map(params![from, measure, MAX_TRENDS], |row| {
            let name = row.get_ref(1)?.as_str()?;
            if *name != *device {
                device = name.into();
            }
            Ok(Trend {
                minute: row.get(0)?,
                device: device.clone(),
                average: row.get(2)?,
                least: row.get(3)?,
                most: row.get(4)?,
                peak: row.get(5)?,
                seconds: row.get(6)?,
            })
        })?;
        let mut trends = rows.collect::<Result<Vec<_>>>()?;
        trends.reverse();
        Ok(trends)
    }

    /// Deletes recordings that ended before `recordings` and minutes before `trends`. Those from a future that a
    /// wrong clock made up go too.
    pub fn clean(&self, now: i64, recordings: i64, trends: i64) -> Result<()> {
        let day = 24 * 60;
        let sql = "DELETE FROM recordings WHERE last < ?1 OR last > ?2";
        self.connection
            .execute(sql, [recordings, now + day * 60_000])?;
        let sql = "DELETE FROM trends WHERE minute < ?1 OR minute > ?2";
        self.connection.execute(sql, [trends, now / 60_000 + day])?;
        Ok(())
    }

    /// Deletes all recordings or all trends, also from the unused parts of the files.
    pub fn clear(&self, recordings: bool, trends: bool) -> Result<()> {
        if recordings {
            self.connection.execute("DELETE FROM recordings", [])?;
        }
        if trends {
            self.connection.execute("DELETE FROM trends", [])?;
        }
        self.connection.execute_batch("VACUUM")?;
        let checkpoint = |_: &rusqlite::Row<'_>| Ok(());
        self.connection
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], checkpoint)
    }
}

/// Moves a damaged database out of the way. Its log belongs to it, and would damage the next one.
fn set_aside(path: &Path, aside: &Path) -> io::Result<()> {
    fs::rename(path, aside)?;
    for ending in ["-wal", "-shm"] {
        let mut name = path.as_os_str().to_owned();
        name.push(ending);
        match fs::remove_file(name) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trend(minute: i64, device: &str, value: f64, seconds: f64) -> (&'static str, Trend) {
        let trend = Trend {
            minute,
            device: device.into(),
            average: value,
            least: value - 1.0,
            most: value + 1.0,
            peak: minute * 60_000 + value as i64,
            seconds,
        };
        ("cpu", trend)
    }

    fn database() -> (tempfile::TempDir, PathBuf, Database) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("history.db");
        let (database, aside) = Database::open(&path).unwrap();
        assert_eq!(aside, None);
        (folder, path, database)
    }

    fn recordings(database: &Database, since: i64) -> Vec<Vec<u8>> {
        let mut found = Vec::new();
        let each = |data: &[u8]| found.push(data.to_vec());
        database.recordings(since, each).unwrap();
        found
    }

    #[test]
    fn data_survives_a_restart_and_minutes_are_combined() {
        let (_folder, path, mut database) = database();
        database
            .save_trends(&[trend(5, "", 10.0, 20.0), trend(6, "", 1.0, 60.0)])
            .unwrap();
        database.save_recording(7, b"one").unwrap();
        drop(database);
        let (mut database, _) = Database::open(&path).unwrap();
        database.save_trends(&[trend(5, "", 40.0, 10.0)]).unwrap();
        let trends = database.trends("cpu", 0).unwrap();
        assert_eq!(trends.len(), 2);
        assert_eq!((trends[0].average, trends[0].seconds), (20.0, 30.0));
        assert_eq!((trends[0].least, trends[0].most), (9.0, 41.0));
        assert_eq!(trends[0].peak, 300_040);
        assert_eq!(recordings(&database, 0), [b"one"]);
        assert!(recordings(&database, 8).is_empty());
    }

    #[test]
    fn a_minute_shows_the_device_that_was_observed_longer() {
        let (_folder, _, mut database) = database();
        let rows = [trend(5, "a", 1.0, 10.0), trend(5, "b", 2.0, 50.0)];
        database.save_trends(&rows).unwrap();
        let trends = database.trends("cpu", 0).unwrap();
        assert_eq!(trends.len(), 1);
        assert_eq!((&*trends[0].device, trends[0].average), ("b", 2.0));
        assert!(database.trends("cpu' OR 1=1 --", 0).unwrap().is_empty());
    }

    #[test]
    fn a_query_returns_seven_days_at_most() {
        let (_folder, _, mut database) = database();
        let rows: Vec<_> = (0..12_000).map(|m| trend(m, "", 1.0, 60.0)).collect();
        database.save_trends(&rows).unwrap();
        let trends = database.trends("cpu", i64::MIN).unwrap();
        assert_eq!(trends.len(), 10_080);
        assert_eq!(trends.last().unwrap().minute, 11_999, "the newest stay");
    }

    #[test]
    fn expired_and_future_data_is_deleted() {
        let (_folder, _, mut database) = database();
        let now = 1_000_000 * 60_000;
        for last in [now - 10, now - 5, now, now + 2 * 24 * 3_600_000] {
            database.save_recording(last, b"x").unwrap();
        }
        let minutes = [1, 999_999, 1_000_000, 1_002_000];
        database
            .save_trends(&minutes.map(|minute| trend(minute, "", 1.0, 1.0)))
            .unwrap();
        database.clean(now, now - 5, 999_999).unwrap();
        assert_eq!(recordings(&database, 0).len(), 2);
        let left = database.trends("cpu", 0).unwrap();
        assert_eq!(
            left.iter().map(|t| t.minute).collect::<Vec<_>>(),
            [999_999, 1_000_000]
        );
    }

    #[test]
    fn clearing_leaves_nothing_in_the_files() {
        let (folder, _, database) = database();
        let secret = b"secret-program.exe".repeat(400);
        database.save_recording(1, &secret).unwrap();
        database.clear(true, false).unwrap();
        for file in fs::read_dir(folder.path()).unwrap() {
            let bytes = fs::read(file.unwrap().path()).unwrap();
            assert!(!bytes.windows(14).any(|part| part == b"secret-program"));
        }
    }

    #[test]
    fn a_damaged_file_is_set_aside() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("history.db");
        fs::write(&path, "not a database, but long enough to look at").unwrap();
        let (mut database, aside) = Database::open(&path).unwrap();
        assert!(fs::read(aside.unwrap()).unwrap().starts_with(b"not a"));
        database.save_trends(&[trend(1, "", 1.0, 1.0)]).unwrap();
    }

    #[test]
    fn a_file_of_a_newer_version_is_left_alone() {
        let (_folder, path, database) = database();
        let connection = &database.connection;
        connection.pragma_update(None, "user_version", 99).unwrap();
        drop(database);
        let problem = Database::open(&path).err().unwrap();
        assert!(problem.contains("newer version"));
    }

    #[test]
    fn others_can_read_while_it_writes() {
        let (_folder, path, mut database) = database();
        database.save_trends(&[trend(1, "", 1.0, 1.0)]).unwrap();
        let writing = database.connection.transaction().unwrap();
        writing.execute("DELETE FROM trends", []).unwrap();
        let reader = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let count = "SELECT count(*) FROM trends";
        let seen: i32 = reader.query_row(count, [], |row| row.get(0)).unwrap();
        assert_eq!(seen, 1);
    }
}
