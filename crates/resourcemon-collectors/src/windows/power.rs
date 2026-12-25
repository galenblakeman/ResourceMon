//! The processor's rated speed.
#![allow(unsafe_code)]

use std::mem::size_of_val;

use windows::Win32::{
    Foundation::STATUS_SUCCESS,
    System::{
        Power::{CallNtPowerInformation, PROCESSOR_POWER_INFORMATION, ProcessorInformation},
        Threading::{ALL_PROCESSOR_GROUPS, GetActiveProcessorCount},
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

#[cfg(test)]
mod tests {
    #[test]
    fn this_machine_has_a_plausible_speed() {
        let mhz = super::rated_mhz().unwrap();
        assert!((200..20_000).contains(&mhz), "{mhz}");
    }
}
