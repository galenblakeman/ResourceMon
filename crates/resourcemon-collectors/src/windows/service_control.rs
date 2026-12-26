//! Starting and stopping services.
//!
//! A second copy of the program does it, first without and then with administrator rights. So the window never has those
//! rights, and closing it does not leave a restart half done.
#![allow(unsafe_code)]

use std::{
    os::windows::process::CommandExt,
    path::Path,
    process::Command,
    thread::sleep,
    time::{Duration, Instant},
};

use resourcemon_core::ProcessKey;
use windows::{
    Win32::{
        Foundation::{
            ERROR_ACCESS_DENIED, ERROR_CANCELLED, ERROR_INVALID_PARAMETER, ERROR_RETRY,
            ERROR_SERVICE_REQUEST_TIMEOUT, HANDLE, WAIT_OBJECT_0, WIN32_ERROR,
        },
        System::{
            Services::{
                ControlService, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx,
                SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO, SERVICE_CONTROL_STOP, SERVICE_PAUSED,
                SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START, SERVICE_STATUS,
                SERVICE_STATUS_CURRENT_STATE, SERVICE_STATUS_PROCESS, SERVICE_STOP,
                SERVICE_STOPPED, StartServiceW,
            },
            Threading::{
                CREATE_NO_WINDOW, GetExitCodeProcess, OpenProcess,
                PROCESS_QUERY_LIMITED_INFORMATION, WaitForSingleObject,
            },
        },
        UI::{
            Shell::{
                SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
            },
            WindowsAndMessaging::SW_HIDE,
        },
    },
    core::{Error, HRESULT, Owned, PCWSTR, w},
};

use super::{end, services::Handle};
use crate::ServiceAction;

const ARGUMENT: &str = "--service-action";
/// As the Services console of Windows waits.
const PATIENCE: Duration = Duration::from_secs(30);
const ACTIONS: [(&str, ServiceAction); 3] = [
    ("start", ServiceAction::Start),
    ("stop", ServiceAction::Stop),
    ("restart", ServiceAction::Restart),
];

pub fn ask(name: &str, action: ServiceAction, host: Option<ProcessKey>) -> Result<(), String> {
    // Windows allows no slashes in these names. Quotes would end the argument early.
    if name.is_empty() || name.contains(['"', '\\', '/', '\0']) {
        return Err("its name is not valid".into());
    }
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    let action = ACTIONS.iter().find(|(_, known)| *known == action);
    let (action, _) = action.ok_or("it is not known")?;
    let host = host.unwrap_or(ProcessKey { pid: 0, started: 0 });
    let (pid, started) = (host.pid.to_string(), host.started.to_string());
    let arguments = [ARGUMENT, action, name, &pid, &started];
    told(run(&program, arguments).map_err(|error| error.to_string())?)
}

/// Runs a program without a window, and again with administrator rights if it lacks them. Returns its exit code.
fn run(program: &Path, arguments: [&str; 5]) -> std::io::Result<u32> {
    let status = Command::new(program)
        .args(arguments)
        .creation_flags(CREATE_NO_WINDOW.0)
        .status()?;
    let code = status.code().unwrap_or(-1) as u32;
    if code != ERROR_ACCESS_DENIED.0 {
        return Ok(code);
    }
    let [argument, action, name, pid, started] = arguments;
    let arguments = format!("{argument} {action} \"{name}\" {pid} {started}");
    let done = elevated(&program.to_string_lossy(), &arguments);
    Ok(
        done.unwrap_or_else(|error| {
            WIN32_ERROR::from_error(&error).map_or(u32::MAX, |code| code.0)
        }),
    )
}

/// What an exit code of [`helper`] means.
fn told(code: u32) -> Result<(), String> {
    match WIN32_ERROR(code) {
        WIN32_ERROR(0) => Ok(()),
        ERROR_CANCELLED => Err("the permission was not given".into()),
        ERROR_RETRY => Err("it changed in the meantime".into()),
        ERROR_SERVICE_REQUEST_TIMEOUT => Err("it did not finish within 30 seconds".into()),
        code => {
            let text = Error::from_hresult(HRESULT::from_win32(code.0)).message();
            Err(text.trim_end().trim_end_matches('.').to_owned())
        }
    }
}

