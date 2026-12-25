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
        }
    }
}

#[derive(Debug, Clone)]
pub struct StartupApp {
    pub name: String,
    pub source: StartupSource,
    /// `None` if Windows wrote something unknown.
    pub enabled: Option<bool>,
    /// Can contain private paths and arguments, so it is shown only in the window, as command lines of processes are.
    pub command: String,
    pub program: Option<Arc<Program>>,
}

/// Everything that starts by itself, in the order of names, with the tasks of Windows last.
#[derive(Debug, Clone, Default)]
pub struct Startup {
    pub apps: Vec<StartupApp>,
    /// Places that could not be read completely.
    pub incomplete: Vec<StartupSource>,
}
