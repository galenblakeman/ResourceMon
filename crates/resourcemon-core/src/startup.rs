//! What starts by itself when someone signs in.

use std::sync::Arc;

use crate::Program;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupSource {
    UserRun,
    MachineRun,
    UserRunOnce,
    MachineRunOnce,
    UserFolder,
    MachineFolder,
    Packaged,
    Task,
    /// A task that belongs to Windows itself.
    WindowsTask,
    /// The `autostart` folders of Linux desktops.
    UserAutostart,
    SystemAutostart,
    /// Files of launchd on macOS. Agents run for a user, daemons for the system.
    UserAgent,
    MachineAgent,
    Daemon,
    /// Those that belong to macOS itself.
    MacOsAgent,
    MacOsDaemon,
}

impl StartupSource {
    pub fn name(self) -> &'static str {
        match self {
            Self::UserRun => "registry, this user",
            Self::MachineRun => "registry, all users",
            Self::UserRunOnce => "registry once, this user",
            Self::MachineRunOnce => "registry once, all users",
            Self::UserFolder => "Startup folder, this user",
            Self::MachineFolder => "Startup folder, all users",
            Self::Packaged => "packaged app",
            Self::Task => "scheduled task",
            Self::WindowsTask => "scheduled task of Windows",
            Self::UserAutostart => "autostart folder, this user",
            Self::SystemAutostart => "autostart folder, all users",
            Self::UserAgent => "LaunchAgents, this user",
            Self::MachineAgent => "LaunchAgents, all users",
            Self::Daemon => "LaunchDaemons",
            Self::MacOsAgent => "LaunchAgents of macOS",
            Self::MacOsDaemon => "LaunchDaemons of macOS",
        }
    }

    /// Whether it belongs to the system itself, which has hundreds.
    pub fn is_of_system(self) -> bool {
        matches!(
            self,
            Self::WindowsTask | Self::MacOsAgent | Self::MacOsDaemon
        )
    }
}

#[derive(Debug, Clone)]
pub struct StartupApp {
    pub name: String,
    pub source: StartupSource,
    /// `None` if the system does not tell.
    pub enabled: Option<bool>,
    /// Can contain private paths and arguments, so it is shown only in the window, as command lines of processes are.
    pub command: String,
    pub program: Option<Arc<Program>>,
}

/// Everything that starts by itself, in the order of names, with what belongs to the system last.
#[derive(Debug, Clone, Default)]
pub struct Startup {
    pub apps: Vec<StartupApp>,
    /// Places that could not be read completely.
    pub incomplete: Vec<StartupSource>,
}

#[cfg(test)]
mod tests {
    use super::StartupSource::*;

    #[test]
    fn each_source_has_a_name_of_its_own() {
        let sources = [
            UserRun,
            MachineRun,
            UserRunOnce,
            MachineRunOnce,
            UserFolder,
            MachineFolder,
            Packaged,
            Task,
            WindowsTask,
            UserAutostart,
            SystemAutostart,
            UserAgent,
            MachineAgent,
            Daemon,
            MacOsAgent,
            MacOsDaemon,
        ];
        let names: std::collections::HashSet<_> = sources.map(|source| source.name()).into();
        assert_eq!(names.len(), sources.len());
        for source in sources {
            let name = source.name();
            let of_system = name.ends_with("of Windows") || name.ends_with("of macOS");
            assert_eq!(source.is_of_system(), of_system, "{name}");
        }
    }
}
