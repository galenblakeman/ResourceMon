//! Processes from the files of the kernel. `sysinfo` reads one more for each process, which is the slowest and has nothing
//! that is shown, and leaves out shared memory, so that another one had to be read twice.

use std::{
    collections::HashMap,
    ffi::{OsStr, OsString},
    fs::{self, File},
    io::Read,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

use resourcemon_core::{ProcessKey, ProcessSample, Program, Usage};
use sysinfo::System;

use crate::{linux::processor_ticks, platform::whole_name};

/// Set for the threads of the kernel, in `include/linux/sched.h`.
const KERNEL_THREAD: u64 = 0x0020_0000;

/// When a process started, in seconds since 1970, as in its key.
fn started(stat: &Stat) -> u64 {
    /// Read once, because it moves when the clock is set, and processes are known by their start.
    static BOOT: OnceLock<u64> = OnceLock::new();
    let boot = *BOOT.get_or_init(|| System::boot_time().unwrap_or(0));
    (stat.started / rustix::param::clock_ticks_per_second().max(1)).saturating_add(boot)
}

/// When the process that has this ID now started. `sysinfo` would answer by the present clock.
pub fn start_of(pid: u32) -> Option<u64> {
    parse(&fs::read(format!("/proc/{pid}/stat")).ok()?).map(|stat| started(&stat))
}

/// The process that started another one.
pub fn parent_of(pid: u32) -> Option<u32> {
    parse(&fs::read(format!("/proc/{pid}/stat")).ok()?)?.parent
}

pub struct Processes {
    /// The bytes in a page of memory.
    page: u64,
    /// Of all processors together, at the last pass.
    total: Option<u64>,
    /// Those of the last pass.
    known: HashMap<ProcessKey, Known>,
    /// Kept so that not every file needs its own.
    buffer: Vec<u8>,
}

/// What is remembered of a process until the next pass.
struct Known {
    name: Arc<str>,
    /// As the kernel has it, which changes when it goes on as another program.
    comm: OsString,
    /// `None` if its file is hidden.
    program: Option<Arc<Program>>,
    ticks: u64,
    /// Bytes read and written since it started. `None` for those of other users.
    files: Option<[u64; 2]>,
}

impl Processes {
    pub fn new() -> Self {
        Self {
            page: rustix::param::page_size() as u64,
            total: None,
            known: HashMap::new(),
            buffer: Vec::with_capacity(4_096),
        }
    }

    /// `stat` is `/proc/stat`, read just before. `None` if no process can be read.
    pub fn read(&mut self, stat: &str, seconds: f64) -> Option<Vec<ProcessSample>> {
        let total = processor_ticks(stat).map(|[.., total]| total);
        let before = std::mem::replace(&mut self.total, total);
        let passed = total.zip(before).and_then(|(now, then)| {
            let passed = now.checked_sub(then)?;
            (passed > 0).then_some(passed)
        });
        let first_pass = self.known.is_empty();
        let mut last = std::mem::take(&mut self.known);
        let mut samples = Vec::with_capacity(last.len());
        for entry in fs::read_dir("/proc").ok()?.flatten() {
            let pid = entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse().ok());
            let Some(pid) = pid else { continue };
            // One that ended meanwhile has none.
            let Some(stat) = self.file(pid, "stat").and_then(parse) else {
                continue;
            };
            let key = ProcessKey {
                pid,
                started: started(&stat),
            };
            let old = last.remove(&key);
            let cpu = old.as_ref().zip(passed).map(|(old, passed)| {
                let used = stat.ticks.saturating_sub(old.ticks);
                (used as f64 / passed as f64 * 100.0).min(100.0) as f32
            });
            let files = self.file(pid, "io").and_then(parse_files);
            // All that a new process did was since the last pass.
            let files_before = match &old {
                Some(old) => old.files,
                None => (!first_pass).then_some([0; 2]),
            };
            let rate = |which: usize| {
                let bytes = files?[which].saturating_sub(files_before?[which]);
                (seconds > 0.0).then_some(bytes as f64 / seconds)
            };
            let (read, write) = (rate(0), rate(1));
            let pages = self.file(pid, "statm").and_then(parse_pages);
            let [memory, private] =
                [0, 1].map(|which| pages.and_then(|pages| pages[which].checked_mul(self.page)));
            let (name, program) = match old {
                Some(Known {
                    name,
                    comm,
                    program: Some(program),
                    ..
                }) if comm == stat.name => (name, Some(program)),
                old => {
                    let file = (!stat.kernel).then(|| program_file(pid)).flatten();
                    // A process can change its name at any time, and the kernel's threads do. It keeps the first, unless
                    // it runs another program now, or one that cannot be read, such as `sudo`.
                    let old = old.filter(|old| match (&old.program, &file) {
                        (Some(program), Some(file)) => file.to_string_lossy() == *program.path,
                        _ => stat.kernel,
                    });
                    let before = old.as_ref().and_then(|old| old.program.clone());
                    let name = old.map_or_else(
                        || {
                            let name = whole_name(&stat.name, file.as_deref());
                            name.to_string_lossy().into()
                        },
                        |old| old.name,
                    );
                    let program = before.or_else(|| {
                        Some(Arc::new(Program {
                            path: file?.to_string_lossy().into(),
                            ..Default::default()
                        }))
                    });
                    (name, program)
                }
            };
            self.known.insert(
                key,
                Known {
                    name: name.clone(),
                    comm: stat.name,
                    program: program.clone(),
                    ticks: stat.ticks,
                    files,
                },
            );
            samples.push(ProcessSample {
                key,
                program,
                parent: stat.parent,
                name,
                private,
                usage: Usage {
                    cpu,
                    memory,
                    read,
                    write,
                    ..Default::default()
                },
                ..Default::default()
            });
        }
        (!samples.is_empty()).then_some(samples)
    }

    /// A file about a process. `None` if it ended or belongs to another user.
    fn file(&mut self, pid: u32, name: &str) -> Option<&[u8]> {
        self.buffer.clear();
        let mut file = File::open(format!("/proc/{pid}/{name}")).ok()?;
        file.read_to_end(&mut self.buffer).ok()?;
        Some(&self.buffer)
    }
}

