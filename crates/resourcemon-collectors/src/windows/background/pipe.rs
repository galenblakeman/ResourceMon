//! What the service publishes: a short text for whoever opens the pipe, and nothing in the other direction.

use std::{
    collections::HashMap,
    fmt::Write as _,
    fs::{File, OpenOptions},
    io::{Read, Write as _},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle},
    },
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use resourcemon_core::{BoardSensor, BoardSensorKind};
use windows::{
    Win32::{
        Foundation::{ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE},
        Storage::FileSystem::{
            FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAGS_AND_ATTRIBUTES, PIPE_ACCESS_OUTBOUND,
            SECURITY_IDENTIFICATION,
        },
        System::Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId,
            PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
        },
    },
    core::PCWSTR,
};

use super::{
    Access,
    requests::{DiskTotals, MAX_USERS},
    wide,
};

const PIPE: &str = r"\\.\pipe\ResourceMonBackground";
const FIRST: &str = "resourcemon 1";
/// The error when nobody waits at the pipe just now.
const BUSY: i32 = ERROR_PIPE_BUSY.0 as i32;
const MAX_PROCESSES: usize = 8_192;
const MAX_NOTES: usize = 8;
/// Sensors of the main board, and letters in the name of one.
const MAX_BOARD: usize = 64;
const MAX_NAME: usize = 64;
const MAX_VERSION: usize = 32;
const MAX_TEXT: usize = 640 << 10;
/// Windows and administrators do everything. One user reads.
const WHO: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GR;;;";

/// What the service reads all the time.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Live {
    /// Of the program of the service. `None` if it is from before it told.
    pub version: Option<String>,
    /// Seconds since the service started, until which traffic and disks are counted.
    pub elapsed: f64,
    /// Degrees Celsius.
    pub processor: Option<f32>,
    /// Watts that the processor draws.
    pub power: Option<f32>,
    pub board: Vec<BoardSensor>,
    /// Bytes received and sent since the service started, by process ID. `None` when they cannot be counted.
    pub traffic: Option<HashMap<u32, (u64, u64)>>,
    /// Network events that Windows threw away since the service started.
    pub traffic_lost: u64,
    /// Who used the disks. `None` when that cannot be counted.
    pub disks: Option<DiskTotals>,
    /// Why something is missing, for people.
    pub notes: Vec<String>,
}

/// Received and sent bytes per second, by process ID.
pub type Rates = HashMap<u32, (f64, f64)>;

/// The bytes per second that processes read and write, by the letter of the volume. A volume that nobody used is there too.
pub type DiskRates = HashMap<char, Vec<(u32, (f64, f64))>>;

/// What only the service can read about the processor and the main board.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sensors {
    pub temperature: Option<f32>,
    pub power: Option<f32>,
    pub board: Vec<BoardSensor>,
}

/// Turns what the service publishes into rates.
#[derive(Default)]
pub struct Reader {
    last: Option<Live>,
    rates: Option<Rates>,
    disks: Option<DiskRates>,
}

/// Bytes per second between two counts. Counting begins again when another process gets the ID.
fn rate(before: (u64, u64), now: (u64, u64), seconds: f64) -> (f64, f64) {
    let rate = |before, now: u64| now.checked_sub(before).unwrap_or(now) as f64 / seconds;
    (rate(before.0, now.0), rate(before.1, now.1))
}

/// `None` if Windows threw events away in between, because then somebody's share would look too small.
fn disk_rates(before: &DiskTotals, now: &DiskTotals, seconds: f64) -> Option<DiskRates> {
    if before.lost != now.lost {
        return None;
    }
    let mut rates: DiskRates = now.volumes.chars().map(|letter| (letter, vec![])).collect();
    for (user, bytes) in &now.bytes {
        let before = before.bytes.get(user).copied().unwrap_or_default();
        let rate = rate(before, *bytes, seconds);
        if let Some(users) = rates.get_mut(&user.0).filter(|_| rate != (0.0, 0.0)) {
            users.push((user.1, rate));
        }
    }
    Some(rates)
}

