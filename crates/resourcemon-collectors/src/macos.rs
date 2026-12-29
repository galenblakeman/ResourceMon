//! Connections, jobs of launchd and what starts at sign-in on macOS, from the system's own programs and files. See
//! `docs/adr/0011-lists-on-macos.md`.

use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, Read},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6},
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::Duration,
};

use plist::{Dictionary, Value};
use resourcemon_core::{
    Connection, Connections, Program, Protocol, RUNNING, STOPPED, Service, Startup, StartupApp,
    StartupSource,
};

use crate::run::run;

/// These answer within some milliseconds.
const PATIENCE: Duration = Duration::from_secs(3);
const MAX_OUTPUT: u64 = 8 << 20;
/// Real ones have some kilobytes.
const MAX_FILE: u64 = 1 << 20;
/// Far more than any Mac has.
const MAX_FILES: usize = 10_000;

/// What a program of the system prints, and whether it succeeded. `None` if it takes too long or prints too much.
pub fn output(program: &str, arguments: &[&str]) -> Option<(String, bool)> {
    let printed = run(Command::new(program).args(arguments), PATIENCE, MAX_OUTPUT);
    let printed = printed.inspect_err(|problem| tracing::warn!("{problem}"));
    printed.ok().map(|one| (one.text, one.succeeded))
}

/// Without administrator rights, macOS tells only about the programs of this user.
pub fn connections() -> Option<Connections> {
    // It fails too when there is nothing to list, or one process could not be read.
    let (text, _) = output(
        "/usr/sbin/lsof",
        &["-w", "-nP", "-iTCP", "-iUDP", "-FpftdPnT"],
    )?;
    Some(Connections {
        list: sockets(&text),
        ipv4: true,
        ipv6: true,
        own_only: true,
    })
}

/// Reads what `lsof -F` prints: a line for each fact, which begins with a letter for its kind.
fn sockets(text: &str) -> Vec<Connection> {
    #[derive(Default)]
    struct File<'a> {
        six: bool,
        device: &'a str,
        protocol: Option<Protocol>,
        name: &'a str,
        state: Option<&'static str>,
    }
    let mut list = Vec::new();
    // A process can have the same socket several times.
    let mut seen = HashSet::new();
    let mut pid = None;
    let mut file = File::default();
    let mut finish = |pid: Option<u32>, file: File| {
        let known = !file.device.is_empty() && !seen.insert((pid, file.device.to_owned()));
        let Some(protocol) = file.protocol.filter(|_| !known) else {
            return;
        };
        let (local, remote) = match file.name.split_once("->") {
            Some((local, remote)) => (local, address(remote, file.six)),
            None => (file.name, None),
        };
        // One without a port is not in use yet.
        if let Some(local) = address(local, file.six) {
            let tcp = protocol == Protocol::Tcp;
            list.push(Connection {
                protocol,
                local,
                remote: remote.filter(|_| tcp),
                state: file.state.filter(|_| tcp),
                pid,
            });
        }
    };
    for line in text.lines() {
        let Some((kind, value)) = line.split_at_checked(1) else {
            continue;
        };
        match kind {
            "p" | "f" => {
                finish(pid, std::mem::take(&mut file));
                if kind == "p" {
                    pid = value.parse().ok();
                }
            }
            "t" => file.six = value == "IPv6",
            "d" => file.device = value,
            "P" => {
                file.protocol = match value {
                    "TCP" => Some(Protocol::Tcp),
                    "UDP" => Some(Protocol::Udp),
                    _ => None,
                };
            }
            "n" => file.name = value,
            "T" => file.state = value.strip_prefix("ST=").map(state_name).or(file.state),
            _ => {}
        }
    }
    finish(pid, file);
    list
}

/// Such as `127.0.0.1:80`, `[::1]:80` or `*:80`.
fn address(text: &str, six: bool) -> Option<SocketAddr> {
    let (address, port) = text.rsplit_once(':')?;
    let port = port.parse().ok()?;
    let Some(inner) = address.strip_prefix('[') else {
        let address = match address {
            "*" if six => Ipv6Addr::UNSPECIFIED.into(),
            "*" => Ipv4Addr::UNSPECIFIED.into(),
            address => address.parse::<IpAddr>().ok()?,
        };
        return Some((address, port).into());
    };
    let inner = inner.strip_suffix(']')?;
    let inner = inner.split_once('%').map_or(inner, |(address, _)| address);
    let mut parts = inner.parse::<Ipv6Addr>().ok()?.segments();
    let mut scope = 0;
    // The kernel keeps the number of the interface inside of addresses that are valid only there.
    if parts[0] & 0xffc0 == 0xfe80 || parts[0] & 0xff0f == 0xff02 {
        scope = std::mem::take(&mut parts[1]).into();
    }
    Some(SocketAddrV6::new(parts.into(), port, 0, scope).into())
}

