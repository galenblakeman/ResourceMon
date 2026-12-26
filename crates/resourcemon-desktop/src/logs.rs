//! Keeps the app's own warnings and errors in a few small files beside the settings.

use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    thread,
    time::{Duration, Instant},
};

use tracing::{Subscriber, level_filters::LevelFilter};
use tracing_subscriber::{
    Layer,
    filter::Targets,
    fmt::{
        self,
        format::Writer,
        time::{FormatTime, SystemTime},
    },
    registry::LookupSpan,
};

const FILES: usize = 5;
const LARGEST: u64 = 2 << 20;
/// Entries that wait for the drive. More than that are left out, so that nobody waits for it.
const QUEUE: usize = 512;
const LONGEST: usize = 4_000;
/// How long the same entry is only counted.
const REPEAT: Duration = Duration::from_secs(60);
/// Different entries that are counted at the same time.
const COUNTED: usize = 100;

/// Where they are, beside these settings.
pub fn folder(settings: &Path) -> Option<PathBuf> {
    // Also writes it as the system does. Explorer opens another folder if it gets slashes.
    std::path::absolute(settings.parent()?.join("logs")).ok()
}

/// The thread that writes. Dropping this writes what is left.
pub struct Logs {
    queue: SyncSender<Option<String>>,
    ended: Receiver<()>,
}

impl Logs {
    /// `None` if the folder cannot be written, or another copy of the app writes there.
    pub fn start(folder: PathBuf) -> Option<Self> {
        let files = Files::open(folder, LARGEST).ok()?;
        let (queue, entries) = mpsc::sync_channel(QUEUE);
        let (end, ended) = mpsc::channel();
        let run = move || {
            write(files, &entries, REPEAT);
            let _ = end.send(());
        };
        let thread = thread::Builder::new().name("logs".into()).spawn(run);
        thread.is_ok().then_some(Self { queue, ended })
    }

    /// Passes on what the app itself reports. Other libraries could name anything.
    pub fn layer<S: Subscriber + for<'a> LookupSpan<'a>>(&self) -> impl Layer<S> + use<S> {
        let queue = self.queue.clone();
        fmt::layer()
            .with_ansi(false)
            .without_time()
            .with_writer(move || Entry(queue.clone()))
            .with_filter(Targets::new().with_target("resourcemon", LevelFilter::WARN))
    }
}

impl Drop for Logs {
    fn drop(&mut self) {
        // A drive that does not answer must not keep the app open.
        if self.queue.try_send(None).is_ok() {
            let _ = self.ended.recv_timeout(Duration::from_secs(2));
        }
    }
}

/// Gets one whole entry at a time.
struct Entry(SyncSender<Option<String>>);