impl Reader {
    /// What is known about the processor, the traffic of the processes that had any, and who used the disks.
    pub fn read(&mut self) -> (Sensors, Option<&Rates>, Option<&DiskRates>) {
        self.take(read())
    }

    fn take(&mut self, live: Option<Live>) -> (Sensors, Option<&Rates>, Option<&DiskRates>) {
        let Some(live) = live else {
            *self = Self::default();
            return Default::default();
        };
        let before = self.last.as_ref();
        // The service may not have counted again since the last time. Then the last rates still count.
        if before.is_none_or(|last| last.elapsed != live.elapsed) {
            let before = before.map(|last| (last, live.elapsed - last.elapsed));
            let before = before.filter(|(_, seconds)| *seconds > 0.0);
            self.rates = before.and_then(|(last, seconds)| {
                // A reader can miss the moment when the service had no answer because of that.
                if last.traffic_lost != live.traffic_lost {
                    return None;
                }
                let (last, now) = (last.traffic.as_ref()?, live.traffic.as_ref()?);
                let rates = now.iter().map(|(pid, now)| {
                    let last = last.get(pid).copied().unwrap_or_default();
                    (*pid, rate(last, *now, seconds))
                });
                Some(rates.collect())
            });
            self.disks = before.and_then(|(last, seconds)| {
                disk_rates(last.disks.as_ref()?, live.disks.as_ref()?, seconds)
            });
        }
        let last = self.last.insert(live);
        let sensors = Sensors {
            temperature: last.processor,
            power: last.power,
            board: last.board.clone(),
        };
        (sensors, self.rates.as_ref(), self.disks.as_ref())
    }
}

impl Live {
    fn text(&self) -> String {
        let mut text = format!("{FIRST}\nelapsed {:.3}\n", self.elapsed);
        if let Some(version) = &self.version {
            let _ = writeln!(text, "version {version}");
        }
        if let Some(celsius) = self.processor {
            let _ = writeln!(text, "processor {celsius:.2}");
        }
        if let Some(watts) = self.power {
            let _ = writeln!(text, "power {watts:.2}");
        }
        for sensor in self.board.iter().take(MAX_BOARD) {
            let kind = KINDS[sensor.kind as usize];
            let _ = writeln!(text, "{kind} {:.3} {}", sensor.value, sensor.name);
        }
        for note in self.notes.iter().take(MAX_NOTES) {
            let note = note.replace(char::is_control, " ");
            let _ = writeln!(text, "note {}", note.chars().take(200).collect::<String>());
        }
        // Each line has a name, so that an app from before leaves it out.
        if let Some(disks) = &self.disks {
            let _ = writeln!(text, "disks {} {}", disks.lost, disks.volumes);
            for ((letter, pid), (read, written)) in disks.bytes.iter().take(MAX_USERS) {
                let _ = writeln!(text, "disk {letter} {pid} {read} {written}");
            }
        }
        let _ = writeln!(text, "traffic-lost {}", self.traffic_lost);
        if let Some(traffic) = &self.traffic {
            text += "traffic\n";
            for (pid, (received, sent)) in traffic.iter().take(MAX_PROCESSES) {
                let _ = writeln!(text, "{pid} {received} {sent}");
            }
        }
        text += "end\n";
        text
    }

    /// `None` for anything that the service would not write. A newer one may write lines with other names, which are
    /// left out, so that an older app still works with it.
    fn parse(text: &str) -> Option<Self> {
        let mut lines = text.strip_suffix("end\n")?.lines();
        if lines.next()? != FIRST {
            return None;
        }
        let elapsed: f64 = lines.next()?.strip_prefix("elapsed ")?.parse().ok()?;
        let mut live = Self {
            elapsed: Some(elapsed).filter(|elapsed| elapsed.is_finite() && *elapsed >= 0.0)?,
            ..Default::default()
        };
        for line in lines {
            live.add(line)?;
        }
        Some(live)
    }

