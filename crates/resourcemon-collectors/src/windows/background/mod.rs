//! The optional service. It reads what Windows shows only to administrators, and records while the app is closed.
//!
//! It takes no requests. What it knows it writes to a pipe that others can only read, and to its own history.
#![allow(unsafe_code)]

mod board;
mod counts;
mod driver;
pub mod install;
mod options;
mod pipe;
mod processor;
mod requests;
mod trace;
mod traffic;

use std::{
    ffi::c_void,
    sync::{Mutex, OnceLock, PoisonError, mpsc},
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::{ERROR_CALL_NOT_IMPLEMENTED, HLOCAL, LocalFree, NO_ERROR},
        Security::{
            Authorization::{
                ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
            },
            PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
        },
        System::Services::{
            RegisterServiceCtrlHandlerExW, SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP,
            SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP,
            SERVICE_RUNNING, SERVICE_STATUS, SERVICE_STATUS_CURRENT_STATE, SERVICE_STATUS_HANDLE,
            SERVICE_STOP_PENDING, SERVICE_STOPPED, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS,
            SetServiceStatus, StartServiceCtrlDispatcherW,
        },
    },
    core::{PCWSTR, PWSTR},
};

pub use board::Board;
pub use options::Options;
pub use pipe::{Live, Publisher, Reader, Sensors, read};
pub use processor::Processor;
pub use requests::Requests;
pub use trace::clock;
pub use traffic::Traffic;

pub const NAME: &str = "ResourceMonBackground";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Who may do what with something new, from the text form of Windows.
struct Access(PSECURITY_DESCRIPTOR);

impl Access {
    fn new(text: &str) -> windows::core::Result<Self> {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the text ends with zero, and both outlive the call.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(wide(text).as_ptr()),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
        }?;
        Ok(Self(descriptor))
    }

    /// Must not outlive `self`.
    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0.0,
            bInheritHandle: false.into(),
        }
    }
}

impl Drop for Access {
    fn drop(&mut self) {
        // SAFETY: Windows allocated it for this value alone.
        unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

/// Tells the work of the service when to end.
pub struct Stop(mpsc::Receiver<()>);

impl Stop {
    /// Dropping the sender ends the wait.
    pub fn channel() -> (mpsc::Sender<()>, Self) {
        let (sender, receiver) = mpsc::channel();
        (sender, Self(receiver))
    }

    /// Waits, and returns whether the service should end now.
    pub fn wait(&self, longest: Duration) -> bool {
        !matches!(
            self.0.recv_timeout(longest),
            Err(mpsc::RecvTimeoutError::Timeout)
        )
    }
}

/// What the service does until it should stop.
type Work = fn(&Stop) -> Result<(), String>;

static WORK: OnceLock<Work> = OnceLock::new();
static STOPPING: Mutex<Option<mpsc::Sender<()>>> = Mutex::new(None);
static STATUS: OnceLock<usize> = OnceLock::new();

/// Runs as a service, until Windows stops it. Fails if Windows did not start this program as one.
pub fn run(work: Work) -> Result<(), String> {
    let _ = WORK.set(work);
    let mut name = wide(NAME);
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: PWSTR(name.as_mut_ptr()),
            lpServiceProc: Some(main),
        },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    // SAFETY: the table ends with an empty entry and outlives the call, which returns once the service has ended.
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) }.map_err(|error| error.message())
}

unsafe extern "system" fn main(_: u32, _: *mut PWSTR) {
    let (sender, stop) = Stop::channel();
    *STOPPING.lock().unwrap_or_else(PoisonError::into_inner) = Some(sender);
    // SAFETY: the name ends with zero and outlives the call, and the handler lives as long as the program.
    let handle =
        unsafe { RegisterServiceCtrlHandlerExW(PCWSTR(wide(NAME).as_ptr()), Some(control), None) };
    let Ok(handle) = handle else { return };
    let _ = STATUS.set(handle.0 as usize);
    tell(SERVICE_RUNNING, 0);
    // A panic must not pass into Windows, and must count as a failure, so that the service starts again.
    let done = std::panic::catch_unwind(|| WORK.get().map(|work| work(&stop)));
    tell(
        SERVICE_STOPPED,
        u32::from(!matches!(done, Ok(Some(Ok(()))))),
    );
}

unsafe extern "system" fn control(control: u32, _: u32, _: *mut c_void, _: *mut c_void) -> u32 {
    match control {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            tell(SERVICE_STOP_PENDING, 0);
            *STOPPING.lock().unwrap_or_else(PoisonError::into_inner) = None;
            NO_ERROR.0
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR.0,
        _ => ERROR_CALL_NOT_IMPLEMENTED.0,
    }
}

fn tell(state: SERVICE_STATUS_CURRENT_STATE, exit: u32) {
    let Some(handle) = STATUS.get() else { return };
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: if state == SERVICE_RUNNING {
            SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN
        } else {
            0
        },
        dwWin32ExitCode: exit,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: 10_000,
    };
    // SAFETY: the handle came from Windows and stays valid until the program ends.
    let _ = unsafe { SetServiceStatus(SERVICE_STATUS_HANDLE(*handle as _), &status) };
}
