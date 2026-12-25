//! The high-contrast mode of Windows.
#![allow(unsafe_code)]

use std::mem::size_of;

use windows::Win32::{
    Graphics::Gdi::{
        COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT,
        COLOR_HOTLIGHT, COLOR_WINDOW, COLOR_WINDOWTEXT, GetSysColor,
    },
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        WindowsAndMessaging::{
            SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
        },
    },
};

use crate::ContrastColors;

pub fn colors() -> Option<ContrastColors> {
    let size = size_of::<HIGHCONTRASTW>() as u32;
    let mut state = HIGHCONTRASTW {
        cbSize: size,
        ..Default::default()
    };
    // SAFETY: `state` has the size given with it and outlives the call.
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            size,
            Some((&raw mut state).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .ok()?;
    state.dwFlags.contains(HCF_HIGHCONTRASTON).then(current)
}

/// The colors that Windows uses now, whatever the mode.
fn current() -> ContrastColors {
    let color = |index| {
        // SAFETY: takes no pointers.
        let color = unsafe { GetSysColor(index) };
        let [red, green, blue, _] = color.to_le_bytes();
        [red, green, blue]
    };
    ContrastColors {
        window: color(COLOR_WINDOW),
        text: color(COLOR_WINDOWTEXT),
        control: color(COLOR_BTNFACE),
        control_text: color(COLOR_BTNTEXT),
        selected: color(COLOR_HIGHLIGHT),
        selected_text: color(COLOR_HIGHLIGHTTEXT),
        disabled: color(COLOR_GRAYTEXT),
        link: color(COLOR_HOTLIGHT),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_differs_from_its_background() {
        let colors = current();
        assert_ne!(colors.window, colors.text);
        assert_ne!(colors.selected, colors.selected_text);
        // Whether the mode is on depends on the machine, so only the call is checked.
        let _ = super::colors();
    }
}