/// Runs a program with administrator rights, for which Windows asks the user, and returns its exit code.
pub(super) fn elevated(program: &str, arguments: &str) -> windows::core::Result<u32> {
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (program, arguments) = (wide(program), wide(arguments));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(arguments.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: the size is right, and the texts end with zero and outlive the call.
    unsafe { ShellExecuteExW(&mut info) }?;
    // SAFETY: Windows gave this handle to us alone.
    let process: Owned<HANDLE> = unsafe { Owned::new(info.hProcess) };
    let longest = 2 * PATIENCE + Duration::from_secs(10);
    // SAFETY: the handle is open.
    if unsafe { WaitForSingleObject(*process, longest.as_millis() as u32) } != WAIT_OBJECT_0 {
        return Err(ERROR_SERVICE_REQUEST_TIMEOUT.into());
    }
    let mut code = 0;
    // SAFETY: the handle is open, and the number outlives the call.
    unsafe { GetExitCodeProcess(*process, &mut code) }?;
    Ok(code)
}

/// The exit code is an error of Windows, or zero.
pub fn helper(mut arguments: impl Iterator<Item = String>) -> Option<i32> {
    if arguments.next()? != ARGUMENT {
        return None;
    }
    let rest: Vec<String> = arguments.collect();
    let done = parse(&rest)
        .ok_or_else(|| ERROR_INVALID_PARAMETER.into())
        .and_then(|(name, action, host)| execute(name, action, host));
    Some(match done {
        Ok(()) => 0,
        Err(error) => WIN32_ERROR::from_error(&error).map_or(-1, |code| code.0 as i32),
    })
}

fn parse(arguments: &[String]) -> Option<(&str, ServiceAction, ProcessKey)> {
    let [action, name, pid, started] = arguments else {
        return None;
    };
    let (_, action) = ACTIONS.iter().find(|(known, _)| known == action)?;
    let (pid, started) = (pid.parse().ok()?, started.parse().ok()?);
    Some((name, *action, ProcessKey { pid, started }))
}

fn execute(name: &str, action: ServiceAction, host: ProcessKey) -> windows::core::Result<()> {
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: no pointers are passed.
    let manager = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) }?;
    let manager = Handle(manager);
    let open = |access| {
        // SAFETY: the name ends with zero and outlives the call.
        unsafe { OpenServiceW(manager.0, PCWSTR(name.as_ptr()), access) }.map(Handle)
    };
    // What can be refused without any rights is refused before Windows asks for them.
    if !fits(&status(&open(SERVICE_QUERY_STATUS)?)?, action, host) {
        return Err(ERROR_RETRY.into());
    }
    change(&open(access(action))?, action, host)
}

fn access(action: ServiceAction) -> u32 {
    match action {
        ServiceAction::Start => SERVICE_QUERY_STATUS | SERVICE_START,
        ServiceAction::Stop => SERVICE_QUERY_STATUS | SERVICE_STOP,
        ServiceAction::Restart => SERVICE_QUERY_STATUS | SERVICE_START | SERVICE_STOP,
    }
}

fn change(service: &Handle, action: ServiceAction, host: ProcessKey) -> windows::core::Result<()> {
    if action != ServiceAction::Start {
        stop(service, host)?;
    }
    if action != ServiceAction::Stop {
        start(service)?;
    }
    Ok(())
}

fn start(service: &Handle) -> windows::core::Result<()> {
    // SAFETY: the handle allows this.
    unsafe { StartServiceW(service.0, None) }?;
    wait(service, SERVICE_RUNNING)
}

/// Whether a service is still as it was when someone chose this.
fn fits(now: &SERVICE_STATUS_PROCESS, action: ServiceAction, host: ProcessKey) -> bool {
    match action {
        ServiceAction::Start => now.dwCurrentState == SERVICE_STOPPED,
        ServiceAction::Stop | ServiceAction::Restart => runs(now, host),
    }
}

