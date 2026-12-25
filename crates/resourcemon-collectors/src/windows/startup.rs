//! What Windows starts when someone signs in: the registry, the Startup folders, packaged apps and scheduled tasks.
#![allow(unsafe_code)]

use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use resourcemon_core::{Startup, StartupApp, StartupSource};
use roxmltree::{Document, Node};
use windows::{
    Win32::{
        Foundation::ERROR_FILE_NOT_FOUND,
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            TaskScheduler::{ITaskFolder, ITaskService, TASK_ENUM_HIDDEN, TaskScheduler},
            Variant::VARIANT,
        },
    },
    core::BSTR,
};
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};

const VERSION: &str = r"Software\Microsoft\Windows\CurrentVersion\";
const VERSION_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\";
const APP_MODEL: &str =
    r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\";
/// Far more than any computer has. The same limit holds for tasks and packages.
const MAX_ENTRIES: usize = 10_000;
/// Real ones have some kilobytes.
const MAX_MANIFEST: u64 = 4 << 20;
/// Folders of tasks inside folders of tasks.
const MAX_DEPTH: usize = 32;

/// Whether everything in one place could be read.
type Complete = bool;

pub fn read() -> Startup {
    let mut startup = Startup::default();
    let apps = &mut startup.apps;
    let complete = [
        (StartupSource::UserRun, run(false, false, false, apps)),
        (
            StartupSource::MachineRun,
            run(true, false, false, apps) & run(true, true, false, apps),
        ),
        (StartupSource::UserRunOnce, run(false, false, true, apps)),
        (
            StartupSource::MachineRunOnce,
            run(true, false, true, apps) & run(true, true, true, apps),
        ),
        (
            StartupSource::UserFolder,
            folder(CURRENT_USER, "Startup", apps),
        ),
        (
            StartupSource::MachineFolder,
            folder(LOCAL_MACHINE, "Common Startup", apps),
        ),
        (StartupSource::Packaged, packages(apps)),
        (StartupSource::Task, tasks(apps)),
    ];
    startup.incomplete = complete
        .into_iter()
        .filter_map(|(source, complete)| (!complete).then_some(source))
        .collect();
    startup.apps.sort_by_cached_key(|app| {
        (
            app.source == StartupSource::WindowsTask,
            app.name.to_lowercase(),
        )
    });
    startup
}

/// Whether something is simply not there, which is not a failure.
fn missing<T>(result: &windows_registry::Result<T>) -> bool {
    matches!(result, Err(error) if error.code() == ERROR_FILE_NOT_FOUND.to_hresult())
}

fn app(name: String, source: StartupSource, enabled: Option<bool>, command: String) -> StartupApp {
    let file = file(&command).filter(|file| file.is_file());
    let program = file.map(|file| Arc::new(super::programs::read(&file.to_string_lossy())));
    StartupApp {
        name,
        source,
        enabled,
        command,
        program,
    }
}

/// One of the lists in the registry: for all users of the machine or this one, for 32-bit programs, and for one time.
fn run(machine: bool, narrow: bool, once: bool, apps: &mut Vec<StartupApp>) -> Complete {
    let hive = if machine { LOCAL_MACHINE } else { CURRENT_USER };
    let source = match (machine, once) {
        (false, false) => StartupSource::UserRun,
        (true, false) => StartupSource::MachineRun,
        (false, true) => StartupSource::UserRunOnce,
        (true, true) => StartupSource::MachineRunOnce,
    };
    let path = if narrow { VERSION_32 } else { VERSION };
    let key = hive.open(format!("{path}{}", if once { "RunOnce" } else { "Run" }));
    if missing(&key) {
        return true;
    }
    let Ok(values) = key.as_ref().map(Key::values) else {
        return false;
    };
    let Ok(values) = values else { return false };
    let approved = if narrow { "Run32" } else { "Run" };
    for (name, value) in values.take(MAX_ENTRIES) {
        let Ok(command) = String::try_from(value) else {
            continue;
        };
        if command.trim().is_empty() {
            continue;
        }
        // Windows remembers a choice only for the entries that stay.
        let enabled = if once {
            Some(true)
        } else {
            approval(hive, approved, &name)
        };
        apps.push(app(name, source, enabled, command));
    }
    true
}

