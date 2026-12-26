//! Bringing a window to the front and to where it was, and the colors of titles.
#![allow(unsafe_code)]

use std::ffi::c_void;

use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, POINT},
        Graphics::Dwm::{
            DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
            DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
        },
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromPoint},
        System::Threading::GetCurrentThreadId,
        UI::WindowsAndMessaging::{
            EnumThreadWindows, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow,
            SetWindowPos,
        },
    },
    core::BOOL,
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

/// The left, top, right and bottom edge of the screen with this pixel, without the taskbar.
pub fn work_area([x, y]: [i32; 2]) -> Option<[i32; 4]> {
    // SAFETY: takes no pointers.
    let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` says how large it is and lives until the call ends. An invalid monitor is refused.
    let found = unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool();
    let area = info.rcWork;
    found.then_some([area.left, area.top, area.right, area.bottom])
}

/// Colors the title and its text of all windows of this thread but `main`. Before Windows 11, nothing changes.
pub fn color_titles(main: isize, colors: [[u8; 3]; 2], dark: bool) {
    let mut windows: Vec<HWND> = Vec::new();
    let list = LPARAM(&raw mut windows as isize);
    // SAFETY: Windows calls `collect` only during this call, on this thread, and `list` is the vector it expects.
    let _ = unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(collect), list) };
    let [title, text] = colors.map(|[red, green, blue]| u32::from_le_bytes([red, green, blue, 0]));
    for window in windows {
        if window.0 as isize != main {
            set(window, DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(dark));
            set(window, DWMWA_CAPTION_COLOR, COLORREF(title).0);
            set(window, DWMWA_TEXT_COLOR, COLORREF(text).0);
        }
    }
}

/// Only looks matter here, so a refusal is fine.
fn set(window: HWND, what: DWMWINDOWATTRIBUTE, value: u32) {
    // SAFETY: each of these attributes is four bytes, as `value`, which lives until the call ends. Windows checks the
    // handle.
    let _ = unsafe { DwmSetWindowAttribute(window, what, (&raw const value).cast(), 4) };
}

/// Adds a window to the vector that `list` points to.
unsafe extern "system" fn collect(window: HWND, list: LPARAM) -> BOOL {
    // SAFETY: `color_titles` passes its own vector, which nothing else uses until Windows is done.
    let windows = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
    windows.push(window);
    true.into()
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

    #[test]
    fn titles_are_colored_without_windows_too() {
        super::color_titles(0, [[0; 3], [255; 3]], true);
    }

    #[test]
    fn the_main_screen_has_room_for_windows() {
        let [left, top, right, bottom] = super::work_area([0, 0]).unwrap();
        assert!(left < right && top < bottom);
        assert_eq!(super::work_area([i32::MAX; 2]), None);
    }
}