/// The process of a service, if it still runs there. While the handle is open, no other process gets the ID.
fn held(service: &Handle, host: ProcessKey) -> windows::core::Result<Owned<HANDLE>> {
    // SAFETY: has no preconditions. The handle belongs to `process` alone, which keeps the ID from being reused.
    let process: Owned<HANDLE> = unsafe {
        Owned::new(OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            host.pid,
        )?)
    };
    if end::created(*process)? != host.started || !runs(&status(service)?, host) {
        return Err(ERROR_RETRY.into());
    }
    Ok(process)
}

fn stop(service: &Handle, host: ProcessKey) -> windows::core::Result<()> {
    let _process = held(service, host)?;
    let mut answer = SERVICE_STATUS::default();
    // SAFETY: the handle allows this, and the answer outlives the call.
    unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut answer) }?;
    wait(service, SERVICE_STOPPED)
}

fn runs(status: &SERVICE_STATUS_PROCESS, host: ProcessKey) -> bool {
    let state = status.dwCurrentState;
    (state == SERVICE_RUNNING || state == SERVICE_PAUSED)
        && status.dwProcessId == host.pid
        && host.pid != 0
}

pub(super) fn status(service: &Handle) -> windows::core::Result<SERVICE_STATUS_PROCESS> {
    let mut status = SERVICE_STATUS_PROCESS::default();
    let size = size_of::<SERVICE_STATUS_PROCESS>();
    // SAFETY: these are the bytes of a structure of numbers only, for which all values are valid.
    let bytes = unsafe { std::slice::from_raw_parts_mut((&raw mut status).cast::<u8>(), size) };
    let mut needed = 0;
    // SAFETY: the handle is open, and the buffer and the number outlive the call.
    unsafe { QueryServiceStatusEx(service.0, SC_STATUS_PROCESS_INFO, Some(bytes), &mut needed) }?;
    Ok(status)
}

