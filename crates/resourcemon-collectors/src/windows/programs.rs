//! What Windows knows about a program: its file, its title and its icon, and which processes have a window.
#![allow(unsafe_code)]

use std::{collections::HashMap, ffi::c_void, fs, mem::size_of, ptr, sync::Arc, time::SystemTime};

use super::end;
use ntapi::ntexapi::{
    NtQuerySystemInformation, SYSTEM_PROCESS_ID_INFORMATION, SystemProcessIdInformation,
};
use resourcemon_core::{Icon, ProcessKey, Program};
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, LPARAM, TRUE},
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
            Gdi::{
                BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetDC, GetDIBits, HBITMAP,
                HDC, ReleaseDC,
            },
        },
        Security::{GetTokenInformation, TOKEN_QUERY, TokenElevation, TokenSessionId},
        Storage::FileSystem::{
            GetFileVersionInfoSizeW, GetFileVersionInfoW, QueryDosDeviceW, VerQueryValueW,
        },
        System::Threading::{
            OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        },
        UI::{
            Shell::SHDefExtractIconW,
            WindowsAndMessaging::{
                EnumWindows, GW_OWNER, GetClassNameW, GetIconInfo, GetWindow, GetWindowTextLengthW,
                GetWindowThreadProcessId, HICON, ICONINFO, IsHungAppWindow, IsWindowVisible,
            },
        },
    },
    core::{BOOL, HSTRING, Owned, PWSTR},
};

/// Files read in one pass. Opening each takes a moment, and there are many when the application starts.
const READ_PER_PASS: usize = 12;

/// Programs remembered after their last process ended.
const MAX_KEPT: usize = 512;

/// No program describes itself in more than this. Stops a corrupt size from exhausting memory.
const MAX_VERSION_BYTES: u32 = 1024 * 1024;

const ICON_SIZE: usize = 32;

/// Finds the program behind each process, a few new ones at a time.
#[derive(Default)]
pub struct Programs {
    /// `None` when Windows does not tell which file a process runs.
    processes: HashMap<ProcessKey, Option<Arc<Program>>>,
    /// With the time of each file, because an update puts another one in its place.
    files: HashMap<String, (Option<SystemTime>, Arc<Program>)>,
}

impl Programs {
    /// Returns the program of each process, in the same order. Those that are not read yet follow in a later pass.
    pub fn find(&mut self, keys: impl Iterator<Item = ProcessKey>) -> Vec<Option<Arc<Program>>> {
        let mut before = std::mem::take(&mut self.processes);
        let mut budget = READ_PER_PASS;
        let found = keys
            .map(|key| {
                let known = before.remove(&key).or_else(|| {
                    let Some(path) = path(key.pid) else {
                        return Some(None);
                    };
                    let changed = fs::metadata(&path).and_then(|file| file.modified()).ok();
                    if let Some((then, program)) = self.files.get(&path)
                        && *then == changed
                    {
                        return Some(Some(program.clone()));
                    }
                    budget = budget.checked_sub(1)?;
                    let program = Arc::new(read(&path));
                    self.files.insert(path, (changed, program.clone()));
                    Some(Some(program))
                })?;
                self.processes.insert(key, known.clone());
                known
            })
            .collect();
        if self.files.len() > MAX_KEPT {
            self.files
                .retain(|_, (_, program)| Arc::strong_count(program) > 1);
        }
        found
    }
}

pub fn read(path: &str) -> Program {
    let version = VersionInfo::read(path);
    let text = |name| version.as_ref()?.text(name);
    Program {
        path: path.into(),
        title: text("FileDescription"),
        publisher: text("CompanyName"),
        version: text("ProductVersion"),
        file_version: text("FileVersion"),
        icon: icon(path),
    }
}

/// The file a process runs.
fn path(pid: u32) -> Option<String> {
    // SAFETY: has no preconditions.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) };
    // SAFETY: the handle belongs to this function alone.
    let process = process.map(|process| unsafe { Owned::new(process) });
    process
        .ok()
        .and_then(|process| image(&process))
        .or_else(|| dos_path(&unopened(pid)?, device))
}