fn state_name(state: &str) -> &'static str {
    match state {
        "ESTABLISHED" => "established",
        "SYN_SENT" => "opening",
        "SYN_RCVD" => "answering",
        "TIME_WAIT" => "waiting after closing",
        "CLOSED" => "closed",
        "CLOSE_WAIT" => "closed by the other side",
        "LISTEN" => "listening",
        _ => "closing",
    }
}

/// What launchd knows about the jobs of the system or of a user.
#[derive(Default)]
struct Domain {
    /// The label of each job that is loaded, and its process if it runs.
    jobs: Vec<(String, Option<u32>)>,
    /// Labels that someone switched on or off.
    chosen: HashMap<String, bool>,
}

impl Domain {
    fn read(name: &str) -> Option<Self> {
        let (text, succeeded) = output("/bin/launchctl", &["print", name])?;
        let domain = Self::parse(&text).filter(|_| succeeded);
        if domain.is_none() {
            tracing::warn!("launchctl did not describe its jobs as expected");
        }
        domain
    }

    /// The jobs of whoever is signed in at the screen.
    fn of_user() -> Option<Self> {
        let (user, succeeded) = output("/bin/launchctl", &["manageruid"])?;
        let user: u32 = user.trim().parse().ok().filter(|_| succeeded)?;
        Self::read(&format!("gui/{user}"))
    }

    /// Apple does not promise how this looks, so nothing is guessed when it is different.
    fn parse(text: &str) -> Option<Self> {
        let part = |name: &str| {
            let start = format!("\t{name} = {{");
            let lines = text.lines().skip_while(move |line| *line != start);
            let lines: Vec<&str> = lines.skip(1).take_while(|line| *line != "\t}").collect();
            (text.lines().any(|line| line == format!("\t{name} = {{"))).then_some(lines)
        };
        let mut domain = Self::default();
        for line in part("services")? {
            // The process, how it ended last, and after a tab the label.
            let (facts, label) = line.rsplit_once('\t')?;
            let pid: u32 = facts.split_whitespace().next()?.parse().ok()?;
            let pid = (pid > 0).then_some(pid);
            domain.jobs.push((label.to_owned(), pid));
        }
        for line in part("disabled services")? {
            let (label, state) = line.trim().split_once(" => ")?;
            let on = match state {
                // Older systems tell whether it is disabled.
                "enabled" | "false" => true,
                "disabled" | "true" => false,
                _ => return None,
            };
            domain.chosen.insert(label.trim_matches('"').to_owned(), on);
        }
        Some(domain)
    }
}

/// The jobs of launchd, which are to macOS what services are to Windows: those of this user, and those of the system.
pub fn jobs() -> Option<Vec<Service>> {
    let (user, system) = (Domain::of_user()?, Domain::read("system")?);
    let user = user
        .jobs
        .into_iter()
        .map(|(label, pid)| job("", label, pid));
    // As launchctl calls them, because many labels are there twice.
    let system = system.jobs.into_iter();
    let system = system.map(|(label, pid)| job("system/", label, pid));
    Some(user.chain(system).collect())
}

fn job(place: &str, label: String, pid: Option<u32>) -> Service {
    Service {
        name: format!("{place}{label}"),
        title: title(&label).to_owned(),
        state: if pid.is_some() { RUNNING } else { STOPPED },
        pid,
        start: None,
        triggered: false,
        stoppable: false,
    }
}

/// Apps have a job too, such as `application.com.apple.Safari.123.456`, with numbers that change each time and sometimes
/// more after them.
fn title(label: &str) -> &str {
    let Some(app) = label.strip_prefix("application.") else {
        return label;
    };
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|c| c.is_ascii_digit());
    let mut end = 0;
    for part in app.split('.').take_while(|part| !is_number(part)) {
        end += part.len() + 1;
    }
    app.get(..end.saturating_sub(1))
        .filter(|name| !name.is_empty())
        .unwrap_or(label)
}

