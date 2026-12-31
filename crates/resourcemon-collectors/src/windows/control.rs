//! Changing how a process runs, and writing its memory to a file.
#![allow(unsafe_code)]

use std::{
    ffi::c_void,
    fs::File,
    mem::size_of,
    os::windows::io::AsRawHandle,
    sync::{Mutex, PoisonError},
};

use ntapi::ntpsapi::{NtResumeProcess, NtSuspendProcess};
use resourcemon_core::ProcessKey;
use windows::Win32::{
    Foundation::HANDLE,
    System::{
        Diagnostics::Debug::{
            MiniDumpNormal, MiniDumpWithFullMemory, MiniDumpWithThreadInfo, MiniDumpWriteDump,
        },
        Threading::{
            ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, GetPriorityClass,
            GetProcessAffinityMask, GetProcessGroupAffinity, GetProcessInformation,
            IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, PROCESS_CREATION_FLAGS,
            PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            PROCESS_POWER_THROTTLING_STATE, PROCESS_QUERY_INFORMATION, PROCESS_SET_INFORMATION,
            PROCESS_SUSPEND_RESUME, PROCESS_VM_READ, ProcessPowerThrottling, SetPriorityClass,
            SetProcessAffinityMask, SetProcessInformation,
        },
    },
};

use super::{end, programs};
use crate::{Change, Control, Priority};

const REFUSED: &str = "Windows refused";

pub fn control(key: ProcessKey) -> Result<Control, &'static str> {
    let process = end::open(key, Default::default())?;
    let priority = priority(*process);
    let speed = throttling(*process).ok();
    let slowed = speed.map(|state| {
        state.ControlMask & state.StateMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED != 0
    });
    let (mut allowed, mut present) = (0, 0);
    // SAFETY: the handle is open and both masks outlive the call.
    let known = unsafe { GetProcessAffinityMask(*process, &mut allowed, &mut present) }.is_ok();
    Ok(Control {
        priority: priority.and_then(|class| {
            let known = CLASSES.iter().find(|(known, _)| *known == class);
            known.map(|(_, priority)| *priority)
        }),
        efficiency: slowed.map(|slowed| slowed && priority == Some(IDLE_PRIORITY_CLASS)),
        processors: (known && allowed != 0 && in_one_group(*process))
            .then_some((allowed as u64, present as u64)),
    })
}

pub fn change(key: ProcessKey, change: Change) -> Result<(), &'static str> {
    let access = match change {
        Change::Suspend | Change::Resume => PROCESS_SUSPEND_RESUME,
        _ => PROCESS_SET_INFORMATION,
    };
    let process = end::open(key, access)?;
    match change {
        Change::Suspend => {
            // The whole screen would stand still.
            let file = programs::image(&process).ok_or("it could not be checked")?;
            if file.to_lowercase().ends_with("\\dwm.exe") {
                return Err("it draws the screen");
            }
            // SAFETY: the handle is open and allows this.
            answer(unsafe { NtSuspendProcess(process.0.cast()) })
        }
        // SAFETY: as above.
        Change::Resume => answer(unsafe { NtResumeProcess(process.0.cast()) }),
        Change::Priority(priority) => {
            let class = CLASSES.iter().find(|(_, known)| *known == priority);
            set_priority(*process, class.ok_or(REFUSED)?.0)
        }
        Change::Efficiency(on) => efficiency(*process, on),
        Change::Processors(mask) => {
            if mask == 0 || !in_one_group(*process) {
                return Err("its processors cannot be chosen");
            }
            // SAFETY: the handle is open and allows this.
            unsafe { SetProcessAffinityMask(*process, mask as usize) }.map_err(|_| REFUSED)
        }
    }
}

/// Writes what a process has in memory to a new file. `whole` adds everything to its threads and their stacks.
pub fn dump(key: ProcessKey, file: &File, whole: bool) -> Result<(), String> {
    /// The library that writes dumps does one thing at a time, also for different processes.
    static WRITING: Mutex<()> = Mutex::new(());
    let _writing = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let process = end::open(key, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ)?;
    let kind = if whole {
        MiniDumpWithFullMemory
    } else {
        MiniDumpNormal
    };
    let kind = windows::Win32::System::Diagnostics::Debug::MINIDUMP_TYPE(
        kind.0 | MiniDumpWithThreadInfo.0,
    );
    let file = HANDLE(file.as_raw_handle());
    // SAFETY: both handles are open during the call, and nothing else is passed.
    unsafe { MiniDumpWriteDump(*process, key.pid, file, kind, None, None, None) }
        .map_err(|error| error.message())
}

const CLASSES: [(PROCESS_CREATION_FLAGS, Priority); 4] = [
    (IDLE_PRIORITY_CLASS, Priority::Low),
    (BELOW_NORMAL_PRIORITY_CLASS, Priority::BelowNormal),
    (NORMAL_PRIORITY_CLASS, Priority::Normal),
    (ABOVE_NORMAL_PRIORITY_CLASS, Priority::AboveNormal),
];

/// Asks Windows to run a process slowly and with little power, or not to. Changes both settings or none.
fn efficiency(process: HANDLE, on: bool) -> Result<(), &'static str> {
    let before = throttling(process)?;
    let speed = PROCESS_POWER_THROTTLING_EXECUTION_SPEED;
    let mut state = before;
    if on {
        state.ControlMask |= speed;
        state.StateMask |= speed;
    } else {
        // Windows decides again. With only the second one cleared, it would never save power.
        state.ControlMask &= !speed;
        state.StateMask &= !speed;
    }
    set_throttling(process, state)?;
    let class = if on {
        IDLE_PRIORITY_CLASS
    } else {
        NORMAL_PRIORITY_CLASS
    };
    set_priority(process, class).map_err(|error| match set_throttling(process, before) {
        Ok(()) => error,
        Err(_) => "Windows changed only a part of it",
    })
}

