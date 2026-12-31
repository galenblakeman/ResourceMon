//! The thread that owns the database. The window hands work over and never waits for the disk.

use std::{
    fs::{self, File, TryLockError},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, Receiver, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime},
};

use resourcemon_core::{
    Growth, HourlyLows, Minute, Probes, ProcessKey, SystemSample, TREND_DAYS, Trend, UsageTotals,
    milliseconds,
};

use crate::{
    Header, Recording,
    database::{Bounds, Database, Kinds, Logged, MAX_SPIKES},
    merge,
    recording::Names,
};

/// How long one-minute trends are kept.
pub const KEPT_DAYS: u32 = TREND_DAYS[TREND_DAYS.len() - 1];
/// How long it is kept what programs used.
pub const USAGE_DAYS: u32 = resourcemon_core::USAGE_DAYS[resourcemon_core::USAGE_DAYS.len() - 1];
/// How long the longest histories are kept, in days.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kept {
    pub trends: u32,
    pub usage: u32,
    /// Events of the log.
    pub events: u32,
    /// The seconds around peaks.
    pub spikes: u32,
    /// The programs of each minute.
    pub minutes: u32,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            trends: KEPT_DAYS,
            usage: USAGE_DAYS,
            events: USAGE_DAYS,
            spikes: KEPT_DAYS,
            minutes: KEPT_DAYS,
        }
    }
}

impl Kept {
    /// About how large the files become, in bytes. Zero days stand for nothing of a kind.
    // shortcut: measured on one PC with four drives and some 500 processes. Work it out from the saved rows if it is far off elsewhere.
    pub fn usual_size(self) -> u64 {
        // In tenths of a MiB: the last hour in detail and the log of the database, then each day.
        let usage = if self.usage == 0 {
            0
        } else {
            24 + self.usage * 26 / 10
        };
        // Twenty peaks a day of 36 KiB each, and no more than the thousand that are kept.
        let tenths = 70 + self.trends * 33 + usage + self.spikes * 7 + self.minutes * 24;
        u64::from(tenths.div_ceil(10)) << 20
    }
}

/// How large the saved history in a folder is, in bytes. `None` if there is none.
pub fn size(folder: &Path) -> Option<u64> {
    let length = |name: &str| Some(fs::metadata(folder.join(name)).ok()?.len());
    let log = length(&format!("{FILE}-wal")).unwrap_or_default();
    Some(length(FILE)? + log)
}

/// How long samples are kept, which is the longest history that can be chosen.
const KEPT_SAMPLES: Duration = Duration::from_secs(3_600);
/// Work that may wait. There is a little each minute, and an export asks for all measures at once, so more means that the
/// disk does not answer.
const QUEUE: usize = 64;
/// The name of the database in its folder.
pub const FILE: &str = "history.db";
const ELSEWHERE: &str = "another ResourceMon that is running saves it";
/// How long a run keeps history from the future. The clock can be wrong until the network corrects it.
const SETTLING: Duration = Duration::from_secs(3_600);

/// A peak whose seconds are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peak {
    pub time: SystemTime,
    /// Why they were kept.
    pub reason: String,
}

/// The app and the background service both notice a peak while both run. Within so many milliseconds it is the same one.
const SAME_PEAK: u64 = 20_000;

/// Processes whose memory kept growing, the largest growth first.
pub type Growing = Vec<(ProcessKey, Growth)>;