impl Write for Entry {
    fn write(&mut self, entry: &[u8]) -> io::Result<usize> {
        let _ = self
            .0
            .try_send(Some(String::from_utf8_lossy(entry).into_owned()));
        Ok(entry.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Writes each entry once, and after a while how often it came again.
fn write(mut files: Files, entries: &Receiver<Option<String>>, repeat: Duration) {
    let homes = homes();
    let mut counted: HashMap<String, (Instant, u32)> = HashMap::new();
    loop {
        let next = counted.values().map(|(until, _)| *until).min();
        let entry = match next {
            Some(until) => entries.recv_timeout(until.saturating_duration_since(Instant::now())),
            None => entries.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let over = matches!(entry, Ok(None) | Err(RecvTimeoutError::Disconnected));
        let now = Instant::now();
        counted.retain(|entry, (until, again)| {
            let keep = *until > now && !over;
            if !keep && *again > 0 {
                files.add(&format!("{entry} (came {again} more times)"));
            }
            keep
        });
        if over {
            return;
        }
        let Ok(Some(entry)) = entry else { continue };
        let entry = clean(&entry, &homes);
        if let Some((_, again)) = counted.get_mut(&entry) {
            *again += 1;
            continue;
        }
        files.add(&entry);
        if counted.len() < COUNTED {
            counted.insert(entry, (now + repeat, 0));
        }
    }
}

/// How messages can write the user's folder, which contains the user's name.
fn homes() -> Vec<String> {
    let Some(home) = std::env::home_dir() else {
        return Vec::new();
    };
    let home = home.to_string_lossy().into_owned();
    if home.len() < 2 {
        return Vec::new();
    }
    let mut homes = vec![home.replace('\\', "\\\\"), home.replace('\\', "/"), home];
    homes.dedup();
    homes
}

/// One line of limited length, without the user's folder.
fn clean(entry: &str, homes: &[String]) -> String {
    let mut entry = entry.trim().to_owned();
    for home in homes {
        let home = home.to_ascii_lowercase();
        // The same length, so that places in one are places in the other.
        while let Some(start) = entry.to_ascii_lowercase().find(&home) {
            entry.replace_range(start..start + home.len(), "~");
        }
    }
    let shown = |c: char| if c.is_control() { ' ' } else { c };
    entry.chars().take(LONGEST).map(shown).collect()
}

/// The newest file and older ones, which move up when it is full.
struct Files {
    folder: PathBuf,
    newest: Option<File>,
    size: u64,
    largest: u64,
    /// Held as long as this copy of the app writes here.
    _lock: File,
}

impl Files {
    fn open(folder: PathBuf, largest: u64) -> io::Result<Self> {
        fs::create_dir_all(&folder)?;
        let lock = File::create(folder.join("writer.lock"))?;
        lock.try_lock()?;
        let mut files = Self {
            folder,
            newest: None,
            size: 0,
            largest,
            _lock: lock,
        };
        files.open_newest()?;
        Ok(files)
    }

    fn path(&self, number: usize) -> PathBuf {
        self.folder.join(match number {
            0 => "resourcemon.log".into(),
            _ => format!("resourcemon.{number}.log"),
        })
    }

    fn open_newest(&mut self) -> io::Result<()> {
        let path = self.path(0);
        let file = File::options().append(true).create(true).open(path)?;
        self.size = file.metadata()?.len();
        self.newest = Some(file);
        Ok(())
    }

    /// Nobody can be told when this fails, so the entry is left out.
    fn add(&mut self, entry: &str) {
        let mut line = String::new();
        let _ = SystemTime.format_time(&mut Writer::new(&mut line));
        line.push(' ');
        line.push_str(entry);
        line.push('\n');
        let _ = self.append(line.as_bytes());
    }

    fn append(&mut self, line: &[u8]) -> io::Result<()> {
        if self.newest.is_some() && self.size > 0 && self.size + line.len() as u64 > self.largest {
            self.newest = None;
            for number in (1..FILES).rev() {
                // Replaces the one that is there. The older ones may not exist yet.
                let _ = fs::rename(self.path(number - 1), self.path(number));
            }
        }
        if self.newest.is_none() {
            self.open_newest()?;
        }
        // The full file could not be moved.
        if self.size > 0 && self.size + line.len() as u64 > self.largest {
            self.newest = None;
            return Ok(());
        }
        if let Some(file) = &mut self.newest {
            file.write_all(line)?;
            self.size += line.len() as u64;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use tracing_subscriber::layer::SubscriberExt;

    use super::*;

    fn read(folder: &Path, name: &str) -> String {
        fs::read_to_string(folder.join(name)).unwrap_or_default()
    }

    #[test]
    fn only_own_warnings_are_written_once_and_without_the_users_folder() {
        let folder = tempfile::tempdir().unwrap();
        let logs = Logs::start(folder.path().join("logs")).unwrap();
        assert!(
            Logs::start(folder.path().join("logs")).is_none(),
            "a second copy leaves the files alone"
        );
        let home = std::env::home_dir().unwrap();
        let subscriber = tracing_subscriber::registry().with(logs.layer());
        tracing::subscriber::with_default(subscriber, || {
            for _ in 0..3 {
                tracing::warn!("not read:\n{}", home.join("notes").display());
            }
            tracing::error!("{home:?}");
            tracing::info!("nothing to see");
            tracing::warn!(target: "other", "from a library");
        });
        drop(logs);
        let text = read(&folder.path().join("logs"), "resourcemon.log");
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(lines.len(), 3, "{text}");
        assert!(lines[0].starts_with("20") && lines[0].contains("WARN resourcemon_desktop::logs"));
        assert!(lines[0].contains("not read: ~"));
        assert!(lines[1].contains("ERROR"));
        assert!(lines[2].ends_with("notes (came 2 more times)"));
        assert!(!text.contains(&*home.to_string_lossy()), "{text}");
        assert!(Logs::start(folder.path().join("logs")).is_some());
    }

    #[test]
    fn the_folder_is_written_as_the_system_does() {
        let folder = folder(Path::new("some/settings.toml")).unwrap();
        assert!(folder.is_absolute() && folder.ends_with("some/logs"));
        #[cfg(windows)]
        assert!(!folder.to_string_lossy().contains('/'));
    }

    #[test]
    fn five_files_of_limited_size_are_kept() {
        let folder = tempfile::tempdir().unwrap();
        let mut files = Files::open(folder.path().into(), 100).unwrap();
        for number in 0..40 {
            files.add(&format!("entry {number}"));
        }
        let names = fs::read_dir(folder.path()).unwrap();
        assert_eq!(names.count(), FILES + 1, "with the lock");
        assert!(read(folder.path(), "resourcemon.log").contains("entry 39"));
        for number in 0..FILES {
            let size = fs::metadata(files.path(number)).unwrap().len();
            assert!((1..=100).contains(&size), "{size}");
        }
        assert_eq!(clean(&"é".repeat(9_000), &[]).chars().count(), LONGEST);
        // A file where the folder should be.
        assert!(Files::open(files.path(0), 100).is_err());
    }
}