/// Whether someone switched an entry off. Windows does not describe how it writes this, so only what is known counts.
fn approval(hive: &Key, kind: &str, name: &str) -> Option<bool> {
    let key = hive.open(format!(r"{VERSION}Explorer\StartupApproved\{kind}"));
    if missing(&key) {
        return Some(true);
    }
    let key = key.ok()?;
    let value = key.get_value(name);
    if missing(&value) {
        return Some(true);
    }
    decide(&value.ok()?)
}

fn decide(value: &[u8]) -> Option<bool> {
    match value {
        [2, 0, 0, 0, ..] => Some(true),
        [3, 0, 0, 0, ..] => Some(false),
        _ => None,
    }
}

fn folder(hive: &Key, name: &str, apps: &mut Vec<StartupApp>) -> Complete {
    let key = hive.open(format!(r"{VERSION}Explorer\User Shell Folders"));
    let Ok(path) = key.and_then(|key| key.get_string(name)) else {
        return false;
    };
    let source = match name {
        "Startup" => StartupSource::UserFolder,
        _ => StartupSource::MachineFolder,
    };
    let files = match fs::read_dir(expand(&path)) {
        Ok(files) => files,
        Err(error) => return error.kind() == io::ErrorKind::NotFound,
    };
    for file in files.flatten().take(MAX_ENTRIES) {
        let path = file.path();
        let name = file.file_name().to_string_lossy().into_owned();
        if !path.is_file() || name.eq_ignore_ascii_case("desktop.ini") {
            continue;
        }
        let title = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let enabled = approval(hive, "StartupFolder", &name);
        apps.push(app(
            title,
            source,
            enabled,
            format!("\"{}\"", path.display()),
        ));
    }
    true
}

fn packages(apps: &mut Vec<StartupApp>) -> Complete {
    let packages = CURRENT_USER.open(format!(r"{APP_MODEL}Repository\Packages"));
    let Ok(names) = packages.as_ref().map(Key::keys) else {
        return false;
    };
    let (Ok(names), Ok(packages)) = (names, &packages) else {
        return false;
    };
    let mut complete = true;
    let mut seen = HashSet::new();
    for package in names.take(MAX_ENTRIES) {
        let Ok(key) = packages.open(&package) else {
            complete = false;
            continue;
        };
        let Ok(root) = key.get_string("PackageRootFolder") else {
            continue;
        };
        let root = PathBuf::from(root);
        let manifest = root.join("AppxManifest.xml");
        // Bundles have no manifest, and packages that were removed have no folder.
        let Ok(size) = fs::metadata(&manifest).map(|file| file.len()) else {
            continue;
        };
        let text = (size <= MAX_MANIFEST).then(|| fs::read_to_string(&manifest).ok());
        let Some(tasks) = text.flatten().and_then(|text| startup_tasks(&text)) else {
            complete = false;
            continue;
        };
        let family = family(&package);
        for task in tasks {
            if !seen.insert(format!(r"{family}\{}", task.id)) {
                continue;
            }
            let state = CURRENT_USER
                .open(format!(r"{APP_MODEL}SystemAppData\{family}\{}", task.id))
                .and_then(|key| key.get_u32("State"));
            // As Windows.ApplicationModel.StartupTaskState counts them.
            let enabled = match state {
                Ok(0 | 1 | 3) => Some(false),
                Ok(2 | 4) => Some(true),
                _ => None,
            };
            // A name can be a reference to a text inside the app.
            let named = [Some(task.name), key.get_string("DisplayName").ok()];
            let mut named = named.into_iter().flatten().filter(|name| {
                !name.trim().is_empty()
                    && !name.starts_with('@')
                    && !name.starts_with("ms-resource")
            });
            let short = package.split('_').next().unwrap_or(&package);
            let name = named.next().unwrap_or_else(|| short.to_owned());
            let command = task
                .executable
                .map(|file| format!("\"{}\"", root.join(file).display()));
            apps.push(app(
                name,
                StartupSource::Packaged,
                enabled,
                command.unwrap_or_default(),
            ));
        }
    }
    complete
}

/// `Name_Version_Architecture_Resource_Publisher` without the parts in the middle.
fn family(package: &str) -> String {
    let first = package.split('_').next().unwrap_or(package);
    let last = package.rsplit('_').next().unwrap_or(package);
    format!("{first}_{last}")
}

struct PackagedTask {
    id: String,
    name: String,
    executable: Option<String>,
}

