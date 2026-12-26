//! Adds the service to Windows and removes it.
//!
//! Its program and its history are in a folder below Program Files, where only administrators can change something.

use std::{
    fs::{self, File},
    io,
    os::windows::{ffi::OsStringExt, io::FromRawHandle},
    path::{Path, PathBuf},
};

use windows::{
    Win32::{
        Foundation::{
            ERROR_ALREADY_EXISTS, ERROR_CANCELLED, ERROR_INVALID_PARAMETER,
            ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_EXISTS, ERROR_SERVICE_NOT_ACTIVE,
            GENERIC_WRITE, HANDLE, HLOCAL, LocalFree, WIN32_ERROR,
        },
        Security::{
            Authorization::{ConvertSidToStringSidW, SE_FILE_OBJECT, SetNamedSecurityInfoW},
            DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetTokenInformation,
            PROTECTED_DACL_SECURITY_INFORMATION, TOKEN_QUERY, TOKEN_USER, TokenUser,
        },
        Storage::FileSystem::{
            CREATE_ALWAYS, CreateDirectoryW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_NONE,
        },
        System::{
            Com::CoTaskMemFree,
            Services::{
                ChangeServiceConfig2W, ChangeServiceConfigW, ControlService, CreateServiceW,
                DeleteService, ENUM_SERVICE_TYPE, OpenSCManagerW, OpenServiceW, SC_ACTION,
                SC_ACTION_RESTART, SC_MANAGER_CONNECT, SC_MANAGER_CREATE_SERVICE,
                SERVICE_ALL_ACCESS, SERVICE_AUTO_START, SERVICE_CONFIG_DELAYED_AUTO_START_INFO,
                SERVICE_CONFIG_DESCRIPTION, SERVICE_CONFIG_FAILURE_ACTIONS,
                SERVICE_CONFIG_FAILURE_ACTIONS_FLAG, SERVICE_CONFIG_REQUIRED_PRIVILEGES_INFO,
                SERVICE_CONTROL_STOP, SERVICE_DELAYED_AUTO_START_INFO, SERVICE_DESCRIPTIONW,
                SERVICE_ERROR_NORMAL, SERVICE_FAILURE_ACTIONS_FLAG, SERVICE_FAILURE_ACTIONSW,
                SERVICE_QUERY_STATUS, SERVICE_REQUIRED_PRIVILEGES_INFOW, SERVICE_RUNNING,
                SERVICE_STATUS, SERVICE_STOPPED, SERVICE_WIN32_OWN_PROCESS, StartServiceW,
            },
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
        UI::Shell::{FOLDERID_ProgramFiles, KNOWN_FOLDER_FLAG, SHGetKnownFolderPath},
    },
    core::{Error, HRESULT, Owned, PCWSTR, PWSTR, w},
};

use super::super::{
    service_control::{elevated, status, wait},
    services::Handle,
};
use super::{Access, NAME, wide};

const PROGRAM: &str = "resourcemon-service.exe";
/// Windows and administrators change everything, users read and run it.
const PROGRAMS: &str = "O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)";
/// Which programs ran is for the one user who installed the service.
const HISTORY: &str = "O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Missing,
    Stopped,
    Running,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Also replaces an older one, and repairs it.
    Install,
    Remove,
    RemoveWithHistory,
}

const CHANGES: [(&str, Change); 3] = [
    ("install", Change::Install),
    ("remove", Change::Remove),
    ("remove-with-history", Change::RemoveWithHistory),
];

pub fn program_files() -> Option<PathBuf> {
    // SAFETY: the identifier is constant.
    let path =
        unsafe { SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KNOWN_FOLDER_FLAG(0), None) }.ok()?;
    // SAFETY: Windows returned a text that ends with zero.
    let text = std::ffi::OsString::from_wide(unsafe { path.as_wide() });
    // SAFETY: the text belongs to us and is not used any more.
    unsafe { CoTaskMemFree(Some(path.0.cast())) };
    Some(text.into())
}

fn folder() -> Option<PathBuf> {
    Some(program_files()?.join("ResourceMon Background"))
}

