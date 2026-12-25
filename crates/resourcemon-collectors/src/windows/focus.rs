//! Bringing a window to the front, and to where it was.
#![allow(unsafe_code)]

use std::ffi::c_void;

use windows::Win32::{
    Foundation::{HWND, POINT},
    Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromPoint},
    UI::WindowsAndMessaging::{
        SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowPos,
    },
};

/// Moves the corner of a window to this pixel, unless its title would be on no screen.
pub fn place(window: isize, [x, y]: [i32; 2]) -> bool {
    // As much of the title as is needed to move the window by hand.
    let title = POINT {
        x: x.saturating_add(60),
        y: y.saturating_add(16),
    };
    // SAFETY: takes no pointers.
    if unsafe { MonitorFromPoint(title, MONITOR_DEFAULTTONULL) }.is_invalid() {
        return false;
    }
    let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
    // SAFETY: Windows checks the handle; nothing is read through it here.
    unsafe { SetWindowPos(HWND(window as *mut c_void), None, x, y, 0, 0, flags) }.is_ok()
}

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
        assert!(!super::place(1, [0, 0]));
        assert!(!super::place(1, [i32::MAX; 2]));
    }
}
