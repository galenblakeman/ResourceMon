//! One running copy for each settings file: another one asks the first to show itself.
#![allow(unsafe_code)]

use windows::{
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0},
        System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject},
        UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow},
    },
    core::{HSTRING, Owned},
};

/// Held by the first copy until it ends.
pub struct Single(Owned<HANDLE>);

// SAFETY: any thread may use and close the handle of an event.
unsafe impl Send for Single {}

impl Single {
    /// `None` when another copy with this name runs, which then shows itself. An error says nothing about others.
    pub fn claim(name: &str) -> windows::core::Result<Option<Self>> {
        let name = HSTRING::from(format!("Local\\ResourceMon.{name}"));
        // SAFETY: the name is ended by a zero and outlives the call.
        let event = unsafe { CreateEventW(None, false, false, &name) };
        // SAFETY: takes no pointers. Read at once, before another call replaces it.
        let before = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        // SAFETY: this is the only owner of the new handle.
        let event = unsafe { Owned::new(event?) };
        if !before {
            return Ok(Some(Self(event)));
        }
        // This copy was just started by the user, so it may pass the front on. Without that the taskbar blinks.
        // SAFETY: takes no pointers.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        // SAFETY: the handle is open until the end of this function.
        unsafe { SetEvent(*event) }?;
        Ok(None)
    }

    /// Calls `show` each time another copy was started, on a thread of its own.
    pub fn listen(self, show: impl Fn() + Send + 'static) -> std::io::Result<()> {
        let wait = move || {
            let event = self;
            // SAFETY: the handle is open as long as `event`, which this thread owns.
            while unsafe { WaitForSingleObject(*event.0, INFINITE) } == WAIT_OBJECT_0 {
                show();
            }
        };
        std::thread::Builder::new()
            .name("other copies".into())
            .spawn(wait)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, time::Duration};

    use super::*;

    #[test]
    fn a_second_copy_calls_the_first() {
        let name = format!("test-{}", std::process::id());
        let first = Single::claim(&name).unwrap().unwrap();
        let (send, shown) = mpsc::channel();
        first.listen(move || send.send(()).unwrap()).unwrap();
        assert!(Single::claim(&name).unwrap().is_none());
        shown.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(Single::claim(&format!("{name}-other")).unwrap().is_some());
    }
}
