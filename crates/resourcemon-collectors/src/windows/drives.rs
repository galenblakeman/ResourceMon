//! Temperatures of drives, and what NVMe drives say about their health.
#![allow(unsafe_code)]

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, SyncSender},
    },
    time::{Duration, Instant},
};

use super::wide;
use resourcemon_core::DiskHealth;
use windows::{
    Win32::{
        Foundation::HANDLE,
        Storage::FileSystem::{
            CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
            GetDriveTypeW, GetLogicalDrives, OPEN_EXISTING,
        },
        System::{
            IO::DeviceIoControl,
            Ioctl::{
                IOCTL_STORAGE_QUERY_PROPERTY, StorageDeviceProtocolSpecificProperty,
                StorageDeviceTemperatureProperty, VOLUME_DISK_EXTENTS,
            },
            Power::GetDevicePowerState,
        },
    },
    core::{BOOL, Owned, PCWSTR},
};

/// They change slowly, and asking costs the drive some work.
const INTERVAL: Duration = Duration::from_secs(30);
/// Not in the `windows` crate.
const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;
const FIXED: u32 = 3;
const NVME: u32 = 3;
const NVME_LOG: u32 = 2;
const HEALTH_LOG: u32 = 2;
/// The question, the header of the answer, and the log.
const HEALTH_ANSWER: usize = 8 + 40;

#[derive(Debug, Clone, Copy, Default)]
pub struct Drive {
    pub temperature: Option<f32>,
    pub health: Option<DiskHealth>,
}

/// Asked on a thread of its own, because a drive can take long to answer. The same one each time, because NVIDIA's OpenGL
/// driver loses memory with threads that come and go.
#[derive(Default)]
pub struct Drives {
    found: Arc<Mutex<HashMap<String, Drive>>>,
    ask: Option<SyncSender<()>>,
    asked: Option<Instant>,
}

impl Drives {
    /// The last answers by volume, such as `C:`.
    pub fn read(&mut self) -> HashMap<String, Drive> {
        let due = self.asked.is_none_or(|asked| asked.elapsed() >= INTERVAL);
        if due {
            self.asked = Some(Instant::now());
            let ask = self.ask.get_or_insert_with(|| start(self.found.clone()));
            // A full queue means that a drive has not answered yet.
            let _ = ask.try_send(());
        }
        let found = self.found.lock().unwrap_or_else(PoisonError::into_inner);
        found.clone()
    }
}

/// Ends when what it returns is dropped.
fn start(found: Arc<Mutex<HashMap<String, Drive>>>) -> SyncSender<()> {
    let (sender, asked) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        for () in asked {
            let drives = volumes().filter_map(|volume| Some((volume.clone(), ask(&volume)?)));
            let drives = drives.collect();
            *found.lock().unwrap_or_else(PoisonError::into_inner) = drives;
        }
    });
    sender
}

fn volumes() -> impl Iterator<Item = String> {
    // SAFETY: has no preconditions.
    let letters = unsafe { GetLogicalDrives() };
    let present = (0..26u8).filter(move |index| letters >> index & 1 == 1);
    let names = present.map(|index| format!("{}:", char::from(b'A' + index)));
    names.filter(|name| {
        let root = wide(&format!("{name}\\"));
        // SAFETY: the text ends with zero and outlives the call.
        unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) == FIXED }
    })
}

/// Opens a volume without any access rights, which allows questions only.
fn open(volume: &str) -> Option<Owned<HANDLE>> {
    let path = wide(&format!(r"\\.\{volume}"));
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
    let none = FILE_FLAGS_AND_ATTRIBUTES(0);
    // SAFETY: the text ends with zero and outlives the call. Without any access rights, nothing can be read or changed.
    let opened = unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            0,
            share,
            None,
            OPEN_EXISTING,
            none,
            None,
        )
    };
    // SAFETY: the handle belongs to this value alone.
    Some(unsafe { Owned::new(opened.ok()?) })
}

/// The part of a physical disk that a volume is, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Extent {
    pub disk: u32,
    pub from: u64,
    pub to: u64,
}

impl Extent {
    pub fn contains(&self, disk: u32, place: u64) -> bool {
        disk == self.disk && (self.from..self.to).contains(&place)
    }
}

/// Where the volumes are, by letter. One that is spread over several disks is left out.
pub fn extents() -> Vec<(char, Extent)> {
    let volumes = volumes().filter_map(|volume| Some((volume.chars().next()?, extent(&volume)?)));
    volumes.collect()
}

fn extent(volume: &str) -> Option<Extent> {
    let handle = open(volume)?;
    let mut answer = VOLUME_DISK_EXTENTS::default();
    let mut length = 0;
    // SAFETY: the handle is open, and the answer has its size and outlives the call.
    unsafe {
        DeviceIoControl(
            *handle,
            IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
            None,
            0,
            Some((&raw mut answer).cast()),
            size_of_val(&answer) as u32,
            Some(&mut length),
            None,
        )
    }
    .ok()?;
    let [part] = answer.Extents;
    let (from, size) = (part.StartingOffset, part.ExtentLength);
    let whole = answer.NumberOfDiskExtents == 1 && length as usize == size_of_val(&answer);
    let from = u64::try_from(from).ok().filter(|_| whole)?;
    let to = from.checked_add(u64::try_from(size).ok()?)?;
    // A drive without a medium says that it has no length.
    (from < to).then_some(Extent {
        disk: part.DiskNumber,
        from,
        to,
    })
}