/// What launchd starts by itself. Items that apps added under "Login Items" have no list that a program may read.
pub fn startup() -> Startup {
    let user = std::env::home_dir().map(|home| home.join("Library/LaunchAgents"));
    let system = PathBuf::from;
    let places = [
        (user, StartupSource::UserAgent),
        (
            Some(system("/Library/LaunchAgents")),
            StartupSource::MachineAgent,
        ),
        (
            Some(system("/Library/LaunchDaemons")),
            StartupSource::Daemon,
        ),
        (
            Some(system("/System/Library/LaunchAgents")),
            StartupSource::MacOsAgent,
        ),
        (
            Some(system("/System/Library/LaunchDaemons")),
            StartupSource::MacOsDaemon,
        ),
    ];
    let mut startup = Startup::default();
    let mut entries = Vec::new();
    for (folder, source) in places {
        let complete = folder.is_some_and(|folder| read_folder(&folder, source, &mut entries));
        if !complete {
            startup.incomplete.push(source);
        }
    }
    startup.apps = with_states(entries, Domain::of_user(), Domain::read("system"));
    startup.apps.sort_by_cached_key(|app| {
        (
            app.source.is_of_system(),
            app.name.to_lowercase(),
            app.source as u8,
        )
    });
    startup
}

/// One file of launchd.
struct Entry {
    app: StartupApp,
    label: String,
    /// Whether the file itself switches it off.
    disabled: bool,
}

/// Returns whether everything could be read.
fn read_folder(folder: &Path, source: StartupSource, entries: &mut Vec<Entry>) -> bool {
    let files = match fs::read_dir(folder) {
        Ok(files) => files,
        Err(error) => return error.kind() == io::ErrorKind::NotFound,
    };
    let mut complete = true;
    for file in files.take(MAX_FILES) {
        let Ok(path) = file.map(|file| file.path()) else {
            complete = false;
            continue;
        };
        if path.extension().is_none_or(|kind| kind != "plist") {
            continue;
        }
        match read_file(&path) {
            // One without a label is no job.
            Some(file) => entries.extend(entry(&file, source)),
            None => complete = false,
        }
    }
    complete
}

fn read_file(path: &Path) -> Option<Dictionary> {
    // Something else than a file could make this wait for ever.
    let about = fs::metadata(path).ok()?;
    if !about.is_file() || about.len() > MAX_FILE {
        return None;
    }
    let mut bytes = Vec::new();
    let file = fs::File::open(path).ok()?;
    file.take(MAX_FILE).read_to_end(&mut bytes).ok()?;
    Value::from_reader(io::Cursor::new(bytes))
        .ok()?
        .into_dictionary()
}

fn entry(file: &Dictionary, source: StartupSource) -> Option<Entry> {
    let text = |name: &str| file.get(name).and_then(Value::as_string);
    let label = text("Label").filter(|label| !label.is_empty())?;
    let arguments = file.get("ProgramArguments").and_then(Value::as_array);
    let arguments: Vec<&str> = arguments
        .into_iter()
        .flatten()
        .filter_map(Value::as_string)
        .collect();
    let program = text("Program").or(arguments.first().copied());
    let app = program.and_then(|path| path.split_once(".app/"));
    let app = app.and_then(|(path, _)| path.rsplit('/').next());
    let command = if arguments.is_empty() {
        program.unwrap_or_default().to_owned()
    } else {
        arguments.join(" ")
    };
    Some(Entry {
        app: StartupApp {
            name: app.unwrap_or(label).to_owned(),
            source,
            enabled: None,
            command,
            program: program.filter(|path| path.starts_with('/')).map(|path| {
                Arc::new(Program {
                    path: path.into(),
                    ..Default::default()
                })
            }),
        },
        label: label.to_owned(),
        disabled: file.get("Disabled").and_then(Value::as_boolean) == Some(true),
    })
}