/// The same for a process that may not be opened, such as the Desktop Window Manager. The path begins with a device.
/// Windows does not document this question; without an answer, the file stays unknown.
fn unopened(pid: u32) -> Option<String> {
    // The longest path, as many bytes as the length can tell.
    let mut buffer = vec![0_u16; 32_767];
    let bytes = (buffer.len() * 2) as u16;
    // SAFETY: the structure has only numbers and pointers, for which zero is valid.
    let mut question: SYSTEM_PROCESS_ID_INFORMATION = unsafe { std::mem::zeroed() };
    question.ProcessId = ptr::without_provenance_mut(pid as usize);
    question.ImageName.MaximumLength = bytes;
    question.ImageName.Buffer = buffer.as_mut_ptr();
    // SAFETY: the pointer and the size describe `question`, whose buffer has the size that it names.
    let status = unsafe {
        NtQuerySystemInformation(
            SystemProcessIdInformation,
            (&raw mut question).cast(),
            size_of::<SYSTEM_PROCESS_ID_INFORMATION>() as u32,
            ptr::null_mut(),
        )
    };
    let length = usize::from(question.ImageName.Length) / 2;
    let path = String::from_utf16(buffer.get(..length)?).ok()?;
    (status >= 0 && !path.is_empty()).then_some(path)
}

/// Replaces the device at the start of a path with its drive letter.
fn dos_path(path: &str, device: impl Fn(char) -> Option<String>) -> Option<String> {
    ('A'..='Z').find_map(|drive| {
        let rest = path.strip_prefix(device(drive)?.as_str())?;
        rest.starts_with('\\').then(|| format!("{drive}:{rest}"))
    })
}

/// What a drive letter stands for, such as `\Device\HarddiskVolume3`.
fn device(drive: char) -> Option<String> {
    let mut buffer = [0_u16; 1_024];
    let name = HSTRING::from(format!("{drive}:"));
    // SAFETY: the name and the buffer outlive the call, which knows the buffer's size.
    let length = unsafe { QueryDosDeviceW(&name, Some(&mut buffer)) } as usize;
    // The first of several texts that each end with a zero.
    let first = buffer.get(..length)?.split(|unit| *unit == 0).next()?;
    let first = String::from_utf16(first).ok()?;
    (!first.is_empty()).then_some(first)
}

/// The same for one certain process.
pub fn file(key: ProcessKey) -> Option<String> {
    image(&certain(key)?)
}

/// The session of a process, and whether it has the rights of an administrator.
pub fn rights(key: ProcessKey) -> (Option<u32>, Option<bool>) {
    let token = || {
        let process = certain(key)?;
        let mut token = HANDLE::default();
        // SAFETY: the process is open and `token` outlives the call.
        unsafe { OpenProcessToken(*process, TOKEN_QUERY, &mut token) }.ok()?;
        // SAFETY: the handle belongs to this value alone.
        Some(unsafe { Owned::new(token) })
    };
    let Some(token) = token() else {
        return (None, None);
    };
    let number = |what| {
        let (mut value, mut size) = (0_u32, 0);
        let length = size_of_val(&value) as u32;
        // SAFETY: the token is open, and `value` has the size that is passed. Both answers are one number of that size.
        unsafe {
            GetTokenInformation(
                *token,
                what,
                Some((&raw mut value).cast()),
                length,
                &mut size,
            )
        }
        .ok()?;
        (size == length).then_some(value)
    };
    let elevated = number(TokenElevation).map(|elevated| elevated != 0);
    (number(TokenSessionId), elevated)
}

/// Opens one certain process, not another one that has its ID by now.
fn certain(key: ProcessKey) -> Option<Owned<HANDLE>> {
    // SAFETY: has no preconditions. The handle belongs to this function alone.
    let process: Owned<HANDLE> =
        unsafe { Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, key.pid).ok()?) };
    (end::created(*process).ok()? == key.started).then_some(process)
}