fn ask(volume: &str) -> Option<Drive> {
    let handle = open(volume)?;
    let mut awake = BOOL(1);
    // SAFETY: the handle is open and the answer outlives the call.
    let known = unsafe { GetDevicePowerState(*handle, &mut awake) }.as_bool();
    // A question would wake a drive that sleeps.
    if known && !awake.as_bool() {
        return None;
    }
    let question = [StorageDeviceTemperatureProperty.0 as u32, 0, 0];
    let mut answer = [0u32; 128];
    let length = query(*handle, &question, &mut answer);
    let temperature = temperature(&bytes(&answer)[..length]);

    let mut question = [0u32; 12];
    question[0] = StorageDeviceProtocolSpecificProperty.0 as u32;
    // The kind of drive, the kind of data, which, a part of it, where it is after this header, and its length.
    question[2..8].copy_from_slice(&[NVME, NVME_LOG, HEALTH_LOG, 0, 40, 512]);
    let mut answer = [0u32; (HEALTH_ANSWER + 512) / 4];
    let length = query(*handle, &question, &mut answer);
    let health = health(&bytes(&answer)[..length]);
    (temperature.is_some() || health.is_some()).then_some(Drive {
        temperature,
        health,
    })
}

/// Returns how many bytes of the answer are filled.
fn query(handle: HANDLE, question: &[u32], answer: &mut [u32]) -> usize {
    let mut length = 0;
    // SAFETY: both buffers and their sizes match and outlive the call.
    let result = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(question.as_ptr().cast()),
            size_of_val(question) as u32,
            Some(answer.as_mut_ptr().cast()),
            size_of_val(answer) as u32,
            Some(&mut length),
            None,
        )
    };
    match result {
        Ok(()) => (length as usize).min(size_of_val(answer)),
        Err(_) => 0,
    }
}

fn bytes(numbers: &[u32]) -> Vec<u8> {
    numbers
        .iter()
        .flat_map(|number| number.to_ne_bytes())
        .collect()
}

/// From a `STORAGE_TEMPERATURE_DATA_DESCRIPTOR`: the first sensor is that of the whole drive.
fn temperature(answer: &[u8]) -> Option<f32> {
    let number = |at: usize| Some(i16::from_le_bytes([*answer.get(at)?, *answer.get(at + 1)?]));
    let (count, celsius) = (number(12)?, number(26)?);
    // Drives without a sensor give the lowest number, or zero.
    (count > 0 && 0 < celsius && celsius < 150).then_some(f32::from(celsius))
}

/// From a `STORAGE_PROTOCOL_DATA_DESCRIPTOR` with the health log of NVMe behind it.
fn health(answer: &[u8]) -> Option<DiskHealth> {
    let log = answer.get(HEALTH_ANSWER..HEALTH_ANSWER + 512)?;
    let kelvin = u16::from_le_bytes([log[1], log[2]]);
    // An empty log is no log.
    (kelvin != 0).then_some(DiskHealth {
        warning: log[0] != 0,
        spare_percent: log[3].min(100),
        used_percent: log[5],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_of_drives_are_read() {
        let mut answer = vec![0u8; 72];
        answer[12] = 1;
        answer[26..28].copy_from_slice(&45i16.to_le_bytes());
        assert_eq!(temperature(&answer), Some(45.0));
        answer[26..28].copy_from_slice(&i16::MIN.to_le_bytes());
        assert_eq!(temperature(&answer), None, "not reported");
        assert_eq!(temperature(&answer[..20]), None, "cut off");
        assert_eq!(temperature(&[]), None);

        let mut answer = vec![0u8; HEALTH_ANSWER + 512];
        assert_eq!(health(&answer), None, "empty");
        answer[HEALTH_ANSWER..HEALTH_ANSWER + 6].copy_from_slice(&[4, 0x3E, 1, 90, 10, 120]);
        let read = health(&answer).unwrap();
        assert_eq!((read.used_percent, read.spare_percent), (120, 90));
        assert!(read.warning);
        assert_eq!(health(&answer[..HEALTH_ANSWER + 511]), None, "cut off");
    }

    #[test]
    fn real_drives_answer_sensibly() {
        assert!(volumes().any(|volume| volume == "C:"));
        // Virtual machines have none of this.
        for volume in volumes() {
            if let Some(temperature) = ask(&volume).and_then(|drive| drive.temperature) {
                assert!((1.0..150.0).contains(&temperature), "{volume}");
            }
        }
        assert!(ask("1:").is_none());
        assert!(extent("1:").is_none());
        // A computer can have its system on several disks, but then the others are still sensible.
        for (letter, extent) in extents() {
            assert!(
                letter.is_ascii_uppercase() && extent.from < extent.to,
                "{letter}: {extent:?}"
            );
            assert!(extent.contains(extent.disk, extent.from));
            assert!(!extent.contains(extent.disk, extent.to));
        }
    }
}
