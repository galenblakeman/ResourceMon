//! Adds the service to Windows and removes it.
//!
//! Its program and its history are in a folder below Program Files, where only administrators can change something.

use std::{
    fs::{self, File},
    io,
    os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::FromRawHandle},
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
            FILE_SHARE_READ,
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
                SERVICE_CONTROL_STOP, SERVICE_DELAYED_AUTO_START_INFO, SERVICE_DEMAND_START,
                SERVICE_DESCRIPTIONW, SERVICE_ERROR_NORMAL, SERVICE_FAILURE_ACTIONS_FLAG,
                SERVICE_FAILURE_ACTIONSW, SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS,
                SERVICE_REQUIRED_PRIVILEGES_INFOW, SERVICE_RUNNING, SERVICE_STATUS,
                SERVICE_STOPPED, SERVICE_WIN32_OWN_PROCESS,
            },
            Threading::{
                GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_SYNCHRONIZE,
                WaitForSingleObject,
            },
        },
        UI::Shell::{FOLDERID_ProgramFiles, KNOWN_FOLDER_FLAG, SHGetKnownFolderPath},
    },
    core::{Error, GUID, HRESULT, Owned, PCWSTR, PWSTR, w},
};

use super::super::{
    service_control::{PATIENCE, elevated, start, status, wait},
    services::{Handle, command},
};
use super::{Access, NAME, Options, wide};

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
    /// Also replaces an older one, and repairs it. What the user chose for that stays.
    Install,
    /// The same with other options. A service that was stopped stays so. `forget` deletes what it recorded.
    Set {
        options: Options,
        forget: bool,
    },
    Start,
    Stop,
    Remove,
    RemoveWithHistory,
}

const FORGET: &str = "forget";

impl Change {
    /// How the program with administrator rights is told, before and after the user.
    fn words(self) -> (&'static str, Vec<String>) {
        let word = match self {
            Self::Install => "install",
            Self::Set { options, forget } => {
                let mut words = options.words();
                words.extend(forget.then(|| FORGET.into()));
                return ("set", words);
            }
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Remove => "remove",
            Self::RemoveWithHistory => "remove-with-history",
        };
        (word, Vec::new())
    }

    fn read(word: &str, rest: &[String]) -> Option<Self> {
        let set = Self::Set {
            options: Options::read(rest.iter().map(String::as_str)),
            forget: rest.iter().any(|word| word == FORGET),
        };
        let all = [
            Self::Install,
            set,
            Self::Start,
            Self::Stop,
            Self::Remove,
            Self::RemoveWithHistory,
        ];
        // Also refuses words that are not known, or that come twice or in another order.
        all.into_iter()
            .find(|one| one.words() == (word, rest.to_vec()))
    }
}

pub fn program_files() -> Option<PathBuf> {
    known_folder(&FOLDERID_ProgramFiles)
}

pub fn known_folder(id: &GUID) -> Option<PathBuf> {
    // SAFETY: the identifier outlives the call.
    let path = unsafe { SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None) }.ok()?;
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

/// What the user lets the service do. `None` if there is none, or Windows does not tell.
pub fn options() -> Option<Options> {
    let service = open(&manager(SC_MANAGER_CONNECT).ok()?, SERVICE_QUERY_CONFIG).ok()?;
    chosen(&service)
}