enum Work {
    Record(Box<Header>, Vec<SystemSample>),
    Trends(Vec<(&'static str, Trend)>),
    Usage(i64, UsageTotals),
    Probes(Vec<Probes>),
    Lows(i64, HourlyLows),
    Minute(Minute),
    ReadMinute(i64, SyncSender<Option<Minute>>),
    Events(Vec<Logged>),
    ReadEvents(i64, SyncSender<Vec<Logged>>),
    Restore {
        since: SystemTime,
        started: SystemTime,
        reply: SyncSender<Recording>,
    },
    ReadTrends {
        measure: &'static str,
        from: i64,
        reply: SyncSender<Vec<Trend>>,
    },
    ReadProbes(i64, SyncSender<Vec<Probes>>),
    ReadGrowing(SyncSender<Growing>),
    Spike(Box<Header>, Vec<SystemSample>),
    ReadSpike(i64, SyncSender<Option<Recording>>),
    ReadPeaks(SyncSender<Vec<Peak>>),
    Clear(Kinds),
    Keep(Kept),
}

#[derive(Default)]
struct Problems {
    /// Stays, because history was lost or is not saved in this run.
    opening: Option<String>,
    /// Goes away once work succeeds again.
    working: Option<String>,
    /// Another ResourceMon saves history, so none is lost.
    elsewhere: bool,
}

type Shared = Arc<Mutex<Problems>>;

/// The folder in which the background service of this computer keeps its history. It may not exist.
pub fn background() -> Option<PathBuf> {
    let programs = std::env::var_os("ProgramFiles").filter(|_| cfg!(windows))?;
    Some(Path::new(&programs).join("ResourceMon Background/history"))
}

/// Saves readings in the background, and reads them back.
pub struct Storage {
    sender: Option<SyncSender<Work>>,
    thread: Option<JoinHandle<()>>,
    problems: Shared,
}

impl Storage {
    /// Keeps its files in `folder`, and also reads what is saved in the folder `beside`. `wake` is called after each
    /// piece of work that was asked for.
    pub fn open(folder: &Path, beside: Option<PathBuf>, wake: impl Fn() + Send + 'static) -> Self {
        let (sender, work) = mpsc::sync_channel(QUEUE);
        let problems = Shared::default();
        let (folder, shared) = (folder.to_owned(), problems.clone());
        let thread = thread::Builder::new()
            .name("storage".into())
            .spawn(move || run(&folder, beside.as_deref(), &work, &shared, &wake));
        if let Err(error) = &thread {
            let problem = format!("History is not saved: {error}");
            set(&problems, |problems| problems.opening = Some(problem));
        }
        Self {
            sender: Some(sender),
            thread: thread.ok(),
            problems,
        }
    }

    /// What the user should know at once, because history is lost.
    pub fn problem(&self) -> Option<String> {
        self.text(false)
    }

    /// Also what is only worth knowing when looking for history.
    pub fn notice(&self) -> Option<String> {
        self.text(true)
    }

    fn text(&self, all: bool) -> Option<String> {
        let problems = self.problems.lock().unwrap_or_else(PoisonError::into_inner);
        let opening = problems.opening.clone();
        let opening = opening.filter(|_| all || !problems.elsewhere);
        problems.working.clone().or(opening)
    }

    /// Keeps samples for the next start. Those older than an hour are deleted.
    pub fn record(&self, header: Header, samples: Vec<SystemSample>) {
        self.send(Work::Record(Box::new(header), samples));
    }

    /// Changes how long trends and usage are kept, which is the longest time at first. If that is shorter than before, what
    /// is older is deleted at once.
    pub fn keep(&self, kept: Kept) {
        self.send(Work::Keep(kept));
    }

    /// Adds finished minutes. Those older than [`Kept::trends`] are deleted.
    pub fn save_trends(&self, trends: Vec<(&'static str, Trend)>) {
        if !trends.is_empty() {
            self.send(Work::Trends(trends));
        }
    }

    /// Adds what programs used within an hour, counted since 1970. Older than [`Kept::usage`] is deleted.
    pub fn save_usage(&self, hour: i64, totals: UsageTotals) {
        if !totals.programs.is_empty() {
            self.send(Work::Usage(hour, totals));
        }
    }

    /// Adds finished minutes of addresses. Those older than [`KEPT_DAYS`] are deleted.
    pub fn save_probes(&self, minutes: Vec<Probes>) {
        if !minutes.is_empty() {
            self.send(Work::Probes(minutes));
        }
    }

    /// The samples taken after `since` by earlier runs, and by the background service in between. Their elapsed seconds
    /// count from `started`, so they are negative.
    pub fn restore(&self, since: SystemTime, started: SystemTime) -> Receiver<Recording> {
        let (reply, receiver) = mpsc::sync_channel(1);
        self.send(Work::Restore {
            since,
            started,
            reply,
        });
        receiver
    }

    /// The minutes of one measure from minute `from` on. The answer never comes if they cannot be read.
    pub fn trends(&self, measure: &'static str, from: i64) -> Receiver<Vec<Trend>> {
        let (reply, receiver) = mpsc::sync_channel(1);
        self.send(Work::ReadTrends {
            measure,
            from,
            reply,
        });
        receiver
    }

    /// What addresses answered from minute `from` on, as [`Storage::trends`].
    pub fn probes(&self, from: i64) -> Receiver<Vec<Probes>> {
        let (reply, receiver) = mpsc::sync_channel(1);
        self.send(Work::ReadProbes(from, reply));
        receiver
    }

    /// Adds the least memory of the processes that run, within an hour counted since 1970. Other processes are
    /// forgotten, and so are hours older than [`KEPT_DAYS`].
    pub fn save_lows(&self, hour: i64, lows: HourlyLows) {
        self.send(Work::Lows(hour, lows));
    }

    /// Processes whose memory kept growing, as [`Storage::trends`]. Some may have ended since.
    pub fn growing(&self) -> Receiver<Growing> {
        let (reply, receiver) = mpsc::sync_channel(1);
        self.send(Work::ReadGrowing(reply));
        receiver
    }

    /// Keeps the busiest programs of a finished minute. Older than [`Kept::minutes`] is deleted.
    pub fn save_minute(&self, minute: Minute) {
        self.send(Work::Minute(minute));
    }

    /// The busiest programs of a minute, if they were kept, as [`Storage::trends`].
    pub fn minute(&self, minute: i64) -> Receiver<Option<Minute>> {
        let (reply, receiver) = mpsc::sync_channel(1);
        self.send(Work::ReadMinute(minute, reply));
        receiver
    }

    /// Adds events of the log. Those older than [`Kept::events`] are deleted, and so are the oldest of too many.
    pub fn save_events(&self, events: Vec<Logged>) {
        if !events.is_empty() {
            self.send(Work::Events(events));
        }
    }

    /// The events of the log since a time, as [`Storage::trends`].
    pub fn events(&self, since: SystemTime) -> Receiver<Vec<Logged>> {
        let (reply, receiver) = mpsc::sync_channel(1);
        self.send(Work::ReadEvents(milliseconds(since), reply));
        receiver
    }

    /// Keeps the samples around a peak, which is the moment of the header. Older than [`Kept::spikes`] is deleted, and so
    /// are the oldest of too many.
    pub fn save_spike(&self, header: Header, samples: Vec<SystemSample>) {
        self.send(Work::Spike(Box::new(header), samples));
    }

    /// The samples around the peak at a time, if they were kept, as [`Storage::trends`].
    pub fn spike(&self, at: SystemTime) -> Receiver<Option<Recording>> {
        let (reply, receiver) = mpsc::sync_channel(1);
        self.send(Work::ReadSpike(milliseconds(at), reply));
        receiver
    }

    /// The peaks whose seconds are kept, newest first, as [`Storage::trends`].
    pub fn peaks(&self) -> Receiver<Vec<Peak>> {
        let (reply, receiver) = mpsc::sync_channel(1);
        self.send(Work::ReadPeaks(reply));
        receiver
    }

    /// Deletes everything of a kind.
    pub fn clear(&self, kinds: Kinds) {
        self.send(Work::Clear(kinds));
    }

    fn send(&self, work: Work) {
        let Some(sender) = &self.sender else { return };
        if let Err(mpsc::TrySendError::Full(work)) = sender.try_send(work) {
            let problem = match work {
                Work::Clear(_) => "Nothing was deleted, because the disk did not answer in time.",
                _ => "Some history was not saved, because the disk did not answer in time.",
            };
            set(&self.problems, |problems| {
                problems.working = Some(problem.into());
            });
        }
    }
}

/// Reads saved history while the app may be writing it.
pub struct Reader {
    own: Option<Database>,
    beside: Option<Database>,
}

impl Reader {
    /// `None` if nothing was ever saved, neither in this folder nor in the one `beside`.
    pub fn open(folder: &Path, beside: Option<&Path>) -> Result<Option<Self>, String> {
        let path = folder.join(FILE);
        let own = path.exists().then(|| Self::open_file(&path)).transpose()?;
        let own = own.and_then(|reader| reader.own);
        let beside = merge::beside(beside);
        Ok((own.is_some() || beside.is_some()).then_some(Self { own, beside }))
    }

    /// Only this database, wherever it is.
    pub fn open_file(path: &Path) -> Result<Self, String> {
        let own = Database::open_to_read(path);
        let own = own.map_err(|error| format!("History could not be read: {error}."))?;
        Ok(Self {
            own: Some(own),
            beside: None,
        })
    }

    fn both(&self) -> [Option<&Database>; 2] {
        [self.own.as_ref(), self.beside.as_ref()]
    }

    /// As [`Storage::restore`].
    pub fn restore(&self, since: SystemTime, started: SystemTime) -> Result<Recording, String> {
        restore(self.both(), since, started).map_err(|error| error.to_string())
    }

    /// As [`Storage::trends`].
    pub fn trends(&self, measure: &str, from: i64) -> Result<Vec<Trend>, String> {
        merge::trends(self.both(), measure, from).map_err(|error| error.to_string())
    }

    /// As [`Reader::trends`], but with every device that was observed in a minute, not only the one observed longest.
    pub fn trends_of_all(&self, measure: &str, from: i64) -> Result<Vec<Trend>, String> {
        merge::trends_of_all(self.both(), measure, from).map_err(|error| error.to_string())
    }

    /// What programs used from one hour until another, counted since 1970. The last one is not included.
    pub fn usage(&self, from: i64, to: i64) -> Result<UsageTotals, String> {
        merge::usage(self.both(), from, to).map_err(|error| error.to_string())
    }

    /// The busiest programs of each minute from one until another, counted since 1970. The last one is not included.
    pub fn minutes(&self, from: i64, to: i64) -> Result<Vec<Minute>, String> {
        merge::minutes(self.both(), from, to).map_err(|error| error.to_string())
    }

    /// What addresses answered from one minute until another. The last one is not included. Only the app asks them.
    pub fn probes(&self, from: i64, to: i64) -> Result<Vec<Probes>, String> {
        let Some(own) = &self.own else {
            return Ok(Vec::new());
        };
        own.probes(from, to).map_err(|error| error.to_string())
    }

    /// As [`Storage::spike`].
    pub fn spike(&self, at: SystemTime) -> Result<Option<Recording>, String> {
        spike(self.both(), milliseconds(at))
    }

    /// As [`Storage::peaks`].
    pub fn peaks(&self) -> Result<Vec<Peak>, String> {
        peaks(self.both())
    }

    /// When there were peaks that are kept, from one time until another, in milliseconds since 1970.
    pub fn spikes(&self, from: i64, to: i64) -> Result<Vec<i64>, String> {
        let found = from_both(self.both(), |database| {
            database.spikes(from, to).map_err(|error| error.to_string())
        })?;
        Ok(without_twins(found, |at| *at))
    }

    /// As [`Storage::growing`].
    pub fn growing(&self) -> Result<Growing, String> {
        merge::growing(self.both()).map_err(|error| error.to_string())
    }

    /// What the app itself saved.
    pub fn bounds(&self) -> Result<Bounds, String> {
        let bounds = self.own.as_ref().map(Database::bounds).transpose();
        let bounds = bounds.map_err(|error| error.to_string())?;
        Ok(bounds.unwrap_or_default())
    }

    /// What the background service saved, if it did. It is only an addition, so a failure is not one of the app.
    pub fn background(&self) -> Option<Bounds> {
        let bounds = self.beside.as_ref()?.bounds();
        bounds
            .inspect_err(|error| tracing::warn!("background history: {error}"))
            .ok()
    }
}

impl Drop for Storage {
    /// Finishes the waiting work.
    fn drop(&mut self) {
        self.sender = None;
        if let Some(thread) = self.thread.take() {
            // It only fails if the thread panicked, and then nothing is left to finish.
            let _ = thread.join();
        }
    }
}

fn set(problems: &Shared, change: impl FnOnce(&mut Problems)) {
    change(&mut problems.lock().unwrap_or_else(PoisonError::into_inner));
}

fn run(
    folder: &Path,
    beside: Option<&Path>,
    work: &Receiver<Work>,
    problems: &Shared,
    wake: &dyn Fn(),
) {
    let started = Instant::now();
    let mut opened = start(folder, problems);
    let mut kept = Kept::default();
    wake();
    while let Ok(work) = work.recv() {
        if let Work::Keep(now) = work {
            let before = std::mem::replace(&mut kept, now);
            // Nothing is too old then.
            if now.trends >= before.trends
                && now.usage >= before.usage
                && now.events >= before.events
                && now.spikes >= before.spikes
                && now.minutes >= before.minutes
            {
                wake();
                continue;
            }
        }
        // By now the other ResourceMon may have closed, or the folder may be back.
        if opened.is_none() {
            opened = start(folder, problems);
        }
        // Without a database, dropping the work also ends the wait for its reply.
        let Some((database, _)) = &mut opened else {
            if matches!(work, Work::Clear(_)) {
                set(problems, |problems| {
                    let why = problems.opening.as_deref().unwrap_or_default();
                    problems.working = Some(format!("Nothing was deleted. {why}"));
                });
            }
            wake();
            continue;
        };
        let result = perform(database, beside, work, started.elapsed() > SETTLING, kept);
        if let Err(error) = &result {
            tracing::warn!("history: {error}");
        }
        let problem = result.err();
        set(problems, |problems| {
            problems.working =
                problem.map(|error| format!("History could not be saved or read: {error}."));
        });
        wake();
    }
}

/// Opens the database, and notes what the user should know about that.
fn start(folder: &Path, problems: &Shared) -> Option<(Database, File)> {
    let (opened, problem, elsewhere) = match open(folder) {
        Ok((opened, aside)) => {
            let problem = aside.map(|aside| {
                format!(
                    "Saved history was damaged. A new one was started, and the old file is now {aside}."
                )
            });
            (Some(opened), problem, false)
        }
        Err(error) => {
            let problem = format!("History is not saved: {error}.");
            (None, Some(problem), error == ELSEWHERE)
        }
    };
    set(problems, |problems| {
        // It is tried again and again.
        if let Some(problem) = problem.as_ref().filter(|_| problems.opening != problem) {
            tracing::warn!("{problem}");
        }
        problems.opening = problem;
        problems.elsewhere = elsewhere;
    });
    opened
}

/// The database, and the lock that keeps a second ResourceMon from adding the same minutes again.
fn open(folder: &Path) -> Result<((Database, File), Option<String>), String> {
    let text = |error: std::io::Error| error.to_string();
    fs::create_dir_all(folder).map_err(text)?;
    let lock = File::create(folder.join("history.lock")).map_err(text)?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            return Err(ELSEWHERE.into());
        }
        // Some network folders have no locks. History matters more there.
        Err(TryLockError::Error(error)) => tracing::warn!("no lock for history: {error}"),
    }
    let (database, aside) = Database::open(&folder.join(FILE))?;
    let aside = aside.map(|path| path.display().to_string());
    Ok(((database, lock), aside))
}

/// `settled` is whether the clock can be trusted to tell what is old or from the future.
fn perform(
    database: &mut Database,
    beside: Option<&Path>,
    work: Work,
    settled: bool,
    kept: Kept,
) -> Result<(), String> {
    let text = |error: rusqlite::Error| error.to_string();
    // Those that are read from end to end only when they grew, and all of them once an hour, which is when lows are saved.
    let all = matches!(work, Work::Lows(..) | Work::Keep(_));
    let scanned = Kinds {
        usage: all,
        events: all || matches!(work, Work::Events(_)),
        spikes: all || matches!(work, Work::Spike(..)),
        ..Default::default()
    };
    // Cleans after a failed save too, and then everything. A full database would otherwise stay full.
    let clean = |saved: rusqlite::Result<()>, database: &Database| {
        let scanned = if saved.is_ok() {
            scanned
        } else {
            Kinds::SCANNED
        };
        saved.and(clean(database, settled, kept, scanned))
    };
    match work {
        Work::Record(header, samples) => {
            let Some(last) = samples.iter().filter_map(|sample| sample.time).max() else {
                return Ok(());
            };
            let mut data = Vec::new();
            header
                .write(&mut data, &samples)
                .map_err(|error| error.to_string())?;
            clean(database.save_recording(milliseconds(last), &data), database).map_err(text)
        }
        Work::Trends(trends) => clean(database.save_trends(&trends), database).map_err(text),
        Work::Restore {
            since,
            started,
            reply,
        } => {
            let service = merge::beside(beside);
            let both = [Some(&*database), service.as_ref()];
            let restored = restore(both, since, started).map_err(text)?;
            // Fails only when nobody waits any more.
            let _ = reply.try_send(restored);
            Ok(())
        }
        Work::ReadTrends {
            measure,
            from,
            reply,
        } => {
            let service = merge::beside(beside);
            let both = [Some(&*database), service.as_ref()];
            let _ = reply.try_send(merge::trends(both, measure, from).map_err(text)?);
            Ok(())
        }
        Work::Probes(minutes) => clean(database.save_probes(&minutes), database).map_err(text),
        Work::ReadProbes(from, reply) => {
            let _ = reply.try_send(database.probes(from, i64::MAX).map_err(text)?);
            Ok(())
        }
        Work::Usage(hour, totals) => {
            clean(database.save_usage(hour, &totals), database).map_err(text)
        }
        Work::Lows(hour, lows) => clean(database.save_lows(hour, &lows), database).map_err(text),
        Work::Minute(minute) => clean(database.save_minute(&minute), database).map_err(text),
        Work::ReadMinute(minute, reply) => {
            let service = merge::beside(beside);
            let both = [Some(&*database), service.as_ref()];
            let found = merge::minutes(both, minute, minute + 1).map_err(text)?;
            let _ = reply.try_send(found.into_iter().next());
            Ok(())
        }
        Work::Events(events) => clean(database.save_events(&events), database).map_err(text),
        Work::ReadEvents(since, reply) => {
            let _ = reply.try_send(database.events(since).map_err(text)?);
            Ok(())
        }
        Work::ReadGrowing(reply) => {
            let service = merge::beside(beside);
            let both = [Some(&*database), service.as_ref()];
            let _ = reply.try_send(merge::growing(both).map_err(text)?);
            Ok(())
        }
        Work::Spike(header, samples) => {
            let Some(times) = spike_times(header.moment, &samples) else {
                return Ok(());
            };
            let mut data = Vec::new();
            header
                .write(&mut data, &samples)
                .map_err(|error| error.to_string())?;
            clean(database.save_spike(times, &data), database).map_err(text)
        }
        Work::ReadSpike(at, reply) => {
            let service = merge::beside(beside);
            let _ = reply.try_send(spike([Some(&*database), service.as_ref()], at)?);
            Ok(())
        }
        Work::ReadPeaks(reply) => {
            let service = merge::beside(beside);
            let _ = reply.try_send(peaks([Some(&*database), service.as_ref()])?);
            Ok(())
        }
        Work::Clear(kinds) => database.clear(kinds).map_err(text),
        Work::Keep(_) => clean(Ok(()), database)
            .and_then(|()| database.shrink())
            .map_err(text),
    }
}

/// Deletes what is older than what is kept, and what a wrong clock put into the future.
fn clean(database: &Database, settled: bool, kept: Kept, scanned: Kinds) -> rusqlite::Result<()> {
    let now = milliseconds(SystemTime::now());
    let future = if settled { now } else { i64::MAX / 2 };
    let oldest = now - KEPT_SAMPLES.as_millis() as i64;
    let today = now / 60_000;
    // Until then, only what was old already when the last run ended.
    let today = database
        .newest
        .filter(|_| !settled)
        .map_or(today, |newest| newest.min(today));
    let minutes = |days| today - i64::from(days) * 24 * 60;
    let hours = today / 60 - i64::from(kept.usage) * 24;
    let others = minutes(KEPT_DAYS);
    let [events, spikes] = [kept.events, kept.spikes].map(|days| minutes(days) * 60_000);
    database.clean(
        future,
        oldest,
        [minutes(kept.trends), others, minutes(kept.minutes)],
        hours,
        [events, spikes],
        scanned,
    )
}

/// The first and the last sample, and the one closest to the moment, by the clock.
fn spike_times(moment: Option<f64>, samples: &[SystemSample]) -> Option<[i64; 3]> {
    let moment = moment?;
    let time = |sample: &SystemSample| sample.time.map(milliseconds);
    let away = |sample: &&SystemSample| (sample.elapsed - moment).abs();
    let closest = samples.iter().min_by(|a, b| away(a).total_cmp(&away(b)))?;
    Some([
        time(samples.first()?)?,
        time(samples.last()?)?,
        time(closest)?,
    ])
}

/// What the app has, and then what the background service has. That is only an addition, so a failure there is none.
fn from_both<T: Default>(
    [own, service]: [Option<&Database>; 2],
    read: impl Fn(&Database) -> Result<T, String>,
) -> Result<[T; 2], String> {
    let own = own.map(&read).transpose()?.unwrap_or_default();
    let service = service.map(read).transpose();
    let service = service.inspect_err(|error| tracing::warn!("background history: {error}"));
    Ok([own, service.ok().flatten().unwrap_or_default()])
}

/// The peaks of both in order of their times, without those of the service that the app has too.
fn without_twins<T>([mut own, service]: [Vec<T>; 2], time: impl Fn(&T) -> i64) -> Vec<T> {
    let known: Vec<i64> = own.iter().map(&time).collect();
    let is_new = |one: &T| {
        let mut known = known.iter();
        known.all(|known| known.abs_diff(time(one)) > SAME_PEAK)
    };
    own.extend(service.into_iter().filter(is_new));
    own.sort_by_key(time);
    own
}

fn spike(both: [Option<&Database>; 2], at: i64) -> Result<Option<Recording>, String> {
    let [own, service] = from_both(both, |database| {
        let data = database.spike(at).map_err(|error| error.to_string())?;
        let read = |data: Vec<u8>| Recording::read(&*data).map_err(|error| error.to_string());
        data.map(read).transpose()
    })?;
    Ok(own.or(service))
}

fn peaks(both: [Option<&Database>; 2]) -> Result<Vec<Peak>, String> {
    let found = from_both(both, |database| {
        let mut peaks = Vec::new();
        let read = database.newest_spikes(MAX_SPIKES as usize, |moment, data| {
            let time = u64::try_from(moment).map(Duration::from_millis);
            let time = time.map(|since| SystemTime::UNIX_EPOCH + since);
            match (time, Header::read(data)) {
                (Ok(time), Ok(header)) => peaks.push(Peak {
                    time,
                    reason: header.reason,
                }),
                (_, header) => tracing::warn!("a peak is left out: {:?}", header.err()),
            }
        });
        read.map_err(|error| error.to_string())?;
        Ok(peaks)
    })?;
    let mut peaks = without_twins(found, |peak| milliseconds(peak.time));
    peaks.reverse();
    Ok(peaks)
}

fn restore(
    [own, service]: [Option<&Database>; 2],
    since: SystemTime,
    started: SystemTime,
) -> rusqlite::Result<Recording> {
    let read = |database| recording(database, since, started);
    let own = own.map(read).transpose()?.unwrap_or_default();
    Ok(match service.map(read) {
        Some(Ok(service)) => merge::samples(own, service),
        // It is only an addition.
        Some(Err(error)) => {
            tracing::warn!("background history: {error}");
            own
        }
        None => own,
    })
}

fn recording(
    database: &Database,
    since: SystemTime,
    started: SystemTime,
) -> rusqlite::Result<Recording> {
    let mut whole = Recording::default();
    let mut names = Names::default();
    database.recordings(milliseconds(since), |data| {
        let part = match Recording::read(data) {
            Ok(part) => part,
            Err(error) => {
                tracing::warn!("a part of the history is left out: {error}");
                return;
            }
        };
        let interval = whole.header.interval_ms.max(part.header.interval_ms);
        whole.header = part.header;
        whole.header.interval_ms = interval;
        for mut sample in part.samples {
            // Only the clock orders the samples of different runs. Without it, or after it was set back, there is no
            // telling where they belong.
            let Some(time) = sample.time.filter(|time| *time >= since) else {
                continue;
            };
            let Ok(before) = started.duration_since(time) else {
                continue;
            };
            sample.elapsed = -before.as_secs_f64();
            let last = whole.samples.last().map(|last| last.elapsed);
            if last.is_none_or(|last| sample.elapsed > last) {
                names.share(&mut sample);
                whole.samples.push(sample);
            }
        }
    })?;
    Ok(whole)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOON: Duration = Duration::from_secs(20);

    fn sample(elapsed: f64, time: SystemTime) -> SystemSample {
        SystemSample {
            elapsed,
            time: Some(time),
            ..Default::default()
        }
    }

    fn header() -> Header {
        Header {
            interval_ms: 1_000,
            ..Default::default()
        }
    }

    fn trend(minute: i64) -> Trend {
        Trend {
            minute,
            device: "".into(),
            average: 1.0,
            least: 1.0,
            most: 1.0,
            peak: 0,
            seconds: 1.0,
        }
    }

    #[test]
    fn samples_come_back_after_a_restart_in_order() {
        let folder = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        let ago = |seconds: u64| now - Duration::from_secs(seconds);
        let storage = Storage::open(folder.path(), None, || {});
        storage.record(header(), vec![sample(1.0, ago(90)), sample(2.0, ago(89))]);
        // Closing finishes the work.
        drop(storage);
        let storage = Storage::open(folder.path(), None, || {});
        // The clock was set back between these two.
        storage.record(header(), vec![sample(0.0, ago(60)), sample(1.0, ago(95))]);
        let restored = storage.restore(ago(300), now).recv_timeout(SOON).unwrap();
        let times: Vec<f64> = restored.samples.iter().map(|s| s.elapsed.round()).collect();
        assert_eq!(times, [-90.0, -89.0, -60.0]);
        assert_eq!(restored.header.interval_ms, 1_000);
        let recent = storage.restore(ago(70), now).recv_timeout(SOON).unwrap();
        assert_eq!(recent.samples.len(), 1);
        storage.clear(Kinds {
            recordings: true,
            ..Default::default()
        });
        let none = storage.restore(ago(300), now).recv_timeout(SOON).unwrap();
        assert!(none.samples.is_empty());
        assert_eq!(storage.problem(), None);
    }

    #[test]
    fn a_peak_has_the_time_of_the_sample_closest_to_it() {
        let time = |second| SystemTime::UNIX_EPOCH + Duration::from_secs(second);
        let samples = [1.0, 2.0, 3.0].map(|at| sample(at, time(at as u64)));
        assert_eq!(
            spike_times(Some(2.2), &samples),
            Some([1_000, 3_000, 2_000])
        );
        assert_eq!(spike_times(None, &samples), None);
        assert_eq!(spike_times(Some(2.2), &[]), None);
        let mut unknown = samples;
        unknown[1].time = None;
        assert_eq!(spike_times(Some(2.2), &unknown), None);
    }

    #[test]
    fn peaks_of_the_service_come_too_but_not_twice() {
        let [own, service] = [(); 2].map(|()| tempfile::tempdir().unwrap());
        let now = SystemTime::now();
        let at = |ago: u64| now - Duration::from_secs(ago);
        for (folder, peaks) in [
            (&own, vec![(600, "both")]),
            (&service, vec![(602, "both"), (300, "closed")]),
        ] {
            let storage = Storage::open(folder.path(), None, || {});
            for (ago, reason) in peaks {
                let header = Header {
                    moment: Some(1.0),
                    reason: reason.into(),
                    ..Default::default()
                };
                storage.save_spike(header, vec![sample(1.0, at(ago))]);
            }
        }
        let beside = service.path().to_owned();
        let reader = Reader::open(own.path(), Some(&beside)).unwrap().unwrap();
        let storage = Storage::open(own.path(), Some(beside), || {});
        for peaks in [
            reader.peaks().unwrap(),
            storage.peaks().recv_timeout(SOON).unwrap(),
        ] {
            let reasons: Vec<_> = peaks.iter().map(|peak| &*peak.reason).collect();
            assert_eq!(reasons, ["closed", "both"], "newest first");
        }
        let all = (milliseconds(at(900)), milliseconds(now));
        assert_eq!(reader.spikes(all.0, all.1).unwrap().len(), 2);
        assert!(reader.spike(at(300)).unwrap().is_some());
        let found = storage.spike(at(300)).recv_timeout(SOON).unwrap();
        assert_eq!(found.unwrap().header.reason, "closed");
    }

    #[test]
    fn what_the_service_read_while_the_app_was_closed_comes_too() {
        let (app, service) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let now = SystemTime::now();
        let ago = |seconds: u64| now - Duration::from_secs(seconds);
        let background = Storage::open(service.path(), None, || {});
        background.record(header(), vec![sample(1.0, ago(50)), sample(2.0, ago(30))]);
        drop(background);
        let beside = Some(service.path().to_owned());
        let storage = Storage::open(app.path(), beside.clone(), || {});
        let alone = storage.restore(ago(300), now).recv_timeout(SOON).unwrap();
        assert_eq!(alone.samples.len(), 2);
        storage.record(header(), vec![sample(1.0, ago(30))]);
        let both = storage.restore(ago(300), now).recv_timeout(SOON).unwrap();
        assert_eq!(both.samples.len(), 2);
        let reader = Reader::open(app.path(), beside.as_deref())
            .unwrap()
            .unwrap();
        assert_eq!(reader.restore(ago(300), now).unwrap().samples.len(), 2);
    }

    #[test]
    fn old_samples_and_trends_are_deleted() {
        let folder = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        let hours = |hours: u64| now - Duration::from_secs(hours * 3_600);
        let storage = Storage::open(folder.path(), None, || {});
        storage.record(header(), vec![sample(1.0, hours(2))]);
        let minute = milliseconds(now) / 60_000;
        let trend = |minute| ("cpu", trend(minute));
        storage.save_trends(vec![trend(minute), trend(minute - 8 * 24 * 60)]);
        let restored = storage.restore(hours(9), now).recv_timeout(SOON).unwrap();
        assert!(restored.samples.is_empty());
        let trends = storage.trends("cpu", 0).recv_timeout(SOON).unwrap();
        assert_eq!(trends.len(), 1);
    }

    #[test]
    fn a_shorter_time_deletes_what_is_older_at_once_and_gives_the_room_back() {
        let folder = tempfile::tempdir().unwrap();
        let storage = Storage::open(folder.path(), None, || {});
        let minute = milliseconds(SystemTime::now()) / 60_000;
        let old = minute - 2 * 24 * 60;
        let mut all: Vec<_> = (0..4_000).map(|back| ("cpu", trend(old - back))).collect();
        all.push(("cpu", trend(minute)));
        storage.save_trends(all);
        let count = || {
            let trends = storage.trends("cpu", 0).recv_timeout(SOON).unwrap();
            trends.len()
        };
        storage.keep(Kept::default());
        assert_eq!(count(), 4_001);
        let before = size(folder.path()).unwrap();
        let kept = Kept {
            trends: 1,
            ..Kept::default()
        };
        storage.keep(kept);
        assert_eq!(count(), 1);
        assert!(size(folder.path()).unwrap() < before / 2);
        // It counts for what follows too, and a longer time does not bring anything back.
        storage.save_trends(vec![("cpu", trend(old))]);
        assert_eq!(count(), 1);
        storage.keep(Kept::default());
        storage.save_trends(vec![("cpu", trend(old))]);
        assert_eq!(count(), 2);
        assert_eq!(size(&folder.path().join("nothing")), None);
        assert!(kept.usual_size() < Kept::default().usual_size());
    }

    #[test]
    fn events_are_kept_for_their_days_and_not_too_many() {
        let folder = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        let event = |days: u64, text: &str| Logged {
            time: milliseconds(now - Duration::from_secs(days * 86_400)),
            sign: "up".into(),
            tone: "cpu".into(),
            text: text.into(),
            file: Some("a.rmincident".into()),
        };
        let storage = Storage::open(folder.path(), None, || {});
        storage.save_events(vec![event(40, "old"), event(10, "a"), event(1, "b")]);
        drop(storage);
        let storage = Storage::open(folder.path(), None, || {});
        let read = || {
            let events = storage.events(SystemTime::UNIX_EPOCH);
            events.recv_timeout(SOON).unwrap()
        };
        // A new clock is not trusted yet, but the newest one of before is.
        storage.save_events(vec![event(0, "c")]);
        assert_eq!(read(), [event(10, "a"), event(1, "b"), event(0, "c")]);
        storage.keep(Kept {
            events: 7,
            ..Default::default()
        });
        assert_eq!(read(), [event(1, "b"), event(0, "c")]);
        storage.save_events(vec![event(0, "many"); crate::MAX_LOGGED]);
        let left = read();
        assert_eq!(left.len(), crate::MAX_LOGGED);
        assert!(left.iter().all(|one| one.text == "many"));
        storage.clear(Kinds {
            events: true,
            ..Default::default()
        });
        assert!(read().is_empty());
        assert_eq!(storage.problem(), None);
    }

    #[test]
    fn others_can_read_while_the_app_writes() {
        let folder = tempfile::tempdir().unwrap();
        assert!(Reader::open(folder.path(), None).unwrap().is_none());
        let now = SystemTime::now();
        let storage = Storage::open(folder.path(), None, || {});
        storage.record(header(), vec![sample(1.0, now)]);
        // The answer comes after the recording is saved.
        let since = now - Duration::from_secs(60);
        storage.restore(since, now).recv_timeout(SOON).unwrap();
        let reader = Reader::open(folder.path(), None).unwrap().unwrap();
        assert_eq!(reader.restore(since, now).unwrap().samples.len(), 1);
        assert_eq!(reader.bounds().unwrap().newest, Some(milliseconds(now)));
        assert!(
            reader.own.unwrap().clear(Kinds::default()).is_err(),
            "it cannot write"
        );
    }

    #[test]
    fn a_second_instance_saves_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let first = Storage::open(folder.path(), None, || {});
        first.trends("cpu", 0).recv_timeout(SOON).unwrap();
        let second = Storage::open(folder.path(), None, || {});
        // The wait ends without an answer.
        assert!(second.trends("cpu", 0).recv_timeout(SOON).is_err());
        assert!(second.notice().unwrap().contains("another ResourceMon"));
        assert_eq!(second.problem(), None);
        assert_eq!(first.problem(), None);
        second.clear(Kinds::default());
        assert!(second.trends("cpu", 0).recv_timeout(SOON).is_err());
        assert!(second.problem().unwrap().contains("Nothing was deleted"));
        // It goes on once the first one has closed.
        drop(first);
        second.save_trends(vec![(
            "cpu",
            trend(milliseconds(SystemTime::now()) / 60_000),
        )]);
        assert_eq!(second.trends("cpu", 0).recv_timeout(SOON).unwrap().len(), 1);
        assert_eq!((second.notice(), second.problem()), (None, None));
    }

