//! Metric models and platform-independent monitoring logic.
//!
//! This crate makes no operating system calls beyond threads and clocks, and knows nothing about any UI.

mod apps;
mod history;
mod model;
mod processes;
mod rates;
mod sampler;

pub use apps::{App, Apps, group};
pub use history::{History, MAX_HISTORY_SAMPLES};
pub use model::{
    CpuSample, DiskSample, GpuSample, Icon, MemorySample, NetworkSample, ProcessKey, ProcessSample,
    Program, Snapshot, SystemInfo, SystemSample, Usage,
};
pub use processes::{ProcessQuery, Row, Rows, SortKey, View, arrange, descendants};
pub use rates::RateTable;
pub use sampler::{Collector, Sampler, SamplerStatus};
