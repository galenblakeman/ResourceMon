//! The list of services, as the Services console of Windows shows it.
#![allow(unsafe_code)]

use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use resourcemon_core::{RUNNING, STOPPED, Service, StartMode};
use windows::{
    Win32::{
        Foundation::ERROR_MORE_DATA,
        System::Services::{
            CloseServiceHandle, ENUM_SERVICE_STATUS_PROCESSW, EnumServicesStatusExW,
            OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfig2W,
            QueryServiceConfigW, SC_ENUM_PROCESS_INFO, SC_HANDLE, SC_MANAGER_CONNECT,
            SC_MANAGER_ENUMERATE_SERVICE, SERVICE_ACCEPT_STOP, SERVICE_AUTO_START, SERVICE_CONFIG,
            SERVICE_CONFIG_DELAYED_AUTO_START_INFO, SERVICE_CONFIG_TRIGGER_INFO,
            SERVICE_CONTINUE_PENDING, SERVICE_DEMAND_START, SERVICE_DISABLED,
            SERVICE_PAUSE_PENDING, SERVICE_PAUSED, SERVICE_QUERY_CONFIG, SERVICE_RUNNING,
            SERVICE_START_PENDING, SERVICE_STATE_ALL, SERVICE_STATUS_CURRENT_STATE,
            SERVICE_STOP_PENDING, SERVICE_WIN32,
        },
    },
    core::{PCWSTR, PWSTR},
};

/// Windows gives at most 256 KiB at a time.
const LIST: usize = 256 << 10;
/// No configuration is longer.
const CONFIG: usize = 8 << 10;
/// Far more than any computer has.
const MAX_SERVICES: usize = 10_000;

/// How long a configuration counts. It rarely changes, and reading all of them takes most of the time.
const CONFIG_AGE: Duration = Duration::from_secs(60);

/// How a service starts, and whether an event starts it too.
type Start = Option<(StartMode, bool)>;

/// Since when they are kept, and those of each service by its name.
static KNOWN: Mutex<Option<(Instant, HashMap<String, Start>)>> = Mutex::new(None);

pub struct Handle(pub SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from one of the open calls below and is closed only here.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

/// A buffer aligned for every structure that Windows writes at its beginning.
struct Buffer(Vec<u64>);

impl Buffer {
    fn new(bytes: usize) -> Self {
        Self(vec![0; bytes / 8])
    }

    fn bytes(&mut self) -> &mut [u8] {
        let length = self.0.len() * 8;
        // SAFETY: the same memory, which has no invalid values as bytes or as numbers.
        unsafe { std::slice::from_raw_parts_mut(self.0.as_mut_ptr().cast(), length) }
    }
}

pub fn read() -> Option<Vec<Service>> {
    let access = SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE;
    // SAFETY: no pointers are passed.
    let manager = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), access) };
    let manager = manager.inspect_err(|error| tracing::warn!("services unavailable: {error}"));
    let manager = Handle(manager.ok()?);
    let mut buffer = Buffer::new(LIST);
    let mut services = Vec::new();
    let mut resume = 0;
    while services.len() < MAX_SERVICES {
        let (mut needed, mut count) = (0, 0);
        // SAFETY: the buffer and the numbers live until the call returns.
        let result = unsafe {
            EnumServicesStatusExW(
                manager.0,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                Some(buffer.bytes()),
                &mut needed,
                &mut count,
                Some(&mut resume),
                PCWSTR::null(),
            )
        };
        let more = match &result {
            Ok(()) => false,
            Err(error) if error.code() == ERROR_MORE_DATA.to_hresult() => true,
            Err(error) => {
                tracing::warn!("services unavailable: {error}");
                return None;
            }
        };
        // SAFETY: Windows wrote `count` of these at the beginning of the buffer, which is aligned for them.
        let found = unsafe {
            let first = buffer.0.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>();
            std::slice::from_raw_parts(first, count as usize)
        };
        services.extend(found.iter().map(|one| {
            let status = &one.ServiceStatusProcess;
            Service {
                name: text(one.lpServiceName),
                title: text(one.lpDisplayName),
                state: state_name(status.dwCurrentState),
                pid: Some(status.dwProcessId).filter(|pid| *pid != 0),
                start: None,
                triggered: false,
                stoppable: status.dwControlsAccepted & SERVICE_ACCEPT_STOP != 0,
            }
        }));
        if !more || count == 0 {
            break;
        }
    }
    let mut buffer = Buffer::new(CONFIG);
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let (_, known) = match &mut *known {
        Some(kept) if kept.0.elapsed() < CONFIG_AGE => kept,
        old => old.insert((Instant::now(), HashMap::new())),
    };
    for service in &mut services {
        let start = match known.get(&service.name) {
            Some(start) => *start,
            None => {
                let start = configuration(&manager, &service.name, &mut buffer);
                known.insert(service.name.clone(), start);
                start
            }
        };
        if let Some((start, triggered)) = start {
            service.start = Some(start);
            service.triggered = triggered;
        }
    }
    Some(services)
}