fn startup_tasks(manifest: &str) -> Option<Vec<PackagedTask>> {
    let document = Document::parse(manifest.trim_start_matches('\u{feff}')).ok()?;
    let extensions = document.descendants().filter(|node| {
        node.has_tag_name_anywhere("Extension")
            && node.attribute("Category") == Some("windows.startupTask")
    });
    let mut tasks = Vec::new();
    for extension in extensions {
        let mut above = extension.ancestors();
        let application = above.find(|node| node.has_tag_name_anywhere("Application"));
        let executable = extension
            .attribute("Executable")
            .or_else(|| application?.attribute("Executable"));
        for task in extension
            .children()
            .filter(|node| node.has_tag_name_anywhere("StartupTask"))
        {
            let id = task.attribute("TaskId").unwrap_or_default();
            // It becomes part of a path in the registry.
            if id.is_empty() || id.contains('\\') {
                continue;
            }
            tasks.push(PackagedTask {
                id: id.to_owned(),
                name: task.attribute("DisplayName").unwrap_or_default().to_owned(),
                executable: executable.map(str::to_owned),
            });
        }
    }
    Some(tasks)
}

/// Finds elements without their namespace, of which manifests have several versions.
trait AnyNamespace<'a> {
    fn has_tag_name_anywhere(&self, name: &str) -> bool;
    fn child(&self, name: &str) -> Option<Node<'a, 'a>>;
    fn child_text(&self, name: &str) -> &'a str;
}

impl<'a> AnyNamespace<'a> for Node<'a, 'a> {
    fn has_tag_name_anywhere(&self, name: &str) -> bool {
        self.is_element() && self.tag_name().name() == name
    }

    fn child(&self, name: &str) -> Option<Node<'a, 'a>> {
        self.children()
            .find(|node| node.has_tag_name_anywhere(name))
    }

    fn child_text(&self, name: &str) -> &'a str {
        let text = self.child(name).and_then(|node| node.text());
        text.unwrap_or_default().trim()
    }
}

/// Asks the Task Scheduler on a thread of its own, because it needs COM, which belongs to a thread.
fn tasks(apps: &mut Vec<StartupApp>) -> Complete {
    let found = std::thread::spawn(|| {
        let mut apps = Vec::new();
        // SAFETY: this thread is new, and what is called here is balanced below.
        if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
            return (apps, false);
        }
        let root = root_folder();
        let complete = root
            .inspect_err(|error| tracing::warn!("scheduled tasks unavailable: {error}"))
            .is_ok_and(|root| task_folder(&root, 0, &mut apps));
        // SAFETY: balances the call above. Everything that uses COM was dropped.
        unsafe { CoUninitialize() };
        (apps, complete)
    });
    let Ok((found, complete)) = found.join() else {
        return false;
    };
    apps.extend(found);
    complete
}