/// Where the service saves what it records.
pub fn history() -> Option<PathBuf> {
    Some(folder()?.join("history"))
}

pub fn state() -> Option<State> {
    let manager = manager(SC_MANAGER_CONNECT).ok()?;
    match open(&manager, SERVICE_QUERY_STATUS) {
        Ok(service) => Some(match status(&service).ok()?.dwCurrentState {
            SERVICE_RUNNING => State::Running,
            _ => State::Stopped,
        }),
        Err(error) if is(&error, ERROR_SERVICE_DOES_NOT_EXIST) => Some(State::Missing),
        Err(_) => None,
    }
}

/// The process of the service while it runs.
pub(super) fn process() -> Option<u32> {
    let service = open(&manager(SC_MANAGER_CONNECT).ok()?, SERVICE_QUERY_STATUS).ok()?;
    let status = status(&service).ok()?;
    (status.dwCurrentState == SERVICE_RUNNING).then_some(status.dwProcessId)
}

/// The program of the service that belongs to this program, if it is there.
pub fn beside() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?.with_file_name(PROGRAM);
    program.exists().then_some(program)
}

/// Asks Windows for administrator rights and changes the service. Waits until it is done.
pub fn ask(change: Change) -> Result<(), String> {
    let program = beside().ok_or_else(|| format!("{PROGRAM} is not beside this program"))?;
    let (word, _) = CHANGES[change as usize];
    let user = user().map_err(|error| text(&error))?;
    told(elevated(
        &program.to_string_lossy(),
        &format!("{word} {user}"),
    ))
}

/// What the exit code of the program with administrator rights means.
fn told(done: windows::core::Result<u32>) -> Result<(), String> {
    match done {
        Ok(0) => Ok(()),
        Ok(code) => Err(text(&Error::from_hresult(HRESULT::from_win32(code)))),
        Err(error) if is(&error, ERROR_CANCELLED) => Err("the permission was not given".into()),
        Err(error) => Err(text(&error)),
    }
}

/// Does what the arguments say, in a program with administrator rights. The result is an exit code.
pub fn change(arguments: &[String]) -> Result<(), (i32, String)> {
    let known = match arguments {
        [word, user] if is_user(user) => CHANGES.iter().find(|(known, _)| known == word),
        _ => None,
    };
    let done = match known {
        Some((_, Change::Install)) => install(&arguments[1]),
        Some((_, change)) => remove(*change == Change::RemoveWithHistory),
        None => Err(ERROR_INVALID_PARAMETER.into()),
    };
    done.map_err(|error| {
        let code = WIN32_ERROR::from_error(&error).map_or(-1, |code| code.0 as i32);
        (code, text(&error))
    })
}

pub fn is_user(text: &str) -> bool {
    let rest = text.strip_prefix("S-1-");
    rest.is_some_and(|rest| {
        rest.len() < 180 && rest.split('-').all(|part| part.parse::<u64>().is_ok())
    })
}

fn install(user: &str) -> windows::core::Result<()> {
    let folder = folder().ok_or(ERROR_INVALID_PARAMETER)?;
    let manager = manager(SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE)?;
    // Its program cannot be replaced while it runs.
    open(&manager, SERVICE_ALL_ACCESS).map_or(Ok(()), |older| stop(&older))?;
    place(&folder, PROGRAMS, &format!("{HISTORY}{user})"))?;
    let service = register(&manager, &folder.join(PROGRAM), user);
    service.and_then(|service| start(&service))
}

/// Makes the folders and puts a copy of this program there.
fn place(folder: &Path, programs: &str, history: &str) -> windows::core::Result<()> {
    directory(folder, programs)?;
    directory(&folder.join("history"), history)?;
    let mut file = create(&folder.join(PROGRAM), programs)?;
    io::copy(&mut File::open(std::env::current_exe()?)?, &mut file)?;
    Ok(file.sync_all()?)
}