pub fn image(process: &Owned<HANDLE>) -> Option<String> {
    // The longest path that Windows has.
    let mut buffer = vec![0_u16; 32_768];
    let mut length = buffer.len() as u32;
    let text = PWSTR(buffer.as_mut_ptr());
    // SAFETY: the handle is open, and `text` points to `length` writable units.
    unsafe { QueryFullProcessImageNameW(**process, PROCESS_NAME_WIN32, text, &mut length) }.ok()?;
    let path = String::from_utf16(buffer.get(..length as usize)?).ok()?;
    (!path.is_empty()).then_some(path)
}

/// The description that a program's file carries.
struct VersionInfo {
    data: Vec<u8>,
    /// Language and code page, as they appear in the name of a text.
    language: String,
}

impl VersionInfo {
    fn read(path: &str) -> Option<Self> {
        let path = HSTRING::from(path);
        // SAFETY: the path outlives the call.
        let bytes = unsafe { GetFileVersionInfoSizeW(&path, None) };
        if bytes == 0 || bytes > MAX_VERSION_BYTES {
            return None;
        }
        let mut data = vec![0_u8; bytes as usize];
        // SAFETY: `data` has `bytes` writable bytes.
        unsafe { GetFileVersionInfoW(&path, None, bytes, data.as_mut_ptr().cast()) }.ok()?;
        let mut info = Self {
            data,
            language: "040904B0".into(),
        };
        if let Some(&[a, b, c, d, ..]) = info.value(r"\VarFileInfo\Translation", 1) {
            let [language, page] = [[a, b], [c, d]].map(u16::from_le_bytes);
            info.language = format!("{language:04X}{page:04X}");
        }
        Some(info)
    }

    /// The bytes of a value, whose length Windows counts in units of `unit` bytes.
    fn value(&self, name: &str, unit: usize) -> Option<&[u8]> {
        let mut start: *mut c_void = ptr::null_mut();
        let mut length = 0;
        let name = HSTRING::from(name);
        // SAFETY: `data` was filled by `GetFileVersionInfoW`, and the results are written to live variables.
        let found =
            unsafe { VerQueryValueW(self.data.as_ptr().cast(), &name, &mut start, &mut length) };
        if !found.as_bool() {
            return None;
        }
        // Checked, so that a damaged file cannot make this read past its data.
        let from = (start as usize).checked_sub(self.data.as_ptr() as usize)?;
        let to = from.checked_add((length as usize).checked_mul(unit)?)?;
        self.data.get(from..to)
    }

    fn text(&self, name: &str) -> Option<String> {
        let name = format!(r"\StringFileInfo\{}\{name}", self.language);
        let units: Vec<u16> = self
            .value(&name, 2)?
            .as_chunks()
            .0
            .iter()
            .map(|unit| u16::from_le_bytes(*unit))
            .take_while(|unit| *unit != 0)
            .collect();
        let text = String::from_utf16_lossy(&units);
        let text = text.trim();
        // A description is one line. Anything longer is not a name.
        (!text.is_empty() && text.len() <= 200).then(|| text.to_owned())
    }
}

