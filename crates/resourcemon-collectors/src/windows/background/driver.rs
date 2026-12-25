//! The PawnIO driver, if someone installed it. It runs only modules that its author signed.

use std::path::Path;

use windows::{
    Win32::{
        Foundation::{HANDLE, HMODULE, WAIT_ABANDONED, WAIT_OBJECT_0},
        System::{
            LibraryLoader::{
                GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
                LoadLibraryExW,
            },
            Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
        },
    },
    core::{HRESULT, Owned, PCSTR, PCWSTR, s},
};

use super::{install, wide};

type Open = unsafe extern "system" fn(*mut HANDLE) -> HRESULT;
type Load = unsafe extern "system" fn(HANDLE, *const u8, usize) -> HRESULT;
type Execute = unsafe extern "system" fn(
    HANDLE,
    PCSTR,
    *const u64,
    usize,
    *mut u64,
    usize,
    *mut usize,
) -> HRESULT;
type Close = unsafe extern "system" fn(HANDLE) -> HRESULT;

/// The driver with one of its modules.
pub struct Driver {
    handle: HANDLE,
    execute: Execute,
    close: Close,
}

impl Drop for Driver {
    fn drop(&mut self) {
        // SAFETY: the handle is open and closed only here.
        let _ = unsafe { (self.close)(self.handle) };
    }
}

impl Driver {
    /// Fails without the driver and without administrator rights.
    pub fn open(module: &[u8]) -> Result<Self, String> {
        let folder = install::program_files().ok_or("there is no folder for programs")?;
        let path = folder.join(r"PawnIO\PawnIOLib.dll");
        if !path.exists() {
            return Err("the PawnIO driver is not installed".into());
        }
        let text = |error: windows::core::Error| error.message();
        let library = library(&path).map_err(text)?;
        let find = |name| {
            // SAFETY: the library stays loaded until the program ends.
            unsafe { GetProcAddress(library, name) }.ok_or("the PawnIO library is not complete")
        };
        // SAFETY: these are the types of these functions in the header of the library.
        let (open, load, execute, close) = unsafe {
            (
                std::mem::transmute::<unsafe extern "system" fn() -> isize, Open>(find(s!(
                    "pawnio_open"
                ))?),
                std::mem::transmute::<unsafe extern "system" fn() -> isize, Load>(find(s!(
                    "pawnio_load"
                ))?),
                std::mem::transmute::<unsafe extern "system" fn() -> isize, Execute>(find(s!(
                    "pawnio_execute"
                ))?),
                std::mem::transmute::<unsafe extern "system" fn() -> isize, Close>(find(s!(
                    "pawnio_close"
                ))?),
            )
        };
        let mut handle = HANDLE::default();
        // SAFETY: the handle outlives the call.
        unsafe { open(&mut handle) }.ok().map_err(text)?;
        let driver = Self {
            handle,
            execute,
            close,
        };
        // SAFETY: the handle is open, and the module and its length outlive the call.
        unsafe { load(driver.handle, module.as_ptr(), module.len()) }
            .ok()
            .map_err(text)?;
        Ok(driver)
    }

    /// Calls a function of the module that answers with one number.
    pub fn ask(&self, function: PCSTR, input: u64) -> Option<u64> {
        let mut value = [0];
        (self.call(function, &[input], &mut value)? == 1).then_some(value[0])
    }

    /// Calls a function of the module that answers with nothing.
    pub fn run(&self, function: PCSTR, inputs: &[u64]) -> Option<()> {
        self.call(function, inputs, &mut []).map(|_| ())
    }

    /// Returns how many numbers came back.
    fn call(&self, function: PCSTR, inputs: &[u64], outputs: &mut [u64]) -> Option<usize> {
        let mut count = 0;
        // SAFETY: the handle is open, and the numbers of both sides outlive the call and are as many as it says.
        let result = unsafe {
            (self.execute)(
                self.handle,
                function,
                inputs.as_ptr(),
                inputs.len(),
                outputs.as_mut_ptr(),
                outputs.len(),
                &mut count,
            )
        };
        result.is_ok().then_some(count)
    }
}

fn library(path: &Path) -> windows::core::Result<HMODULE> {
    let path = wide(&path.to_string_lossy());
    let places = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
    // SAFETY: the path ends with zero and outlives the call. Only administrators can write to its folder.
    unsafe { LoadLibraryExW(PCWSTR(path.as_ptr()), None, places) }
}

/// Monitoring tools agree on names to take turns, because some registers are read in more than one step.
pub struct Turns(Owned<HANDLE>);

impl Turns {
    pub fn new(name: PCWSTR) -> Result<Self, String> {
        // SAFETY: the name is a constant of the caller, which ends with zero.
        let mutex = unsafe { CreateMutexW(None, false, name) }.map_err(|error| error.message())?;
        // SAFETY: the handle belongs to this value alone.
        Ok(Self(unsafe { Owned::new(mutex) }))
    }

    /// Runs `work` when it is our turn, or gives up after `milliseconds`.
    pub fn take<T>(&self, milliseconds: u32, work: impl FnOnce() -> T) -> Option<T> {
        // SAFETY: the handle is open.
        let turn = unsafe { WaitForSingleObject(*self.0, milliseconds) };
        if turn != WAIT_OBJECT_0 && turn != WAIT_ABANDONED {
            return None;
        }
        /// Ends the turn, also if the work panics.
        struct End(HANDLE);
        impl Drop for End {
            fn drop(&mut self) {
                // SAFETY: this thread has the turn, and the handle is open for as long.
                let _ = unsafe { ReleaseMutex(self.0) };
            }
        }
        let _end = End(*self.0);
        Some(work())
    }
}

#[cfg(test)]
mod tests {
    use windows::core::w;

    use super::*;

    #[test]
    fn only_one_has_the_turn() {
        const NAME: PCWSTR = w!(r"Local\ResourceMonTestTurn");
        let turns = Turns::new(NAME).unwrap();
        let other = || {
            let other = std::thread::spawn(|| Turns::new(NAME).unwrap().take(0, || ()));
            other.join().unwrap()
        };
        assert_eq!(turns.take(0, other), Some(None), "someone else has it");
        assert_eq!(other(), Some(()), "it was given back");
    }
}
