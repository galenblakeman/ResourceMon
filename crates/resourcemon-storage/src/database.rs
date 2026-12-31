//! The tables and every statement. Values always reach SQLite as parameters.

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use resourcemon_core::{
    App, Growth, HourlyLows, Minute, Probes, ProcessKey, SortKey, Trend, UsageTotals, Used,
};
use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension, params};

/// What each version added. A file gets the steps that it does not have yet.
const STEPS: [&str; 9] = [
    "CREATE TABLE recordings (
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
    ) WITHOUT ROWID;",
    // What programs used, by whole hours since 1970.
    "CREATE TABLE hours (
        hour INTEGER PRIMARY KEY,
        seconds REAL NOT NULL,
        busy REAL NOT NULL
    );
    CREATE TABLE usage (
        hour INTEGER NOT NULL,
        program TEXT NOT NULL,
        cpu REAL NOT NULL,
        io REAL NOT NULL,
        gpu REAL,
        processes INTEGER NOT NULL,
        last INTEGER,
        PRIMARY KEY (hour, program)
    ) WITHOUT ROWID;",
    // Whether addresses answered, by whole minutes since 1970.
    "CREATE TABLE probes (
        minute INTEGER NOT NULL,
        target TEXT NOT NULL,
        replies INTEGER NOT NULL,
        timeouts INTEGER NOT NULL,
        unavailable INTEGER NOT NULL,
        total REAL NOT NULL,
        slowest REAL,
        PRIMARY KEY (minute, target)
    ) WITHOUT ROWID;",
    // The least private memory of running processes, by whole hours since 1970.
    "CREATE TABLE lows (
        pid INTEGER NOT NULL,
        started INTEGER NOT NULL,
        hour INTEGER NOT NULL,
        bytes INTEGER NOT NULL,
        PRIMARY KEY (pid, started, hour)
    ) WITHOUT ROWID;",
    // Bytes from and to networks.
    "ALTER TABLE usage ADD COLUMN received REAL;
    ALTER TABLE usage ADD COLUMN sent REAL;",
    // What a program used can be unknown, which is not zero.
    "ALTER TABLE usage ALTER COLUMN cpu DROP NOT NULL;
    ALTER TABLE usage ALTER COLUMN io DROP NOT NULL;",
    // Events of the log, as they were shown.
    "CREATE TABLE events (
        id INTEGER PRIMARY KEY,
        time INTEGER NOT NULL,
        sign TEXT NOT NULL,
        tone TEXT NOT NULL,
        text TEXT NOT NULL,
        file TEXT
    );",
    // The seconds around peaks. Times are in milliseconds since 1970.
    "CREATE TABLE spikes (
        id INTEGER PRIMARY KEY,
        first INTEGER NOT NULL,
        last INTEGER NOT NULL,
        moment INTEGER NOT NULL,
        data BLOB NOT NULL
    );
    CREATE INDEX spikes_by_time ON spikes (moment);",
    // The busiest programs of each whole minute since 1970, and how much of it was observed.
    "CREATE TABLE programs (
        minute INTEGER NOT NULL,
        program TEXT NOT NULL,
        seconds REAL NOT NULL,
        processes INTEGER NOT NULL,
        cpu REAL,
        gpu REAL,
        memory REAL,
        gpu_memory REAL,
        io REAL,
        network REAL,
        PRIMARY KEY (minute, program)
    ) WITHOUT ROWID;",
];
/// What the last columns of `programs` hold.
const COLUMNS: [SortKey; 6] = [
    SortKey::Cpu,
    SortKey::Gpu,
    SortKey::Memory,
    SortKey::GpuMemory,
    SortKey::Io,
    SortKey::Network,
];
const VERSION: usize = STEPS.len();
/// The file never grows beyond this many pages of 4 KiB, which is 256 MiB.
const MAX_PAGES: u32 = 65_536;
/// Minutes that one query returns: seven days.
pub const MAX_TRENDS: u32 = 7 * 24 * 60;
/// Minutes of addresses that one query returns, enough for the three addresses and a change of them.
const MAX_PROBES: u32 = 4 * MAX_TRENDS;
/// Events that are kept, the newest ones, and that the log holds.
pub const MAX_LOGGED: usize = 5_000;
/// Peaks that are kept, the newest ones.
pub const MAX_SPIKES: u32 = 1_000;
/// Milliseconds that a time may be outside of what is kept around a peak.
const BESIDE_SPIKE: i64 = 10_000;
/// Programs that one query returns.
const MAX_USED: u32 = 10_000;
/// Programs of minutes that one query returns. A question is about a few minutes, and each has 30 at most.
const MAX_BUSIEST: u32 = 1_000;

type Result<T> = std::result::Result<T, rusqlite::Error>;

pub struct Database {
    connection: Connection,
    /// Whether usage was not saved since it was opened. The first processes may be counted already, before a restart.
    resumed: bool,
    /// The newest minute that was there when it was opened, which was saved with another clock.
    pub newest: Option<i64>,
}

