//! The AI agents that can use the MCP server, and adding it to them.
//!
//! Their settings are only read here. Their own command lines change them, as each knows its own format.

use std::{
    env,
    fs::File,
    io::{self, Read},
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
    /// Its command line, without which nothing can be changed.
    pub program: Option<PathBuf>,
    pub entry: Result<Entry, String>,
}

impl Agent {
    pub const ALL: [Self; 2] = [Self::ClaudeCode, Self::Codex];

    pub fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
        }
    }

    fn command(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude",
            Self::Codex => "codex",
        }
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
            None => self.command().to_owned(),
            Some(path) if !path.contains(' ') => path,
            // As PowerShell wants it.
            Some(path) if cfg!(windows) => format!("& \"{path}\""),
            Some(path) => format!("\"{path}\""),
        };
        let scope = match self {
            Self::ClaudeCode => "--scope user ",
            Self::Codex => "",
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
        let mut arguments = vec!["mcp".as_ref(), "add".as_ref()];
        if self == Self::ClaudeCode {
            arguments.extend(["--scope", "user", "--transport", "stdio"].map(Path::new));
        }
        arguments.extend([Path::new(NAME), Path::new("--"), &server]);
        self.tell(&arguments)?;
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
        let mut arguments = vec!["mcp", "remove"];
        if self == Self::ClaudeCode {
            arguments.extend(["--scope", "user"]);
        }
        arguments.push(NAME);
        self.tell(&arguments)?;
        match self.entry(&server)? {
            Entry::Missing => Ok(()),
            _ => Err(format!("{} still has it", self.name())),
        }
    }

    /// What there is to change, unless that is another server.
    fn checked(self, server: &Path) -> Result<Entry, String> {
        match self.entry(server)? {
            Entry::Other(other) => Err(format!(
                "{} uses another server with this name: {other}. This removes it: {}",
                self.name(),
                self.removal(self.program().as_deref())
            )),
            entry => Ok(entry),
        }
    }

    fn entry(self, server: &Path) -> Result<Entry, String> {
        let path = self.settings().ok_or("there is no home folder")?;
        let failed = |error: io::Error| format!("{} could not be read: {error}", path.display());
        let mut text = String::new();
        match File::open(&path) {
            Ok(file) => file.take(MAX_SETTINGS).read_to_string(&mut text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Entry::Missing),
            Err(error) => Err(error),
        }
        .map_err(failed)?;
        self.parse(&text, server)
            .ok_or_else(|| format!("{} could not be understood", path.display()))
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
            Self::ClaudeCode => (serde_json::from_str(text).ok()?, "mcpServers"),
            Self::Codex => (toml::from_str(text).ok()?, "mcp_servers"),
        };
        let Some(entry) = settings.get(servers).and_then(|all| all.get(NAME)) else {
            return Some(Entry::Missing);
        };
        let command = entry["command"].as_str().or(entry["url"].as_str());
        let command = command.unwrap_or("not a program");
        Some(if !same(Path::new(command), server) {
            Entry::Other(command.into())
        } else if entry["enabled"] == false {
            Entry::Off
        } else {
            Entry::Ours
        })
    }

    /// In the folders of PATH, where the installers put it, and in the agent's desktop app.
    fn program(self) -> Option<PathBuf> {
        let name = self.command();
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
    use std::{fs, time::SystemTime};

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