pub(super) fn wait(
    service: &Handle,
    state: SERVICE_STATUS_CURRENT_STATE,
) -> windows::core::Result<()> {
    let began = Instant::now();
    loop {
        let now = status(service)?;
        if now.dwCurrentState == state {
            return Ok(());
        }
        // A service that gives up while starting tells why.
        if state == SERVICE_RUNNING && now.dwCurrentState == SERVICE_STOPPED {
            return match now.dwWin32ExitCode {
                0 => Err(ERROR_RETRY.into()),
                code => Err(WIN32_ERROR(code).into()),
            };
        }
        if began.elapsed() > PATIENCE {
            return Err(ERROR_SERVICE_REQUEST_TIMEOUT.into());
        }
        sleep(Duration::from_millis(250));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOBODY: ProcessKey = ProcessKey { pid: 0, started: 0 };

    #[test]
    fn only_complete_requests_are_accepted() {
        let read = |text: &str| {
            let words: Vec<String> = text.split(' ').map(str::to_owned).collect();
            helper(words.into_iter())
        };
        let invalid = Some(ERROR_INVALID_PARAMETER.0 as i32);
        assert_eq!(read("--other start x 0 0"), None);
        assert_eq!(read("--service-action"), invalid);
        assert_eq!(read("--service-action pause x 0 0"), invalid);
        assert_eq!(read("--service-action start x 0 0 more"), invalid);
        assert_eq!(read("--service-action stop x -1 0"), invalid);
        for name in ["", "a\" --x \"", "a\\b", "a/b"] {
            assert!(ask(name, ServiceAction::Start, None).is_err());
        }
    }

    #[test]
    fn exit_codes_are_told_in_words() {
        assert_eq!(told(0), Ok(()));
        for (code, words) in [
            (ERROR_CANCELLED, "the permission was not given"),
            (ERROR_RETRY, "it changed in the meantime"),
            (
                ERROR_SERVICE_REQUEST_TIMEOUT,
                "it did not finish within 30 seconds",
            ),
        ] {
            assert_eq!(told(code.0), Err(words.into()));
        }
        let other = told(ERROR_INVALID_PARAMETER.0).unwrap_err();
        assert!(
            !other.is_empty() && !other.ends_with(['.', '\n']),
            "{other}"
        );
    }

    #[test]
    fn a_service_must_be_as_it_was_when_someone_chose() {
        let host = ProcessKey { pid: 7, started: 1 };
        let now = |state, pid| SERVICE_STATUS_PROCESS {
            dwCurrentState: state,
            dwProcessId: pid,
            ..Default::default()
        };
        let stopped = now(SERVICE_STOPPED, 0);
        assert!(fits(&stopped, ServiceAction::Start, NOBODY));
        assert!(!fits(&stopped, ServiceAction::Stop, NOBODY));
        for state in [SERVICE_RUNNING, SERVICE_PAUSED] {
            assert!(!fits(&now(state, 7), ServiceAction::Start, host));
            assert!(fits(&now(state, 7), ServiceAction::Stop, host));
            assert!(!fits(&now(state, 8), ServiceAction::Restart, host));
        }
    }

    /// A handle that can only read, so that it cannot start or stop anything.
    fn look_at(name: &str) -> windows::core::Result<Handle> {
        // SAFETY: no pointers are passed.
        let manager =
            Handle(unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) }?);
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: the name ends with zero and outlives the call.
        unsafe { OpenServiceW(manager.0, PCWSTR(name.as_ptr()), SERVICE_QUERY_STATUS) }.map(Handle)
    }

    #[test]
    fn a_process_that_does_not_run_the_service_is_not_held() {
        let service = look_at("EventLog").unwrap();
        let retry = Error::from(ERROR_RETRY);
        let pid = std::process::id();
        // SAFETY: has no preconditions. This program has the ID and goes on running.
        let own = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) };
        // SAFETY: the handle belongs to this value alone.
        let own = unsafe { Owned::new(own.unwrap()) };
        let started = end::created(*own).unwrap();
        for started in [started, started + 1] {
            let refused = held(&service, ProcessKey { pid, started }).unwrap_err();
            assert_eq!(refused.code(), retry.code());
        }
        assert!(held(&service, NOBODY).is_err());
    }

    #[test]
    fn only_the_rights_that_an_action_needs_are_asked_for() {
        let [start, stop, restart] = ACTIONS.map(|(_, action)| access(action));
        assert_eq!((start & SERVICE_STOP, stop & SERVICE_START), (0, 0));
        assert_eq!(restart, start | stop);
        assert!(
            [start, stop]
                .iter()
                .all(|one| one & SERVICE_QUERY_STATUS != 0)
        );
    }

    #[test]
    fn waiting_ends_when_the_state_is_reached_or_cannot_be() {
        wait(&look_at("EventLog").unwrap(), SERVICE_RUNNING).unwrap();
        let services = super::super::services::read().unwrap();
        let stopped = services
            .iter()
            .filter(|one| one.state == resourcemon_core::STOPPED)
            .find_map(|one| look_at(&one.name).ok())
            .expect("some service is always stopped");
        wait(&stopped, SERVICE_STOPPED).unwrap();
        assert!(wait(&stopped, SERVICE_RUNNING).is_err(), "it gave up");
    }

    /// Nothing here changes a service: each request is refused before it is sent.
    #[test]
    fn what_changed_is_left_alone() {
        let code = |name, action, host| {
            let error = execute(name, action, host).unwrap_err();
            WIN32_ERROR::from_error(&error).unwrap().0
        };
        let missing = code("ResourceMonNoSuchService", ServiceAction::Stop, NOBODY);
        assert_eq!(missing, 1060);
        let services = super::super::services::read().unwrap();
        let running = services.iter().find(|one| one.name == "EventLog").unwrap();
        assert_eq!(running.state, resourcemon_core::RUNNING);
        let start = code("EventLog", ServiceAction::Start, NOBODY);
        assert_eq!(start, ERROR_RETRY.0, "it runs already");
        let other = ProcessKey {
            pid: running.pid.unwrap() + 1,
            started: 1,
        };
        for action in [ServiceAction::Stop, ServiceAction::Restart] {
            assert_eq!(code("EventLog", action, other), ERROR_RETRY.0);
            assert_eq!(code("EventLog", action, NOBODY), ERROR_RETRY.0);
        }
    }
}
