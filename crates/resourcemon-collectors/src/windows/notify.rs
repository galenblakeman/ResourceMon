//! A message from an icon in the notification area.
#![allow(unsafe_code)]

use std::ffi::c_void;

use windows::Win32::{
    Foundation::HWND,
    UI::Shell::{NIF_INFO, NIIF_WARNING, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW},
};

/// Shows a message from the icon that `window` added under the number `icon`. Returns whether Windows took it.
/// Windows decides whether the user sees it, such as in quiet hours.
pub fn notify(window: isize, icon: u32, title: &str, text: &str) -> bool {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: HWND(window as *mut c_void),
        uID: icon,
        uFlags: NIF_INFO,
        dwInfoFlags: NIIF_WARNING,
        ..Default::default()
    };
    let mut wide_title = [0; 64];
    let mut wide_text = [0; 256];
    copy(title, &mut wide_title);
    copy(text, &mut wide_text);
    data.szInfoTitle = wide_title;
    data.szInfo = wide_text;
    // SAFETY: `data` is initialized, tells its size, and is only read during the call. Windows checks the handle.
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool()
}

/// Copies whole characters, and leaves at least one zero at the end.
fn copy(text: &str, to: &mut [u16]) {
    let mut end = 0;
    for character in text.chars() {
        let next = end + character.len_utf16();
        if next >= to.len() {
            break;
        }
        character.encode_utf16(&mut to[end..next]);
        end = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_icon_that_is_not_there_is_refused() {
        assert!(!notify(0, 1, "title", "text"));
        assert!(!notify(1, 1, "title", "text"));
    }

    #[test]
    fn long_texts_are_cut_between_characters() {
        let mut short = [7; 4];
        copy("ab😀", &mut short);
        assert_eq!(short[..2], [97, 98]);
        let mut buffer = [0; 5];
        copy("ab😀cd", &mut buffer);
        assert_eq!(buffer[4], 0);
        assert_eq!(String::from_utf16(&buffer[..4]).unwrap(), "ab😀");
    }
}
