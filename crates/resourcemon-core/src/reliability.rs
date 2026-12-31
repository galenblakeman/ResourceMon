//! Problems that the system wrote down: crashes, shutdowns, errors of disks and the like.

use std::{
    borrow::Cow,
    collections::HashMap,
    time::{Duration, SystemTime},
};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Crash,
    Hang,
    /// The computer went off without being shut down.
    LostPower,
    Hardware,
    Disk,
    FileSystem,
    Display,
    ServiceFailed,
    LowMemory,
    ProcessorLimited,
    UpdateFailed,
    UpdateInstalled,
    /// A person or program asked for it.
    ShutDown,
}

impl EventKind {
    /// By who wrote the event on Windows, its number there, and its level: 1 is the worst, 4 only informs.
    pub fn of(source: &str, id: u32, level: u32) -> Option<Self> {
        Some(match (source, id) {
            ("Application Error", 1000) => Self::Crash,
            ("Application Hang", 1002) => Self::Hang,
            ("Microsoft-Windows-Kernel-Power", 41) | ("EventLog", 6008) => Self::LostPower,
            ("Microsoft-Windows-WHEA-Logger", _) => Self::Hardware,
            ("disk", _) => Self::Disk,
            // A storage reset, written by the driver of the disk. Parts of Windows use the number for something else.
            (source, 129) if !source.starts_with("Microsoft-Windows-") => Self::Disk,
            // The same number also says that a volume is healthy.
            ("Ntfs", _) if (1..=3).contains(&level) => Self::FileSystem,
            ("Display", 4101) => Self::Display,
            ("Microsoft-Windows-Kernel-Processor-Power", 37) => Self::ProcessorLimited,
            ("Service Control Manager", _) => Self::ServiceFailed,
            ("Microsoft-Windows-Resource-Exhaustion-Detector", _) => Self::LowMemory,
            ("Microsoft-Windows-WindowsUpdateClient", 20) => Self::UpdateFailed,
            ("Microsoft-Windows-WindowsUpdateClient", 19) => Self::UpdateInstalled,
            ("User32", 1074) => Self::ShutDown,
            _ => return None,
        })
    }

    /// Whether it belongs in a list of problems. The others only explain them.
    pub fn is_problem(self) -> bool {
        matches!(
            self,
            Self::Crash | Self::Hang | Self::LostPower | Self::Disk | Self::FileSystem
        )
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Crash => "App crashed",
            Self::Hang => "App stopped responding",
            Self::LostPower => "Unexpected shutdown",
            Self::Hardware => "Hardware error",
            Self::Disk => "Disk error",
            Self::FileSystem => "File system error",
            Self::Display => "Display driver restarted",
            Self::ServiceFailed => "Service ended unexpectedly",
            Self::LowMemory => "Memory ran low",
            Self::ProcessorLimited => "Processor slowed by firmware",
            Self::UpdateFailed => "Update failed",
            Self::UpdateInstalled => "Update installed",
            Self::ShutDown => "Shutdown or restart",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Crash => "crash",
            Self::Hang => "hang",
            Self::LostPower => "unexpected_shutdown",
            Self::Hardware => "hardware_error",
            Self::Disk => "disk_error",
            Self::FileSystem => "file_system_error",
            Self::Display => "display_driver_restart",
            Self::ServiceFailed => "service_failed",
            Self::LowMemory => "low_memory",
            Self::ProcessorLimited => "processor_limited",
            Self::UpdateFailed => "update_failed",
            Self::UpdateInstalled => "update_installed",
            Self::ShutDown => "shutdown_or_restart",
        }
    }
}

/// What failed and where. Two failures with the same signature probably have the same cause.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Failure {
    pub app: String,
    pub app_version: String,
    /// Empty for an app that stopped responding, as what follows.
    pub module: String,
    pub module_version: String,
    pub code: String,
    pub offset: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub time: SystemTime,
    pub kind: EventKind,
    /// Who wrote it, and its number there.
    pub source: String,
    pub id: u32,
    /// Only for crashes and apps that stopped responding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
}

/// How far one log can be trusted.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LogState {
    pub name: Cow<'static, str>,
    /// Whether it could be read to its end.
    pub complete: bool,
    /// Whether it held more than is read. The newest ones were.
    pub limited: bool,
    /// Older events are gone.
    pub oldest: Option<SystemTime>,
}

/// Newest first.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Events {
    pub list: Vec<Event>,
    pub logs: Vec<LogState>,
}

const POWER: (&str, u32) = ("Microsoft-Windows-Kernel-Power", 41);
const LOG: (&str, u32) = ("EventLog", 6008);
/// Both are written at the start after one lost shutdown.
const SAME_SHUTDOWN: Duration = Duration::from_secs(300);

impl Events {
    /// Keeps the newest ones, and says so.
    pub fn limit(&mut self, count: usize) {
        if self.list.len() > count {
            self.list.truncate(count);
            for log in &mut self.logs {
                (log.limited, log.complete) = (true, false);
            }
        }
    }