fn icon(path: &str) -> Option<Icon> {
    let mut handle = HICON::default();
    let size = ICON_SIZE as u32;
    // `ExtractIconExW` gives larger ones where Windows enlarges everything, of which only a part would be read.
    // SAFETY: the path outlives the call, which writes at most one handle.
    let found =
        unsafe { SHDefExtractIconW(&HSTRING::from(path), 0, 0, Some(&mut handle), None, size) };
    if found.is_err() || handle.is_invalid() {
        return None;
    }
    // SAFETY: Windows just made this icon for this function, which owns it.
    let handle = unsafe { Owned::new(handle) };
    let mut info = ICONINFO::default();
    // SAFETY: the icon is valid and `info` outlives the call.
    unsafe { GetIconInfo(*handle, &mut info) }.ok()?;
    // SAFETY: `GetIconInfo` makes copies of both bitmaps, which the caller has to delete.
    let (color, mask) = unsafe { (Owned::new(info.hbmColor), Owned::new(info.hbmMask)) };
    if color.is_invalid() {
        return None;
    }
    let mut rgba = pixels(*color)?;
    let (pixels, _) = rgba.as_chunks_mut::<4>();
    // Old icons have no transparency of their own but a mask, which is white where nothing is drawn.
    if pixels.iter().all(|pixel| pixel[3] == 0) {
        let mask = self::pixels(*mask)?;
        for (pixel, mask) in pixels.iter_mut().zip(mask.as_chunks::<4>().0) {
            pixel[3] = if mask[0] == 0 { 255 } else { 0 };
        }
    }
    for pixel in pixels {
        // Windows stores blue first.
        pixel.swap(0, 2);
    }
    Some(Icon {
        size: ICON_SIZE,
        rgba: rgba.into(),
    })
}