    #[test]
    fn a_wrong_clock_deletes_nothing_until_there_was_time_to_correct_it() {
        let folder = tempfile::tempdir().unwrap();
        let ((mut database, _lock), _) = open(folder.path()).unwrap();
        // This computer believes that it is long before the newest minutes.
        let minute = milliseconds(SystemTime::now()) / 60_000 + 3 * 24 * 60;
        let save = |minute| Work::Trends(vec![("cpu", trend(minute))]);
        perform(&mut database, None, save(minute), false, Kept::default()).unwrap();
        assert_eq!(database.trends("cpu", 0).unwrap().len(), 1);
        perform(&mut database, None, save(minute + 1), true, Kept::default()).unwrap();
        assert!(database.trends("cpu", 0).unwrap().is_empty());

        // Or that it is long after them.
        let today = milliseconds(SystemTime::now()) / 60_000;
        let old = today - 60 * 24 * 60;
        let ancient = old - 60 * 24 * 60;
        for minute in [ancient, old] {
            database.save_trends(&[("cpu", trend(minute))]).unwrap();
        }
        drop((database, _lock));
        let ((mut database, _lock), _) = open(folder.path()).unwrap();
        perform(&mut database, None, save(today), false, Kept::default()).unwrap();
        let minutes = |database: &Database| {
            let kept = database.trends("cpu", 0).unwrap();
            kept.iter().map(|trend| trend.minute).collect::<Vec<_>>()
        };
        assert_eq!(minutes(&database), [old, today], "short runs delete too");
        perform(&mut database, None, save(today), true, Kept::default()).unwrap();
        assert_eq!(minutes(&database), [today]);
    }

