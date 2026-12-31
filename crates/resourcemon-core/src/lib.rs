//! Metric models and platform-independent monitoring logic.
//!
//! This crate makes no operating system calls beyond threads and clocks, and knows nothing about any UI.

mod apps;
mod changes;
mod compare;
mod connections;
mod growth;
mod hardware;
mod history;
mod keeping;
mod minutes;
mod model;
mod moments;
mod probe;
mod processes;
mod rates;
mod reliability;
mod rules;
mod sampler;
mod services;
mod startup;
mod traffic;
mod trends;
mod usage;

pub use apps::{App, Apps, group};
pub use changes::{Changed, Changes, Running};
pub use compare::{DiskUse, Leaders, Mean, Periods, compare, disk_use, disk_use_of, leaders};
pub use connections::{Connection, Connections, Endpoints, Protocol, by_program, port_owners};
pub use growth::{GROWTH_BYTES, GROWTH_HOURS, Growth, HourlyLows, LowMeter};
pub use hardware::{Adapter, Board, Drive, Hardware, MemoryModule, Processor};
pub use history::{History, MAX_HISTORY_SAMPLES};
pub use keeping::{TREND_DAYS, USAGE_DAYS};
pub use minutes::{Minute, MinuteMeter};
pub use model::{
    BoardSensor, BoardSensorKind, CpuSample, DiskHealth, DiskSample, DiskUser, GpuSample, Icon,
    MemoryPressure, MemorySample, NetworkSample, ProcessKey, ProcessSample, Program, Signature,
    Snapshot, SystemInfo, SystemSample, ThermalZone, Usage, hung,
};
pub use moments::{Moment, Moments};
pub use probe::{MAX_TARGETS, ProbeOutcome, ProbeReading, Probes, is_target};
pub use processes::{
    ProcessQuery, Row, Rows, SortKey, View, any_name, arrange, descendants, matches_name_or_pid,
    missing_last,
};
pub use rates::RateTable;
pub use reliability::{Event, EventKind, Events, Failure, LogState, Recurring};
pub use rules::{Fired, MAX_PROGRAMS, Metric, Reading, Rule, Rules, is_program};
pub use sampler::{Collector, Sampler, SamplerStatus};
pub use services::{
    EXITED, FAILED, RUNNING, STOPPED, Service, ServiceGroup, StartMode, service_groups,
};
pub use startup::{Startup, StartupApp, StartupSource};
pub use traffic::{TRAFFIC_SPAN, TRAFFIC_STEP, Traffic};
pub use trends::{Trend, Trends, milliseconds};
pub use usage::{OTHERS, UsageMeter, UsageTotals, Used};
