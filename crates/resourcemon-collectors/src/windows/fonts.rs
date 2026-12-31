//! The fonts of Windows, without a copy of their files in memory.
#![allow(unsafe_code)]

use std::fs::File;

use memmap2::Mmap;
use windows::Win32::UI::Shell::FOLDERID_Fonts;

use super::background::install::known_folder;

/// A file of the Windows folder for fonts, by its name.
pub fn system_font(name: &str) -> Option<Mmap> {
    // Only administrators can write there, which the mapping relies on.
    if name.contains(['\\', '/', ':']) {
        return None;
    }
    let file = File::open(known_folder(&FOLDERID_Fonts)?.join(name)).ok()?;
    // SAFETY: the contents must not change while they are mapped. Windows does not let a mapped file be shortened, and
    // replaces fonts with new files.
    unsafe { Mmap::map(&file) }.ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_files_of_the_folder_are_mapped() {
        let font = super::system_font("segoeui.ttf").unwrap();
        assert_eq!(font[..4], [0, 1, 0, 0], "a TrueType font");
        assert!(super::system_font(r"..\win.ini").is_none());
        assert!(super::system_font(r"C:\Windows\win.ini").is_none());
        assert!(super::system_font("no such font.ttf").is_none());
    }
}