fn root_folder() -> windows::core::Result<ITaskFolder> {
    let nothing = VARIANT::default();
    // SAFETY: COM is ready on this thread, and the arguments outlive the calls.
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        service.Connect(&nothing, &nothing, &nothing, &nothing)?;
        service.GetFolder(&BSTR::from(r"\"))
    }
}

fn task_folder(folder: &ITaskFolder, depth: usize, apps: &mut Vec<StartupApp>) -> Complete {
    if depth > MAX_DEPTH || apps.len() > MAX_ENTRIES {
        return false;
    }
    let mut complete = true;
    // SAFETY: COM is ready on this thread, and the arguments outlive the calls. Places count from one.
    unsafe {
        match folder.GetTasks(TASK_ENUM_HIDDEN.0) {
            Ok(tasks) => {
                for place in 1..=tasks.Count().unwrap_or(0) {
                    let read = tasks.get_Item(&VARIANT::from(place)).and_then(|task| {
                        let (path, name) = (task.Path()?, task.Name()?);
                        Ok((path, name, task.Enabled()?.as_bool(), task.Xml()?))
                    });
                    let Ok((path, name, enabled, xml)) = read else {
                        complete = false;
                        continue;
                    };
                    match task(
                        &path.to_string(),
                        &name.to_string(),
                        enabled,
                        &xml.to_string(),
                    ) {
                        Some(found) => apps.extend(found),
                        None => complete = false,
                    }
                }
            }
            Err(_) => complete = false,
        }
        match folder.GetFolders(0) {
            Ok(folders) => {
                for place in 1..=folders.Count().unwrap_or(0) {
                    let child = folders.get_Item(&VARIANT::from(place));
                    complete &= child.is_ok_and(|child| task_folder(&child, depth + 1, apps));
                }
            }
            Err(_) => complete = false,
        }
    }
    complete
}

/// A task that starts with Windows or when someone signs in. Inside, `None` is for all others; outside, for damaged ones.
fn task(path: &str, name: &str, enabled: bool, xml: &str) -> Option<Option<StartupApp>> {
    let document = Document::parse(xml).ok()?;
    let root = document.root_element();
    let mut starts = false;
    let mut on = false;
    for trigger in root.child("Triggers").iter().flat_map(Node::children) {
        if matches!(trigger.tag_name().name(), "LogonTrigger" | "BootTrigger") {
            starts = true;
            on |= !trigger.child_text("Enabled").eq_ignore_ascii_case("false");
        }
    }
    if !starts {
        return Some(None);
    }
    let actions = root.child("Actions");
    let action = actions.and_then(|actions| actions.child("Exec"));
    let command = action.map_or_else(String::new, |action| {
        let file = action.child_text("Command");
        let quote = if file.contains(' ') && !file.starts_with('"') {
            "\""
        } else {
            ""
        };
        let command = format!("{quote}{file}{quote} {}", action.child_text("Arguments"));
        command.trim_end().to_owned()
    });
    let source = if path.to_lowercase().starts_with(r"\microsoft\windows\") {
        StartupSource::WindowsTask
    } else {
        StartupSource::Task
    };
    Some(Some(app(
        name.to_owned(),
        source,
        Some(enabled && on),
        command,
    )))
}

/// The program that a command starts, as far as that is clear.
fn file(command: &str) -> Option<PathBuf> {
    let command = expand(command.trim());
    let path = if let Some(rest) = command.strip_prefix('"') {
        rest.split('"').next()?
    } else {
        let end = command.to_ascii_lowercase().find(".exe").map(|at| at + 4);
        match end {
            Some(end) => &command[..end],
            None => command.split_whitespace().next()?,
        }
    };
    let path = Path::new(path);
    // Without a folder, which file it is depends on where Windows looks.
    path.is_absolute().then(|| path.to_owned())
}

/// Puts the values of variables such as `%ProgramFiles%` in their places.
fn expand(text: &str) -> String {
    let mut result = String::new();
    let mut parts = text.split('%');
    result += parts.next().unwrap_or_default();
    while let Some(name) = parts.next() {
        let Some(after) = parts.next() else {
            result = result + "%" + name;
            break;
        };
        match std::env::var(name) {
            Ok(value) if !name.is_empty() => result += &value,
            _ => result = result + "%" + name + "%",
        }
        result += after;
    }
    result
}

/// Whether this program starts when the user signs in.
pub fn starts_itself(name: &str) -> bool {
    let key = CURRENT_USER.open(format!("{VERSION}Run"));
    let registered = key.and_then(|key| key.get_string(name)).is_ok();
    registered && approval(CURRENT_USER, "Run", name) != Some(false)
}

/// Makes this program start when the user signs in, or not any more. Changes only this user's own list.
pub fn start_itself(name: &str, start: bool) -> io::Result<()> {
    let own = std::env::current_exe()?;
    let key = CURRENT_USER.create(format!("{VERSION}Run"))?;
    if start {
        key.set_string(name, format!("\"{}\"", own.display()))?;
        // Someone may have switched it off in the settings of Windows.
        let approved = CURRENT_USER.create(format!(r"{VERSION}Explorer\StartupApproved\Run"))?;
        let removed = approved.remove_value(name);
        if missing(&removed) {
            Ok(())
        } else {
            Ok(removed?)
        }
    } else {
        let removed = key.remove_value(name);
        if missing(&removed) {
            Ok(())
        } else {
            Ok(removed?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_this_computer_starts() {
        let startup = read();
        assert!(startup.apps.iter().all(|app| !app.name.is_empty()));
        // Every Windows has tasks of its own that run at the start.
        assert!(
            startup
                .apps
                .iter()
                .any(|app| app.source == StartupSource::WindowsTask)
        );
    }

    #[test]
    fn approvals_that_are_not_known_stay_open() {
        assert_eq!(decide(&[2, 0, 0, 0, 9, 9]), Some(true));
        assert_eq!(decide(&[3, 0, 0, 0]), Some(false));
        for unknown in [&[6, 0, 0, 0][..], &[2, 1, 0, 0], &[2], &[]] {
            assert_eq!(decide(unknown), None);
        }
    }

    #[test]
    fn finds_the_program_in_a_command() {
        let found = |command: &str| file(command).map(|file| file.display().to_string());
        assert_eq!(found(r#""C:\A b\c.exe" -x "y""#).unwrap(), r"C:\A b\c.exe");
        assert_eq!(found(r"C:\A b\c.EXE -x").unwrap(), r"C:\A b\c.EXE");
        assert_eq!(found(r"C:\a.cmd -x").unwrap(), r"C:\a.cmd");
        let windows = std::env::var("SystemRoot").unwrap();
        assert_eq!(
            found(r"%SystemRoot%\x.exe").unwrap(),
            format!(r"{windows}\x.exe")
        );
        for unclear in ["c.exe", "", "\"", "%no such%\\x.exe"] {
            assert_eq!(found(unclear), None, "{unclear}");
        }
        assert_eq!(expand("100% a%%b"), "100% a%%b");
    }

    #[test]
    fn tasks_count_only_when_they_start_with_windows() {
        let xml = |trigger: &str| {
            format!(
                r#"<?xml version="1.0" encoding="UTF-16"?><Task xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
                <Triggers>{trigger}</Triggers><Actions><Exec><Command>C:\no such\x.exe</Command><Arguments>-a</Arguments></Exec></Actions></Task>"#
            )
        };
        let on = xml("<LogonTrigger />");
        let found = task(r"\x", "x", true, &on).unwrap().unwrap();
        assert_eq!(
            (found.source, found.enabled),
            (StartupSource::Task, Some(true))
        );
        assert_eq!(found.command, r#""C:\no such\x.exe" -a"#);
        let off = xml("<BootTrigger><Enabled>false</Enabled></BootTrigger>");
        let found = task(r"\Microsoft\Windows\x", "x", true, &off)
            .unwrap()
            .unwrap();
        assert_eq!(
            (found.source, found.enabled),
            (StartupSource::WindowsTask, Some(false))
        );
        assert!(
            task(r"\x", "x", true, &xml("<TimeTrigger />"))
                .unwrap()
                .is_none()
        );
        assert!(task(r"\x", "x", true, "<Task").is_none());
    }

    #[test]
    fn manifests_tell_their_startup_tasks() {
        let manifest = "\u{feff}<?xml version='1.0'?><Package xmlns='a' xmlns:u='b'><Applications>
            <Application Executable='main.exe'><Extensions>
            <u:Extension Category='windows.startupTask'><u:StartupTask TaskId='one' DisplayName='One' /></u:Extension>
            <u:Extension Category='windows.startupTask' Executable='two.exe'><u:StartupTask TaskId='a\\b' /><u:StartupTask TaskId='two' /></u:Extension>
            <u:Extension Category='other'><u:StartupTask TaskId='three' /></u:Extension>
            </Extensions></Application></Applications></Package>";
        let tasks = startup_tasks(manifest).unwrap();
        let tasks: Vec<_> = tasks
            .iter()
            .map(|task| (&*task.id, task.executable.as_deref()))
            .collect();
        assert_eq!(tasks, [("one", Some("main.exe")), ("two", Some("two.exe"))]);
        assert!(startup_tasks("<!DOCTYPE x [<!ENTITY a 'b'>]><x>&a;</x>").is_none());
        assert_eq!(family("App_1.0_x64__abc"), "App_abc");
    }

    #[test]
    fn this_program_can_be_added_and_removed() {
        struct Remove<'a>(&'a str);

        impl Drop for Remove<'_> {
            fn drop(&mut self) {
                // Also when the test fails, or Windows would start this file at the next sign-in.
                let key = CURRENT_USER.create(format!("{VERSION}Run"));
                let _ = key.and_then(|key| key.remove_value(self.0));
            }
        }

        // A name of its own, so that nothing real is touched.
        let name = format!("ResourceMon test {}", std::process::id());
        let _remove = Remove(&name);
        assert!(!starts_itself(&name));
        start_itself(&name, true).unwrap();
        assert!(starts_itself(&name));
        start_itself(&name, false).unwrap();
        assert!(!starts_itself(&name));
        start_itself(&name, false).unwrap();
    }
}