    /// Counts each unexpected shutdown once, though Windows writes two events about it, and puts the newest first.
    pub fn tidy(&mut self) {
        let is =
            |event: &Event, (source, id): (&str, u32)| event.source == source && event.id == id;
        let named = self.list.iter().filter(|event| is(event, LOG));
        let mut named: Vec<SystemTime> = named.map(|event| event.time).collect();
        self.list.retain(|event| {
            let twin = named.iter().position(|time| {
                let apart = time.duration_since(event.time);
                is(event, POWER) && apart.unwrap_or_else(|error| error.duration()) <= SAME_SHUTDOWN
            });
            twin.map(|twin| named.swap_remove(twin)).is_none()
        });
        self.list.sort_by_key(|event| std::cmp::Reverse(event.time));
    }

    /// Failures of apps that happened in the same way, the most frequent first.
    pub fn recurring(&self) -> Vec<Recurring> {
        let mut groups: HashMap<(EventKind, Failure), Recurring> = HashMap::new();
        for event in &self.list {
            let Some(failure) = &event.failure else {
                continue;
            };
            // An update of the app often keeps the fault.
            let key = Failure {
                app: failure.app.to_lowercase(),
                app_version: String::new(),
                module: failure.module.to_lowercase(),
                module_version: String::new(),
                ..failure.clone()
            };
            let group = groups
                .entry((event.kind, key))
                .or_insert_with(|| Recurring {
                    kind: event.kind,
                    failure: failure.clone(),
                    versions: Vec::new(),
                    count: 0,
                    first: event.time,
                    last: event.time,
                });
            group.count += 1;
            if event.time > group.last {
                (group.last, group.failure) = (event.time, failure.clone());
            }
            group.first = group.first.min(event.time);
            if !group.versions.contains(&failure.app_version) && group.versions.len() < MAX_VERSIONS
            {
                group.versions.push(failure.app_version.clone());
            }
        }
        let mut groups: Vec<Recurring> = groups.into_values().collect();
        groups.sort_by(|a, b| b.count.cmp(&a.count).then(b.last.cmp(&a.last)));
        groups
    }
}

const MAX_VERSIONS: usize = 10;

#[derive(Debug, Clone, PartialEq)]
pub struct Recurring {
    pub kind: EventKind,
    /// The newest one.
    pub failure: Failure,
    pub versions: Vec<String>,
    pub count: usize,
    pub first: SystemTime,
    pub last: SystemTime,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(second: u64, kind: EventKind, (source, id): (&str, u32), app: &str) -> Event {
        Event {
            time: SystemTime::UNIX_EPOCH + Duration::from_secs(second),
            kind,
            source: source.into(),
            id,
            failure: (!app.is_empty()).then(|| Failure {
                app: app.into(),
                app_version: second.to_string(),
                ..Default::default()
            }),
        }
    }

    #[test]
    fn each_event_has_the_key_of_its_kind() {
        for (source, id, key) in [
            ("Application Error", 1000, "crash"),
            ("Application Hang", 1002, "hang"),
            (POWER.0, POWER.1, "unexpected_shutdown"),
            ("Microsoft-Windows-WHEA-Logger", 18, "hardware_error"),
            ("disk", 7, "disk_error"),
            ("stornvme", 129, "disk_error"),
            ("Ntfs", 55, "file_system_error"),
            ("Display", 4101, "display_driver_restart"),
            ("Service Control Manager", 7031, "service_failed"),
            (
                "Microsoft-Windows-Resource-Exhaustion-Detector",
                2004,
                "low_memory",
            ),
            (
                "Microsoft-Windows-Kernel-Processor-Power",
                37,
                "processor_limited",
            ),
            ("Microsoft-Windows-WindowsUpdateClient", 20, "update_failed"),
            (
                "Microsoft-Windows-WindowsUpdateClient",
                19,
                "update_installed",
            ),
            ("User32", 1074, "shutdown_or_restart"),
        ] {
            let kind = EventKind::of(source, id, 2);
            assert_eq!(kind.map(EventKind::key), Some(key), "{source} {id}");
        }
        assert_eq!(EventKind::of("Ntfs", 98, 4), None, "a healthy volume");
        assert_eq!(EventKind::of("Microsoft-Windows-Other", 129, 2), None);
    }

    #[test]
    fn one_lost_shutdown_counts_once() {
        let lost = |second, of| event(second, EventKind::LostPower, of, "");
        let mut events = Events {
            list: vec![
                lost(100, POWER),
                lost(130, LOG),
                lost(9_000, POWER),
                lost(140, POWER),
            ],
            ..Default::default()
        };
        events.tidy();
        let left: Vec<u32> = events.list.iter().map(|event| event.id).collect();
        assert_eq!(
            left,
            [41, 41, 6008],
            "the second 41 had no other event beside it"
        );
    }

    #[test]
    fn the_same_failure_is_counted_over_versions() {
        let hang = |second, app| event(second, EventKind::Hang, ("Application Hang", 1002), app);
        let crash = event(5, EventKind::Crash, ("Application Error", 1000), "a.exe");
        let events = Events {
            list: vec![
                hang(30, "A.exe"),
                hang(10, "a.exe"),
                hang(50, "b.exe"),
                crash,
            ],
            ..Default::default()
        };
        let groups = events.recurring();
        assert_eq!(groups.len(), 3);
        assert_eq!((groups[0].count, groups[0].versions.len()), (2, 2));
        assert_eq!(groups[0].failure.app_version, "30", "the newest");
        assert!(groups[0].first < groups[0].last);
    }
}
