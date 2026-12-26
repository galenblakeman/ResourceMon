//! The services of systemd on Linux.
//!
//! `systemctl show` makes systemd itself work for about two milliseconds for each unit, so it is not asked regularly. The
//! list of units costs next to nothing, and the control groups in `/proc` tell which processes belong to which service.

use std::{
    collections::{HashMap, HashSet},
    io::Read,
    process::{Command, Stdio},
    sync::{Mutex, PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};

use resourcemon_core::{EXITED, FAILED, ProcessKey, RUNNING, STOPPED, Service, StartMode};

use crate::ServiceAction;

/// Reading how services start takes systemd about a second, and it rarely changes.
const INSTALLED_AGE: Duration = Duration::from_secs(600);
const READING: Duration = Duration::from_secs(15);
/// Long enough to type a password, and for the 90 seconds that systemd gives a service.
const CHANGING: Duration = Duration::from_secs(180);
/// Real lists have some ten kilobytes.
const MAX_OUTPUT: u64 = 4 << 20;
const MAX_SERVICES: usize = 10_000;

/// How services start, which systemd reads from hundreds of files.
#[derive(Default)]
struct Installed {
    /// By the name of the file, which many services can share: `getty@.service`.
    files: HashMap<String, Option<StartMode>>,
    /// Those that a timer, a socket or a path starts.
    triggered: HashSet<String>,
}

impl Installed {
    fn start(&self, name: &str) -> Option<StartMode> {
        let template = || Some(format!("{}@.service", name.split_once('@')?.0));
        let file = self.files.get(name);
        *file.or_else(|| self.files.get(&template()?))?
    }
}

pub fn read() -> Option<Vec<Service>> {
    static INSTALLED: Mutex<Option<(Instant, Installed)>> = Mutex::new(None);
    let units = [
        "list-units",
        "--type=service",
        "--all",
        "--plain",
        "--no-legend",
        "--full",
    ];
    let units = systemctl(&units, READING).ok()?;
    let mut installed = INSTALLED.lock().unwrap_or_else(PoisonError::into_inner);
    if installed
        .as_ref()
        .is_none_or(|(at, _)| at.elapsed() >= INSTALLED_AGE)
    {
        *installed = Some((Instant::now(), read_installed()));
    }
    let (_, installed) = installed.as_ref()?;
    Some(services(&units, installed, &hosts()))
}

fn read_installed() -> Installed {
    let files = [
        "list-unit-files",
        "--type=service",
        "--plain",
        "--no-legend",
        "--full",
    ];
    let triggers = [
        "show",
        "--property=Triggers",
        "--",
        "*.timer",
        "*.socket",
        "*.path",
    ];
    Installed {
        files: files_of(&systemctl(&files, READING).unwrap_or_default()),
        triggered: triggered(&systemctl(&triggers, READING).unwrap_or_default()),
    }
}

fn files_of(text: &str) -> HashMap<String, Option<StartMode>> {
    let files = text.lines().filter_map(|line| {
        let mut fields = line.split_whitespace();
        let (name, state) = (fields.next()?, fields.next()?);
        let start = match state {
            // Another name of a service that is listed too.
            "alias" => return None,
            "enabled" | "enabled-runtime" => Some(StartMode::Automatic),
            // systemd calls those disabled that start only when something asks for them.
            "disabled" | "static" | "indirect" | "linked" | "linked-runtime" => {
                Some(StartMode::Manual)
            }
            "masked" | "masked-runtime" => Some(StartMode::Disabled),
            _ => None,
        };
        Some((name.to_owned(), start))
    });
    files.take(MAX_SERVICES).collect()
}

fn triggered(text: &str) -> HashSet<String> {
    let units = text
        .lines()
        .filter_map(|line| line.strip_prefix("Triggers="));
    units
        .flat_map(str::split_whitespace)
        .take(MAX_SERVICES)
        .map(str::to_owned)
        .collect()
}

/// The loaded services, then those that only have a file. `hosts` are the main processes by service.
fn services(units: &str, installed: &Installed, hosts: &HashMap<String, u32>) -> Vec<Service> {
    let mut known = HashSet::new();
    let mut services = Vec::new();
    for line in units.lines().take(MAX_SERVICES) {
        let mut rest = line;
        let mut field = || {
            let (field, after) = rest.trim_start().split_once(' ')?;
            rest = after;
            Some(field)
        };
        let (Some(name), Some(load), Some(active), Some(sub)) =
            (field(), field(), field(), field())
        else {
            continue;
        };
        // Something asked for it, but it is not installed.
        if load == "not-found" {
            continue;
        }
        known.insert(name);
        let state = state_name(active, sub);
        let running = !matches!(state, STOPPED | FAILED | EXITED);
        services.push(Service {
            name: name.to_owned(),
            title: title(name, rest.trim()).to_owned(),
            state,
            pid: hosts.get(name).copied().filter(|_| running),
            start: installed.start(name),
            triggered: installed.triggered.contains(name),
            stoppable: matches!(state, RUNNING | EXITED),
        });
    }
    let files = installed.files.keys().map(String::as_str);
    // A template is not a service itself.
    let files = files.filter(|name| !known.contains(name) && !name.ends_with("@.service"));
    let mut files: Vec<&str> = files.collect();
    files.sort_unstable();
    services.extend(files.into_iter().map(|name| Service {
        name: name.to_owned(),
        title: name.to_owned(),
        state: STOPPED,
        pid: None,
        start: installed.start(name),
        triggered: installed.triggered.contains(name),
        stoppable: false,
    }));
    services
}

/// What `systemd-run` starts is described by its command line, which can contain passwords.
fn title<'a>(name: &'a str, description: &'a str) -> &'a str {
    let command = description.starts_with("[systemd-run]") || name.starts_with("run-");
    if command || description.is_empty() {
        name
    } else {
        description
    }
}

fn state_name(active: &str, sub: &str) -> &'static str {
    match (active, sub) {
        // It did its work, and counts as active until it is stopped.
        ("active", "exited") => EXITED,
        ("active" | "reloading" | "refreshing", _) => RUNNING,
        ("activating", _) => "starting",
        ("deactivating", _) => "stopping",
        ("failed", _) => FAILED,
        _ => STOPPED,
    }
}