/// An empty file that nobody else can open until it is closed.
fn create(path: &Path, access: &str) -> windows::core::Result<File> {
    let access = Access::new(access)?;
    let path = wide(&path.to_string_lossy());
    // SAFETY: the path ends with zero, and it and the descriptor outlive the call.
    let file = unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            GENERIC_WRITE.0,
            FILE_SHARE_NONE,
            Some(&access.attributes()),
            CREATE_ALWAYS,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }?;
    // SAFETY: the handle belongs to the file alone.
    Ok(unsafe { File::from_raw_handle(file.0) })
}

/// Tells Windows about the service, or about its new program if it knows the service already.
fn register(manager: &Handle, program: &Path, user: &str) -> windows::core::Result<Handle> {
    let command = wide(&format!("\"{}\" run {user}", program.display()));
    let (name, shown) = (wide(NAME), w!("ResourceMon Background"));
    // SAFETY: the texts end with zero and outlive the call.
    let created = unsafe {
        CreateServiceW(
            manager.0,
            PCWSTR(name.as_ptr()),
            shown,
            SERVICE_ALL_ACCESS,
            SERVICE_WIN32_OWN_PROCESS,
            SERVICE_AUTO_START,
            SERVICE_ERROR_NORMAL,
            PCWSTR(command.as_ptr()),
            None,
            None,
            None,
            None,
            None,
        )
    };
    match created {
        Err(error) if is(&error, ERROR_SERVICE_EXISTS) => {
            let service = open(manager, SERVICE_ALL_ACCESS)?;
            // SAFETY: as above.
            unsafe {
                ChangeServiceConfigW(
                    service.0,
                    ENUM_SERVICE_TYPE(SERVICE_WIN32_OWN_PROCESS.0),
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    PCWSTR(command.as_ptr()),
                    None,
                    None,
                    None,
                    None,
                    None,
                    shown,
                )
            }?;
            Ok(service)
        }
        created => created.map(Handle),
    }
}

fn start(service: &Handle) -> windows::core::Result<()> {
    configure(service)?;
    // SAFETY: the handle allows this.
    unsafe { StartServiceW(service.0, None) }?;
    wait(service, SERVICE_RUNNING)
}

fn configure(service: &Handle) -> windows::core::Result<()> {
    let mut about = wide(
        "Counts the network traffic of each program, reads the processor's temperature, and records history while \
        ResourceMon is closed. ResourceMon works without it.",
    );
    let about = SERVICE_DESCRIPTIONW {
        lpDescription: PWSTR(about.as_mut_ptr()),
    };
    // Starting with Windows must not wait for this.
    let delayed = SERVICE_DELAYED_AUTO_START_INFO {
        fDelayedAutostart: true.into(),
    };
    // Everything else that the system account may do is taken away.
    let mut rights: Vec<u16> = "SeChangeNotifyPrivilege\0SeSystemProfilePrivilege\0\0"
        .encode_utf16()
        .collect();
    let rights = SERVICE_REQUIRED_PRIVILEGES_INFOW {
        pmszRequiredPrivileges: PWSTR(rights.as_mut_ptr()),
    };
    let mut again = [SC_ACTION {
        Type: SC_ACTION_RESTART,
        Delay: 60_000,
    }; 3];
    let again = SERVICE_FAILURE_ACTIONSW {
        dwResetPeriod: 86_400,
        cActions: again.len() as u32,
        lpsaActions: again.as_mut_ptr(),
        ..Default::default()
    };
    // Otherwise Windows does so only after a crash, and not when the service says that it failed.
    let also = SERVICE_FAILURE_ACTIONS_FLAG {
        fFailureActionsOnNonCrashFailures: true.into(),
    };
    for (kind, value) in [
        (SERVICE_CONFIG_DESCRIPTION, (&raw const about).cast()),
        (
            SERVICE_CONFIG_DELAYED_AUTO_START_INFO,
            (&raw const delayed).cast(),
        ),
        (
            SERVICE_CONFIG_REQUIRED_PRIVILEGES_INFO,
            (&raw const rights).cast(),
        ),
        (SERVICE_CONFIG_FAILURE_ACTIONS, (&raw const again).cast()),
        (
            SERVICE_CONFIG_FAILURE_ACTIONS_FLAG,
            (&raw const also).cast(),
        ),
    ] {
        // SAFETY: each value has the type that belongs to its kind, and outlives the call.
        unsafe { ChangeServiceConfig2W(service.0, kind, Some(value)) }?;
    }
    Ok(())
}