    fn add(&mut self, line: &str) -> Option<()> {
        if let Some(celsius) = line.strip_prefix("processor ") {
            let celsius: f32 = celsius.parse().ok()?;
            self.processor = (0.0 < celsius && celsius < 150.0).then_some(celsius);
        } else if let Some(watts) = line.strip_prefix("power ") {
            let watts: f32 = watts.parse().ok()?;
            self.power = (0.0..5_000.0).contains(&watts).then_some(watts);
        } else if let Some((kind, rest)) = board(line) {
            let (value, name) = rest.split_once(' ')?;
            let value: f32 = value.parse().ok()?;
            if self.board.len() == MAX_BOARD || name.len() > MAX_NAME {
                return None;
            }
            self.board.extend(kind.allows(value).then(|| BoardSensor {
                kind,
                name: name.into(),
                value,
            }));
        } else if let Some(note) = line.strip_prefix("note ") {
            if self.notes.len() == MAX_NOTES {
                return None;
            }
            self.notes.push(note.to_owned());
        } else if let Some(version) = line.strip_prefix("version ") {
            self.version = (version.len() <= MAX_VERSION).then(|| version.to_owned());
        } else if let Some(rest) = line.strip_prefix("disks ") {
            self.disks = Some(disk_totals(rest)?);
        } else if let Some(rest) = line.strip_prefix("disk ") {
            add_disk(self.disks.as_mut()?, rest)?;
        } else if let Some(lost) = line.strip_prefix("traffic-lost ") {
            self.traffic_lost = lost.parse().ok()?;
        } else if line == "traffic" {
            self.traffic = Some(HashMap::new());
        } else if !line.starts_with(|first: char| first.is_ascii_lowercase()) {
            add_traffic(self.traffic.as_mut()?, line)?;
        }
        Some(())
    }
}

fn disk_totals(rest: &str) -> Option<DiskTotals> {
    let (lost, volumes) = rest.split_once(' ')?;
    if volumes.len() > 26 || !volumes.chars().all(|c| c.is_ascii_uppercase()) {
        return None;
    }
    Some(DiskTotals {
        lost: lost.parse().ok()?,
        volumes: volumes.to_owned(),
        bytes: HashMap::new(),
    })
}

fn add_disk(disks: &mut DiskTotals, rest: &str) -> Option<()> {
    let mut parts = rest.split(' ');
    let letter = parts.next()?.parse().ok()?;
    let pid = parts.next()?.parse().ok()?;
    let mut number = || parts.next()?.parse::<u64>().ok();
    let bytes = (number()?, number()?);
    if disks.bytes.len() == MAX_USERS {
        return None;
    }
    disks.bytes.insert((letter, pid), bytes);
    Some(())
}

fn add_traffic(traffic: &mut HashMap<u32, (u64, u64)>, line: &str) -> Option<()> {
    let mut numbers = line.split(' ');
    let mut number = || numbers.next()?.parse::<u64>().ok();
    let (pid, received, sent) = (number()?, number()?, number()?);
    if traffic.len() == MAX_PROCESSES {
        return None;
    }
    traffic.insert(u32::try_from(pid).ok()?, (received, sent));
    Some(())
}

/// How the lines about the main board begin, in the order of the kinds.
const KINDS: [&str; 3] = ["board-temperature", "board-fan", "board-voltage"];

fn board(line: &str) -> Option<(BoardSensorKind, &str)> {
    let mut kinds = KINDS.iter().zip(BoardSensorKind::ALL);
    kinds.find_map(|(word, kind)| Some((kind, line.strip_prefix(word)?.strip_prefix(' ')?)))
}

/// What the service published last. `None` when it does not run.
pub fn read() -> Option<Live> {
    /// Whom to believe. Asking for it takes longer than reading.
    static KNOWN: AtomicU32 = AtomicU32::new(0);
    let live = read_from(PIPE, |server| {
        if KNOWN.load(Ordering::Relaxed) != server {
            // Any program can use the name while the service does not run, and could then never answer.
            if super::install::process() != Some(server) {
                return false;
            }
            KNOWN.store(server, Ordering::Relaxed);
        }
        true
    });
    if live.is_none() {
        // The service may have ended, and Windows gives its number to other programs.
        KNOWN.store(0, Ordering::Relaxed);
    }
    live
}

