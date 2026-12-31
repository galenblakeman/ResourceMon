//! What the app, the command line and the MCP server share, so that they give the same answers: settings, the choice of
//! devices, names and units, capture rules and exports. No window code.

pub mod captures;
pub mod csv;
pub mod dates;
pub mod devices;
pub mod diagnosis;
pub mod flow;
pub mod format;
pub mod hardware;
pub mod http;
pub mod lang;
pub mod measures;
pub mod probe;
pub mod reading;
pub mod recent;
pub mod recorder;
pub mod report;
pub mod saved;
pub mod settings;
pub mod spikes;
pub mod update;
#[cfg(target_os = "macos")]
mod update_mac;
pub mod winmon;

pub use devices::{Devices, Resource, Unit, round_up};
pub use settings::Monitoring;
