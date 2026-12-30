//! The AI agents that can use the MCP server, and adding it to them.
//!
//! The command lines of Claude Code and Codex change their settings, which are only read here. LM Studio and Jan have none
//! for it, so their files are changed here. Unsloth lets only its own window add a program, which takes [`setup`].

use std::{
    env,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use crate::run::run;

/// What the server is called in the settings of an agent.
const NAME: &str = "resourcemon";
const SERVER: &str = if cfg!(windows) {
    "resourcemon-mcp.exe"
} else {
    "resourcemon-mcp"
};
/// Claude Code keeps more than settings in its file.
const MAX_SETTINGS: u64 = 64 << 20;
const MAX_OUTPUT: u64 = 64 << 10;
const PATIENCE: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agent {
    ClaudeCode,
    Codex,
    LmStudio,
    Jan,
}

/// Which server an agent starts under our name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Missing,
    /// The one beside this program.
    Ours,
    /// The one beside this program, but the agent was told not to start it.
    Off,
    /// Another one, such as that of another copy of ResourceMon.
    Other(String),
}

/// What there is of an agent on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Its command line, or the folder of its settings if it has none. Without it nothing can be changed.
    pub program: Option<PathBuf>,
    pub entry: Result<Entry, String>,
}

impl Agent {
    pub const ALL: [Self; 4] = [Self::ClaudeCode, Self::Codex, Self::LmStudio, Self::Jan];