fn remove(with_history: bool) -> windows::core::Result<()> {
    unregister()?;
    let folder = folder().ok_or(ERROR_INVALID_PARAMETER)?;
    Ok(clear(&folder, with_history)?)
}

fn unregister() -> windows::core::Result<()> {
    let manager = manager(SC_MANAGER_CONNECT)?;
    match open(&manager, SERVICE_ALL_ACCESS) {
        Ok(service) => delete(&service),
        Err(error) if is(&error, ERROR_SERVICE_DOES_NOT_EXIST) => Ok(()),
        Err(error) => Err(error),
    }
}

fn delete(service: &Handle) -> windows::core::Result<()> {
    stop(service)?;
    // SAFETY: the handle allows this.
    unsafe { DeleteService(service.0) }
}

/// Deletes the program, and the folder too if the history shall go.
fn clear(folder: &Path, with_history: bool) -> io::Result<()> {
    let gone = |result: io::Result<()>| match result {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    };
    gone(fs::remove_file(folder.join(PROGRAM)))?;
    if with_history {
        gone(fs::remove_dir_all(folder.join("history")))?;
        gone(fs::remove_dir(folder))?;
    }
    Ok(())
}

fn stop(service: &Handle) -> windows::core::Result<()> {
    let mut answer = SERVICE_STATUS::default();
    // SAFETY: the handle allows this, and the answer outlives the call.
    match unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut answer) } {
        Err(error) if is(&error, ERROR_SERVICE_NOT_ACTIVE) => Ok(()),
        Err(error) => Err(error),
        Ok(()) => wait(service, SERVICE_STOPPED),
    }
}

fn directory(path: &Path, access: &str) -> windows::core::Result<()> {
    let access = Access::new(access)?;
    let path = wide(&path.to_string_lossy());
    // SAFETY: the path ends with zero, and it and the descriptor outlive the call.
    match unsafe { CreateDirectoryW(PCWSTR(path.as_ptr()), Some(&access.attributes())) } {
        // Only an administrator can have made it, but perhaps for another user.
        Err(error) if is(&error, ERROR_ALREADY_EXISTS) => allow(&path, &access),
        done => done,
    }
}

/// Replaces who may use a folder and what is in it. The path ends with zero.
fn allow(path: &[u16], access: &Access) -> windows::core::Result<()> {
    let (mut present, mut defaulted) = Default::default();
    let mut list = std::ptr::null_mut();
    // SAFETY: the descriptor is valid, and all three variables outlive the call.
    unsafe { GetSecurityDescriptorDacl(access.0, &mut present, &mut list, &mut defaulted) }?;
    // SAFETY: the path ends with zero, and the list is a part of the descriptor. Both outlive the call.
    unsafe {
        SetNamedSecurityInfoW(
            PCWSTR(path.as_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(list),
            None,
        )
    }
    .ok()
}

fn manager(access: u32) -> windows::core::Result<Handle> {
    // SAFETY: no pointers are passed.
    unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), access) }.map(Handle)
}

fn open(manager: &Handle, access: u32) -> windows::core::Result<Handle> {
    // SAFETY: the name ends with zero and outlives the call.
    unsafe { OpenServiceW(manager.0, PCWSTR(wide(NAME).as_ptr()), access) }.map(Handle)
}

fn is(error: &Error, code: WIN32_ERROR) -> bool {
    error.code() == code.to_hresult()
}

fn text(error: &Error) -> String {
    error.message().trim_end().trim_end_matches('.').to_owned()
}

