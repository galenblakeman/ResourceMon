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
    CpuSample, DiskSample, GpuSample, MemorySample, NetworkSample, ProcessKey, ProcessSample,
    Snapshot, SystemInfo, SystemSample, Usage,
};
pub use processes::{ProcessQuery, SortKey, arrange};
pub use rates::RateTable;
pub use sampler::{Collector, Sampler, SamplerStatus};
