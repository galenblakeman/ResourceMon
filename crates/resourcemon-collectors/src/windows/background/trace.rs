//! A live session of Windows' event tracing, which hands events to something that counts them.

use std::{ffi::c_void, sync::Arc, thread::JoinHandle};

use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, WIN32_ERROR},
        System::Diagnostics::Etw::{
            CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, EVENT_CONTROL_CODE_ENABLE_PROVIDER,
            EVENT_RECORD, EVENT_TRACE_CONTROL, EVENT_TRACE_CONTROL_FLUSH,
            EVENT_TRACE_CONTROL_QUERY, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_FLAG,
            EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE,
            EVENT_TRACE_SYSTEM_LOGGER_MODE, EnableTraceEx2, OpenTraceW,
            PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_RAW_TIMESTAMP,
            PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE, ProcessTrace, StartTraceW,
            TRACE_LEVEL_INFORMATION, WNODE_FLAG_TRACED_GUID,
        },
        System::Performance::QueryPerformanceCounter,
    },
    core::{GUID, PCWSTR, PWSTR},
};

use super::wide;

/// Where events come from.
pub enum Source {
    /// A provider, and which of its events.
    Provider(GUID, u64),
    /// The kernel itself.
    Kernel(EVENT_TRACE_FLAG),
}

/// What an event is and says.
pub struct Event<'a> {
    pub provider: GUID,
    /// For events of a provider.
    pub id: u16,
    /// For events of the kernel, whose `id` is zero.
    pub opcode: u8,
    /// When it happened, see `clock`.
    pub at: i64,
    data: &'a [u8],
}

impl<'a> Event<'a> {
    #[cfg(test)]
    pub fn new(provider: GUID, id: u16, opcode: u8, data: &'a [u8]) -> Self {
        Self {
            provider,
            id,
            opcode,
            at: 0,
            data,
        }
    }

    pub fn u32(&self, at: usize) -> Option<u32> {
        Some(u32::from_le_bytes(*self.data.get(at..)?.first_chunk()?))
    }

    pub fn u64(&self, at: usize) -> Option<u64> {
        Some(u64::from_le_bytes(*self.data.get(at..)?.first_chunk()?))
    }
}

/// The time now, on the clock that stamps the events. Unlike the time of day, nobody sets it.
pub fn clock() -> i64 {
    let mut now = 0;
    // SAFETY: the number outlives the call, which cannot fail on any Windows since XP.
    let _ = unsafe { QueryPerformanceCounter(&mut now) };
    now
}

/// Gets every event, on the thread of the session.
pub trait Count: Send + Sync + 'static {
    fn count(&self, event: &Event<'_>);
}

pub struct Session<T: Count> {
    name: Vec<u16>,
    reader: PROCESSTRACE_HANDLE,
    thread: Option<JoinHandle<()>>,
    pub counts: Arc<T>,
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
        // Stamps events with the performance counter, see `clock`.
        settings.Wnode.ClientContext = 1;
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

fn control(name: &[u16], what: EVENT_TRACE_CONTROL) -> Option<EVENT_TRACE_PROPERTIES> {
    let mut properties = Properties::new();
    // SAFETY: the name ends with zero, and the settings have room for what comes back.
    let done = unsafe {
        ControlTraceW(
            CONTROLTRACE_HANDLE::default(),
            PCWSTR(name.as_ptr()),
            (&raw mut properties).cast(),
            what,
        )
    };
    (done == ERROR_SUCCESS).then_some(properties.settings)
}

fn check(code: WIN32_ERROR) -> Result<(), String> {
    if code == ERROR_SUCCESS {
        return Ok(());
    }
    Err(windows::core::Error::from_hresult(code.to_hresult()).message())
}

impl<T: Count> Session<T> {
    /// Needs administrator rights.
    pub fn start(name: &str, source: &Source, counts: T) -> Result<Self, String> {
        let mut name = wide(name);
        // Sessions outlive a program that crashed.
        control(&name, EVENT_TRACE_CONTROL_STOP);
        let mut properties = Properties::new();
        if let Source::Kernel(flags) = source {
            properties.settings.LogFileMode |= EVENT_TRACE_SYSTEM_LOGGER_MODE;
            properties.settings.EnableFlags = *flags;
        }
        let mut handle = CONTROLTRACE_HANDLE::default();
        // SAFETY: the name ends with zero, and the settings have room for a copy of it.
        check(unsafe {
            StartTraceW(
                &mut handle,
                PCWSTR(name.as_ptr()),
                (&raw mut properties).cast(),
            )
        })?;
        let mut session = Self {
            reader: PROCESSTRACE_HANDLE {
                Value: INVALID_TRACE,
            },
            thread: None,
            counts: Arc::new(counts),
            name: Vec::new(),
        };
        // From here on, dropping it stops the session.
        std::mem::swap(&mut session.name, &mut name);
        if let Source::Provider(provider, events) = source {
            // SAFETY: the session is open, and the identifier outlives the call.
            check(unsafe {
                EnableTraceEx2(
                    handle,
                    provider,
                    EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
                    TRACE_LEVEL_INFORMATION as u8,
                    *events,
                    0,
                    0,
                    None,
                )
            })?;
        }
        let mut file = EVENT_TRACE_LOGFILEW {
            LoggerName: PWSTR(session.name.as_mut_ptr()),
            Context: Arc::as_ptr(&session.counts).cast_mut().cast(),
            ..Default::default()
        };
        file.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME
            | PROCESS_TRACE_MODE_EVENT_RECORD
            | PROCESS_TRACE_MODE_RAW_TIMESTAMP;
        file.Anonymous2.EventRecordCallback = Some(event::<T>);
        // SAFETY: the name outlives the call. The counts outlive the thread that uses them, see `drop`.
        let reader = unsafe { OpenTraceW(&mut file) };
        if reader.Value == INVALID_TRACE {
            return Err(windows::core::Error::from_thread().message());
        }
        session.reader = reader;
        let thread = std::thread::Builder::new()
            .name("trace".into())
            .spawn(move || {
                // SAFETY: the handle is open. This returns when the session ends.
                let _ = unsafe { ProcessTrace(&[reader], None, None) };
            });
        session.thread = Some(thread.map_err(|error| error.to_string())?);
        Ok(session)
    }