    #[test]
    fn a_save_that_fails_still_deletes_what_is_old() {
        let folder = tempfile::tempdir().unwrap();
        let ((mut database, _lock), _) = open(folder.path()).unwrap();
        database.save_trends(&[("cpu", trend(1))]).unwrap();
        database.save_spike([0; 3], &[]).unwrap();
        let refuse =
            "CREATE TRIGGER full BEFORE INSERT ON trends BEGIN SELECT RAISE(ABORT, 'full'); END";
        let other = rusqlite::Connection::open(folder.path().join(FILE)).unwrap();
        other.execute_batch(refuse).unwrap();
        let minute = milliseconds(SystemTime::now()) / 60_000;
        let save = Work::Trends(vec![("cpu", trend(minute))]);
        let failed = perform(&mut database, None, save, true, Kept::default());
        assert!(failed.unwrap_err().contains("full"));
        assert!(database.trends("cpu", 0).unwrap().is_empty());
        assert!(database.spikes(0, 1).unwrap().is_empty());
    }

    #[test]
    fn only_what_grew_is_read_from_end_to_end_to_clean_it() {
        let folder = tempfile::tempdir().unwrap();
        let ((mut database, _lock), _) = open(folder.path()).unwrap();
        let minute = milliseconds(SystemTime::now()) / 60_000;
        let old = Logged {
            time: 0,
            sign: "up".into(),
            tone: "cpu".into(),
            text: "old".into(),
            file: None,
        };
        let fill = |database: &mut Database| {
            database.save_events(std::slice::from_ref(&old)).unwrap();
            database.save_spike([0; 3], &[]).unwrap();
        };
        let left = |database: &Database| {
            let spikes = database.spikes(0, 1).unwrap().len();
            (database.events(0).unwrap().len(), spikes)
        };
        let mut after = |work| {
            fill(&mut database);
            perform(&mut database, None, work, true, Kept::default()).unwrap();
            let left = left(&database);
            database.clear(Kinds::SCANNED).unwrap();
            left
        };
        let trends = Work::Trends(vec![("cpu", trend(minute))]);
        assert_eq!(after(trends), (1, 1), "a save each minute leaves them");
        let new = Logged {
            time: minute * 60_000,
            ..old.clone()
        };
        assert_eq!(after(Work::Events(vec![new])), (1, 1), "the new event");
        assert_eq!(
            after(Work::Lows(minute / 60, HourlyLows::default())),
            (0, 0)
        );
        assert_eq!(after(Work::Keep(Kept::default())), (0, 0));
    }

    #[test]
    fn a_folder_that_cannot_be_used_is_reported() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("file");
        fs::write(&file, "").unwrap();
        let storage = Storage::open(&file, None, || {});
        assert!(storage.trends("cpu", 0).recv_timeout(SOON).is_err());
        assert!(storage.problem().unwrap().contains("not saved"));
    }
}