    pub fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::LmStudio => "LM Studio",
            Self::Jan => "Jan",
        }
    }

    /// `None` for those that have no command line for this.
    fn command(self) -> Option<&'static str> {
        match self {
            Self::ClaudeCode => Some("claude"),
            Self::Codex => Some("codex"),
            Self::LmStudio | Self::Jan => None,
        }
    }

    /// The file to change by hand, for those that have no command line for this.
    pub fn file(self) -> Option<PathBuf> {
        self.settings().filter(|_| self.command().is_none())
    }

    pub fn look(self) -> Found {
        Found {
            program: self.program(),
            entry: server().and_then(|server| self.entry(&server)),
        }
    }

    /// What the user can run to remove a server that is not ours, with `program` as [`Self::look`] found it.
    pub fn removal(self, program: Option<&Path>) -> String {
        let path = env::var_os("PATH").unwrap_or_default();
        let known = |folder: &Path| env::split_paths(&path).any(|other| other == folder);
        // Without its folder, the command of a desktop app would not be found.
        let hidden = program.filter(|program| !program.parent().is_some_and(known));
        let command = match hidden.map(|program| program.display().to_string()) {
            None => self.command().unwrap_or_default().to_owned(),
            Some(path) if !path.contains(' ') => path,
            // As PowerShell wants it.
            Some(path) if cfg!(windows) => format!("& \"{path}\""),
            Some(path) => format!("\"{path}\""),
        };
        let scope = match self {
            Self::ClaudeCode => "--scope user ",
            _ => "",
        };
        format!("{command} mcp remove {scope}{NAME}")
    }

    /// Does nothing if it is there already, and refuses to replace another server.
    pub fn add(self) -> Result<(), String> {
        let server = server()?;
        if !server.is_file() {
            return Err(format!("{SERVER} is not beside this program"));
        }
        // macOS starts a downloaded app from a passing place until someone moves it.
        if server.iter().any(|part| part == "AppTranslocation") {
            return Err("move ResourceMon to Applications first".into());
        }
        if self.checked(&server)? == Entry::Ours {
            return Ok(());
        }
        if self.command().is_none() {
            let mut entry = entry(&server)?;
            if self == Self::Jan {
                entry["env"] = serde_json::json!({});
                entry["active"] = true.into();
            }
            self.write(Some(entry))?;
        } else {
            let mut arguments = vec!["mcp".as_ref(), "add".as_ref()];
            if self == Self::ClaudeCode {
                arguments.extend(["--scope", "user", "--transport", "stdio"].map(Path::new));
            }
            arguments.extend([Path::new(NAME), Path::new("--"), &server]);
            self.tell(&arguments)?;
        }
        match self.entry(&server)? {
            Entry::Ours => Ok(()),
            _ => Err(format!("{} did not keep it", self.name())),
        }
    }

    /// Does nothing if there is none, and refuses to remove another server.
    pub fn remove(self) -> Result<(), String> {
        let server = server()?;
        if self.checked(&server)? == Entry::Missing {
            return Ok(());
        }
        if self.command().is_none() {
            self.write(None)?;
        } else {
            let mut arguments = vec!["mcp", "remove"];
            if self == Self::ClaudeCode {
                arguments.extend(["--scope", "user"]);
            }
            arguments.push(NAME);
            self.tell(&arguments)?;
        }
        match self.entry(&server)? {
            Entry::Missing => Ok(()),
            _ => Err(format!("{} still has it", self.name())),
        }
    }

    /// What there is to change, unless that is another server.
    fn checked(self, server: &Path) -> Result<Entry, String> {
        match self.entry(server)? {
            Entry::Other(other) => {
                let way = match self.file() {
                    Some(file) => format!("Remove \"{NAME}\" from {} first", file.display()),
                    None => format!(
                        "This removes it: {}",
                        self.removal(self.program().as_deref())
                    ),
                };
                let name = self.name();
                Err(format!(
                    "{name} uses another server with this name: {other}. {way}"
                ))
            }
            entry => Ok(entry),
        }
    }

    fn entry(self, server: &Path) -> Result<Entry, String> {
        let path = self.settings().ok_or("there is no home folder")?;
        self.parse(&text(&path)?, server)
            .ok_or_else(|| format!("{} could not be understood", path.display()))
    }

    /// Sets our entry in the file of an agent without a command line, or removes it, and keeps all else.
    fn write(self, entry: Option<serde_json::Value>) -> Result<(), String> {
        let path = self.settings().ok_or("there is no home folder")?;
        if self.program().is_none() {
            return Err(format!("{} was not found", self.name()));
        }
        let changed = with_entry(&text(&path)?, entry)
            .ok_or_else(|| format!("{} could not be understood", path.display()))?;
        replace(&path, &changed)
            .map_err(|error| format!("{} could not be changed: {error}", path.display()))
    }

    fn settings(self) -> Option<PathBuf> {
        let home = env::home_dir();
        let own = |name| {
            let folder = env::var_os(name).filter(|folder| !folder.is_empty());
            folder.map(PathBuf::from)
        };
        Some(match self {
            Self::ClaudeCode => own("CLAUDE_CONFIG_DIR").or(home)?.join(".claude.json"),
            Self::Codex => own("CODEX_HOME")
                .or_else(|| Some(home?.join(".codex")))?
                .join("config.toml"),
            Self::LmStudio => {
                let home = home?;
                // Its folder can be moved, and this file tells where to.
                let moved = fs::read_to_string(home.join(".lmstudio-home-pointer")).ok();
                let moved = moved.map(|text| PathBuf::from(text.trim()));
                moved
                    .filter(|folder| folder.is_absolute())
                    .unwrap_or_else(|| home.join(".lmstudio"))
                    .join("mcp.json")
            }
            Self::Jan => {
                let system = if cfg!(windows) {
                    own("APPDATA")
                } else if cfg!(target_os = "macos") {
                    home.map(|home| home.join("Library/Application Support"))
                } else {
                    own("XDG_DATA_HOME").or_else(|| Some(home?.join(".local/share")))
                };
                let folder = own("JAN_DATA_ROOT").or(system)?.join("Jan");
                // The user can move the data.
                let moved = fs::read_to_string(folder.join("settings.json")).ok();
                let moved = moved
                    .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
                    .and_then(|settings| Some(PathBuf::from(settings["data_folder"].as_str()?)));
                moved
                    .filter(|folder| folder.is_absolute())
                    .unwrap_or_else(|| folder.join("data"))
                    .join("mcp_config.json")
            }
        })
    }

    fn parse(self, text: &str, server: &Path) -> Option<Entry> {
        // Some editors begin a file with this mark, which the agents skip too.
        let text = text.trim_start_matches('\u{feff}');
        // Their own files begin empty.
        if text.trim().is_empty() {
            return Some(Entry::Missing);
        }
        // Both formats, as JSON.
        let (settings, servers): (serde_json::Value, _) = match self {
            Self::Codex => (toml::from_str(text).ok()?, "mcp_servers"),
            _ => (serde_json::from_str(text).ok()?, "mcpServers"),
        };
        let Some(entry) = settings.get(servers).and_then(|all| all.get(NAME)) else {
            return Some(Entry::Missing);
        };
        let command = entry["command"].as_str().or(entry["url"].as_str());
        let command = command.unwrap_or("not a program");
        Some(if !same(Path::new(command), server) {
            Entry::Other(command.into())
        } else if entry["enabled"] == false || entry["active"] == false {
            Entry::Off
        } else {
            Entry::Ours
        })
    }

    /// In the folders of PATH, where the installers put it, and in the agent's desktop app.
    fn program(self) -> Option<PathBuf> {
        let Some(name) = self.command() else {
            let folder = self.settings()?.parent()?.to_owned();
            return folder.is_dir().then_some(folder);
        };
        let names = if cfg!(windows) {
            vec![format!("{name}.exe"), format!("{name}.cmd")]
        } else {
            vec![name.to_owned()]
        };
        let folder = |name: &str| env::var_os(name).map(PathBuf::from);
        let path = env::var_os("PATH").unwrap_or_default();
        let mut folders: Vec<PathBuf> = env::split_paths(&path).collect();
        // An app that was not started from a terminal can have a shorter PATH than the user.
        folders.extend(env::home_dir().map(|home| home.join(".local/bin")));
        if cfg!(windows) {
            folders.extend(folder("APPDATA").map(|roaming| roaming.join("npm")));
        } else {
            folders.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
        }
        let mut all = folders
            .iter()
            .filter(|folder| folder.is_absolute())
            .flat_map(|folder| names.iter().map(|name| folder.join(name)));
        all.find(|program| program.is_file()).or_else(|| {
            let (roaming, local) = (folder("APPDATA")?, folder("LOCALAPPDATA")?);
            newest(&self.apps(&roaming, &local), &names[0])
        })
    }

    /// Where their desktop apps for Windows keep the versions of the command line. This is not documented.
    fn apps(self, roaming: &Path, local: &Path) -> Vec<PathBuf> {
        match self {
            Self::ClaudeCode => {
                let of = |parent: PathBuf| {
                    let is_claude = |path: &PathBuf| {
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        name.to_lowercase().starts_with("claude_")
                    };
                    folders(&parent).into_iter().filter(is_claude)
                };
                let packages = of(local.join("Packages"));
                let packages = packages.map(|app| app.join(r"LocalCache\Roaming\Claude"));
                let all = of(local.join("Claude-Data")).chain(packages);
                all.chain([roaming.join("Claude")])
                    .map(|data| data.join("claude-code"))
                    .collect()
            }
            Self::Codex => vec![local.join(r"OpenAI\Codex\bin")],
            Self::LmStudio | Self::Jan => Vec::new(),
        }
    }

    fn tell(self, arguments: &[impl AsRef<std::ffi::OsStr>]) -> Result<(), String> {
        let program = self.program();
        let program = program.ok_or_else(|| format!("{} was not found", self.name()))?;
        let mut command = Command::new(&program);
        command.args(arguments);
        // A script from npm needs Node.js, which is often beside it.
        let path = env::var_os("PATH").unwrap_or_default();
        let beside = program.parent().map(Path::to_owned);
        if let Ok(path) = env::join_paths(env::split_paths(&path).chain(beside)) {
            command.env("PATH", path);
        }
        // Its settings can depend on the folder that it starts in.
        if let Some(home) = env::home_dir() {
            command.current_dir(home);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let printed = run(&mut command, PATIENCE, MAX_OUTPUT)?;
        if printed.succeeded {
            return Ok(());
        }
        let said = [&printed.errors, &printed.text].map(|text| text.trim());
        let said = said.into_iter().find(|text| !text.is_empty());
        let said = said.map_or("it did not say why", |said| said.trim_end_matches('.'));
        let said: String = said.chars().take(300).collect();
        Err(format!("{}: {said}", self.name()))
    }
}