    /// Whether it still counts. Another administrator can end it.
    pub fn runs(&self) -> bool {
        let thread = self.thread.as_ref();
        thread.is_some_and(|thread| !thread.is_finished())
    }

    /// Asks for the events that wait in the buffers. Windows does so only once a second by itself. Some still come only after
    /// the next time, see `Counts`.
    pub fn hand_over(&self) -> bool {
        control(&self.name, EVENT_TRACE_CONTROL_FLUSH).is_some()
    }

    /// How many events, or parts of the buffer, Windows had to throw away since the start.
    pub fn lost(&self) -> Option<u64> {
        let settings = control(&self.name, EVENT_TRACE_CONTROL_QUERY)?;
        Some(u64::from(settings.EventsLost) + u64::from(settings.RealTimeBuffersLost))
    }
}

const INVALID_TRACE: u64 = u64::MAX;

impl<T: Count> Drop for Session<T> {
    fn drop(&mut self) {
        control(&self.name, EVENT_TRACE_CONTROL_STOP);
        if self.reader.Value != INVALID_TRACE {
            // SAFETY: the handle is open and closed only here.
            let _ = unsafe { CloseTrace(self.reader) };
        }
        // Only then may the counts go, which the thread points to.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

unsafe extern "system" fn event<T: Count>(record: *mut EVENT_RECORD) {
    // SAFETY: Windows passes a record that is valid until this function returns.
    let record = unsafe { &*record };
    if record.UserData.is_null() {
        return;
    }
    // SAFETY: `Session` keeps the counts until the thread that runs this has ended.
    let counts = unsafe { &*record.UserContext.cast::<T>() };
    // SAFETY: Windows says how many bytes there are.
    let data = unsafe {
        std::slice::from_raw_parts(
            record.UserData.cast_const().cast::<c_void>().cast::<u8>(),
            record.UserDataLength.into(),
        )
    };
    let header = &record.EventHeader;
    counts.count(&Event {
        provider: header.ProviderId,
        id: header.EventDescriptor.Id,
        opcode: header.EventDescriptor.Opcode,
        at: header.TimeStamp,
        data,
    });
}

#[cfg(test)]
mod tests {
    use std::{
        sync::Mutex,
        time::{Duration, Instant},
    };

    use windows::Win32::System::Diagnostics::Etw::EVENT_TRACE_FLAG_THREAD;

    use super::*;

    /// The first and the last time.
    struct Times(Mutex<Option<(i64, i64)>>);

    impl Count for Times {
        fn count(&self, event: &Event<'_>) {
            let mut times = self.0.lock().unwrap();
            let (first, last) = times.unwrap_or((event.at, event.at));
            *times = Some((first.min(event.at), last.max(event.at)));
        }
    }

    /// Only for administrators. Everyone else gets an error.
    #[test]
    fn events_have_the_time_of_our_clock() {
        let before = clock();
        let source = Source::Kernel(EVENT_TRACE_FLAG_THREAD);
        let Ok(session) = Session::start("ResourceMon time test", &source, Times(Mutex::new(None)))
        else {
            return;
        };
        let began = Instant::now();
        let mut times = None;
        while times.is_none() && began.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(200));
            session.hand_over();
            times = *session.counts.0.lock().unwrap();
        }
        let (first, last) = times.expect("threads run all the time");
        assert!(
            before <= first && last <= clock(),
            "{before} {first} {last}"
        );
    }
}