/// The upper left part of a bitmap as rows from the top, four bytes for each pixel.
fn pixels(bitmap: HBITMAP) -> Option<Vec<u8>> {
    struct Screen(HDC);
    impl Drop for Screen {
        fn drop(&mut self) {
            // SAFETY: the context came from `GetDC` with the same window, and is released once.
            unsafe { ReleaseDC(None, self.0) };
        }
    }
    let mut pixels = vec![0_u8; ICON_SIZE * ICON_SIZE * 4];
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: ICON_SIZE as i32,
            // Negative means that the first row is the top one.
            biHeight: -(ICON_SIZE as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: no window means the whole screen, which always exists.
    let screen = Screen(unsafe { GetDC(None) });
    // SAFETY: the header describes exactly the size of `pixels`, and the bitmap is valid.
    let rows = unsafe {
        GetDIBits(
            screen.0,
            bitmap,
            0,
            ICON_SIZE as u32,
            Some(pixels.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        )
    };
    (rows > 0).then_some(pixels)
}

/// The processes with a window that the user can see. Titles are not read, only whether there is one, and whether it has
/// stopped answering.
pub fn windowed() -> HashMap<u32, bool> {
    fn is_ghost(window: HWND) -> bool {
        let mut class = [0; 8];
        // SAFETY: the call allows a window that has just closed, and writes at most the length of the live buffer.
        let length = unsafe { GetClassNameW(window, &mut class) };
        String::from_utf16_lossy(&class[..length.max(0) as usize]) == "Ghost"
    }

    unsafe extern "system" fn visit(window: HWND, found: LPARAM) -> BOOL {
        // SAFETY: `found` is the map that `windowed` passed, which nothing else uses during the call.
        let found = unsafe { &mut *(found.0 as *mut HashMap<u32, bool>) };
        let mut pid = 0;
        let mut cloaked = 0_u32;
        // SAFETY: these calls allow a window that has just closed, and write to live variables of the size given.
        let shown = unsafe {
            GetWindowThreadProcessId(window, Some(&mut pid));
            let _ = DwmGetWindowAttribute(
                window,
                DWMWA_CLOAKED,
                ptr::from_mut(&mut cloaked).cast(),
                size_of::<u32>() as u32,
            );
            IsWindowVisible(window).as_bool()
                // Windows draws a copy over a window that does not respond. It belongs to dwm.exe, which is not at fault.
                && !is_ghost(window)
                // Windows asks one of our own for it, which waits for its thread. That one waits for this when the app closes.
                && (pid == std::process::id() || GetWindowTextLengthW(window) > 0)
                // Dialogs belong to another window.
                && GetWindow(window, GW_OWNER).is_err()
        };
        if shown && cloaked == 0 {
            // SAFETY: as above.
            let hung = unsafe { IsHungAppWindow(window) }.as_bool();
            *found.entry(pid).or_default() |= hung;
        }
        TRUE
    }
    let mut found = HashMap::new();
    // SAFETY: `visit` receives the map only during this call, and does not unwind.
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(ptr::from_mut(&mut found) as isize)) };
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notepad() -> String {
        format!(
            r"{}\System32\notepad.exe",
            std::env::var("SystemRoot").unwrap()
        )
    }

    #[test]
    fn describes_a_program_of_windows() {
        let program = read(&notepad());
        assert!(program.title.is_some());
        assert!(program.publisher.unwrap().contains("Microsoft"));
        assert!(program.file_version.is_some());
        let icon = program.icon.unwrap();
        assert_eq!(icon.rgba.len(), icon.size * icon.size * 4);
        let (pixels, _) = icon.rgba.as_chunks::<4>();
        assert!(pixels.iter().any(|pixel| pixel[3] == 255));
        assert!(pixels.iter().any(|pixel| pixel[3] == 0));
    }

    #[test]
    fn values_lie_inside_the_data() {
        let info = VersionInfo::read(&notepad()).unwrap();
        let value = info.value(r"\VarFileInfo\Translation", 1).unwrap();
        assert!(value.len() >= 4);
        assert!(info.value(r"\No\Such", 1).is_none());
        // Longer than the data that Windows returned.
        assert!(info.value(r"\VarFileInfo\Translation", 1 << 30).is_none());
    }

    #[test]
    fn files_without_a_description_are_nameless() {
        let program = read(r"C:\no\such\file.exe");
        assert!(program.title.is_none() && program.icon.is_none());
    }

    #[test]
    fn finds_programs_that_may_not_be_opened() {
        let own = std::env::current_exe().unwrap();
        let native = unopened(std::process::id()).unwrap();
        assert!(native.starts_with(r"\Device\"), "{native}");
        assert_eq!(dos_path(&native, device).unwrap(), own.to_str().unwrap());
        assert_eq!(unopened(u32::MAX), None);

        let device = |drive| (drive == 'C').then(|| r"\Device\HarddiskVolume3".to_owned());
        let found = |path: &str| dos_path(path, device);
        assert_eq!(
            found(r"\Device\HarddiskVolume3\a.exe").unwrap(),
            r"C:\a.exe"
        );
        assert_eq!(found(r"\Device\HarddiskVolume31\a.exe"), None);
    }

    #[test]
    fn finds_this_program_and_forgets_ended_processes() {
        let mut programs = Programs::default();
        let own = ProcessKey {
            pid: std::process::id(),
            started: 1,
        };
        let found = programs.find([own].into_iter());
        let path = &found[0].as_ref().unwrap().path;
        assert_eq!(**path, *std::env::current_exe().unwrap().to_str().unwrap());
        let again = programs.find([own].into_iter());
        assert!(Arc::ptr_eq(
            again[0].as_ref().unwrap(),
            found[0].as_ref().unwrap()
        ));
        programs.find(std::iter::empty());
        assert!(programs.processes.is_empty());
        // As if the file was another one then.
        for (time, _) in programs.files.values_mut() {
            *time = None;
        }
        let updated = programs.find([own].into_iter());
        assert!(!Arc::ptr_eq(
            updated[0].as_ref().unwrap(),
            found[0].as_ref().unwrap()
        ));
    }

    #[test]
    fn lists_windows_without_failing() {
        // A machine without a desktop has none, so only the call itself is checked.
        assert!(!windowed().contains_key(&0));
    }

    #[test]
    fn a_window_of_this_program_that_does_not_answer_holds_nothing_up() {
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP, WS_VISIBLE,
        };
        // SAFETY: the class belongs to Windows, and no pointer outlives the call.
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                windows::core::w!("STATIC"),
                windows::core::w!("ResourceMon test"),
                WS_POPUP | WS_VISIBLE,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        // This thread owns the window and handles no messages while it waits.
        let (done, found) = std::sync::mpsc::channel();
        std::thread::spawn(move || done.send(windowed()));
        let found = found.recv_timeout(std::time::Duration::from_secs(10));
        // SAFETY: this thread made the window.
        unsafe { DestroyWindow(window) }.unwrap();
        assert!(found.unwrap().contains_key(&std::process::id()));
    }
}