fn read_from(name: &str, trust: impl Fn(u32) -> bool) -> Option<Live> {
    let mut tries = 0;
    let pipe = loop {
        // Whoever is at the other end learns who asks, but cannot act for them.
        let opened = OpenOptions::new()
            .read(true)
            .security_qos_flags(SECURITY_IDENTIFICATION.0)
            .open(name);
        match opened {
            Ok(pipe) => break pipe,
            // Someone else was a moment faster, and there is a place for the next one soon.
            Err(error) if error.raw_os_error() == Some(BUSY) && tries < 50 => tries += 1,
            Err(_) => return None,
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    let mut server = 0;
    // SAFETY: the handle is open, and the number outlives the call.
    unsafe { GetNamedPipeServerProcessId(HANDLE(pipe.as_raw_handle()), &mut server) }.ok()?;
    if !trust(server) {
        return None;
    }
    let mut text = String::new();
    pipe.take(MAX_TEXT as u64).read_to_string(&mut text).ok()?;
    Live::parse(&text)
}

/// Gives everyone who opens the pipe the present text.
pub struct Publisher(Arc<Mutex<String>>);

impl Publisher {
    pub fn start(user: &str) -> Result<Self, String> {
        Self::at(PIPE, &format!("{WHO}{user})"))
    }

    fn at(name: &'static str, who: &str) -> Result<Self, String> {
        let text = Arc::new(Mutex::new(Live::default().text()));
        let published = text.clone();
        let failed = |error: windows::core::Error| format!("The pipe: {}", error.message());
        let access = Access::new(who).map_err(failed)?;
        // Fails if another program already uses the name.
        let first = create(name, &access, true).map_err(failed)?.0 as usize;
        // The descriptor and the handle move to the thread as they are.
        let descriptor = access.0.0 as usize;
        std::mem::forget(access);
        std::thread::Builder::new()
            .name("pipe".into())
            .spawn(move || {
                let access = Access(windows::Win32::Security::PSECURITY_DESCRIPTOR(
                    descriptor as _,
                ));
                let mut next = HANDLE(first as _);
                loop {
                    // SAFETY: the handle is open and nothing else uses it.
                    let connected = unsafe { ConnectNamedPipe(next, None) };
                    let connected = match connected {
                        Ok(()) => true,
                        Err(error) => error.code() == ERROR_PIPE_CONNECTED.to_hresult(),
                    };
                    // The next one exists before this one closes, so that nobody else can take the name.
                    let Ok(following) = create(name, &access, false) else {
                        std::thread::sleep(Duration::from_secs(1));
                        // SAFETY: as above.
                        let _ = unsafe { DisconnectNamedPipe(next) };
                        continue;
                    };
                    // SAFETY: the handle is open, and from here on belongs to the file alone.
                    let mut pipe = unsafe { File::from_raw_handle(next.0) };
                    next = following;
                    if connected {
                        let text = published.lock().unwrap_or_else(PoisonError::into_inner);
                        let text = text.clone();
                        // The buffer has room for all of it, so this does not wait for the reader.
                        let _ = pipe.write_all(text.as_bytes());
                    }
                }
            })
            .map_err(|error| error.to_string())?;
        Ok(Self(text))
    }

    pub fn set(&self, live: &Live) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = live.text();
    }
}

fn create(name: &str, access: &Access, first: bool) -> windows::core::Result<HANDLE> {
    let first = if first {
        FILE_FLAG_FIRST_PIPE_INSTANCE
    } else {
        FILE_FLAGS_AND_ATTRIBUTES(0)
    };
    // SAFETY: the name ends with zero, and it and the descriptor outlive the call.
    let pipe = unsafe {
        CreateNamedPipeW(
            PCWSTR(wide(name).as_ptr()),
            PIPE_ACCESS_OUTBOUND | first,
            PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            MAX_TEXT as u32,
            0,
            0,
            Some(&access.attributes()),
        )
    };
    if pipe.is_invalid() {
        return Err(windows::core::Error::from_thread());
    }
    Ok(pipe)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sensor(kind: BoardSensorKind, name: &str, value: f32) -> BoardSensor {
        let name = name.into();
        BoardSensor { kind, name, value }
    }

    #[test]
    fn only_what_the_service_writes_is_read() {
        let live = Live {
            version: Some("7.1.0".into()),
            elapsed: 12.5,
            processor: Some(64.25),
            power: Some(88.5),
            board: vec![
                sensor(BoardSensorKind::Fan, "CPU Fan", 1_240.0),
                sensor(BoardSensorKind::Voltage, "+12V", 12.096),
                sensor(BoardSensorKind::Temperature, "VRM MOS", 48.5),
            ],
            traffic: Some(HashMap::from([(4, (1, 2)), (90, (u64::MAX, 0))])),
            traffic_lost: 7,
            disks: Some(DiskTotals {
                lost: 3,
                volumes: "CD".into(),
                bytes: HashMap::from([(('C', 4), (5, u64::MAX)), (('D', 4), (0, 1))]),
            }),
            notes: vec!["no driver".into()],
        };
        assert_eq!(Live::parse(&live.text()), Some(live.clone()));
        assert_eq!(Live::parse(&Live::default().text()), Some(Live::default()));
        let text = live.text();
        assert_eq!(Live::parse(&text[..text.len() - 2]), None, "cut off");
        for bad in [
            "",
            "end\n",
            "resourcemon 2\nelapsed 1\nend\n",
            "resourcemon 1\nelapsed NaN\nend\n",
            "resourcemon 1\nelapsed 1\n4 1 2\nend\n",
            "resourcemon 1\nelapsed 1\nboard-fan 900\nend\n",
            "resourcemon 1\nelapsed 1\nboard-fan fast CPU Fan\nend\n",
            "resourcemon 1\nelapsed 1\ntraffic\n-4 1 2\nend\n",
            "resourcemon 1\nelapsed 1\ntraffic\n4 1\nend\n",
            "resourcemon 1\nelapsed 1\ndisk C 4 1 2\nend\n",
            "resourcemon 1\nelapsed 1\ndisks 0 C\ndisk C 4 1\nend\n",
            "resourcemon 1\nelapsed 1\ndisks 0 c:\nend\n",
        ] {
            assert_eq!(Live::parse(bad), None, "{bad:?}");
        }
        let newer = "resourcemon 1\nelapsed 1\nversion 9.0.0\nfan 1200 rpm\ntraffic\n4 1 2\nend\n";
        let newer = Live::parse(newer).unwrap();
        assert_eq!(newer.version.as_deref(), Some("9.0.0"));
        assert_eq!(newer.traffic.unwrap()[&4], (1, 2));
        let hot = "resourcemon 1\nelapsed 1\nprocessor 900\nend\n";
        assert_eq!(Live::parse(hot).unwrap().processor, None);
        let hot = "resourcemon 1\nelapsed 1\nboard-temperature 900 CPU\nend\n";
        assert_eq!(Live::parse(hot).unwrap().board, []);
    }

    #[test]
    fn counters_become_rates() {
        let live = |elapsed, traffic: &[(u32, (u64, u64))]| {
            Some(Live {
                elapsed,
                processor: Some(50.0),
                traffic: Some(traffic.iter().copied().collect()),
                ..Default::default()
            })
        };
        let mut reader = Reader::default();
        let one = |first, second| Some(Rates::from([(7, (first, second))]));
        let first = reader.take(live(1.0, &[(7, (100, 10))]));
        assert_eq!(first.0.temperature, Some(50.0));
        assert_eq!(first.1, None, "one reading has no rate");
        let now = reader.take(live(3.0, &[(7, (300, 10))]));
        assert_eq!(now.1.cloned(), one(100.0, 0.0));
        let same = reader.take(live(3.0, &[(7, (300, 10))]));
        assert_eq!(
            same.1.cloned(),
            one(100.0, 0.0),
            "nothing was counted since"
        );
        let again = reader.take(live(4.0, &[(7, (50, 10))]));
        assert_eq!(
            again.1.cloned(),
            one(50.0, 0.0),
            "another process has the ID"
        );
        let mut lost = |elapsed, traffic_lost| {
            let live = live(elapsed, &[(7, (50, 10))]);
            reader
                .take(live.map(|live| Live {
                    traffic_lost,
                    ..live
                }))
                .1
                .is_none()
        };
        assert!(lost(5.0, 3), "events were lost since the last time");
        assert!(!lost(6.0, 3));
        // The service started again.
        assert_eq!(reader.take(live(0.5, &[(7, (50, 10))])).1, None);
        assert_eq!(reader.take(None), Default::default());
    }

    #[test]
    fn who_used_a_disk_is_known_unless_events_were_lost() {
        let live = |elapsed, lost, read| {
            Some(Live {
                elapsed,
                disks: Some(DiskTotals {
                    lost,
                    volumes: "CD".into(),
                    bytes: HashMap::from([(('C', 7), (read, 10)), (('C', 8), (1, 1))]),
                }),
                ..Default::default()
            })
        };
        let mut reader = Reader::default();
        assert_eq!(reader.take(live(1.0, 0, 100)).2, None);
        let rates = reader.take(live(3.0, 0, 300)).2.cloned();
        let expected = HashMap::from([('C', vec![(7, (100.0, 0.0))]), ('D', vec![])]);
        assert_eq!(rates, Some(expected));
        assert_eq!(reader.take(live(4.0, 5, 900)).2, None, "events were lost");
        assert!(reader.take(live(5.0, 5, 901)).2.is_some());
    }

    #[test]
    fn nobody_is_turned_away_when_many_ask_at_once() {
        const NAME: &str = r"\\.\pipe\ResourceMonBusyTest";
        let _publisher = Publisher::at(NAME, "D:P(A;;GA;;;WD)").unwrap();
        let missed: usize = std::thread::scope(|scope| {
            let readers = [(); 6].map(|()| {
                scope.spawn(|| {
                    (0..50)
                        .filter(|_| read_from(NAME, |_| true).is_none())
                        .count()
                })
            });
            readers.map(|reader| reader.join().unwrap()).iter().sum()
        });
        assert_eq!(missed, 0, "of 300");
    }

    #[test]
    fn everyone_who_opens_the_pipe_gets_the_present_text() {
        const NAME: &str = r"\\.\pipe\ResourceMonTest";
        let trust = |server| server == std::process::id();
        assert_eq!(read_from(NAME, trust), None, "nobody publishes");
        let who = "D:P(A;;GA;;;WD)";
        let publisher = Publisher::at(NAME, who).unwrap();
        assert!(Publisher::at(NAME, who).is_err(), "the name is taken");
        // Someone who connects and never reads holds up nobody.
        let _idle = OpenOptions::new().read(true).open(NAME).unwrap();
        for elapsed in [1.0, 2.0, 3.0] {
            let traffic = (0..5_000).map(|pid| (pid, (u64::MAX, u64::MAX))).collect();
            let live = Live {
                version: None,
                elapsed,
                processor: None,
                power: None,
                board: Vec::new(),
                traffic: Some(traffic),
                traffic_lost: 0,
                disks: None,
                notes: Vec::new(),
            };
            publisher.set(&live);
            let read = (0..100).find_map(|_| {
                std::thread::sleep(Duration::from_millis(10));
                read_from(NAME, trust)
            });
            assert_eq!(read, Some(live));
        }
        assert_eq!(read_from(NAME, |_| false), None, "not the service");
        let write = OpenOptions::new().write(true).open(NAME);
        assert!(write.is_err(), "nothing can be sent to it");
    }
}
