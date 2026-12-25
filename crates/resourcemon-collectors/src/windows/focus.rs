//! Bringing a window to the front.
#![allow(unsafe_code)]

use std::ffi::c_void;

use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::SetForegroundWindow};

/// Windows allows this to the program whose shortcut or icon was used last. It refuses others, and handles that are
/// not windows.
pub fn bring_to_front(window: isize) -> bool {
    // SAFETY: Windows checks the handle; nothing is read through it here.
    unsafe { SetForegroundWindow(HWND(window as *mut c_void)) }.as_bool()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_handle_that_is_no_window_is_refused() {
        assert!(!super::bring_to_front(0));
        assert!(!super::bring_to_front(1));
    }
}
