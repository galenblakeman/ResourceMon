//! Bytes that each process reads from and writes to each volume, counted from the disk events of the kernel.
//!
//! These are requests that reached the disk. What Windows still has in memory causes none, and what it writes later on behalf
//! of a program counts for the process "System".

use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use windows::Win32::System::Diagnostics::Etw::{
    DiskIoGuid as DISK, EVENT_TRACE_FLAG_DISK_IO, EVENT_TRACE_FLAG_THREAD, ThreadGuid as THREAD,
};

use super::{
    super::drives::{Extent, extents},
    counts::{Bytes, Counts},
    trace::{Count, Event, Session, Source},
};

/// Volumes rarely come and go.
const LOOK_AGAIN: Duration = Duration::from_secs(30);
/// Windows uses the numbers of ended threads again, so there are about as many as run at once.
const MAX_THREADS: usize = 65_536;
/// A process counts once for each volume that it uses.
pub const MAX_USERS: usize = 4_096;

/// Whose bytes: the letter of the volume and the process ID.
type User = (char, u32);

/// From the start until the last reading.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DiskTotals {
    /// How much Windows had to throw away. While that grows, the bytes are too low.
    pub lost: u64,
    /// The letters of the volumes that can be told apart.
    pub volumes: String,
    /// Read and written.
    pub bytes: Bytes<User>,
}

#[derive(Default)]
struct State {
    /// The process of each thread.
    threads: HashMap<u32, u32>,
    volumes: Vec<(char, Extent)>,
    bytes: Counts<User>,
}

type Totals = Mutex<State>;

pub struct Requests {
    session: Session<Totals>,
    looked: Instant,
    /// How much was lost until the last reading.
    lost: u64,
}

impl Requests {
    /// Needs administrator rights.
    pub fn start(name: &str) -> Result<Self, String> {
        let state = State {
            volumes: extents(),
            ..Default::default()
        };
        let source = Source::Kernel(EVENT_TRACE_FLAG_DISK_IO | EVENT_TRACE_FLAG_THREAD);
        Ok(Self {
            session: Session::start(name, &source, Mutex::new(state))?,
            looked: Instant::now(),
            lost: 0,
        })
    }

    /// Asks for what is not counted yet.
    pub fn hand_over(&self) -> bool {
        self.session.hand_over()
    }

    /// `now` comes from `clock`. `None` once the counting has ended, which another administrator can cause.
    pub fn read(&mut self, now: i64) -> Option<DiskTotals> {
        if !self.session.runs() {
            return None;
        }
        let lost = std::mem::replace(&mut self.lost, self.session.lost()?);
        let again = self.looked.elapsed() >= LOOK_AGAIN;
        let found = again.then(extents);
        let mut state = lock(&self.session.counts);
        if let Some(found) = found {
            self.looked = Instant::now();
            state.volumes = found;
        }
        Some(DiskTotals {
            lost,
            volumes: state.volumes.iter().map(|(letter, _)| letter).collect(),
            bytes: state.bytes.read(now, MAX_USERS),
        })
    }

    /// Forgets processes that have ended.
    pub fn keep(&self, runs: impl Fn(u32) -> bool) {
        let mut state = lock(&self.session.counts);
        state.bytes.keep(|(_, pid)| runs(*pid));
    }
}