/// Who runs this program, in the text form of Windows.
fn user() -> windows::core::Result<String> {
    let mut token = HANDLE::default();
    // SAFETY: the handle outlives the call.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }?;
    // SAFETY: the handle belongs to this value alone.
    let token = unsafe { Owned::new(token) };
    // More than the longest possible one, and aligned for the structure at its beginning.
    let mut buffer = [0_u64; 32];
    let mut size = size_of_val(&buffer) as u32;
    // SAFETY: the buffer has the size that is passed.
    unsafe {
        GetTokenInformation(
            *token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            size,
            &mut size,
        )
    }?;
    // SAFETY: Windows filled the buffer with this structure.
    let sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let mut name = PWSTR::null();
    // SAFETY: the identifier is in the buffer.
    unsafe { ConvertSidToStringSidW(sid, &mut name) }?;
    // SAFETY: Windows returned a text that ends with zero.
    let text = unsafe { name.to_string() };
    // SAFETY: the text belongs to us and is not used any more.
    unsafe { LocalFree(Some(HLOCAL(name.0.cast()))) };
    Ok(text?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_changes_for_a_real_user_are_made() {
        let me = user().unwrap();
        assert!(is_user(&me), "{me}");
        for bad in ["", "S-1-", "S-1-5-x", "S-1-5-18)(A;;GA;;;WD", "BU"] {
            assert!(!is_user(bad), "{bad}");
        }
        for bad in [vec!["install"], vec!["install", "BU"], vec!["format", &me]] {
            let bad: Vec<String> = bad.into_iter().map(Into::into).collect();
            let (code, _) = change(&bad).unwrap_err();
            assert_eq!(code, ERROR_INVALID_PARAMETER.0 as i32);
        }
        for (place, (_, change)) in CHANGES.iter().enumerate() {
            assert_eq!(*change as usize, place);
        }
    }

    #[test]
    fn a_refusal_is_told_apart_from_an_error() {
        assert_eq!(told(Ok(0)), Ok(()));
        let refused = told(Err(ERROR_CANCELLED.into())).unwrap_err();
        assert_eq!(refused, "the permission was not given");
        let wrong = Error::from(ERROR_INVALID_PARAMETER);
        assert_eq!(told(Ok(ERROR_INVALID_PARAMETER.0)), Err(text(&wrong)));
        assert_eq!(told(Err(wrong.clone())), Err(text(&wrong)));
    }

    /// In a folder of the test, with access that lets it be deleted again.
    #[test]
    fn the_program_is_copied_and_only_history_that_shall_go_is_deleted() {
        let beside = tempfile::tempdir().unwrap();
        let folder = beside.path().join("service");
        let access = format!("D:P(A;OICI;FA;;;{})", user().unwrap());
        place(&folder, &access, &access).unwrap();
        let program = folder.join(PROGRAM);
        let own = fs::metadata(std::env::current_exe().unwrap()).unwrap();
        assert_eq!(fs::metadata(&program).unwrap().len(), own.len());
        let saved = folder.join("history").join("saved");
        fs::write(&saved, "kept").unwrap();
        fs::write(&program, "older").unwrap();
        place(&folder, &access, &access).unwrap();
        assert_eq!(fs::metadata(&program).unwrap().len(), own.len());
        assert!(saved.exists(), "a repair keeps the history");
        // Another user installs it, and then the first one again.
        let less = access.replace("FA", "0x1200a9");
        place(&folder, &access, &less).unwrap();
        assert!(fs::write(&saved, "changed").is_err());
        assert_eq!(fs::read_to_string(&saved).unwrap(), "kept");
        place(&folder, &access, &access).unwrap();
        fs::write(&saved, "kept").unwrap();

        clear(&folder, false).unwrap();
        assert!(!program.exists() && saved.exists());
        clear(&folder, true).unwrap();
        assert!(!folder.exists());
        clear(&folder, true).unwrap();
        assert!(place(&folder, "nonsense", &access).is_err());
        assert!(!folder.exists());
    }

    #[test]
    fn the_descriptions_of_access_are_valid() {
        Access::new(PROGRAMS).unwrap();
        Access::new(&format!("{HISTORY}{})", user().unwrap())).unwrap();
        assert!(Access::new("D:P(nonsense)").is_err());
        assert!(state().is_some());
    }
}