/// An address that tells SQLite to read a file as it is.
fn unchanging(path: &Path) -> PathBuf {
    let path = path.to_string_lossy().replace('\\', "/");
    let path = path
        .replace('%', "%25")
        .replace('?', "%3f")
        .replace('#', "%23");
    let slash = if path.starts_with('/') { "" } else { "/" };
    format!("file://{slash}{path}?immutable=1").into()
}

/// What there is in a database.
#[derive(Debug, Default, PartialEq)]
pub struct Bounds {
    /// The time of the newest sample, in milliseconds since 1970.
    pub newest: Option<i64>,
    /// The first and the last minute with averages.
    pub minutes: Option<(i64, i64)>,
}

/// An event of the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Logged {
    /// In milliseconds since 1970.
    pub time: i64,
    /// The names of its sign and its color.
    pub sign: String,
    pub tone: String,
    pub text: String,
    /// The name of its incident, without the folder, which can name the user.
    pub file: Option<String>,
}

/// What to delete.
#[derive(Debug, Clone, Copy, Default)]
pub struct Kinds {
    pub recordings: bool,
    pub trends: bool,
    pub usage: bool,
    pub events: bool,
    pub spikes: bool,
    /// The programs of each minute.
    pub minutes: bool,
}

impl Kinds {
    /// The kinds with a table that is read from end to end to find what is old in it: `lows`, `events` and `spikes`.
    pub const SCANNED: Self = Self {
        recordings: false,
        trends: false,
        usage: true,
        events: true,
        spikes: true,
        minutes: false,
    };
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
                // shortcut: only the last damaged file is kept, number them if someone needs older ones.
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
        let missing = usize::try_from(version).ok();
        let Some(missing) = missing.and_then(|version| STEPS.get(version..)) else {
            let newer = "a newer version of ResourceMon made the file";
            return Err(Unusable::Other(newer.into()));
        };
        if !missing.is_empty() {
            let steps = missing.concat();
            let steps = format!("BEGIN; {steps} PRAGMA user_version = {VERSION}; COMMIT;");
            connection.execute_batch(&steps)?;
        }
        // Finds damage that would otherwise show up at some later reading.
        let sound: String = connection.pragma_query_value(None, "quick_check", |row| row.get(0))?;
        if sound != "ok" {
            return Err(Unusable::Damaged);
        }
        let newest = "SELECT max(minute) FROM (SELECT max(minute) AS minute FROM trends UNION ALL
            SELECT max(minute) FROM probes UNION ALL SELECT max(hour) * 60 FROM usage
            UNION ALL SELECT max(time) / 60000 FROM events
            UNION ALL SELECT max(last) / 60000 FROM spikes
            UNION ALL SELECT max(minute) FROM programs)";
        let newest = connection.query_row(newest, [], |row| row.get(0))?;
        Ok(Self {
            connection,
            resumed: true,
            newest,
        })
    }

    /// Opens the database beside the program that writes it, without changing it.
    pub fn open_to_read(path: &Path) -> std::result::Result<Self, String> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let open = |path: &Path, flags| -> Result<(Self, usize)> {
            let connection = Connection::open_with_flags(path, flags)?;
            connection.busy_timeout(Duration::from_secs(5))?;
            connection.pragma_update(None, "cache_size", -512)?;
            let version: i32 =
                connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
            let version = usize::try_from(version).unwrap_or_default();
            let database = Self {
                connection,
                resumed: false,
                newest: None,
            };
            Ok((database, version))
        };
        let mut opened = open(path, flags);
        let mut log = path.as_os_str().to_owned();
        log.push("-wal");
        if opened.is_err() && !Path::new(&log).exists() {
            // Nobody has it open. SQLite would now create files beside it, which not everyone may.
            opened = open(&unchanging(path), flags | OpenFlags::SQLITE_OPEN_URI);
        }
        let text = |error: rusqlite::Error| match error.sqlite_error_code() {
            // Its own text has the path, which can name the user, and MCP answers must not.
            Some(ErrorCode::CannotOpen) => "the file cannot be opened".into(),
            _ => error.to_string(),
        };
        match opened.map_err(text)? {
            // An app that was not started since an update leaves an older one.
            (database, 1..=VERSION) => Ok(database),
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
        self.minutes(
            "SELECT minute, device, average, least, most, peak, max(seconds) FROM trends
            WHERE minute >= ?1 AND measure = ?2 GROUP BY minute ORDER BY minute DESC LIMIT ?3",
            params![from, measure, MAX_TRENDS],
        )
    }

    /// As [`Self::trends`], but with every device of a minute.
    pub fn trends_of_all(&self, measure: &str, from: i64) -> Result<Vec<Trend>> {
        self.minutes(
            "SELECT minute, device, average, least, most, peak, seconds FROM trends
            WHERE minute >= ?1 AND measure = ?2 ORDER BY minute DESC LIMIT ?3",
            params![from, measure, 8 * MAX_TRENDS],
        )
    }

    /// The device that a measure was read from last before a minute.
    pub fn device_before(&self, measure: &str, minute: i64) -> Result<Option<String>> {
        let sql = "SELECT device FROM trends WHERE minute < ?1 AND measure = ?2
            ORDER BY minute DESC, seconds DESC LIMIT 1";
        let found = self
            .connection
            .query_row(sql, params![minute, measure], |row| row.get(0));
        found.optional()
    }

    fn minutes(&self, sql: &str, params: impl rusqlite::Params) -> Result<Vec<Trend>> {
        let mut query = self.connection.prepare(sql)?;
        let mut device: std::sync::Arc<str> = "".into();
        let rows = query.query_map(params, |row| {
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

    /// Adds what programs used to an hour, all or nothing.
    pub fn save_usage(&mut self, hour: i64, totals: &UsageTotals) -> Result<()> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "INSERT INTO hours VALUES (?1, ?2, ?3) ON CONFLICT DO UPDATE SET
                seconds = min(3600, seconds + excluded.seconds), busy = busy + excluded.busy",
            params![hour, totals.seconds, totals.busy],
        )?;
        {
            let mut insert = transaction.prepare(
                "INSERT INTO usage VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                ON CONFLICT DO UPDATE SET
                    cpu = coalesce(cpu + excluded.cpu, cpu, excluded.cpu),
                    io = coalesce(io + excluded.io, io, excluded.io),
                    gpu = coalesce(gpu + excluded.gpu, gpu, excluded.gpu),
                    received = coalesce(received + excluded.received, received, excluded.received),
                    sent = coalesce(sent + excluded.sent, sent, excluded.sent),
                    processes = iif(?10, max(processes, excluded.processes), processes + excluded.processes),
                    last = coalesce(max(last, excluded.last), last, excluded.last)",
            )?;
            for (program, used) in &totals.programs {
                if used.last.is_none() && used.processes == 0 {
                    continue;
                }
                insert.execute(params![
                    hour,
                    &**program,
                    used.cpu,
                    used.io,
                    used.gpu,
                    used.processes,
                    used.last,
                    used.received,
                    used.sent,
                    self.resumed
                ])?;
            }
        }
        transaction.commit()?;
        self.resumed = false;
        Ok(())
    }

    /// The hours with usage and how many seconds of each were observed.
    pub fn hours(&self, from: i64, to: i64) -> Result<Vec<(i64, f64)>> {
        if !self.connection.table_exists(None, "hours")? {
            return Ok(Vec::new());
        }
        let sql = "SELECT hour, seconds FROM hours WHERE hour >= ?1 AND hour < ?2 ORDER BY hour";
        let mut query = self.connection.prepare(sql)?;
        let rows = query.query_map([from, to], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect()
    }

    /// What programs used from one hour until another, the last one not included.
    pub fn usage(&self, from: i64, to: i64) -> Result<UsageTotals> {
        let mut totals = UsageTotals::default();
        if !self.connection.table_exists(None, "usage")? {
            return Ok(totals);
        }
        let sql = "SELECT total(seconds), total(busy) FROM hours WHERE hour >= ?1 AND hour < ?2";
        let read = |row: &rusqlite::Row<'_>| Ok((row.get(0)?, row.get(1)?));
        (totals.seconds, totals.busy) = self.connection.query_row(sql, [from, to], read)?;
        // An app that was not started since an update leaves a file without these columns.
        let traffic = if self.connection.column_exists(None, "usage", "received")? {
            "sum(received), sum(sent)"
        } else {
            "NULL, NULL"
        };
        let sql = format!(
            "SELECT program, sum(cpu), sum(io), sum(gpu), max(processes), max(last), {traffic} FROM usage
            WHERE hour >= ?1 AND hour < ?2 GROUP BY program ORDER BY sum(cpu) DESC LIMIT ?3"
        );
        let mut query = self.connection.prepare(&sql)?;
        let rows = query.query_map(params![from, to, MAX_USED], |row| {
            let used = Used {
                cpu: row.get(1)?,
                io: row.get(2)?,
                gpu: row.get(3)?,
                processes: row.get(4)?,
                last: row.get(5)?,
                received: row.get(6)?,
                sent: row.get(7)?,
            };
            Ok((row.get_ref(0)?.as_str()?.into(), used))
        })?;
        totals.programs = rows.collect::<Result<_>>()?;
        Ok(totals)
    }

    /// Adds minutes, all or none.
    pub fn save_probes(&mut self, minutes: &[Probes]) -> Result<()> {
        let transaction = self.connection.transaction()?;
        {
            let mut insert = transaction.prepare(
                "INSERT INTO probes VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT DO UPDATE SET
                    replies = replies + excluded.replies,
                    timeouts = timeouts + excluded.timeouts,
                    unavailable = unavailable + excluded.unavailable,
                    total = total + excluded.total,
                    slowest = coalesce(max(slowest, excluded.slowest), slowest, excluded.slowest)",
            )?;
            for one in minutes {
                insert.execute(params![
                    one.minute,
                    one.target,
                    one.replies,
                    one.timeouts,
                    one.unavailable,
                    one.total,
                    one.slowest
                ])?;
            }
        }
        transaction.commit()
    }

    /// What addresses answered from one minute until another, the last one not included. The oldest are left out if
    /// there are too many.
    pub fn probes(&self, from: i64, to: i64) -> Result<Vec<Probes>> {
        if !self.connection.table_exists(None, "probes")? {
            return Ok(Vec::new());
        }
        let mut query = self.connection.prepare(
            "SELECT * FROM probes WHERE minute >= ?1 AND minute < ?2
            ORDER BY minute DESC, target DESC LIMIT ?3",
        )?;
        let rows = query.query_map(params![from, to, MAX_PROBES], |row| {
            Ok(Probes {
                minute: row.get(0)?,
                target: row.get(1)?,
                replies: row.get(2)?,
                timeouts: row.get(3)?,
                unavailable: row.get(4)?,
                total: row.get(5)?,
                slowest: row.get(6)?,
            })
        })?;
        let mut minutes: Vec<Probes> = rows.collect::<Result<_>>()?;
        minutes.reverse();
        Ok(minutes)
    }

    /// Adds events of the log, all or none.
    pub fn save_events(&mut self, events: &[Logged]) -> Result<()> {
        let transaction = self.connection.transaction()?;
        {
            let mut insert = transaction.prepare(
                "INSERT INTO events (time, sign, tone, text, file) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for one in events {
                insert.execute(params![one.time, one.sign, one.tone, one.text, one.file])?;
            }
        }
        transaction.commit()
    }

    /// The events since a time, in the order they were saved. The oldest are left out if there are too many.
    pub fn events(&self, since: i64) -> Result<Vec<Logged>> {
        let mut query = self.connection.prepare(
            "SELECT time, sign, tone, text, file FROM events WHERE time >= ?1 ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = query.query_map(params![since, MAX_LOGGED as i64], |row| {
            Ok(Logged {
                time: row.get(0)?,
                sign: row.get(1)?,
                tone: row.get(2)?,
                text: row.get(3)?,
                file: row.get(4)?,
            })
        })?;
        let mut events = rows.collect::<Result<Vec<_>>>()?;
        events.reverse();
        Ok(events)
    }

    /// Keeps the compressed recording of a peak, with the times of its first and last sample and of the peak.
    pub fn save_spike(&self, [first, last, moment]: [i64; 3], data: &[u8]) -> Result<()> {
        let sql = "INSERT INTO spikes (first, last, moment, data) VALUES (?1, ?2, ?3, ?4)";
        self.connection
            .execute(sql, params![first, last, moment, data])?;
        Ok(())
    }

    /// The recording that holds a time or ends just beside it. Of several, the one with the nearest peak.
    pub fn spike(&self, at: i64) -> Result<Option<Vec<u8>>> {
        if !self.connection.table_exists(None, "spikes")? {
            return Ok(None);
        }
        let sql = "SELECT data FROM spikes WHERE first <= ?1 + ?2 AND last >= ?1 - ?2
            ORDER BY abs(moment - ?1) LIMIT 1";
        let found = self
            .connection
            .query_row(sql, [at, BESIDE_SPIKE], |row| row.get(0));
        found.optional()
    }

    /// Gives the times and the recordings of the newest peaks to `each`, newest first.
    pub fn newest_spikes(&self, most: usize, mut each: impl FnMut(i64, &[u8])) -> Result<()> {
        if !self.connection.table_exists(None, "spikes")? {
            return Ok(());
        }
        let sql = "SELECT moment, data FROM spikes ORDER BY moment DESC LIMIT ?1";
        let mut query = self.connection.prepare(sql)?;
        let mut rows = query.query([most as i64])?;
        while let Some(row) = rows.next()? {
            each(row.get(0)?, row.get_ref(1)?.as_blob()?);
        }
        Ok(())
    }

    /// When there were peaks from one time until another, the last one not included.
    pub fn spikes(&self, from: i64, to: i64) -> Result<Vec<i64>> {
        if !self.connection.table_exists(None, "spikes")? {
            return Ok(Vec::new());
        }
        let sql = "SELECT moment FROM spikes WHERE moment >= ?1 AND moment < ?2
            ORDER BY moment LIMIT ?3";
        let mut query = self.connection.prepare(sql)?;
        let rows = query.query_map([from, to, i64::from(MAX_SPIKES)], |row| row.get(0))?;
        rows.collect()
    }

    /// Keeps the busiest programs of a minute. If a part of it is there already, such as from before a restart, the part
    /// that observed more of it stays.
    pub fn save_minute(&mut self, minute: &Minute) -> Result<()> {
        let transaction = self.connection.transaction()?;
        let sql = "SELECT max(seconds) FROM programs WHERE minute = ?1";
        let known: Option<f64> = transaction.query_row(sql, [minute.minute], |row| row.get(0))?;
        if known.is_some_and(|known| known >= minute.seconds) {
            return Ok(());
        }
        transaction.execute("DELETE FROM programs WHERE minute = ?1", [minute.minute])?;
        {
            let mut insert = transaction
                .prepare("INSERT INTO programs VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)")?;
            for app in &minute.programs {
                let [cpu, gpu, memory, gpu_memory, io, network] = COLUMNS.map(|key| app.value(key));
                insert.execute(params![
                    minute.minute,
                    &*app.name,
                    minute.seconds,
                    app.processes,
                    cpu,
                    gpu,
                    memory,
                    gpu_memory,
                    io,
                    network
                ])?;
            }
        }
        transaction.commit()
    }

    /// The busiest programs of each minute from one until another, the last one not included.
    pub fn busiest(&self, from: i64, to: i64) -> Result<Vec<Minute>> {
        let mut minutes: Vec<Minute> = Vec::new();
        if !self.connection.table_exists(None, "programs")? {
            return Ok(minutes);
        }
        let sql =
            "SELECT minute, program, seconds, processes, cpu, gpu, memory, gpu_memory, io, network
            FROM programs WHERE minute >= ?1 AND minute < ?2 ORDER BY minute LIMIT ?3";
        let mut query = self.connection.prepare(sql)?;
        let mut rows = query.query(params![from, to, MAX_BUSIEST])?;
        while let Some(row) = rows.next()? {
            let minute = row.get(0)?;
            let mut values = [None; COLUMNS.len()];
            for (at, value) in values.iter_mut().enumerate() {
                *value = row.get(4 + at)?;
            }
            let value = |key| values[COLUMNS.iter().position(|column| *column == key)?];
            let app = App::new(row.get_ref(1)?.as_str()?.into(), row.get(3)?, value);
            match minutes.last_mut().filter(|last| last.minute == minute) {
                Some(last) => last.programs.push(app),
                None => minutes.push(Minute {
                    minute,
                    seconds: row.get(2)?,
                    programs: vec![app],
                }),
            }
        }
        Ok(minutes)
    }

    /// Adds the least memory of processes within an hour, and forgets all processes that are not among them, all or
    /// nothing.
    pub fn save_lows(&mut self, hour: i64, lows: &HourlyLows) -> Result<()> {
        let transaction = self.connection.transaction()?;
        {
            let mut known = transaction.prepare("SELECT DISTINCT pid, started FROM lows")?;
            let known = known.query_map([], |row| Ok((key(row)?, row.get(1)?)))?;
            let known = known.collect::<Result<Vec<(ProcessKey, i64)>>>()?;
            let mut forget =
                transaction.prepare("DELETE FROM lows WHERE pid = ?1 AND started = ?2")?;
            for (key, started) in known {
                if !lows.contains_key(&key) {
                    forget.execute(params![key.pid, started])?;
                }
            }
            let mut insert = transaction.prepare(
                "INSERT INTO lows VALUES (?1, ?2, ?3, ?4)
                ON CONFLICT DO UPDATE SET bytes = min(bytes, excluded.bytes)",
            )?;
            for (key, bytes) in lows {
                let bytes = i64::try_from(*bytes).unwrap_or(i64::MAX);
                insert.execute(params![key.pid, key.started.cast_signed(), hour, bytes])?;
            }
        }
        transaction.commit()
    }

    /// Processes whose memory kept growing, the largest growth first. Some may have ended since. Holds the hours of one
    /// process at a time.
    pub fn growing(&self) -> Result<Vec<(ProcessKey, Growth)>> {
        let mut growing = Vec::new();
        if !self.connection.table_exists(None, "lows")? {
            return Ok(growing);
        }
        let sql = "SELECT pid, started, hour, bytes FROM lows ORDER BY pid, started, hour";
        let mut query = self.connection.prepare(sql)?;
        let mut rows = query.query([])?;
        let mut present = None;
        let mut lows = Vec::new();
        loop {
            let row = rows.next()?;
            let next = row.map(key).transpose()?;
            if next != present {
                let growth = Growth::find(&lows);
                growing.extend(present.zip(growth));
                lows.clear();
                present = next;
            }
            let Some(row) = row else { break };
            lows.push((row.get(2)?, row.get::<_, i64>(3)?.max(0).cast_unsigned()));
        }
        growing.sort_by_key(|(key, growth)| (std::cmp::Reverse(growth.bytes()), key.pid));
        Ok(growing)
    }

    /// Deletes recordings that ended before `recordings`, minutes of trends before the first of `minutes`, those of
    /// addresses and the least memory before the second one, those of programs before the third one, hours before
    /// `usage`, and events and peaks before their times. Those from a future that a wrong clock made up go too, which is more than a day after `now`.
    /// The tables of [`Kinds::SCANNED`] are only cleaned if they are in `scanned`, because that reads all of them.
    pub fn clean(
        &self,
        now: i64,
        recordings: i64,
        [trends, others, programs]: [i64; 3],
        usage: i64,
        [events, spikes]: [i64; 2],
        scanned: Kinds,
    ) -> Result<()> {
        let day = 24 * 60;
        let sql = "DELETE FROM recordings WHERE last < ?1 OR last > ?2";
        self.connection
            .execute(sql, [recordings, now + day * 60_000])?;
        for (table, oldest) in [
            ("trends", trends),
            ("probes", others),
            ("programs", programs),
        ] {
            let sql = format!("DELETE FROM {table} WHERE minute < ?1 OR minute > ?2");
            self.connection
                .execute(&sql, [oldest, now / 60_000 + day])?;
        }
        if scanned.usage {
            let sql = "DELETE FROM lows WHERE hour < ?1 OR hour > ?2";
            self.connection
                .execute(sql, [others.div_euclid(60), now / 3_600_000 + 24])?;
        }
        for table in ["hours", "usage"] {
            let sql = format!("DELETE FROM {table} WHERE hour < ?1 OR hour > ?2");
            self.connection
                .execute(&sql, [usage, now / 3_600_000 + 24])?;
        }
        if scanned.events {
            let sql = "DELETE FROM events WHERE time < ?1 OR time > ?2
                OR id <= (SELECT max(id) FROM events) - ?3";
            let most = MAX_LOGGED as i64;
            self.connection
                .execute(sql, [events, now + day * 60_000, most])?;
        }
        if scanned.spikes {
            let sql = "DELETE FROM spikes WHERE last < ?1 OR last > ?2
                OR id <= (SELECT max(id) FROM spikes) - ?3";
            self.connection
                .execute(sql, [spikes, now + day * 60_000, i64::from(MAX_SPIKES)])?;
        }
        Ok(())
    }

    /// Deletes everything of some kinds, also from the unused parts of the files.
    pub fn clear(&self, kinds: Kinds) -> Result<()> {
        let tables = [
            (kinds.recordings, "recordings"),
            (kinds.trends, "trends"),
            (kinds.trends, "probes"),
            (kinds.usage, "hours"),
            (kinds.usage, "usage"),
            (kinds.usage, "lows"),
            (kinds.events, "events"),
            (kinds.spikes, "spikes"),
            (kinds.minutes, "programs"),
        ];
        for (_, table) in tables.iter().filter(|(chosen, _)| *chosen) {
            self.connection
                .execute(&format!("DELETE FROM {table}"), [])?;
        }
        self.compact()
    }

    /// Gives unused parts of the file back to the disk, if they are a quarter of it or more.
    pub fn shrink(&self) -> Result<()> {
        let pages = |name| {
            self.connection
                .pragma_query_value(None, name, |row| row.get::<_, i64>(0))
        };
        if pages("freelist_count")? * 4 < pages("page_count")? {
            return Ok(());
        }
        self.compact()
    }

    fn compact(&self) -> Result<()> {
        self.connection.execute_batch("VACUUM")?;
        let checkpoint = |_: &rusqlite::Row<'_>| Ok(());
        self.connection
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], checkpoint)
    }
}

