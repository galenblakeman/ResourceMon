//! Every process in one system call.
//!
//! Opening each process instead, as `sysinfo` does, is slower and fails for protected processes, which would
//! then look idle to a user without administrator rights.
#![allow(unsafe_code)]

use std::{
    collections::HashMap,
    mem::{offset_of, size_of_val},
    ptr,
    sync::Arc,
    time::Instant,
};

use ntapi::ntexapi::{
    NtQuerySystemInformation, SYSTEM_PROCESS_INFORMATION, SystemProcessInformation,
};
use resourcemon_core::{ProcessKey, ProcessSample, Usage};

const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;

/// Windows counts CPU time in units of 100 nanoseconds.
const TICKS_PER_SECOND: f64 = 10_000_000.0;

/// About 100,000 threads. Stops a bad size from exhausting memory.
const MAX_BUFFER_BYTES: usize = 64 * 1024 * 1024;

pub struct ProcessReader {
    logical_processors: f64,
    /// Reused between passes. `u64` gives the alignment the records need.
    buffer: Vec<u64>,
    previous: HashMap<ProcessKey, Baseline>,
    last_pass: Option<Instant>,
}

struct Baseline {
    cpu_ticks: u64,
    read: u64,
    written: u64,
    name: Arc<str>,
}

/// One process as Windows reports it.
#[derive(Debug, PartialEq)]
struct Record<'a> {
    key: ProcessKey,
    cpu_ticks: u64,
    working_set: u64,
    private: u64,
    read: u64,
    written: u64,
    parent: u32,
    threads: u32,
    handles: u32,
    /// UTF-16.
    name: &'a [u16],
}

impl ProcessReader {
    pub fn new(logical_processors: usize) -> Self {
        Self {
            logical_processors: logical_processors as f64,
            buffer: vec![0; 64 * 1024],
            previous: HashMap::new(),
            last_pass: None,
        }
    }

    pub fn read(&mut self) -> Option<Vec<ProcessSample>> {
        let length = self.query()?;
        let now = Instant::now();
        let seconds = self
            .last_pass
            .replace(now)
            .map(|last| (now - last).as_secs_f64());
        let capacity = seconds
            .map(|seconds| seconds * TICKS_PER_SECOND * self.logical_processors)
            .filter(|capacity| *capacity > 0.0);

        let mut current = HashMap::with_capacity(self.previous.len() + 16);
        let mut samples = Vec::with_capacity(self.previous.len() + 16);
        for record in Records::new(&self.buffer, length) {
            // PID 0 is the time nothing ran.
            if record.key.pid == 0 {
                continue;
            }
            let before = self.previous.remove(&record.key);
            let cpu = before.as_ref().and_then(|before| {
                let ticks = record.cpu_ticks.checked_sub(before.cpu_ticks)?;
                Some((100.0 * ticks as f64 / capacity?).clamp(0.0, 100.0) as f32)
            });
            let rate = |now: u64, before: Option<u64>| {
                let seconds = seconds.filter(|seconds| *seconds > 0.0)?;
                Some(now.checked_sub(before?)? as f64 / seconds)
            };
            let read = rate(record.read, before.as_ref().map(|before| before.read));
            let write = rate(record.written, before.as_ref().map(|before| before.written));
            let name = before.map_or_else(|| process_name(&record), |before| before.name);
            samples.push(ProcessSample {
                key: record.key,
                parent: Some(record.parent).filter(|pid| *pid != 0),
                name: name.clone(),
                private: Some(record.private),
                usage: Usage {
                    cpu,
                    memory: Some(record.working_set),
                    read,
                    write,
                    threads: Some(record.threads),
                    handles: Some(record.handles),
                    ..Default::default()
                },
                ..Default::default()
            });
            let baseline = Baseline {
                cpu_ticks: record.cpu_ticks,
                read: record.read,
                written: record.written,
                name,
            };
            current.insert(record.key, baseline);
        }
        self.previous = current;
        Some(samples)
    }

    /// Fills the buffer and returns how many bytes Windows wrote.
    fn query(&mut self) -> Option<usize> {
        // Threads can appear between learning the size and reading, so allow a few attempts.
        for _ in 0..5 {
            let bytes = size_of_val(self.buffer.as_slice());
            let mut needed = 0;
            // SAFETY: the pointer and size describe `buffer`, and `needed` outlives the call.
            let status = unsafe {
                NtQuerySystemInformation(
                    SystemProcessInformation,
                    self.buffer.as_mut_ptr().cast(),
                    bytes as u32,
                    &mut needed,
                )
            };
            let needed = needed as usize;
            if status >= 0 {
                return Some(needed.min(bytes));
            }
            if status != STATUS_INFO_LENGTH_MISMATCH || needed > MAX_BUFFER_BYTES {
                tracing::warn!("process list unavailable: {status:#x}");
                return None;
            }
            // An eighth more than needed, so that a few new threads do not force another resize.
            let words = needed.max(bytes).div_ceil(8);
            self.buffer.resize(words + words / 8, 0);
        }
        None
    }
}

fn process_name(record: &Record) -> Arc<str> {
    if record.name.is_empty() {
        return format!("Process {}", record.key.pid).into();
    }
    String::from_utf16_lossy(record.name).into()
}

/// Walks the variable-length records in a buffer. Offsets and pointers in it are checked, not trusted.
struct Records<'a> {
    bytes: &'a [u8],
    offset: Option<usize>,
}