fn lock(totals: &Totals) -> std::sync::MutexGuard<'_, State> {
    totals.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Count for Totals {
    fn count(&self, event: &Event<'_>) {
        // The places are those of version 3 of both events, the one since Windows 8.
        match (event.provider, event.opcode) {
            // A thread started, or ran already when the counting began.
            (THREAD, 1 | 3) => {
                let (Some(pid), Some(thread)) = (event.u32(0), event.u32(4)) else {
                    return;
                };
                let mut state = lock(self);
                if state.threads.len() < MAX_THREADS || state.threads.contains_key(&thread) {
                    state.threads.insert(thread, pid);
                }
            }
            // The disk finished reading or writing.
            (DISK, 10 | 11) => {
                let (disk, bytes, place) = (event.u32(0), event.u32(8), event.u64(16));
                let (Some(disk), Some(bytes), Some(place), Some(thread)) =
                    (disk, bytes, place, event.u32(48))
                else {
                    return;
                };
                let mut state = lock(self);
                let Some(&pid) = state.threads.get(&thread) else {
                    return;
                };
                let mut volumes = state.volumes.iter();
                let volume = volumes.find(|(_, extent)| extent.contains(disk, place));
                let Some(&(letter, _)) = volume else {
                    return;
                };
                let bytes = u64::from(bytes);
                let bytes = if event.opcode == 10 {
                    (bytes, 0)
                } else {
                    (0, bytes)
                };
                state.bytes.add(event.at, (letter, pid), bytes, MAX_USERS);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs::OpenOptions,
        io::{Read, Write},
        os::windows::fs::OpenOptionsExt,
    };

    use windows::Win32::Storage::FileSystem::{FILE_FLAG_NO_BUFFERING, FILE_FLAG_WRITE_THROUGH};

    use super::{super::clock, *};

    fn thread(pid: u32, thread: u32) -> Vec<u8> {
        [pid.to_le_bytes(), thread.to_le_bytes()].concat()
    }

    fn request(disk: u32, bytes: u32, place: u64, thread: u32) -> Vec<u8> {
        let mut data = [disk, 0, bytes, 0].map(u32::to_le_bytes).concat();
        data.extend(place.to_le_bytes());
        data.extend([7; 24]);
        data.extend(thread.to_le_bytes());
        data
    }

    #[test]
    fn requests_count_for_the_process_of_their_thread_and_the_volume_they_are_in() {
        let extent = |from, to| Extent { disk: 1, from, to };
        let state = State {
            volumes: vec![('C', extent(100, 200)), ('D', extent(200, 300))],
            ..Default::default()
        };
        let totals = Mutex::new(state);
        let see = |provider, opcode, data: &[u8]| {
            totals.count(&Event::new(provider, 0, opcode, data));
        };
        see(THREAD, 3, &thread(4, 40));
        see(THREAD, 1, &thread(8, 80));
        see(DISK, 10, &request(1, 10, 100, 40));
        see(DISK, 11, &request(1, 5, 199, 40));
        see(DISK, 11, &request(1, 7, 200, 80));
        // Outside both volumes, on another disk, of an unknown thread, too short, and something else.
        see(DISK, 10, &request(1, 10, 300, 40));
        see(DISK, 10, &request(0, 10, 100, 40));
        see(DISK, 10, &request(1, 10, 100, 41));
        see(DISK, 10, &request(1, 10, 100, 40)[..50]);
        see(DISK, 14, &request(1, 10, 100, 40));
        // The number of a thread belongs to another process now.
        see(THREAD, 2, &thread(4, 40));
        see(THREAD, 1, &thread(9, 40));
        see(DISK, 10, &request(1, 3, 150, 40));
        let expected = HashMap::from([(('C', 4), (10, 5)), (('D', 8), (0, 7)), (('C', 9), (3, 0))]);
        assert_eq!(totals.lock().unwrap().bytes.read(1, 9), expected);
    }

    /// Writes and reads past what Windows keeps in memory.
    fn use_the_disk(path: &std::path::Path, bytes: usize) {
        /// Small enough for the stack.
        const PIECE: usize = 64 << 10;
        #[repr(align(4096))]
        struct Aligned([u8; PIECE]);
        let flags = FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH;
        let mut data = Box::new(Aligned([7; PIECE]));
        let mut options = OpenOptions::new();
        options.custom_flags(flags.0).write(true).create_new(true);
        let mut file = options.open(path).unwrap();
        for _ in 0..bytes / PIECE {
            file.write_all(&data.0).unwrap();
        }
        drop(file);
        let mut options = OpenOptions::new();
        let mut file = options.custom_flags(flags.0).read(true).open(path).unwrap();
        for _ in 0..bytes / PIECE {
            file.read_exact(&mut data.0).unwrap();
        }
    }

    /// Administrators get numbers, everyone else an error.
    #[test]
    fn real_requests_are_counted_or_it_says_why_not() {
        const BYTES: usize = 64 << 20;
        let mut requests = match Requests::start("ResourceMon disk test") {
            Ok(requests) => requests,
            Err(error) => {
                assert!(!error.is_empty());
                println!("Not tried: {error}");
                return;
            }
        };
        let path = std::env::temp_dir().join(format!("resourcemon-{}.tmp", std::process::id()));
        use_the_disk(&path, BYTES);
        std::fs::remove_file(&path).unwrap();
        // Events come at least once a second.
        assert!(requests.hand_over());
        std::thread::sleep(Duration::from_secs(3));
        requests.read(clock()).unwrap();
        let totals = requests.read(clock()).unwrap();
        println!("lost {}, volumes {}", totals.lost, totals.volumes);
        let mut all: Vec<_> = totals.bytes.iter().collect();
        all.sort_by_key(|(_, (read, written))| std::cmp::Reverse(read + written));
        for ((letter, pid), (read, written)) in all.iter().take(12) {
            println!("{letter}: process {pid} read {read} wrote {written}");
        }
        let letter = path.to_string_lossy().chars().next().unwrap();
        if totals.lost == 0 && totals.volumes.contains(letter) {
            let (read, written) = totals.bytes[&(letter, std::process::id())];
            // Other tests in this process use the disk too: that of the installation copies this whole program five times.
            // None may be missing, and none may count twice.
            let expected = BYTES as u64..2 * BYTES as u64;
            assert!(
                expected.contains(&read) && expected.contains(&written),
                "{read} {written}"
            );
        }
        // What this process did last has to be read before it is forgotten.
        requests.read(clock()).unwrap();
        requests.read(clock()).unwrap();
        requests.keep(|_| false);
        // Others go on using the disk, but this process does not.
        let user = (letter, std::process::id());
        assert!(!requests.read(clock()).unwrap().bytes.contains_key(&user));
    }
}