/// The service of the system that a process belongs to, from its file `cgroup`. What runs in a session, in a container
/// or for a user's own systemd is no service of the system, but that systemd is.
fn service_of(cgroup: &str) -> Option<&str> {
    let path = cgroup.lines().find_map(|line| {
        let mut fields = line.splitn(3, ':').skip(1);
        let controllers = fields.next()?;
        let path = fields.next()?;
        matches!(controllers, "" | "name=systemd").then_some(path)
    })?;
    let mut parts = path.split('/');
    let unit = parts.find(|part| part.ends_with(".service") || part.ends_with(".scope"))?;
    unit.ends_with(".service").then_some(unit)
}

/// From `/proc/<pid>/stat`. The name before it can contain spaces and parentheses.
fn parent(stat: &str) -> Option<u32> {
    let (_, rest) = stat.rsplit_once(')')?;
    rest.split_whitespace().nth(1)?.parse().ok()
}

/// The main process of each service: the first that no other process of the service started.
fn hosts() -> HashMap<String, u32> {
    let mut members: HashMap<String, Vec<u32>> = HashMap::new();
    for process in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let name = process.file_name();
        let Some(pid) = name.to_str().and_then(|name| name.parse().ok()) else {
            continue;
        };
        let Ok(cgroup) = std::fs::read_to_string(process.path().join("cgroup")) else {
            continue;
        };
        if let Some(service) = service_of(&cgroup) {
            members.entry(service.to_owned()).or_default().push(pid);
        }
    }
    let parent = |pid: u32| parent(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?);
    let hosts = members.into_iter().filter_map(|(service, mut pids)| {
        pids.sort_unstable();
        let first = |pid: &&u32| parent(**pid).is_some_and(|by| pids.binary_search(&by).is_err());
        let host = pids.iter().find(first).copied()?;
        Some((service, host))
    });
    hosts.collect()
}

/// Only the full name of one service, never an option, a pattern or a path.
fn is_service(name: &str) -> bool {
    let known = |c: char| c.is_ascii_alphanumeric() || "-_.:@\\".contains(c);
    name.len() <= 255
        && name.strip_suffix(".service").is_some_and(|start| {
            !start.is_empty() && !start.starts_with('-') && !start.ends_with('@')
        })
        && name.chars().all(known)
}

/// Asks systemd, which lets the desktop ask for a password if it needs one.
pub fn change(name: &str, action: ServiceAction, host: Option<ProcessKey>) -> Result<(), String> {
    if !is_service(name) {
        return Err("it is not the name of a service".into());
    }
    if let Some(host) = host {
        let cgroup = std::fs::read_to_string(format!("/proc/{}/cgroup", host.pid));
        if cgroup.ok().as_deref().and_then(service_of) != Some(name) {
            return Err("another process runs it now".into());
        }
    }
    let action = match action {
        ServiceAction::Start => "start",
        ServiceAction::Stop => "stop",
        ServiceAction::Restart => "restart",
    };
    systemctl(&[action, "--", name], CHANGING).map(drop)
}

/// What `systemctl` prints, or the first line of why it failed.
fn systemctl(arguments: &[&str], limit: Duration) -> Result<String, String> {
    let mut child = Command::new("systemctl")
        .args(["--system", "--no-pager"])
        .args(arguments)
        .env("LC_ALL", "C")
        // Without a terminal there, it leaves the question for a password to the desktop.
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("systemctl did not start: {error}"))?;
    let (send, receive) = mpsc::channel();
    // Both at once, because it waits when nobody reads one of them.
    let output = child.stdout.take().map(|pipe| collect(pipe, send.clone()));
    let errors = child.stderr.take().map(|pipe| collect(pipe, send));
    let until = Instant::now() + limit;
    for _ in 0..2 {
        let left = until.saturating_duration_since(Instant::now());
        if receive.recv_timeout(left).is_err() {
            let _ = child.kill();
            let _ = child.wait();
            return Err("systemd did not answer in time".into());
        }
    }
    let status = child.wait().map_err(|error| error.to_string())?;
    let text = |thread: Option<thread::JoinHandle<Vec<u8>>>| {
        let bytes = thread.and_then(|thread| thread.join().ok());
        String::from_utf8_lossy(&bytes.unwrap_or_default()).into_owned()
    };
    let (output, errors) = (text(output), text(errors));
    if status.success() {
        return Ok(output);
    }
    let line = errors.lines().find(|line| !line.trim().is_empty());
    let line = line.unwrap_or("systemd refused it").trim();
    Err(line
        .trim_end_matches('.')
        .chars()
        .take(300)
        .collect::<String>())
}

