//! The processor's rated speed, and keeping the computer awake.
#![allow(unsafe_code)]

use std::mem::size_of_val;

use windows::Win32::{
    Foundation::STATUS_SUCCESS,
    System::{
        Power::{
            CallNtPowerInformation, ES_CONTINUOUS, ES_SYSTEM_REQUIRED, PROCESSOR_POWER_INFORMATION,
            ProcessorInformation, SetThreadExecutionState,
        },
        Threading::{
            ALL_PROCESSOR_GROUPS, GetActiveProcessorCount, GetCurrentThread, SetThreadPriority,
            THREAD_PRIORITY_BELOW_NORMAL,
        },
    },
};

/// The highest, because hybrid processors rate their kinds of cores differently and Windows counts from that one.
pub fn rated_mhz() -> Option<u32> {
    // SAFETY: takes no pointers.
    let count = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) } as usize;
    let mut processors = vec![PROCESSOR_POWER_INFORMATION::default(); count];
    // SAFETY: `processors` is writable for the size given with it, and there is no input.
    let status = unsafe {
        CallNtPowerInformation(
            ProcessorInformation,
            None,
            0,
            Some(processors.as_mut_ptr().cast()),
            size_of_val(&*processors) as u32,
        )
    };
    if status != STATUS_SUCCESS {
        tracing::warn!("processor speed unavailable: {:#x}", status.0);
        return None;
    }
    processors
        .iter()
        .map(|processor| processor.MaxMhz)
        .max()
        .filter(|mhz| *mhz > 0)
}

/// Lets every other program go before this thread, so that the computer can still be used.
pub fn go_last() {
    // SAFETY: the handle stands for the calling thread and need not be closed.
    let done = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    if let Err(error) = done {
        tracing::warn!("the thread keeps its priority: {error}");
    }
}

/// Keeps the computer from going to sleep until it is dropped, on the thread that made it.
pub struct Awake(std::marker::PhantomData<*const ()>);

impl Awake {
    #[expect(clippy::new_without_default, reason = "it does something")]
    pub fn new() -> Self {
        // SAFETY: takes no pointers.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        Self(std::marker::PhantomData)
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: takes no pointers.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_thread_can_go_last() {
        use windows::Win32::System::Threading::GetThreadPriority;
        let priority = std::thread::spawn(|| {
            super::go_last();
            // SAFETY: the handle stands for the calling thread.
            unsafe { GetThreadPriority(super::GetCurrentThread()) }
        });
        assert_eq!(
            priority.join().unwrap(),
            super::THREAD_PRIORITY_BELOW_NORMAL.0
        );
    }

    #[test]
    fn staying_awake_ends_with_its_value() {
        use super::*;
        drop(Awake::new());
        // SAFETY: takes no pointers. The answer is what was asked before.
        let before = unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        assert_eq!(before, ES_CONTINUOUS);
    }

    #[test]
    fn this_machine_has_a_plausible_speed() {
        let mhz = super::rated_mhz().unwrap();
        assert!((200..20_000).contains(&mhz), "{mhz}");
    }
}
