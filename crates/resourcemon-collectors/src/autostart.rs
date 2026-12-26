//! What a Linux desktop starts when someone signs in: the files in the `autostart` folders of the XDG specification.

use std::{
    collections::{HashMap, HashSet},
    env,
    fs::{self, File},
    io::{self, Read},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::Arc,
};

use resourcemon_core::{Program, Startup, StartupApp, StartupSource};

const MAX_ENTRIES: usize = 4_096;
/// Real ones have some kilobytes, most of them translations.
const MAX_FILE: u64 = 256 << 10;

/// What decides whether an entry starts in this session.
struct Session {
    /// The user's own folder first. A file there replaces one with the same name in the others.
    folders: Vec<(PathBuf, StartupSource)>,
    desktops: Vec<String>,
    /// Where programs without a path are.
    programs: Vec<PathBuf>,
}

pub fn read() -> Startup {
    list(&Session::current())
}

impl Session {
    fn current() -> Self {
        let set = |name| env::var_os(name).filter(|value| !value.is_empty());
        let own = set("XDG_CONFIG_HOME").map(PathBuf::from);
        let own = own.or_else(|| Some(env::home_dir()?.join(".config")));
        let shared = set("XDG_CONFIG_DIRS").unwrap_or_else(|| "/etc/xdg".into());
        let own = own.map(|folder| (folder, StartupSource::UserAutostart));
        let shared = env::split_paths(&shared).map(|one| (one, StartupSource::SystemAutostart));
        let folders = own.into_iter().chain(shared);
        let desktops = env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        Self {
            folders: folders
                .filter(|(folder, _)| folder.is_absolute())
                .map(|(folder, source)| (folder.join("autostart"), source))
                .collect(),
            desktops: desktops.split(':').map(str::to_owned).collect(),
            programs: env::split_paths(&set("PATH").unwrap_or_default()).collect(),
        }
    }

    fn is_in(&self, desktops: &str) -> bool {
        let mut desktops = desktops.split(';').filter(|name| !name.is_empty());
        desktops.any(|name| self.desktops.iter().any(|own| own == name))
    }

    fn find(&self, program: &str) -> Option<PathBuf> {
        let runs = |path: &PathBuf| {
            path.is_absolute()
                && path
                    .metadata()
                    .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
        };
        if program.contains('/') {
            return Some(program.into()).filter(runs);
        }
        let mut places = self.programs.iter().map(|folder| folder.join(program));
        places.find(runs)
    }
}

fn list(session: &Session) -> Startup {
    let mut startup = Startup::default();
    let mut seen = HashSet::new();
    for (folder, source) in &session.folders {
        let mut failed = false;
        let entries = match fs::read_dir(folder) {
            Ok(entries) => Some(entries),
            Err(error) => {
                failed = error.kind() != io::ErrorKind::NotFound;
                None
            }
        };
        for entry in entries.into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|ending| ending != "desktop") {
                continue;
            }
            if startup.apps.len() >= MAX_ENTRIES {
                failed = true;
                break;
            }
            if !seen.insert(entry.file_name()) {
                continue;
            }
            let text = text(&path);
            failed |= text.is_err();
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            startup
                .apps
                .push(app(&name, *source, &text.unwrap_or_default(), session));
        }
        if failed && !startup.incomplete.contains(source) {
            startup.incomplete.push(*source);
        }
    }
    startup
        .apps
        .sort_by_cached_key(|app| app.name.to_lowercase());
    startup
}

fn text(path: &Path) -> io::Result<String> {
    // Opening a pipe would wait for whoever writes to it.
    if !fs::metadata(path)?.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_FILE + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn app(file: &str, source: StartupSource, text: &str, session: &Session) -> StartupApp {
    let values = values(text);
    let get = |key| values.get(key).copied().unwrap_or_default();
    let is = |key, value: &str| get(key).eq_ignore_ascii_case(value);
    let command = get("Exec");
    let off = is("Hidden", "true")
        || is("X-GNOME-Autostart-enabled", "false") && session.is_in("GNOME")
        || values
            .get("OnlyShowIn")
            .is_some_and(|names| !names.is_empty() && !session.is_in(names))
        || session.is_in(get("NotShowIn"))
        || values
            .get("TryExec")
            .is_some_and(|program| !program.is_empty() && session.find(program).is_none());
    // The user's own file with nothing but Hidden switches off the one of the system.
    let known = is("Type", "Application") && (!command.is_empty() || is("DBusActivatable", "true"));
    let name = Some(get("Name")).filter(|name| !name.is_empty());
    StartupApp {
        name: name.unwrap_or(file).to_owned(),
        source,
        enabled: if off {
            Some(false)
        } else {
            known.then_some(true)
        },
        command: command.to_owned(),
        program: program(command, session).map(|path| {
            Arc::new(Program {
                path: path.to_string_lossy().into(),
                ..Default::default()
            })
        }),
    }
}

/// What the main part of the file says. Translations have keys of their own, such as `Name[de]`.
fn values(text: &str) -> HashMap<&str, &str> {
    let mut values = HashMap::new();
    let mut main = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            main = line == "[Desktop Entry]";
        } else if main
            && !line.starts_with('#')
            && let Some((key, value)) = line.split_once('=')
        {
            values.entry(key.trim_end()).or_insert(value.trim_start());
        }
    }
    values
}