/// Tells which of them launchd starts. A file alone does not say it, because a choice of the user counts more.
fn with_states(
    entries: Vec<Entry>,
    user: Option<Domain>,
    system: Option<Domain>,
) -> Vec<StartupApp> {
    let is_daemon = |entry: &Entry| {
        matches!(
            entry.app.source,
            StartupSource::Daemon | StartupSource::MacOsDaemon
        )
    };
    let mut files: HashMap<(bool, String), usize> = HashMap::new();
    for entry in &entries {
        let key = (is_daemon(entry), entry.label.clone());
        *files.entry(key).or_default() += 1;
    }
    let loaded = |domain: &Option<Domain>| -> HashSet<String> {
        let jobs = domain.iter().flat_map(|domain| &domain.jobs);
        jobs.map(|(label, _)| label.clone()).collect()
    };
    let loaded = [loaded(&user), loaded(&system)];
    let state = |entry: &Entry| {
        let daemon = is_daemon(entry);
        let domain = if daemon { &system } else { &user }.as_ref()?;
        let chosen = domain.chosen.get(&entry.label).copied();
        if chosen == Some(false) {
            return Some(false);
        }
        // launchd loads one of several files with the same label, and does not say which.
        if files[&(daemon, entry.label.clone())] > 1 {
            return None;
        }
        if chosen.is_none() && entry.disabled {
            return Some(false);
        }
        // One that is not loaded can be off under "Login Items", or meant for another kind of session.
        loaded[usize::from(daemon)]
            .contains(&entry.label)
            .then_some(true)
    };
    let states: Vec<_> = entries.iter().map(state).collect();
    let apps = entries.into_iter().zip(states);
    apps.map(|(entry, enabled)| StartupApp {
        enabled,
        ..entry.app
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_facts_of_lsof() {
        let text = "p605\nf11\ntIPv4\nd0xa1\nPTCP\nn192.168.1.85:57915->192.168.1.46:59735\nTST=ESTABLISHED\nTQR=0\nTQS=0\n\
            f12\ntIPv4\nd0xa1\nPTCP\nn192.168.1.85:57915->192.168.1.46:59735\nTST=ESTABLISHED\n\
            f14\ntIPv6\nd0xa2\nPTCP\nn*:57915\nTST=LISTEN\nTQR=0\n\
            f15\ntIPv4\nd0xa3\nPUDP\nn*:*\n\
            p609\nf4\ntIPv6\nd0xa1\nPUDP\nn[fe80:4::1]:5353->[ff02:4::fb]:5353\n\
            f5\ntIPv4\nd0xa4\nPUDP\nn*:3722\n\
            f6\ntIPv4\nd0xa5\nPICMP\nn*:1\nnonsense\n\n";
        let list = sockets(text);
        assert_eq!(
            list.len(),
            4,
            "once for each process, and only with a port: {list:?}"
        );
        assert_eq!(list[0].pid, Some(605));
        assert_eq!(list[0].local, "192.168.1.85:57915".parse().unwrap());
        assert_eq!(list[0].remote, Some("192.168.1.46:59735".parse().unwrap()));
        assert_eq!(list[0].state, Some("established"));
        assert_eq!(list[1].local, "[::]:57915".parse().unwrap());
        assert_eq!(
            (list[1].remote, list[1].state),
            (None, Some("listening")),
            "the queues are no states"
        );
        assert_eq!(list[2].local, "[fe80::1%4]:5353".parse().unwrap());
        assert_eq!(
            (list[2].pid, list[2].remote, list[2].state),
            (Some(609), None, None)
        );
        assert_eq!(list[3].local, "0.0.0.0:3722".parse().unwrap());
        assert!(sockets("").is_empty());
    }

    const DOMAIN: &str = "gui/501 = {\n\ttype = login\n\tservices = {\n\
        \t\t    2881   (pe) \tcom.example.runs\n\t\t       0      - \tcom.example.waits\n\
        \t\t       7     -9 \tapplication.com.example.App.12.34\n\t}\n\n\tdisabled services = {\n\
        \t\t\"com.example.off\" => disabled\n\t\t\"com.example.waits\" => enabled\n\
        \t\t\"com.example.older\" => true\n\t}\n}\n";

    #[test]
    fn reads_jobs_and_gives_up_on_another_layout() {
        let domain = Domain::parse(DOMAIN).unwrap();
        assert_eq!(domain.jobs.len(), 3);
        assert_eq!(domain.jobs[0], ("com.example.runs".into(), Some(2881)));
        assert_eq!(domain.jobs[1].1, None);
        assert!(domain.chosen["com.example.waits"]);
        assert!(!domain.chosen["com.example.off"]);
        assert!(!domain.chosen["com.example.older"]);
        assert_eq!(title(&domain.jobs[2].0), "com.example.App");
        let long = "application.com.example.App2.12.34.2AF4D0C1-77";
        assert_eq!(title(long), "com.example.App2");
        assert_eq!(title("com.example.1.2"), "com.example.1.2");
        assert_eq!(title("application.12"), "application.12");
        for other in [
            "",
            "Could not find domain",
            &DOMAIN.replace("2881", "none"),
            &DOMAIN.replace("=> disabled", "=> perhaps"),
            &DOMAIN.replace("disabled services", "switched off"),
        ] {
            assert!(Domain::parse(other).is_none(), "{other}");
        }
    }

    #[test]
    fn a_choice_counts_more_than_a_file() {
        let file = |label: &str, source, disabled| {
            let text = format!(
                "<plist version=\"1.0\"><dict><key>Label</key><string>{label}</string>\
                <key>Disabled</key><{disabled}/><key>ProgramArguments</key><array>\
                <string>/Applications/An App.app/Contents/MacOS/x</string><string>--quiet</string></array></dict></plist>"
            );
            let file = Value::from_reader(io::Cursor::new(text)).unwrap();
            entry(file.as_dictionary().unwrap(), source).unwrap()
        };
        let agent = StartupSource::UserAgent;
        let entries = || {
            vec![
                file("com.example.runs", agent, false),
                file("com.example.runs", StartupSource::Daemon, false),
                file("com.example.waits", agent, true),
                file("com.example.off", agent, false),
                file("com.example.file", agent, true),
                file("com.example.gone", agent, false),
                file("com.example.twice", agent, false),
                file("com.example.twice", StartupSource::MacOsAgent, false),
            ]
        };
        let first = &entries()[0].app;
        assert_eq!(first.name, "An App");
        assert_eq!(
            first.command,
            "/Applications/An App.app/Contents/MacOS/x --quiet"
        );
        let apps = with_states(entries(), Domain::parse(DOMAIN), None);
        let states: Vec<_> = apps.iter().map(|app| app.enabled).collect();
        assert_eq!(
            states,
            [
                Some(true),
                None,
                Some(true),
                Some(false),
                Some(false),
                None,
                None,
                None
            ]
        );
        assert!(entry(&Dictionary::new(), agent).is_none());
    }

    #[test]
    fn a_folder_is_complete_only_if_every_file_could_be_read() {
        let folder = tempfile::tempdir().unwrap();
        let read = |folder: &Path| {
            let mut entries = Vec::new();
            let complete = read_folder(folder, StartupSource::UserAgent, &mut entries);
            let labels: Vec<_> = entries.into_iter().map(|entry| entry.label).collect();
            (labels, complete)
        };
        assert_eq!(read(&folder.path().join("none")), (vec![], true));
        let write = |name: &str, text: &str| fs::write(folder.path().join(name), text).unwrap();
        let file = |facts: &str| format!("<plist version=\"1.0\"><dict>{facts}</dict></plist>");
        write("job.plist", &file("<key>Label</key><string>job</string>"));
        write("without-label.plist", &file(""));
        write("note.txt", "no list");
        assert_eq!(read(folder.path()), (vec!["job".into()], true));

        let broken = folder.path().join("broken.plist");
        fs::write(&broken, "nothing").unwrap();
        assert_eq!(read(folder.path()), (vec!["job".into()], false));
        // Longer than any real one, although it would be valid.
        let long = " ".repeat(MAX_FILE as usize);
        fs::write(
            &broken,
            file("<key>Label</key><string>long</string>") + &long,
        )
        .unwrap();
        assert_eq!(read(folder.path()), (vec!["job".into()], false));
        fs::remove_file(&broken).unwrap();
        fs::create_dir(&broken).unwrap();
        assert_eq!(read(folder.path()), (vec!["job".into()], false));
        assert_eq!(read(&folder.path().join("note.txt")), (vec![], false));
    }

    #[test]
    fn a_program_that_does_not_end_is_stopped() {
        let start = std::time::Instant::now();
        assert!(output("/bin/sleep", &["60"]).is_none());
        assert!(start.elapsed() < Duration::from_secs(20));
        assert!(output("/no/such/program", &[]).is_none());
    }
}