/// The command line of a service, and whether it starts with Windows.
pub(super) fn command(service: &Handle) -> Option<(String, bool)> {
    let mut buffer = Buffer::new(CONFIG);
    let mut needed = 0;
    let place = buffer.0.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
    // SAFETY: the buffer has `CONFIG` bytes, aligned for the structure, and lives until the end.
    unsafe { QueryServiceConfigW(service.0, Some(place), CONFIG as u32, &mut needed) }.ok()?;
    // SAFETY: the call succeeded, so the structure is there.
    let (command, start) = unsafe { ((*place).lpBinaryPathName, (*place).dwStartType) };
    Some((text(command), start == SERVICE_AUTO_START))
}

/// `None` if Windows does not allow to see it.
fn configuration(manager: &Handle, name: &str, buffer: &mut Buffer) -> Start {
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: the name ends with zero and lives until the call returns.
    let service = unsafe { OpenServiceW(manager.0, PCWSTR(name.as_ptr()), SERVICE_QUERY_CONFIG) };
    let service = Handle(service.ok()?);
    let mut needed = 0;
    let place = buffer.0.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
    // SAFETY: the buffer has `CONFIG` bytes, aligned for the structure, and lives until the call returns.
    unsafe { QueryServiceConfigW(service.0, Some(place), CONFIG as u32, &mut needed) }.ok()?;
    // SAFETY: the call succeeded, so the structure is there.
    let start = unsafe { (*place).dwStartType };
    // Both answers begin with a number that is zero for "no".
    let mut flag = |level: SERVICE_CONFIG| {
        // SAFETY: as above.
        let read =
            unsafe { QueryServiceConfig2W(service.0, level, Some(buffer.bytes()), &mut needed) };
        read.is_ok() && buffer.0[0] as u32 != 0
    };
    let triggered = flag(SERVICE_CONFIG_TRIGGER_INFO);
    let start = match start {
        SERVICE_AUTO_START if flag(SERVICE_CONFIG_DELAYED_AUTO_START_INFO) => StartMode::Delayed,
        SERVICE_AUTO_START => StartMode::Automatic,
        SERVICE_DEMAND_START => StartMode::Manual,
        SERVICE_DISABLED => StartMode::Disabled,
        _ => return None,
    };
    // Nothing starts a disabled one.
    Some((start, triggered && start != StartMode::Disabled))
}

fn text(text: PWSTR) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: Windows points to text that ends with zero in the buffer, which is still there.
    String::from_utf16_lossy(unsafe { text.as_wide() })
}

fn state_name(state: SERVICE_STATUS_CURRENT_STATE) -> &'static str {
    match state {
        SERVICE_RUNNING => RUNNING,
        SERVICE_START_PENDING => "starting",
        SERVICE_STOP_PENDING => "stopping",
        SERVICE_CONTINUE_PENDING => "resuming",
        SERVICE_PAUSE_PENDING => "pausing",
        SERVICE_PAUSED => "paused",
        _ => STOPPED,
    }
}

#[cfg(test)]
mod tests {
    use windows::core::w;

    use super::*;

    #[test]
    fn the_command_line_of_a_service_is_read() {
        // SAFETY: no pointers are passed.
        let manager = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) };
        let manager = Handle(manager.unwrap());
        // SAFETY: the name ends with zero and is constant.
        let service = unsafe { OpenServiceW(manager.0, w!("RpcSs"), SERVICE_QUERY_CONFIG) };
        let (command, automatic) = command(&Handle(service.unwrap())).unwrap();
        assert!(command.to_lowercase().contains("svchost.exe"), "{command}");
        assert!(automatic);
    }

    #[test]
    fn finds_services_that_every_windows_has() {
        let services = read().unwrap();
        // Remote procedure calls. Windows does not work without it.
        let rpc = services.iter().find(|service| service.name == "RpcSs");
        let rpc = rpc.unwrap();
        assert_eq!(
            (rpc.state, rpc.start),
            (RUNNING, Some(StartMode::Automatic))
        );
        assert!(rpc.pid.is_some() && !rpc.title.is_empty());
        assert!(
            services
                .iter()
                .any(|service| service.state == STOPPED && service.pid.is_none())
        );
        let mut names: Vec<_> = services.iter().map(|service| &service.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), services.len(), "none is there twice");
    }

    #[test]
    fn a_service_that_does_not_exist_has_no_configuration() {
        // SAFETY: no pointers are passed.
        let manager = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) };
        let manager = Handle(manager.unwrap());
        let mut buffer = Buffer::new(CONFIG);
        assert!(configuration(&manager, "no such service", &mut buffer).is_none());
        assert_eq!(text(PWSTR::null()), "");
        assert_eq!(state_name(SERVICE_STATUS_CURRENT_STATE(99)), STOPPED);
    }
}