fn chosen(service: &Handle) -> Option<Options> {
    let (command, automatic) = command(service)?;
    Some(Options {
        automatic,
        ..Options::of(&command)
    })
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
    let (word, rest) = change.words();
    let user = user().map_err(|error| text(&error))?;
    let arguments = [&[word.into(), user], &*rest].concat().join(" ");
    told(elevated(&program.to_string_lossy(), &arguments))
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
        [word, user, rest @ ..] if is_user(user) => {
            Change::read(word, rest).map(|change| (change, user))
        }
        _ => None,
    };
    let done = match known {
        Some((Change::Install, user)) => install(user, None, false),
        Some((Change::Set { options, forget }, user)) => install(user, Some(options), forget),
        Some((Change::Start, _)) => registered().and_then(|service| start(&service)),
        Some((Change::Stop, _)) => registered().and_then(|service| stop(&service)),
        Some((Change::Remove, _)) => remove(false),
        Some((Change::RemoveWithHistory, _)) => remove(true),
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

fn registered() -> windows::core::Result<Handle> {
    open(&manager(SC_MANAGER_CONNECT)?, SERVICE_ALL_ACCESS)
}

/// Without `options`, those of an older one stay.
fn install(user: &str, options: Option<Options>, forget: bool) -> windows::core::Result<()> {
    // At once, because stopping an older service takes long enough to put another program in this place.
    let program = held()?;
    let (folder, manager) = target()?;
    let (kept, stopped) = retire(&manager)?;
    let chosen = options.or(kept).unwrap_or_default();
    let service = replace(&manager, &program, &folder, user, chosen, forget).inspect_err(|_| {
        // What ran before goes on, if it is still there.
        if !stopped && let Ok(older) = open(&manager, SERVICE_ALL_ACCESS) {
            let _ = start(&older);
        }
    })?;
    if stays_stopped(stopped, options) {
        return Ok(());
    }
    start(&service)
}

/// This program, which nobody can change, rename or replace while it is open. Its folder is one that anyone can write to.
fn held() -> io::Result<File> {
    let mut options = File::options();
    let options = options.read(true).share_mode(FILE_SHARE_READ.0);
    options.open(std::env::current_exe()?)
}

fn target() -> windows::core::Result<(PathBuf, Handle)> {
    let folder = folder().ok_or(ERROR_INVALID_PARAMETER)?;
    let manager = manager(SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE)?;
    Ok((folder, manager))
}

/// Stops an older service, because its program cannot be replaced while it runs. Returns what the user chose for it, and
/// whether it was stopped already.
fn retire(manager: &Handle) -> windows::core::Result<(Option<Options>, bool)> {
    let Ok(older) = open(manager, SERVICE_ALL_ACCESS) else {
        return Ok((None, false));
    };
    let stopped = status(&older)?.dwCurrentState == SERVICE_STOPPED;
    stop(&older)?;
    Ok((chosen(&older), stopped))
}

fn replace(
    manager: &Handle,
    program: &File,
    folder: &Path,
    user: &str,
    options: Options,
    forget: bool,
) -> windows::core::Result<Handle> {
    prepare(program, folder, user, forget)?;
    let service = register(manager, &folder.join(PROGRAM), user, options)?;
    configure(&service, options.automatic)?;
    Ok(service)
}

fn prepare(program: &File, folder: &Path, user: &str, forget: bool) -> windows::core::Result<()> {
    if forget {
        gone(fs::remove_dir_all(folder.join("history")))?;
    }
    place(program, folder, PROGRAMS, &format!("{HISTORY}{user})"))
}

/// Other options do not start a service that was stopped. A repair, which has none, starts it in any case.
fn stays_stopped(stopped: bool, options: Option<Options>) -> bool {
    stopped && options.is_some()
}

/// Makes the folders and puts a copy of the program there.
fn place(
    mut program: &File,
    folder: &Path,
    programs: &str,
    history: &str,
) -> windows::core::Result<()> {
    directory(folder, programs)?;
    directory(&folder.join("history"), history)?;
    // The older program stays whole until the new one is.
    let new = folder.join("resourcemon-service.new");
    let mut copy = || {
        let mut file = create(&new, programs)?;
        io::copy(&mut program, &mut file)?;
        file.sync_all()?;
        drop(file);
        Ok(fs::rename(&new, folder.join(PROGRAM))?)
    };
    copy().inspect_err(|_| {
        let _ = fs::remove_file(&new);
    })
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
fn register(
    manager: &Handle,
    program: &Path,
    user: &str,
    options: Options,
) -> windows::core::Result<Handle> {
    let words = [&["run".into(), user.into()], &*options.words()].concat();
    let words = words.join(" ");
    let command = wide(&format!("\"{}\" {words}", program.display()));
    let begins = if options.automatic {
        SERVICE_AUTO_START
    } else {
        SERVICE_DEMAND_START
    };
    let (name, shown) = (wide(NAME), w!("ResourceMon Background"));
    // SAFETY: the texts end with zero and outlive the call.
    let created = unsafe {
        CreateServiceW(
            manager.0,
            PCWSTR(name.as_ptr()),
            shown,
            SERVICE_ALL_ACCESS,
            SERVICE_WIN32_OWN_PROCESS,
            begins,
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
                    begins,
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

fn configure(service: &Handle, automatic: bool) -> windows::core::Result<()> {
    let mut about = wide(
        "Counts the network traffic of each program, reads the processor's temperature, and records history while \
        ResourceMon is closed. ResourceMon works without it.",
    );
    let about = SERVICE_DESCRIPTIONW {
        lpDescription: PWSTR(about.as_mut_ptr()),
    };
    // Starting with Windows must not wait for this.
    let delayed = SERVICE_DELAYED_AUTO_START_INFO {
        fDelayedAutostart: automatic.into(),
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

/// Nothing is wrong if it was not there.
fn gone(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Deletes the program, and the folder too if the history shall go.
fn clear(folder: &Path, with_history: bool) -> io::Result<()> {
    gone(fs::remove_file(folder.join(PROGRAM)))?;
    if with_history {
        gone(fs::remove_dir_all(folder.join("history")))?;
        gone(fs::remove_dir(folder))?;
    }
    Ok(())
}

/// Also waits for its process, which holds the program a moment longer than the service runs.
fn stop(service: &Handle) -> windows::core::Result<()> {
    let id = status(service)?.dwProcessId;
    // SAFETY: has no preconditions. The handle belongs to `process` alone.
    let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, id).map(|one| Owned::new(one)) };
    let mut answer = SERVICE_STATUS::default();
    // SAFETY: the handle allows this, and the answer outlives the call.
    match unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut answer) } {
        Err(error) if is(&error, ERROR_SERVICE_NOT_ACTIVE) => Ok(()),
        Err(error) => Err(error),
        Ok(()) => wait(service, SERVICE_STOPPED),
    }?;
    if let Ok(process) = process {
        // SAFETY: the handle is open. If this takes too long, replacing the program tells why.
        unsafe { WaitForSingleObject(*process, PATIENCE.as_millis() as u32) };
    }
    Ok(())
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
    use windows::Win32::Foundation::ERROR_ACCESS_DENIED;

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
    }

    #[test]
    fn each_change_is_read_as_it_was_written() {
        let options = Options {
            disks: false,
            automatic: false,
            usage_days: 7,
            ..Options::default()
        };
        let set = |forget| Change::Set { options, forget };
        for change in [
            Change::Install,
            set(false),
            set(true),
            Change::Start,
            Change::Stop,
            Change::Remove,
            Change::RemoveWithHistory,
        ] {
            let (word, rest) = change.words();
            assert_eq!(Change::read(word, &rest), Some(change));
        }
        let read = |word, rest: &[&str]| {
            let rest: Vec<String> = rest.iter().map(|word| (*word).into()).collect();
            Change::read(word, &rest)
        };
        assert_eq!(read("set", &["manual", "no-disks"]), None);
        assert_eq!(read("set", &["no-disks", "other"]), None);
        assert_eq!(read("set", &["trend-days=2"]), None);
        assert_eq!(read("remove", &[FORGET]), None);
        assert_eq!(read("format", &[]), None);
    }

    #[test]
    fn only_other_options_leave_a_stopped_service_stopped() {
        let options = Some(Options::default());
        assert!(stays_stopped(true, options));
        assert!(!stays_stopped(true, None), "a repair starts it");
        assert!(!stays_stopped(false, options));
        assert!(!stays_stopped(false, None));
    }

    /// The handles do not allow a change, not even for an administrator, so Windows refuses each one.
    #[test]
    fn a_change_that_windows_refuses_is_an_error() {
        let manager = manager(SC_MANAGER_CONNECT).unwrap();
        // SAFETY: the name is constant.
        let running = unsafe { OpenServiceW(manager.0, w!("EventLog"), SERVICE_QUERY_STATUS) };
        let running = Handle(running.unwrap());
        assert!(is(&stop(&running).unwrap_err(), ERROR_ACCESS_DENIED));
        assert_eq!(status(&running).unwrap().dwCurrentState, SERVICE_RUNNING);

        let before = state();
        for automatic in [true, false] {
            let options = Options {
                automatic,
                ..Options::default()
            };
            let made = register(&manager, Path::new("C:\\none.exe"), "S-1-5-18", options);
            assert!(is(&made.err().unwrap(), ERROR_ACCESS_DENIED));
        }
        assert_eq!(state(), before);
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
        let place = |folder: &Path, programs: &str, history: &str| {
            super::place(&held().unwrap(), folder, programs, history)
        };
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
        fs::write(&program, "older").unwrap();
        let held = create(&folder.join("resourcemon-service.new"), &access).unwrap();
        assert!(place(&folder, &access, &access).is_err());
        assert_eq!(fs::read_to_string(&program).unwrap(), "older");
        drop(held);
        place(&folder, &access, &access).unwrap();
        // Only the program and the history.
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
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
    fn the_program_cannot_be_replaced_while_it_is_held() {
        let held = held().unwrap();
        let program = std::env::current_exe().unwrap();
        assert!(File::options().write(true).open(&program).is_err());
        assert!(fs::rename(&program, program.with_extension("moved")).is_err());
        drop(held);
    }

    #[test]
    fn the_descriptions_of_access_are_valid() {
        Access::new(PROGRAMS).unwrap();
        Access::new(&format!("{HISTORY}{})", user().unwrap())).unwrap();
        assert!(Access::new("D:P(nonsense)").is_err());
        assert!(state().is_some());
    }
}
