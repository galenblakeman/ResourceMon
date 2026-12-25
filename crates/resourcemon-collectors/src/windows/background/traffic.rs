//! Bytes that each process receives and sends, counted from the network events of Windows.

use std::{
    collections::HashMap,
    ffi::c_void,
    sync::{Arc, Mutex, PoisonError},
    thread::JoinHandle,
};

use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, WIN32_ERROR},
        System::Diagnostics::Etw::{
            CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, EVENT_CONTROL_CODE_ENABLE_PROVIDER,
            EVENT_RECORD, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES,
            EVENT_TRACE_REAL_TIME_MODE, EnableTraceEx2, OpenTraceW,
            PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE,
            ProcessTrace, StartTraceW, TRACE_LEVEL_INFORMATION, WNODE_FLAG_TRACED_GUID,
        },
    },
    core::{GUID, PCWSTR, PWSTR},
};

use super::wide;

/// `Microsoft-Windows-Kernel-Network`.
const PROVIDER: GUID = GUID::from_u128(0x7dd42a49_5329_4832_8dfd_43d979153a88);
const IPV4_AND_IPV6: u64 = 0x10 | 0x20;
const MAX_PROCESSES: usize = 8_192;

/// Received and sent, by process ID.
type Totals = Mutex<HashMap<u32, (u64, u64)>>;

pub struct Traffic {
    name: Vec<u16>,
    reader: PROCESSTRACE_HANDLE,
    thread: Option<JoinHandle<()>>,
    totals: Arc<Totals>,
}

/// The settings of a session, with room behind them for its name.
#[repr(C)]
struct Properties {
    settings: EVENT_TRACE_PROPERTIES,
    name: [u16; 128],
}

impl Properties {
    fn new() -> Self {
        let mut properties = Self {
            settings: EVENT_TRACE_PROPERTIES::default(),
            name: [0; 128],
        };
        let settings = &mut properties.settings;
        settings.Wnode.BufferSize = size_of::<Self>() as u32;
        settings.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        settings.LoggerNameOffset = std::mem::offset_of!(Self, name) as u32;
        // At most 4 MiB, handed over at least once a second.
        settings.BufferSize = 64;
        settings.MinimumBuffers = 8;
        settings.MaximumBuffers = 64;
        settings.FlushTimer = 1;
        settings.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        properties
    }
}

fn stop(name: &[u16]) {
    let mut properties = Properties::new();
    // SAFETY: the name ends with zero, and the settings have room for what comes back.
    let _ = unsafe {
        ControlTraceW(
            CONTROLTRACE_HANDLE::default(),
            PCWSTR(name.as_ptr()),
            (&raw mut properties).cast(),
            EVENT_TRACE_CONTROL_STOP,
        )
    };
}

fn check(code: WIN32_ERROR) -> Result<(), String> {
    if code == ERROR_SUCCESS {
        return Ok(());
    }
    Err(windows::core::Error::from_hresult(code.to_hresult()).message())
}

impl Traffic {
    /// Needs administrator rights.
    pub fn start(name: &str) -> Result<Self, String> {
        let mut name = wide(name);
        // Sessions outlive a program that crashed.
        stop(&name);
        let mut properties = Properties::new();
        let mut session = CONTROLTRACE_HANDLE::default();
        // SAFETY: the name ends with zero, and the settings have room for a copy of it.
        check(unsafe {
            StartTraceW(
                &mut session,
                PCWSTR(name.as_ptr()),
                (&raw mut properties).cast(),
            )
        })?;
        let mut traffic = Self {
            reader: PROCESSTRACE_HANDLE {
                Value: INVALID_TRACE,
            },
            thread: None,
            totals: Arc::default(),
            name: Vec::new(),
        };
        // From here on, dropping it stops the session.
        std::mem::swap(&mut traffic.name, &mut name);
        // SAFETY: the session is open, and the identifier outlives the call.
        check(unsafe {
            EnableTraceEx2(
                session,
                &PROVIDER,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
                TRACE_LEVEL_INFORMATION as u8,
                IPV4_AND_IPV6,
                0,
                0,
                None,
            )
        })?;
        let mut file = EVENT_TRACE_LOGFILEW {
            LoggerName: PWSTR(traffic.name.as_mut_ptr()),
            Context: Arc::as_ptr(&traffic.totals).cast_mut().cast(),
            ..Default::default()
        };
        file.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        file.Anonymous2.EventRecordCallback = Some(event);
        // SAFETY: the name outlives the call. The totals outlive the thread that uses them, see `drop`.
        let reader = unsafe { OpenTraceW(&mut file) };
        if reader.Value == INVALID_TRACE {
            return Err(windows::core::Error::from_thread().message());
        }
        traffic.reader = reader;
        let thread = std::thread::Builder::new()
            .name("traffic".into())
            .spawn(move || {
                // SAFETY: the handle is open. This returns when the session ends.
                let _ = unsafe { ProcessTrace(&[reader], None, None) };
            });
        traffic.thread = Some(thread.map_err(|error| error.to_string())?);
        Ok(traffic)
    }