fn priority(process: HANDLE) -> Option<PROCESS_CREATION_FLAGS> {
    // SAFETY: the handle is open. Zero stands for a failure.
    let class = unsafe { GetPriorityClass(process) };
    (class != 0).then_some(PROCESS_CREATION_FLAGS(class))
}

fn set_priority(process: HANDLE, class: PROCESS_CREATION_FLAGS) -> Result<(), &'static str> {
    // SAFETY: the handle is open and allows this.
    unsafe { SetPriorityClass(process, class) }.map_err(|_| REFUSED)
}

fn throttling(process: HANDLE) -> Result<PROCESS_POWER_THROTTLING_STATE, &'static str> {
    let mut state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ..Default::default()
    };
    let (place, size) = (
        (&raw mut state).cast::<c_void>(),
        size_of_val(&state) as u32,
    );
    // SAFETY: the handle is open, and `place` has room for the structure that belongs to this kind of question.
    unsafe { GetProcessInformation(process, ProcessPowerThrottling, place, size) }
        .map_err(|_| "this Windows does not tell")?;
    Ok(state)
}

fn set_throttling(
    process: HANDLE,
    state: PROCESS_POWER_THROTTLING_STATE,
) -> Result<(), &'static str> {
    let size = size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32;
    // SAFETY: the handle allows this, and the structure belongs to this kind of change and outlives the call.
    unsafe {
        SetProcessInformation(
            process,
            ProcessPowerThrottling,
            (&raw const state).cast(),
            size,
        )
    }
    .map_err(|_| REFUSED)
}

/// Whether one mask covers all processors that the process may use. Windows has groups of up to 64.
fn in_one_group(process: HANDLE) -> bool {
    let (mut count, mut group) = (1_u16, 0_u16);
    // SAFETY: the handle is open, and `group` has room for the one group that `count` promises.
    unsafe { GetProcessGroupAffinity(process, &mut count, &mut group) }.as_bool() && count == 1
}

fn answer(status: i32) -> Result<(), &'static str> {
    (status >= 0).then_some(()).ok_or(REFUSED)
}

#[cfg(test)]
mod tests {
    use super::{super::end::tests::child, *};

    #[test]
    fn a_process_is_changed_and_changed_back() {
        let (mut child, key) = child();
        let now = || control(key).unwrap();
        let masks = || {
            let process = end::open(key, PROCESS_QUERY_INFORMATION).unwrap();
            let state = throttling(*process).unwrap();
            (state.ControlMask, state.StateMask)
        };
        let before = masks();
        assert_eq!(
            (now().priority, now().efficiency),
            (Some(Priority::Normal), Some(false))
        );

        change(key, Change::Priority(Priority::BelowNormal)).unwrap();
        assert_eq!(now().priority, Some(Priority::BelowNormal));

        change(key, Change::Efficiency(true)).unwrap();
        assert_eq!(
            (now().priority, now().efficiency),
            (Some(Priority::Low), Some(true))
        );
        change(key, Change::Efficiency(false)).unwrap();
        assert_eq!(masks(), before, "Windows decides again");
        assert_eq!(
            (now().priority, now().efficiency),
            (Some(Priority::Normal), Some(false))
        );

        // A computer with more than 64 processors has no single mask.
        if let Some((_, present)) = now().processors {
            let first = present & present.wrapping_neg();
            change(key, Change::Processors(first)).unwrap();
            assert_eq!(now().processors, Some((first, present)));
        }
        assert!(change(key, Change::Processors(0)).is_err());
        child.kill().unwrap();
        child.wait().unwrap();
    }

    #[test]
    fn a_suspended_process_waits_until_it_is_resumed() {
        use std::io::Write;
        let (mut child, key) = child();
        change(key, Change::Suspend).unwrap();
        // It would end at the end of its input.
        let mut input = child.stdin.take().unwrap();
        input.write_all(b"b\r\na\r\n").unwrap();
        drop(input);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(child.try_wait().unwrap().is_none(), "it stands still");
        change(key, Change::Resume).unwrap();
        assert!(child.wait().unwrap().success());
    }

    #[test]
    fn a_dump_is_written_for_the_process_that_was_meant() {
        let (mut child, key) = child();
        let folder = std::env::temp_dir().join(format!("resourcemon-dump-{}", child.id()));
        let another = ProcessKey {
            started: key.started + 1,
            ..key
        };
        let file = || File::create(&folder).unwrap();
        assert!(dump(another, &file(), false).is_err());
        // Windows cannot read a process that has not finished starting, which takes longer on a busy machine.
        let begun = std::time::Instant::now();
        while let Err(error) = dump(key, &file(), false) {
            assert!(begun.elapsed().as_secs() < 10, "{error}");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let start = std::fs::read(&folder).unwrap();
        std::fs::remove_file(&folder).unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(start.starts_with(b"MDMP") && start.len() > 4_096);
    }

    #[test]
    fn the_system_process_is_left_alone() {
        let key = ProcessKey { pid: 4, started: 0 };
        assert!(control(key).is_err());
        assert!(change(key, Change::Suspend).is_err());
    }
}