/// Reads everything on a thread of its own, and tells when that is done.
fn collect(
    pipe: impl Read + Send + 'static,
    done: mpsc::Sender<()>,
) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.take(MAX_OUTPUT).read_to_end(&mut bytes);
        let _ = done.send(());
        bytes
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNITS: &str = "\
ssh.service            loaded    active       running OpenBSD Secure Shell  server
getty@tty1.service     loaded    active       running Getty on tty1
setup.service          loaded    active       exited  Set up
broken.service         loaded    failed       failed  Broken
slow.service           loaded    activating   start   Slow
run-u7.service         loaded    active       running /usr/bin/tool --password=secret
other.service          loaded    active       running [systemd-run] tool --password=secret
gone.service           not-found inactive     dead    gone.service
cut
";
    const FILES: &str = "\
ssh.service       enabled  enabled
sshd.service      alias    -
getty@.service    enabled  enabled
backup.service    static   -
never.service     masked   enabled
strange.service   new      -
";

    #[test]
    fn loaded_and_installed_services_are_one_list() {
        let installed = Installed {
            files: files_of(FILES),
            triggered: triggered("Triggers=backup.service\n\nTriggers=a.service ssh.service\n"),
        };
        let hosts = HashMap::from([("ssh.service".into(), 7), ("setup.service".into(), 8)]);
        let all = services(UNITS, &installed, &hosts);
        let found: Vec<_> = all
            .iter()
            .map(|one| (&*one.name, one.state, one.pid, one.start, one.stoppable))
            .collect();
        let automatic = Some(StartMode::Automatic);
        assert_eq!(
            found,
            [
                ("ssh.service", RUNNING, Some(7), automatic, true),
                ("getty@tty1.service", RUNNING, None, automatic, true),
                ("setup.service", EXITED, None, None, true),
                ("broken.service", FAILED, None, None, false),
                ("slow.service", "starting", None, None, false),
                ("run-u7.service", RUNNING, None, None, true),
                ("other.service", RUNNING, None, None, true),
                (
                    "backup.service",
                    STOPPED,
                    None,
                    Some(StartMode::Manual),
                    false
                ),
                (
                    "never.service",
                    STOPPED,
                    None,
                    Some(StartMode::Disabled),
                    false
                ),
                ("strange.service", STOPPED, None, None, false),
            ]
        );
        assert_eq!(all[0].title, "OpenBSD Secure Shell  server");
        assert!(all[0].triggered && all[7].triggered && !all[1].triggered);
        assert!(
            all.iter().all(|one| !one.title.contains("secret")),
            "command lines stay out"
        );
    }

    #[test]
    fn processes_belong_to_the_outermost_service() {
        for (cgroup, service) in [
            ("0::/system.slice/ssh.service\n", Some("ssh.service")),
            (
                "0::/system.slice/system-getty.slice/getty@tty1.service",
                Some("getty@tty1.service"),
            ),
            (
                "0::/user.slice/user-1000.slice/user@1000.service/app.slice/a.service",
                Some("user@1000.service"),
            ),
            ("0::/user.slice/user-1000.slice/session-2.scope", None),
            ("0::/machine.slice/one.scope/system.slice/ssh.service", None),
            (
                "5:memory:/x.service\n1:name=systemd:/system.slice/a.service",
                Some("a.service"),
            ),
            ("0::/", None),
            ("", None),
        ] {
            assert_eq!(service_of(cgroup), service, "{cgroup}");
        }
        assert_eq!(parent("12 (a) b (c)) S 7 12 12 0"), Some(7));
        assert_eq!(parent("12"), None);
    }

    /// None of these reaches systemd.
    #[test]
    fn only_one_plain_service_can_be_changed() {
        for name in [
            "",
            ".service",
            "ssh",
            "ssh.socket",
            "getty@.service",
            "--now.service",
            "*.service",
            "a/b.service",
            "a b.service",
        ] {
            assert!(!is_service(name), "{name}");
            assert!(change(name, ServiceAction::Stop, None).is_err());
        }
        assert!(is_service("getty@tty1.service") && is_service(r"a\x2db.service"));
        let own = ProcessKey {
            pid: std::process::id(),
            started: 1,
        };
        let refused = change("no-such.service", ServiceAction::Stop, Some(own));
        assert_eq!(refused, Err("another process runs it now".into()));
    }
}