    /// Bytes since the start. `None` once the counting has ended, which another administrator can cause.
    pub fn read(&self) -> Option<HashMap<u32, (u64, u64)>> {
        let runs = self
            .thread
            .as_ref()
            .is_some_and(|thread| !thread.is_finished());
        let totals = self.totals.lock().unwrap_or_else(PoisonError::into_inner);
        runs.then(|| totals.clone())
    }

    /// Forgets processes that have ended.
    pub fn keep(&self, runs: impl Fn(u32) -> bool) {
        let mut totals = self.totals.lock().unwrap_or_else(PoisonError::into_inner);
        totals.retain(|pid, _| runs(*pid));
    }
}

const INVALID_TRACE: u64 = u64::MAX;

impl Drop for Traffic {
    fn drop(&mut self) {
        stop(&self.name);
        if self.reader.Value != INVALID_TRACE {
            // SAFETY: the handle is open and closed only here.
            let _ = unsafe { CloseTrace(self.reader) };
        }
        // Only then may the totals go, which the thread points to.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

unsafe extern "system" fn event(record: *mut EVENT_RECORD) {
    // SAFETY: Windows passes a record that is valid until this function returns.
    let record = unsafe { &*record };
    // SAFETY: `Traffic` keeps the totals until the thread that runs this has ended.
    let totals = unsafe { &*record.UserContext.cast::<Totals>() };
    if record.EventHeader.ProviderId != PROVIDER || record.UserData.is_null() {
        return;
    }
    // SAFETY: Windows says how many bytes there are.
    let data = unsafe {
        std::slice::from_raw_parts(
            record.UserData.cast_const().cast::<c_void>().cast::<u8>(),
            record.UserDataLength.into(),
        )
    };
    count(totals, record.EventHeader.EventDescriptor.Id, data);
}

/// The events for TCP and UDP, version 4 and 6, all begin with the process ID and the number of bytes.
fn count(totals: &Totals, id: u16, data: &[u8]) {
    let sent = match id {
        10 | 26 | 42 | 58 => true,
        11 | 27 | 43 | 59 => false,
        _ => return,
    };
    let number = |at| Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?));
    let (Some(pid), Some(bytes)) = (number(0), number(4)) else {
        return;
    };
    let mut totals = totals.lock().unwrap_or_else(PoisonError::into_inner);
    if totals.len() >= MAX_PROCESSES && !totals.contains_key(&pid) {
        return;
    }
    let total = totals.entry(pid).or_default();
    let side = if sent { &mut total.1 } else { &mut total.0 };
    *side = side.saturating_add(bytes.into());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_added_to_their_process() {
        let totals = Totals::default();
        let data = |pid: u32, bytes: u32| {
            let mut data = pid.to_le_bytes().to_vec();
            data.extend(bytes.to_le_bytes());
            data.extend([9; 12]);
            data
        };
        for (id, pid, bytes) in [
            (10, 4, 100),
            (58, 4, 1),
            (11, 4, 7),
            (43, 8, 5),
            (12, 4, 900),
        ] {
            count(&totals, id, &data(pid, bytes));
        }
        count(&totals, 10, &[1, 2, 3, 4, 5]);
        let expected = HashMap::from([(4, (7, 101)), (8, (5, 0))]);
        assert_eq!(*totals.lock().unwrap(), expected);
    }

    #[test]
    fn counting_works_or_says_why_not() {
        // Administrators get numbers, everyone else an error.
        match Traffic::start("ResourceMon test") {
            Ok(traffic) => assert!(traffic.read().is_some()),
            Err(error) => assert!(!error.is_empty()),
        }
    }
}