impl<'a> Records<'a> {
    fn new(buffer: &'a [u64], length: usize) -> Self {
        let length = length.min(size_of_val(buffer));
        // SAFETY: the bytes lie within `buffer`, and any initialized `u64` is eight valid bytes.
        let bytes = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast(), length) };
        Self {
            bytes,
            offset: Some(0),
        }
    }

    /// The text at an address the record holds, if it lies wholly inside the buffer.
    fn text(&self, address: usize, bytes: usize) -> &'a [u16] {
        let inside = address
            .checked_sub(self.bytes.as_ptr() as usize)
            .and_then(|start| self.bytes.get(start..start.checked_add(bytes)?));
        // SAFETY: any two bytes are a valid `u16`. `align_to` leaves out misaligned ends, which a valid record lacks.
        inside.map_or(&[], |text| unsafe { text.align_to::<u16>() }.1)
    }
}

impl<'a> Iterator for Records<'a> {
    type Item = Record<'a>;

    fn next(&mut self) -> Option<Record<'a>> {
        let offset = self.offset.take()?;
        // The thread list that ends each record is not read, and can be empty.
        let header = offset_of!(SYSTEM_PROCESS_INFORMATION, Threads);
        let record = self.bytes.get(offset..)?.get(..header)?;
        let record: *const SYSTEM_PROCESS_INFORMATION = record.as_ptr().cast();
        macro_rules! field {
            ($type:ty, $name:ident) => {
                // SAFETY: every field before `Threads` lies in the slice checked above. All of them are plain
                // integers or pointers, for which any bytes are valid, and the read allows any alignment.
                unsafe { ptr::read_unaligned(ptr::addr_of!((*record).$name).cast::<$type>()) }
            };
        }
        let next = field!(u32, NextEntryOffset) as usize;
        self.offset = (next != 0).then(|| offset.saturating_add(next));
        let name = field!(ntapi::winapi::shared::ntdef::UNICODE_STRING, ImageName);
        Some(Record {
            key: ProcessKey {
                pid: field!(usize, UniqueProcessId) as u32,
                started: field!(u64, CreateTime),
            },
            cpu_ticks: field!(u64, UserTime).saturating_add(field!(u64, KernelTime)),
            working_set: field!(usize, WorkingSetSize) as u64,
            private: field!(usize, PrivatePageCount) as u64,
            read: field!(u64, ReadTransferCount),
            written: field!(u64, WriteTransferCount),
            parent: field!(usize, InheritedFromUniqueProcessId) as u32,
            threads: field!(u32, NumberOfThreads),
            handles: field!(u32, HandleCount),
            name: self.text(name.Buffer as usize, name.Length.into()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: usize = offset_of!(SYSTEM_PROCESS_INFORMATION, Threads);

    #[test]
    fn finds_this_process_and_measures_its_work() {
        let mut reader = ProcessReader::new(1);
        let find = |samples: Vec<ProcessSample>| {
            samples
                .into_iter()
                .find(|sample| sample.key.pid == std::process::id())
                .unwrap()
        };
        let first = find(reader.read().unwrap());
        assert_eq!(first.usage.cpu, None);
        assert_eq!(first.usage.read, None);
        assert!(first.usage.memory.unwrap() > 0);
        assert!(first.private.unwrap() > 0);
        assert!(first.usage.threads.unwrap() > 0 && first.usage.handles.unwrap() > 0);
        assert!(first.parent.is_some());
        assert!(first.name.ends_with(".exe"));

        let started = Instant::now();
        let mut read = 0;
        while started.elapsed().as_millis() < 200 {
            read += std::fs::read(std::env::current_exe().unwrap())
                .unwrap()
                .len();
        }
        let second = find(reader.read().unwrap());
        assert_eq!(second.key, first.key);
        assert!(second.usage.cpu.unwrap() > 0.0);
        // The pass took at least as long as the reading, and well under a minute.
        assert!(second.usage.read.unwrap() > read as f64 / 60.0);
        assert!(Arc::ptr_eq(&first.name, &second.name));
    }

    #[test]
    fn grows_a_buffer_that_is_too_small() {
        let mut reader = ProcessReader::new(1);
        reader.buffer = vec![0; 1];
        assert!(reader.read().unwrap().len() > 1);
    }

    #[test]
    fn walks_records_and_stops_at_a_truncated_one() {
        let stride = HEADER.next_multiple_of(8);
        let mut buffer = vec![0_u64; 2 * stride / 8];
        buffer[0] = stride as u64;
        buffer[offset_of!(SYSTEM_PROCESS_INFORMATION, UniqueProcessId) / 8] = 7;
        let pids = |length| {
            Records::new(&buffer, length)
                .map(|record| record.key.pid)
                .collect::<Vec<_>>()
        };
        assert_eq!(pids(2 * stride), [7, 0]);
        assert_eq!(pids(2 * stride - 8), [7]);
        assert!(pids(8).is_empty());
        assert!(pids(0).is_empty());
    }

    #[test]
    fn corrupt_offsets_and_pointers_stay_inside_the_buffer() {
        for fill in [u64::MAX, 0x0101_0101_0101_0101, 1] {
            let buffer = vec![fill; 4 * HEADER / 8];
            for record in Records::new(&buffer, size_of_val(buffer.as_slice())).take(10_000) {
                assert!(record.name.is_empty());
            }
        }
    }
}