/// The program that a process runs, also if it was updated or removed since.
fn program_file(pid: u32) -> Option<PathBuf> {
    let file = fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let there = file.as_os_str().as_bytes().strip_suffix(b" (deleted)");
    Some(match there {
        Some(there) => Path::new(OsStr::from_bytes(there)).to_owned(),
        None => file,
    })
}

struct Stat {
    name: OsString,
    parent: Option<u32>,
    kernel: bool,
    /// Of processor time, in programs and in the kernel.
    ticks: u64,
    /// In ticks since the system started.
    started: u64,
}

/// From `/proc/<pid>/stat`. The name can contain spaces and parentheses.
fn parse(stat: &[u8]) -> Option<Stat> {
    let first = stat.iter().position(|byte| *byte == b'(')?;
    let last = stat.iter().rposition(|byte| *byte == b')')?;
    let name = OsStr::from_bytes(stat.get(first + 1..last)?).to_owned();
    let rest = std::str::from_utf8(&stat[last + 1..]).ok()?;
    // The numbers of the fields in proc_pid_stat(5) begin at 1, and the first here is the third.
    let mut fields = rest.split_ascii_whitespace();
    let mut at = 3;
    let mut field = |number: usize| {
        let field = fields.nth(number - at)?.parse::<u64>().ok();
        at = number + 1;
        field
    };
    let (parent, flags) = (field(4)?, field(9)?);
    let (user, kernel, started) = (field(14)?, field(15)?, field(22)?);
    Some(Stat {
        name,
        parent: u32::try_from(parent).ok().filter(|parent| *parent > 0),
        kernel: flags & KERNEL_THREAD != 0,
        ticks: user.checked_add(kernel)?,
        started,
    })
}

/// From `/proc/<pid>/io`: the bytes that reached drives, read and written.
fn parse_files(io: &[u8]) -> Option<[u64; 2]> {
    let text = std::str::from_utf8(io).ok()?;
    let bytes = |name: &str| {
        let value = text.lines().find_map(|line| line.strip_prefix(name))?;
        value.trim().parse().ok()
    };
    Some([bytes("read_bytes:")?, bytes("write_bytes:")?])
}

/// From `/proc/<pid>/statm`: the pages in memory, and those of them that belong to the process alone, without files and
/// the memory that it can share.
fn parse_pages(statm: &[u8]) -> Option<[u64; 2]> {
    let mut fields = std::str::from_utf8(statm).ok()?.split_ascii_whitespace();
    let resident: u64 = fields.nth(1)?.parse().ok()?;
    let shared = fields.next()?.parse().ok()?;
    Some([resident, resident.saturating_sub(shared)])
}

