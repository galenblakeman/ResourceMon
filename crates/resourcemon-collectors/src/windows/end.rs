//! Ending a process.
#![allow(unsafe_code)]

use resourcemon_core::ProcessKey;
use windows::{
    Win32::{
        Foundation::{E_ACCESSDENIED, FILETIME, HANDLE, STILL_ACTIVE},
        System::Threading::{
            GetExitCodeProcess, GetProcessTimes, IsProcessCritical, OpenProcess,
            PROCESS_ACCESS_RIGHTS, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
            TerminateProcess,
        },
    },
    core::{BOOL, Owned},
};

/// A process that may be ended. While this exists, its ID cannot be given to another one.
pub struct Target(Owned<HANDLE>);

impl Target {
    /// As [`open`].
    pub fn open(key: ProcessKey) -> Result<Self, &'static str> {
        open(key, PROCESS_TERMINATE).map(Self)
    }

    /// Also succeeds if it ended by itself, for which Windows refuses.
    pub fn end(self) -> Result<(), &'static str> {
        // SAFETY: the handle is open and allows this.
        match unsafe { TerminateProcess(*self.0, 1) } {
            Err(_) if !has_ended(*self.0) => Err("Windows refused"),
            _ => Ok(()),
        }
    }
}

fn has_ended(process: HANDLE) -> bool {
    let mut code = 0;
    // SAFETY: the handle is open and `code` outlives the call.
    let read = unsafe { GetExitCodeProcess(process, &mut code) };
    read.is_ok() && code != STILL_ACTIVE.0 as u32
}

/// Opens a process. Refuses one that Windows depends on, one without permission, and another one with the same ID.
pub fn open(key: ProcessKey, access: PROCESS_ACCESS_RIGHTS) -> Result<Owned<HANDLE>, &'static str> {
    let access = access | PROCESS_QUERY_LIMITED_INFORMATION;
    // SAFETY: has no preconditions. The handle belongs to the result alone.
    let process: Owned<HANDLE> = match unsafe { OpenProcess(access, false, key.pid) } {
        // SAFETY: as above.
        Ok(process) => unsafe { Owned::new(process) },
        Err(error) if error.code() == E_ACCESSDENIED => {
            return Err("Windows does not allow it without administrator rights");
        }
        Err(_) => return Err(crate::ENDED),
    };
    if created(*process).map_err(|_| "its start could not be checked")? != key.started {
        return Err(crate::ENDED);
    }
    let mut critical = BOOL::default();
    // SAFETY: the handle is open and `critical` outlives the call.
    unsafe { IsProcessCritical(*process, &mut critical) }.map_err(|_| "it could not be checked")?;
    if critical.as_bool() {
        return Err("Windows depends on it");
    }
    Ok(process)
}

/// When a process started, as in its key.
pub fn created(process: HANDLE) -> windows::core::Result<u64> {
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: the handle is open and all four times outlive the call.
    unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) }?;
    Ok(u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
}

#[cfg(test)]
pub mod tests {
    use std::{
        os::windows::process::CommandExt,
        process::{Child, Command, Stdio},
    };

    use super::*;

    /// A harmless process of this test, which waits for input that never comes.
    pub fn child() -> (Child, ProcessKey) {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // Otherwise it would have the priority of the tests, which is lower on some build machines.
        const NORMAL_PRIORITY: u32 = 0x20;
        let child = Command::new("sort.exe")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW | NORMAL_PRIORITY)
            .spawn()
            .unwrap();
        let mut reader = super::super::processes::ProcessReader::new(1);
        let samples = reader.read().unwrap();
        let key = samples.iter().find(|sample| sample.key.pid == child.id());
        let key = key.unwrap().key;
        (child, key)
    }

    #[test]
    fn ends_only_the_process_that_was_meant() {
        let (mut child, key) = child();
        let another = ProcessKey {
            started: key.started + 1,
            ..key
        };
        assert!(Target::open(another).is_err());
        assert!(child.try_wait().unwrap().is_none(), "it still runs");
        Target::open(key).unwrap().end().unwrap();
        assert_eq!(child.wait().unwrap().code(), Some(1));
    }

    #[test]
    fn a_process_that_ended_meanwhile_is_no_failure() {
        let (mut child, key) = child();
        let target = Target::open(key).unwrap();
        assert!(!has_ended(*target.0));
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(has_ended(*target.0));
        assert_eq!(target.end(), Ok(()));
    }

    #[test]
    fn the_system_process_is_refused() {
        let key = ProcessKey { pid: 4, started: 0 };
        assert!(Target::open(key).is_err());
    }
}