/// What Unsloth and most other MCP clients take when it is pasted.
pub fn setup() -> Result<String, String> {
    let entry = entry(&server()?)?;
    with_entry("", Some(entry)).ok_or_else(|| "it could not be written".into())
}

fn entry(server: &Path) -> Result<serde_json::Value, String> {
    let command = server.to_str().ok_or("its path is not Unicode")?;
    Ok(serde_json::json!({ "command": command, "args": [] }))
}

/// These settings with our entry, or without it. `None` if they are not what they should be, and must stay as they are.
///
/// shortcut: this sorts the names in the file, use `preserve_order` of `serde_json` if someone minds.
fn with_entry(text: &str, entry: Option<serde_json::Value>) -> Option<String> {
    let text = text.trim_start_matches('\u{feff}');
    let mut settings = match text.trim() {
        "" => serde_json::json!({}),
        text => serde_json::from_str(text).ok()?,
    };
    let servers = settings.as_object_mut()?.entry("mcpServers");
    let servers = servers
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()?;
    match entry {
        Some(entry) => servers.insert(NAME.into(), entry),
        None => servers.remove(NAME),
    };
    serde_json::to_string_pretty(&settings).ok()
}

/// Empty if there is no such file.
fn text(path: &Path) -> Result<String, String> {
    let mut text = String::new();
    match File::open(path) {
        Ok(file) => file.take(MAX_SETTINGS).read_to_string(&mut text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(error),
    }
    .map_err(|error| format!("{} could not be read: {error}", path.display()))?;
    Ok(text)
}

/// In one step, because a file that is cut short would lose the other servers and their keys.
fn replace(path: &Path, text: &str) -> io::Result<()> {
    // The file itself, if this is a link to it.
    let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".resourcemon.tmp");
    let temporary = path.with_file_name(name);
    let written = File::create(&temporary).and_then(|mut file| {
        // The keys in it stay as private as they were.
        #[cfg(unix)]
        if let Ok(before) = path.metadata() {
            file.set_permissions(before.permissions())?;
        }
        file.write_all(text.as_bytes())?;
        file.sync_all()
    });
    let written = written.and_then(|()| fs::rename(&temporary, &path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// The MCP server beside this program.
fn server() -> Result<PathBuf, String> {
    let own = env::current_exe().map_err(|error| error.to_string())?;
    // Homebrew links to the program in the app. On Windows this would give a form of path that few programs know.
    #[cfg(unix)]
    let own = own.canonicalize().unwrap_or(own);
    Ok(own.with_file_name(SERVER))
}

fn same(one: &Path, other: &Path) -> bool {
    match (one.canonicalize(), other.canonicalize()) {
        (Ok(one), Ok(other)) => one == other,
        _ => one == other,
    }
}

fn folders(parent: &Path) -> Vec<PathBuf> {
    let entries = parent
        .read_dir()
        .into_iter()
        .flatten()
        .flatten()
        .take(1_000);
    entries
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect()
}

/// The last written program in the folders in these, or in the folders in those.
fn newest(parents: &[PathBuf], name: &str) -> Option<PathBuf> {
    let versions = parents.iter().flat_map(|parent| folders(parent));
    let all = versions.flat_map(|version| {
        let mut all = folders(&version);
        all.push(version);
        all
    });
    let all = all.filter_map(|folder| {
        let program = folder.join(name);
        let written = program.metadata().ok()?.modified().ok()?;
        Some((written, program))
    });
    all.max().map(|(_, program)| program)
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use super::*;

    #[test]
    fn tells_our_server_from_another_and_from_none() {
        let server = Path::new("/apps/resourcemon-mcp");
        let read = |agent: Agent, text: &str| agent.parse(text, server);
        let claude = |text| read(Agent::ClaudeCode, text);
        let codex = |text| read(Agent::Codex, text);
        let other = |command: &str| Some(Entry::Other(command.into()));
        for text in [
            "",
            "{}",
            "\u{feff}{}",
            r#"{"mcpServers":{"winmon":{"command":"a"}}}"#,
        ] {
            assert_eq!(claude(text), Some(Entry::Missing), "{text}");
        }
        assert_eq!(
            claude(r#"{"mcpServers":{"resourcemon":{"command":"/apps/resourcemon-mcp"}}}"#),
            Some(Entry::Ours)
        );
        assert_eq!(
            claude(r#"{"mcpServers":{"resourcemon":{"command":"/old/resourcemon-mcp"}}}"#),
            other("/old/resourcemon-mcp")
        );
        assert_eq!(claude("{"), None, "it must not look like a missing one");
        assert_eq!(codex("model = 'x'"), Some(Entry::Missing));
        assert_eq!(
            codex("[mcp_servers.resourcemon]\ncommand = '/apps/resourcemon-mcp'"),
            Some(Entry::Ours)
        );
        assert_eq!(
            codex("[mcp_servers.resourcemon]\ncommand = '/apps/resourcemon-mcp'\nenabled = false"),
            Some(Entry::Off)
        );
        assert_eq!(
            codex("[mcp_servers.resourcemon]\nurl = 'https://example.com'"),
            other("https://example.com")
        );
        assert_eq!(codex("[mcp_servers"), None);
        let jan =
            r#"{"mcpServers":{"resourcemon":{"command":"/apps/resourcemon-mcp","active":false}}}"#;
        assert_eq!(read(Agent::Jan, jan), Some(Entry::Off));
    }

    #[test]
    fn changes_only_our_entry_in_a_file() {
        let before =
            r#"{"mcpServers":{"other":{"command":"a","env":{"KEY":"b"}}},"mcpSettings":{"c":1.5}}"#;
        let ours = serde_json::json!({ "command": "d" });
        let added = with_entry(before, Some(ours)).unwrap();
        let value = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
        assert_eq!(value(&added)["mcpServers"]["resourcemon"]["command"], "d");
        let removed = with_entry(&added, None).unwrap();
        assert_eq!(value(&removed), value(before));
        for broken in ["{", "[]", r#"{"mcpServers":[]}"#, "{} // a comment"] {
            assert_eq!(with_entry(broken, None), None, "{broken}");
        }
    }

    #[test]
    fn tells_a_command_that_the_terminal_finds() {
        let removal = |path| Agent::Codex.removal(path);
        assert_eq!(removal(None), "codex mcp remove resourcemon");
        let path = env::var_os("PATH").unwrap();
        let known = env::split_paths(&path).next().unwrap().join("codex");
        assert_eq!(removal(Some(&known)), "codex mcp remove resourcemon");
        let hidden = Path::new("/apps/codex");
        assert_eq!(removal(Some(hidden)), "/apps/codex mcp remove resourcemon");
        let spaced = removal(Some(Path::new("/my apps/codex")));
        assert!(spaced.ends_with("\"/my apps/codex\" mcp remove resourcemon"));
        assert_eq!(spaced.starts_with('&'), cfg!(windows));
    }

    #[test]
    fn finds_the_newest_program_of_a_desktop_app() {
        let folder = tempfile::tempdir().unwrap();
        let apps = folder.path().join("Claude-Data/claude_x/claude-code");
        for (place, seconds) in [("2.0.9/a", 1), ("2.0.10/b", 3), ("1.0.0", 2)] {
            fs::create_dir_all(apps.join(place)).unwrap();
            let file = File::create(apps.join(place).join("claude.exe")).unwrap();
            let written = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
            file.set_modified(written).unwrap();
        }
        let places = Agent::ClaudeCode.apps(Path::new("/none"), folder.path());
        let found = newest(&places, "claude.exe").unwrap();
        assert_eq!(found, apps.join("2.0.10/b/claude.exe"));
        assert_eq!(newest(&places, "codex.exe"), None);
    }
}