/// The process that the first two columns name.
fn key(row: &rusqlite::Row<'_>) -> Result<ProcessKey> {
    Ok(ProcessKey {
        pid: row.get(0)?,
        started: row.get::<_, i64>(1)?.cast_unsigned(),
    })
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
        database
            .clean(now, now - 5, [999_999; 3], 0, [0; 2], Kinds::SCANNED)
            .unwrap();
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
        let recordings = Kinds {
            recordings: true,
            ..Default::default()
        };
        database.clear(recordings).unwrap();
        for file in fs::read_dir(folder.path()).unwrap() {
            let bytes = fs::read(file.unwrap().path()).unwrap();
            assert!(!bytes.windows(14).any(|part| part == b"secret-program"));
        }
    }

    #[test]
    fn a_file_that_cannot_be_opened_is_not_named() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("history.db");
        let error = Database::open_to_read(&path).err().unwrap();
        assert_eq!(error, "the file cannot be opened");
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
    fn usage_is_added_up_by_hour_and_forgotten() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("history.db");
        let mut database = Database::open(&path).unwrap().0;
        let used = |cpu, gpu, last| Used {
            cpu: Some(cpu),
            io: Some(10.0),
            gpu,
            processes: 1,
            last,
            received: gpu,
            sent: None,
        };
        let totals = |programs: [(&str, Used); 2]| UsageTotals {
            seconds: 60.0,
            busy: 9.0,
            programs: programs.map(|(name, used)| (name.into(), used)).into(),
        };
        let idle = Used::default();
        let first = totals([("a", used(1.0, None, Some(5))), ("idle", idle)]);
        let second = totals([
            ("a", used(2.0, Some(0.5), None)),
            ("b", used(4.0, None, None)),
        ]);
        database.save_usage(100, &first).unwrap();
        database.save_usage(100, &second).unwrap();
        database.save_usage(101, &second).unwrap();
        let both = database.usage(100, 102).unwrap();
        assert_eq!(
            (both.seconds, both.busy, both.programs.len()),
            (180.0, 27.0, 2)
        );
        let a = both.programs["a"];
        assert_eq!((a.cpu, a.io, a.gpu), (Some(5.0), Some(30.0), Some(1.0)));
        assert_eq!((a.received, a.sent), (Some(1.0), None));
        // Two in one hour. Those of the next can be the same ones.
        assert_eq!((a.processes, a.last), (2, Some(5)));
        // The first after a restart can be the same ones too.
        drop(database);
        let mut database = Database::open(&path).unwrap().0;
        for count in [1, 2] {
            database.save_usage(101, &second).unwrap();
            let again = database.usage(101, 102).unwrap();
            assert_eq!(again.programs["b"].processes, count);
        }
        assert_eq!(database.usage(101, 101).unwrap(), UsageTotals::default());

        database
            .clean(101 * 3_600_000, 0, [0; 3], 101, [0; 2], Kinds::SCANNED)
            .unwrap();
        assert_eq!(database.usage(0, 200).unwrap().busy, 27.0);
        let usage = Kinds {
            usage: true,
            ..Default::default()
        };
        database.clear(usage).unwrap();
        assert_eq!(database.usage(0, 200).unwrap(), UsageTotals::default());

        // Nobody could read the second one, and of the first only once.
        let unknown = Used {
            cpu: None,
            io: None,
            ..used(0.0, None, None)
        };
        for a in [used(1.0, None, None), unknown] {
            let totals = totals([("a", a), ("unknown", unknown)]);
            database.save_usage(100, &totals).unwrap();
        }
        let programs = database.usage(100, 101).unwrap().programs;
        assert_eq!(
            (programs["a"].cpu, programs["a"].io),
            (Some(1.0), Some(10.0))
        );
        assert_eq!(
            (programs["unknown"].cpu, programs["unknown"].io),
            (None, None)
        );
    }

    #[test]
    fn answers_of_addresses_are_added_up_and_forgotten() {
        let (_folder, _path, mut database) = database();
        let one = |minute, target: &str, slowest: Option<f64>| Probes {
            minute,
            target: target.into(),
            replies: u32::from(slowest.is_some()),
            timeouts: u32::from(slowest.is_none()),
            total: slowest.unwrap_or(0.0),
            slowest,
            ..Default::default()
        };
        database
            .save_probes(&[one(1, "a", None), one(1, "b", None)])
            .unwrap();
        database
            .save_probes(&[one(1, "a", Some(9.0)), one(2, "a", Some(3.0))])
            .unwrap();
        database.save_probes(&[one(1, "a", None)]).unwrap();
        let minutes = database.probes(1, 2).unwrap();
        assert_eq!(minutes.len(), 2);
        assert_eq!((minutes[0].replies, minutes[0].timeouts), (1, 2));
        assert_eq!((minutes[0].total, minutes[0].slowest), (9.0, Some(9.0)));
        assert_eq!(minutes[1].slowest, None);
        database
            .clean(3 * 60_000, 0, [2; 3], 0, [0; 2], Kinds::SCANNED)
            .unwrap();
        assert_eq!(database.probes(0, 9).unwrap().len(), 1);
        let trends = Kinds {
            trends: true,
            ..Default::default()
        };
        database.clear(trends).unwrap();
        assert!(database.probes(0, 9).unwrap().is_empty());
    }

    #[test]
    fn programs_of_a_minute_come_from_the_part_that_observed_more() {
        let (_folder, _path, mut database) = database();
        let minute = |minute, seconds, name: &str| Minute {
            minute,
            seconds,
            programs: vec![App::new(name.into(), 2, |key| {
                (key == SortKey::Memory).then_some(4096.0)
            })],
        };
        for one in [
            minute(1, 60.0, "old"),
            minute(5, 20.0, "short"),
            minute(5, 40.0, "long"),
            minute(5, 10.0, "shorter"),
            minute(6, 60.0, "next"),
        ] {
            database.save_minute(&one).unwrap();
        }
        let found = database.busiest(5, 6).unwrap();
        assert_eq!((found.len(), found[0].programs.len()), (1, 1));
        assert_eq!((found[0].minute, found[0].seconds), (5, 40.0));
        let app = &found[0].programs[0];
        assert_eq!((&*app.name, app.processes), ("long", 2));
        assert_eq!(app.value(SortKey::Memory), Some(4096.0));
        assert_eq!(app.value(SortKey::Cpu), None, "not zero");
        assert_eq!(database.busiest(0, 9).unwrap().len(), 3);

        database
            .clean(7 * 60_000, 0, [0, 0, 5], 0, [0; 2], Kinds::SCANNED)
            .unwrap();
        assert_eq!(database.busiest(0, 9).unwrap().len(), 2);
        let minutes = Kinds {
            minutes: true,
            ..Default::default()
        };
        database.clear(minutes).unwrap();
        assert!(database.busiest(0, 9).unwrap().is_empty());
    }

    #[test]
    fn growing_processes_are_found_until_they_end() {
        const MIB: u64 = 1 << 20;
        let (_folder, _path, mut database) = database();
        let key = |pid| ProcessKey {
            pid,
            // Any 64 bits come back.
            started: u64::MAX - 5,
        };
        for hour in 0..20 {
            let grown = 200 + hour * 50;
            let lows = [(1, 700), (2, grown), (3, 2 * grown), (4, grown)];
            // The last one ended before the last hour.
            let lows = lows.into_iter().take(if hour < 19 { 4 } else { 3 });
            let lows: HourlyLows = lows.map(|(pid, low)| (key(pid), low * MIB)).collect();
            database.save_lows(hour as i64, &lows).unwrap();
        }
        let growing = database.growing().unwrap();
        let found: Vec<_> = growing.iter().map(|(key, _)| *key).collect();
        assert_eq!(found, [key(3), key(2)]);
        assert_eq!(growing[0].1.bytes(), 2 * growing[1].1.bytes());

        // An hour that was saved in two parts keeps the lower one.
        let lows = |bytes| [(key(2), bytes)].into();
        database.save_lows(10, &lows(0)).unwrap();
        database.save_lows(10, &lows(900 * MIB)).unwrap();
        assert!(database.growing().unwrap().is_empty());

        let hours = |database: &Database| -> u32 {
            let sql = "SELECT count(*) FROM lows";
            database
                .connection
                .query_row(sql, [], |row| row.get(0))
                .unwrap()
        };
        assert_eq!(hours(&database), 20);
        database
            .clean(19 * 3_600_000, 0, [15 * 60; 3], 0, [0; 2], Kinds::SCANNED)
            .unwrap();
        assert_eq!(hours(&database), 5);
        let usage = Kinds {
            usage: true,
            ..Default::default()
        };
        database.clear(usage).unwrap();
        assert_eq!(hours(&database), 0);
    }

    #[test]
    fn a_file_of_the_first_version_keeps_its_contents() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("history.db");
        let connection = Connection::open(&path).unwrap();
        connection.execute_batch(STEPS[0]).unwrap();
        connection.pragma_update(None, "user_version", 1).unwrap();
        drop(connection);
        // Read before the app upgrades it.
        let old = Database::open_to_read(&path).unwrap();
        assert_eq!(old.usage(0, 9).unwrap(), UsageTotals::default());
        assert!(old.probes(0, 9).unwrap().is_empty());
        assert!(old.growing().unwrap().is_empty());
        assert!(old.busiest(0, 9).unwrap().is_empty());
        old.connection.close().unwrap();

        let connection = Connection::open(&path).unwrap();
        let sql = "INSERT INTO trends VALUES (7, 'cpu', '', 1, 1, 1, 1, 60)";
        connection.execute(sql, []).unwrap();
        drop(connection);
        let (mut database, aside) = Database::open(&path).unwrap();
        assert_eq!((aside, database.trends("cpu", 0).unwrap().len()), (None, 1));
        let totals = UsageTotals {
            seconds: 1.0,
            ..Default::default()
        };
        database.save_usage(1, &totals).unwrap();
        assert!(Database::open_to_read(&path).is_ok());
    }

    #[test]
    fn usage_that_was_never_unknown_survives_the_update() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("history.db");
        let connection = Connection::open(&path).unwrap();
        connection.execute_batch(&STEPS[..5].concat()).unwrap();
        let row = "INSERT INTO usage VALUES (100, 'a', 1.5, 20, NULL, 1, 7, NULL, 3)";
        connection.execute_batch(row).unwrap();
        connection.pragma_update(None, "user_version", 5).unwrap();
        drop(connection);
        let old = Database::open_to_read(&path).unwrap();
        let before = old.usage(100, 101).unwrap();
        drop(old);
        let mut database = Database::open(&path).unwrap().0;
        assert_eq!(database.usage(100, 101).unwrap(), before);
        assert_eq!(before.programs["a"].cpu, Some(1.5));
        let unknown = Used {
            processes: 1,
            ..Default::default()
        };
        let totals = UsageTotals {
            programs: [("b".into(), unknown)].into(),
            ..Default::default()
        };
        database.save_usage(100, &totals).unwrap();
        assert_eq!(database.usage(100, 101).unwrap().programs["b"].cpu, None);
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

    #[test]
    fn only_the_newest_peaks_stay_and_the_nearest_is_found() {
        let (_folder, _, database) = database();
        let most = i64::from(MAX_SPIKES);
        for at in 0..most + 5 {
            let at = at * 60_000;
            let data = at.to_string();
            let times = [at - 20_000, at + 15_000, at];
            database.save_spike(times, data.as_bytes()).unwrap();
        }
        let now = (most + 5) * 60_000;
        database
            .clean(now, 0, [0; 3], 0, [0; 2], Kinds::SCANNED)
            .unwrap();
        let left = database.spikes(0, i64::MAX).unwrap();
        assert_eq!((left.len(), left[0]), (MAX_SPIKES as usize, 5 * 60_000));
        let found = |at: i64| database.spike(at).unwrap();
        assert_eq!(found(600_000 + 24_000), Some(b"600000".to_vec()));
        assert_eq!(found(600_000 + 40_000), Some(b"660000".to_vec()));
        assert_eq!(found(600_000 + 28_000), None, "between two");
        let sooner = [0, now - 60_000];
        database
            .clean(now, 0, [0; 3], 0, sooner, Kinds::SCANNED)
            .unwrap();
        assert_eq!(database.spikes(0, i64::MAX).unwrap().len(), 1);
    }
}