/// The file of the program that a command starts, as the list of processes names it. Nothing is run to find out.
fn program(command: &str, session: &Session) -> Option<PathBuf> {
    let command = command.trim_start();
    let first = match command.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"')?.0,
        None => command.split_whitespace().next()?,
    };
    if first.contains(['%', '\\', '$']) {
        return None;
    }
    let path = fs::canonicalize(session.find(first)?).ok()?;
    // These say nothing about what they start.
    let launchers = [
        "env", "sh", "dash", "bash", "fish", "zsh", "ksh", "perl", "ruby", "java", "node", "php",
        "flatpak", "snap", "dotnet", "busybox", "gio", "xdg-open",
    ];
    let name = path.file_name()?.to_string_lossy();
    (!launchers.contains(&&*name) && !name.starts_with("python")).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(folder: &Path, name: &str, text: &str) {
        fs::create_dir_all(folder).unwrap();
        fs::write(folder.join(name), text).unwrap();
    }

    #[test]
    fn the_session_decides_what_starts() {
        let folder = tempfile::tempdir().unwrap();
        let (own, shared) = (folder.path().join("own"), folder.path().join("shared"));
        let entry = |more: &str| {
            format!(
                "# x\n[Desktop Entry]\nType=Application\nExec=cat -u\n{more}\n[Other]\nHidden=true\n"
            )
        };
        write(&own, "off.desktop", "[Desktop Entry]\nHidden=true\n");
        write(&own, "mine.desktop", &entry("Name=Mine\nName[de]=Meins"));
        write(&own, "note.txt", "");
        write(&shared, "off.desktop", &entry("Name=Off"));
        write(&shared, "here.desktop", &entry("OnlyShowIn=GNOME;XFCE;"));
        write(&shared, "there.desktop", &entry("OnlyShowIn=KDE;"));
        write(&shared, "not.desktop", &entry("NotShowIn=XFCE;"));
        write(&shared, "try.desktop", &entry("TryExec=no-such-program"));
        // Only GNOME looks at it.
        write(
            &shared,
            "gnome.desktop",
            &entry("X-GNOME-Autostart-enabled=false"),
        );
        write(&shared, "broken.desktop", "nothing");
        fs::create_dir(shared.join("folder.desktop")).unwrap();
        let session = Session {
            folders: vec![
                (own, StartupSource::UserAutostart),
                (shared, StartupSource::SystemAutostart),
                (folder.path().join("none"), StartupSource::SystemAutostart),
            ],
            desktops: vec!["XFCE".into()],
            programs: vec!["/usr/bin".into(), "/bin".into()],
        };
        let found = list(&session);
        let states: Vec<_> = found
            .apps
            .iter()
            .map(|app| (&*app.name, app.enabled))
            .collect();
        assert_eq!(
            states,
            [
                ("broken", None),
                ("folder", None),
                ("gnome", Some(true)),
                ("here", Some(true)),
                ("Mine", Some(true)),
                ("not", Some(false)),
                ("off", Some(false)),
                ("there", Some(false)),
                ("try", Some(false)),
            ]
        );
        assert_eq!(found.incomplete, [StartupSource::SystemAutostart]);
        let mine = &found.apps[4];
        assert_eq!(
            (mine.source, &*mine.command),
            (StartupSource::UserAutostart, "cat -u")
        );
        assert!(mine.program.is_some());
    }

    #[test]
    fn a_launcher_does_not_stand_for_what_it_starts() {
        let session = Session {
            folders: Vec::new(),
            desktops: Vec::new(),
            programs: vec!["/usr/bin".into(), "/bin".into()],
        };
        assert!(program("\"/bin/cat\" %u", &session).is_some());
        for command in [
            "",
            "sh -c 'cat'",
            "env A=1 cat",
            "no-such-program",
            "bin/cat",
            "\"/bin/cat",
            "$HOME/cat",
        ] {
            assert_eq!(program(command, &session), None, "{command}");
        }
    }
}