#[cfg(test)]
mod tests {
    use std::{thread::sleep, time::Duration};

    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, UpdateKind};

    use super::*;

    #[test]
    fn a_name_can_look_like_other_fields() {
        let text =
            b"42 (a) R 1 (b c) S 7 42 42 0 -1 4194560 1 0 0 0 30 12 0 0 20 0 1 0 5000 1 2 3\n";
        let stat = parse(text).unwrap();
        assert_eq!(stat.name, "a) R 1 (b c");
        assert_eq!((stat.parent, stat.kernel), (Some(7), false));
        assert_eq!((stat.ticks, stat.started), (42, 5_000));
        let kernel = b"2 (kthreadd) S 0 0 0 0 -1 2129984 0 0 0 0 0 1 0 0 20 0 1 0 9 0 0\n";
        let kernel = parse(kernel).unwrap();
        assert!(kernel.kernel && kernel.parent.is_none());
        for broken in [&b""[..], b"1 (a", b"1 )a(", b"1 (a) S 1 2 3"] {
            assert!(parse(broken).is_none());
        }
    }

    #[test]
    fn private_memory_leaves_out_what_is_shared() {
        assert_eq!(
            parse_pages(b"6706 4290 2804 16 0 1500 0"),
            Some([4_290, 1_486])
        );
        assert_eq!(parse_pages(b"0 0 0 0 0 0 0"), Some([0, 0]), "the kernel's");
        assert_eq!(
            parse_pages(b"10 5 7"),
            Some([5, 0]),
            "read while it changed"
        );
        assert_eq!(parse_pages(b"10 5"), None);
    }

    #[test]
    fn only_bytes_of_drives_count() {
        let text = b"rchar: 9\nwchar: 8\nsyscr: 7\nsyscw: 6\nread_bytes: 4096\nwrite_bytes: 0\n\
            cancelled_write_bytes: 5\n";
        assert_eq!(parse_files(text), Some([4_096, 0]));
        assert_eq!(parse_files(b""), None, "hidden");
    }

    #[test]
    fn a_process_that_goes_on_as_another_program_gets_its_name() {
        let mut child = std::process::Command::new("sh")
            .args(["-c", "read line; exec sleep 30"])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let (pid, waiting) = (child.id(), child.stdin.take());
        let mut processes = Processes::new();
        let mut look = || {
            let all = processes.read("", 0.0).unwrap();
            let found = all.into_iter().find(|one| one.key.pid == pid);
            let found = found.unwrap();
            (found.key, found.name, found.program.unwrap().path.clone())
        };
        let until = |look: &mut dyn FnMut() -> (ProcessKey, Arc<str>, Arc<str>), name: &str| {
            for _ in 0..100 {
                let found = look();
                if &*found.1 == name {
                    return found;
                }
                sleep(Duration::from_millis(50));
            }
            panic!("it never became {name}");
        };
        let (key, _, shell) = until(&mut look, "sh");
        // Ends the wait of the shell.
        drop(waiting);
        let (after, _, program) = until(&mut look, "sleep");
        assert_eq!(after, key, "still the same process");
        assert_ne!(program, shell);
        assert_eq!(start_of(key.pid), Some(key.started));
        assert_eq!(crate::end_processes(&[key]), Ok(()));
        child.wait().unwrap();
        for ended in [&[key][..], &[key, key]] {
            assert!(crate::end_processes(ended).is_err(), "nothing was ended");
        }
    }

    #[test]
    fn processes_are_the_same_as_those_of_sysinfo() {
        let stat = || fs::read_to_string("/proc/stat").unwrap();
        let mut processes = Processes::new();
        let first = processes.read(&stat(), 0.0).unwrap();
        assert!(
            first
                .iter()
                .all(|one| one.usage.cpu.is_none() && one.usage.read.is_none()),
            "rates need two passes"
        );
        // Works for a moment, so that there is something to measure.
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_millis(200) {
            std::hint::spin_loop();
        }
        sleep(Duration::from_millis(50));
        let second = processes.read(&stat(), 0.25).unwrap();
        let mut system = System::new().unwrap();
        let kind = ProcessRefreshKind::nothing()
            .with_memory()
            .with_exe(UpdateKind::Always)
            .without_tasks();
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
        let mut same = 0;
        for one in &second {
            let pid = sysinfo::Pid::from_u32(one.key.pid);
            // Others can end or start meanwhile.
            let Some(other) = system.process(pid) else {
                continue;
            };
            if other.start_time() != one.key.started {
                continue;
            }
            same += 1;
            assert_eq!(one.parent, other.parent().map(|parent| parent.as_u32()));
        }
        assert!(same * 10 >= second.len() * 9, "{same} of {}", second.len());
        let own = |list: &[ProcessSample]| {
            let own = list.iter().find(|one| one.key.pid == std::process::id());
            own.unwrap().clone()
        };
        let own = own(&second);
        let other = system.process(sysinfo::Pid::from_u32(own.key.pid)).unwrap();
        assert_eq!(own.key.started, other.start_time());
        let file = other.exe().unwrap().to_string_lossy();
        assert_eq!(*own.program.unwrap().path, *file);
        assert!(own.usage.cpu.unwrap() > 0.0);
        assert!(own.usage.read.is_some() && own.usage.write.is_some());
        let (memory, private) = (own.usage.memory.unwrap(), own.private.unwrap());
        assert!(0 < private && private <= memory);
        assert!(memory.abs_diff(other.memory()) < 64 << 20);
    }
}
