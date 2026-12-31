//! ResourceMon on the command line: the same readings as in the app, as text or JSON.

mod text;
mod watch;

use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, SystemTime},
};

use clap::{Args, Parser, Subcommand, ValueEnum};
use resourcemon_collectors::{
    SystemCollector,
    agents::{Agent, Entry},
};
use resourcemon_core::{
    Collector, Connections, Events, History, ProcessQuery, ProcessSample, Service, Snapshot,
    SortKey, Traffic, milliseconds,
};
use resourcemon_monitor::{
    Devices, Monitoring, captures, csv,
    dates::{self, DAY},
    diagnosis, format, hardware,
    measures::{self, MEASURES, seconds_since, time},
    recent::{self, Recent, Sources, Watch},
    report::{self, Page, UsageAsked, list},
    saved::{MAX_DETAIL, Saved},
    settings, update,
};
use resourcemon_storage::{KEPT_DAYS, Recording};
use serde_json::Value;
use signal_hook::{consts::TERM_SIGNALS, flag};
use tracing_subscriber::EnvFilter;

const INTERVAL: Duration = Duration::from_secs(1);
/// Every collected reading.
const ALL: (f64, f64) = (f64::NEG_INFINITY, f64::INFINITY);

/// Shows what this computer is doing, now and in the history that the ResourceMon app saved.
#[derive(Parser)]
#[command(name = "resourcemon", version)]
struct Cli {
    /// Print JSON for other programs. Amounts are in base units, and null means unavailable
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Whether a new version is out
    Update {
        /// Install it. Only for a copy that the installer for Windows put there, or an app on a Mac
        #[arg(long)]
        install: bool,
    },
    /// The interactive monitor, which also starts without any command. Press ? there for its keys
    Watch(watch::Watch),
    /// All resources and the busiest processes
    Status(Processes),
    /// Processor use, for each logical processor too
    Cpu,
    /// Physical memory, committed memory and the page file or swap
    Memory,
    /// Graphics adapters
    Gpu,
    /// Volumes with their space and activity
    Disk,
    /// Network adapters
    Network,
    /// Processes, busiest first
    Processes(Processes),
    /// Programs with network connections or open ports
    Connections {
        /// Only programs with this in their name or process ID
        #[arg(long, default_value = "")]
        filter: String,
        /// How many to show. 0 shows all
        #[arg(long, default_value_t = 20)]
        top: usize,
        /// Also list each connection with its addresses
        #[arg(long)]
        endpoints: bool,
    },
    /// Services of Windows or systemd, or on macOS the jobs of launchd, and what their processes use
    #[command(visible_alias = "jobs")]
    Services {
        /// cpu, memory, io or name
        #[arg(long, default_value = "cpu")]
        sort: String,
        /// Only services with this in their name, process name or process ID
        #[arg(long, default_value = "")]
        filter: String,
        /// Only services in this state, such as running or stopped
        #[arg(long)]
        state: Option<String>,
        /// How many to show. 0 shows all
        #[arg(long, default_value_t = 20)]
        top: usize,
        /// Leave out the processes that a service started
        #[arg(long)]
        without_workers: bool,
    },
    /// What each program uses during some seconds, added up
    Usage {
        /// How many seconds to observe
        #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u32).range(1..=60))]
        seconds: u32,
        #[command(flatten)]
        chosen: Programs,
    },
    /// What each program receives and sends during some seconds. Needs the background service for Windows
    Traffic {
        /// How many seconds to observe
        #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..=60))]
        seconds: u32,
        /// received, sent, receive or send. The last two are speeds
        #[arg(long, default_value = "received")]
        sort: String,
        /// Only programs with this in their name
        #[arg(long, default_value = "")]
        filter: String,
        /// How many to show. 0 shows all
        #[arg(long, default_value_t = 20)]
        top: usize,
    },
    /// The background service for Windows, which counts traffic and records while the app is closed
    Background {
        #[command(subcommand)]
        change: Option<Background>,
    },
    /// Whether Claude Code, Codex, LM Studio and Jan use the MCP server, which lets them read what ResourceMon knows
    Mcp {
        #[command(subcommand)]
        change: Option<Mcp>,
    },
    /// What each program used on past days, as the app saved it
    UsageHistory {
        /// The last hours instead of days
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..=840), conflicts_with_all = ["days", "ending"])]
        hours: Option<u32>,
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..=35))]
        days: u32,
        /// The last day, such as 2026-01-31. Otherwise today
        #[arg(long, value_parser = dates::date)]
        ending: Option<dates::Date>,
        #[command(flatten)]
        chosen: Programs,
        #[command(flatten)]
        source: Source,
    },
    /// What starts when someone signs in
    Startup {
        /// Only those with this in their name
        #[arg(long, default_value = "")]
        filter: String,
        /// Also list what the system starts for itself: scheduled tasks of Windows, or agents and daemons of macOS
        #[arg(long, visible_alias = "system")]
        windows_tasks: bool,
    },
    /// What this computer is built from
    Hardware,
    /// Apps that crashed or stopped responding, the most frequent first
    Crashes {
        #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u32).range(1..=90))]
        days: u32,
        /// Only apps with this in their name
        #[arg(long, default_value = "")]
        filter: String,
    },
    /// Crashes, unexpected shutdowns, disk errors and other events that Windows wrote down
    Reliability {
        #[arg(long, default_value_t = 7, value_parser = clap::value_parser!(u32).range(1..=90))]
        days: u32,
    },
    /// Whether the addresses in the app's preferences answered, if it records that
    NetworkReliability {
        /// How far back, such as 1h or 7d
        #[arg(long, default_value = "24h", value_parser = duration)]
        duration: Duration,
    },
    /// Running processes whose memory kept growing for hours, from what the app saved
    MemoryGrowth,
    /// Which program uses a port of this computer
    Port {
        #[arg(value_parser = clap::value_parser!(u16).range(1..))]
        port: u16,
    },
    #[command(flatten)]
    Kept(Kept),
}

/// The commands about what was recorded, and those that record. The help lists them after the others.
#[derive(Subcommand)]
enum Kept {
    /// Detailed history of the last hour, if the app saves it
    History {
        #[command(flatten)]
        metric: Metric,
        /// How far back, such as 90s, 10m or 1h
        #[arg(long, default_value = "1h", value_parser = duration)]
        duration: Duration,
        #[command(flatten)]
        source: Source,
    },
    /// What changed around a moment of the last hour
    Moment(Moment),
    /// One-minute averages of the last days
    Trends {
        #[command(flatten)]
        metric: Metric,
        /// How far back, such as 6h or 7d
        #[arg(long, default_value = "1d", value_parser = duration)]
        duration: Duration,
        #[command(flatten)]
        source: Source,
    },
    /// Saved incidents, newest first
    Incidents {
        /// Another folder than that of the app
        folder: Option<PathBuf>,
    },
    /// What happened in one saved incident
    Incident {
        file: PathBuf,
        /// Another metric than the one the incident is about
        #[arg(long, value_parser = metric)]
        metric: Option<usize>,
        #[command(flatten)]
        at: At,
    },
    /// Copy an incident of WinMon to those of ResourceMon
    Import {
        /// A file that ends with .wmincident
        file: PathBuf,
    },
    /// One metric in two saved incidents
    Compare {
        first: PathBuf,
        second: PathBuf,
        /// Another metric than the one the incidents are about
        #[arg(long, value_parser = metric)]
        metric: Option<usize>,
    },
    /// Average, lowest and highest of every resource during the next seconds
    Sample {
        #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u32).range(1..=60))]
        seconds: u32,
        /// Also measure this process
        #[arg(long)]
        pid: Option<u32>,
    },
    /// Which resources are at their limit, and what uses them
    Diagnose {
        /// For freeze and crash, the logs of Windows are read too
        #[arg(long, value_enum, default_value = "slow")]
        symptom: Symptom,
        /// Only apps with this in their name, for freeze and crash
        #[arg(long, default_value = "")]
        app: String,
        /// When it happened, in universal time, such as 2026-01-31T08:30:00Z. Otherwise now, or the last failures
        #[arg(long, value_parser = format::from_utc, conflicts_with = "file")]
        at: Option<SystemTime>,
        /// A saved incident instead
        #[arg(long)]
        file: Option<PathBuf>,
    },
    /// Record everything for some seconds and save it as an incident
    Record {
        /// A new .rmincident file. Otherwise one in the folder of the app
        file: Option<PathBuf>,
        #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u32).range(1..=300))]
        seconds: u32,
        #[command(flatten)]
        metric: Metric,
    },
    /// Wait for a reading to stay at its limit, and save an incident each time
    Capture(Capture),
    /// The app's rules for captures and alerts
    Rules,
    /// Whether the app saves history, and how recent it is
    Recorder,
    /// Write readings to a CSV file
    Export {
        #[arg(long, value_enum)]
        kind: Kind,
        /// How far back, such as 10m, 1h or 7d. Does not matter for processes, services and connections
        #[arg(long, default_value = "1h", value_parser = duration)]
        duration: Duration,
        #[arg(long, short)]
        output: PathBuf,
        /// Replace the file if there is one
        #[arg(long)]
        force: bool,
        #[command(flatten)]
        source: Source,
    },
}

#[derive(Clone, Copy, Subcommand)]
enum Background {
    /// Install, update, repair or start it. Windows asks for the permission of an administrator
    Install,
    /// Remove it. Windows asks for the permission of an administrator
    Remove {
        /// Also delete what it recorded
        #[arg(long)]
        with_history: bool,
    },
}

#[derive(Clone, Copy, Subcommand)]
enum Mcp {
    /// Add the MCP server to an agent, for all your projects. It starts the server by itself
    Add {
        /// claude-code, codex, lm-studio or jan. Without it, all that are on this computer
        #[arg(value_parser = agent)]
        agent: Option<Agent>,
    },
    /// Remove it again. The server of another copy of ResourceMon stays
    Remove {
        /// claude-code, codex, lm-studio or jan. Without it, all that use the server of this copy
        #[arg(value_parser = agent)]
        agent: Option<Agent>,
    },
}

/// Where saved history comes from.
#[derive(Args)]
struct Source {
    /// Another history.db, such as a copy from another computer, or the folder with it. Times count back from its
    /// newest reading
    #[arg(long = "file", value_name = "PATH")]
    file: Option<PathBuf>,
}

impl Source {
    /// The history, and until when it goes.
    fn open(&self) -> Result<(Saved, SystemTime), String> {
        let mut saved = Saved::open()?;
        if let Some(file) = &self.file {
            saved = saved.elsewhere(file)?;
        }
        let end = saved.end()?;
        Ok((saved, end))
    }
}

#[derive(Args)]
struct Processes {
    #[arg(long, default_value = "cpu", value_parser = report::sort_key)]
    sort: SortKey,
    /// Only processes with this in their name or ID
    #[arg(long, default_value = "")]
    filter: String,
    /// How many to show. 0 shows all
    #[arg(long, default_value_t = 10)]
    top: usize,
}

#[derive(Args)]
struct Programs {
    /// cpu-time, io, network, gpu-time, processes or last-active
    #[arg(long, default_value = "cpu-time")]
    sort: String,
    /// Only programs with this in their name
    #[arg(long, default_value = "")]
    filter: String,
    /// How many to show. 0 shows all
    #[arg(long, default_value_t = 20)]
    top: usize,
}

impl Programs {
    fn asked(&self) -> UsageAsked<'_> {
        UsageAsked {
            sort: &self.sort,
            filter: &self.filter,
            page: first(self.top),
        }
    }
}

#[derive(Args)]
struct Metric {
    /// cpu, memory, disk, second-disk, third-disk, fourth-disk, network, gpu, or a name from the CSV files
    #[arg(long, default_value = "cpu", value_parser = metric)]
    metric: usize,
}

#[derive(Args)]
struct Moment {
    #[command(flatten)]
    metric: Metric,
    #[command(flatten)]
    at: At,
    #[command(flatten)]
    source: Source,
}

#[derive(Args)]
struct At {
    /// The moment in universal time, such as 2026-01-31T08:30:00Z. Otherwise the peak, or what an incident is about
    #[arg(long, value_parser = format::from_utc)]
    at: Option<SystemTime>,
    /// How many programs to compare
    #[arg(long, default_value_t = 5)]
    top: usize,
}

#[derive(Args)]
struct Capture {
    /// cpu, memory, committed, paging, disk, second-disk, disk-response, second-disk-response, network, gpu,
    /// any-program, not-responding, disk-space, any-disk-space, a temperature such as cpu-temperature, cpu-limited,
    /// gpu-hot, or program-cpu, program-memory, program-network and the same with service-. Without a file, only
    /// noticed: program-exit, service-stop, disk-space, any-disk-space. For addresses that the app records: probe-slow,
    /// probe-timeout. Those of a disk also begin with second-, third- or fourth-
    #[arg(long)]
    metric: String,
    /// In percent, or in ms for response times, Mbit/s for network, reads a second for paging and MiB for the memory of
    /// a program or service. Their processor use counts in percent of one logical processor
    #[arg(long)]
    limit: Option<f64>,
    /// How many seconds the reading must stay there. For an address, how many answers in a row, one every 5 seconds
    #[arg(long, default_value_t = 10)]
    hold: u32,
    /// The program, the Windows service or the address that the metric is about. An address can also be its number
    #[arg(long, default_value = "")]
    program: String,
    /// How long to wait, such as 10m or 1d. An incident that is not complete then is still finished. After Ctrl+C it is
    /// saved as it is
    #[arg(long, default_value = "1h", value_parser = duration)]
    duration: Duration,
    /// Stop after this many incidents
    #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..=100))]
    most: u32,
    /// Another folder than that of the app
    #[arg(long)]
    folder: Option<PathBuf>,
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum Symptom {
    Slow,
    Freeze,
    Crash,
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum Kind {
    /// All resources, one row for each sample
    Resources,
    /// The busiest programs of each sample
    Programs,
    /// Processes that run now
    Processes,
    /// Services or jobs now
    Services,
    /// Connections now, with their addresses
    Connections,
    /// What each program used, received and sent, by whole hours, saved by the app
    Usage,
    /// One-minute averages
    Trends,
}

fn metric(text: &str) -> Result<usize, String> {
    measures::find(text)
}

/// Such as `90s`, `10m`, `1h` or `7d`.
fn duration(text: &str) -> Result<Duration, String> {
    let wrong = || format!("Use a time up to {KEPT_DAYS}d, such as 90s, 10m, 1h or 7d.");
    let text = text.trim();
    let (number, unit) = text
        .split_at_checked(text.len().saturating_sub(1))
        .ok_or_else(wrong)?;
    let unit: u64 = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3_600,
        "d" => 86_400,
        _ => return Err(wrong()),
    };
    let number: u64 = number.parse().map_err(|_| wrong())?;
    let seconds = number.checked_mul(unit).ok_or_else(wrong)?;
    let most = u64::from(KEPT_DAYS) * 86_400;
    if (1..=most).contains(&seconds) {
        Ok(Duration::from_secs(seconds))
    } else {
        Err(wrong())
    }
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "error".into()))
        .with_writer(io::stderr)
        .init();
    let cli = Cli::parse();
    let printed = run(&cli).and_then(|text| match io::stdout().write_all(text.as_bytes()) {
        // Whoever read the output, such as `head`, has enough.
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        written => written.map_err(|error| error.to_string()),
    });
    match printed {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// What a command found, and how to write it as text.
type Answer = (Result<Value, String>, fn(&Value) -> String);

fn run(cli: &Cli) -> Result<String, String> {
    let now = SystemTime::now();
    let monitor = Command::Watch(watch::Watch::default());
    let answer: Answer = match cli.command.as_ref().unwrap_or(&monitor) {
        Command::Watch(_) if cli.json => {
            return Err("The monitor has no JSON. Use `resourcemon status --json`.".into());
        }
        Command::Watch(chosen) => return watch::run(chosen),
        Command::Status(chosen) => return status(chosen, cli.json),
        Command::Kept(kept) => return run_kept(kept, cli.json, now),
        Command::Update { install } => (newer(*install), text::update),
        Command::Cpu => (section("cpu"), text::cpu),
        Command::Memory => (section("memory"), text::memory),
        Command::Gpu => (section("gpus"), text::gpus),
        Command::Disk => (section("disks"), text::disks),
        Command::Network => (section("networks"), text::networks),
        Command::Processes(chosen) => {
            (live().map(|live| processes(&live, chosen)), text::processes)
        }
        Command::Connections {
            filter,
            top,
            endpoints,
        } => (connected(filter, *top, *endpoints), text::connections),
        Command::Services {
            sort,
            filter,
            state,
            top,
            without_workers,
        } => {
            let asked = report::Services {
                sort,
                filter,
                state: state.as_deref(),
                workers: !without_workers,
            };
            (services(&asked, *top), text::services)
        }
        Command::Usage { seconds, chosen } => (usage(*seconds, chosen), text::usage),
        Command::Traffic {
            seconds,
            sort,
            filter,
            top,
        } => {
            let asked = UsageAsked {
                sort,
                filter,
                page: first(*top),
            };
            (traffic(*seconds, &asked), text::traffic)
        }
        Command::Background { change } => (background(*change), text::background),
        Command::Mcp { change } => (mcp(*change), text::mcp),
        Command::UsageHistory {
            hours,
            days,
            ending,
            chosen,
            source,
        } => (
            past_usage(*hours, *days, *ending, chosen, source),
            text::usage,
        ),
        Command::Startup {
            filter,
            windows_tasks,
        } => (startup(filter, *windows_tasks), text::startup),
        Command::Hardware => (found_hardware(), |answer| {
            hardware::as_text(&hardware::sections(answer))
        }),
        Command::Crashes { days, filter } => (
            events(*days).map(|events| report::crashes(&events, filter, first(0))),
            text::crashes,
        ),
        Command::Reliability { days } => (
            events(*days).map(|events| report::reliability(&events, first(0))),
            text::reliability,
        ),
        Command::NetworkReliability { duration } => (
            network_reliability(minutes(*duration, now)),
            text::network_reliability,
        ),
        Command::MemoryGrowth => (memory_growth(), text::memory_growth),
        Command::Port { port } => (port_owner(*port), text::port),
    };
    shown(answer, cli.json)
}

fn run_kept(kept: &Kept, as_json: bool, now: SystemTime) -> Result<String, String> {
    let answer: Answer = match kept {
        Kept::History {
            metric,
            duration,
            source,
        } => (history(metric.metric, *duration, source), text::history),
        Kept::Moment(chosen) => (moment(chosen), text::moment),
        Kept::Trends {
            metric,
            duration,
            source,
        } => (trends(metric.metric, *duration, source), text::trends),
        Kept::Incidents { folder } => (incidents(folder.as_deref()), text::incidents),
        Kept::Incident { file, metric, at } => (incident(file, *metric, at), text::incident),
        Kept::Import { file } => (import(file), |value| {
            format!("Saved {}\n", value["file"].as_str().unwrap_or(""))
        }),
        Kept::Compare {
            first,
            second,
            metric,
        } => (compare(first, second, *metric), text::compare),
        Kept::Sample { seconds, pid } => (sample(*seconds, *pid), text::sample),
        Kept::Diagnose {
            symptom: Symptom::Slow,
            app,
            at,
            file,
        } => (
            slowness(app, *at, file.as_deref(), now).map(report::now),
            text::diagnosis,
        ),
        Kept::Diagnose {
            symptom,
            app,
            at,
            file,
        } => {
            if file.is_some() {
                return Err("An incident has no logs. Use --file without a symptom.".into());
            }
            let freezes = *symptom == Symptom::Freeze;
            (failures(freezes, app, *at, now), text::failures)
        }
        Kept::Record {
            file,
            seconds,
            metric,
        } => (
            record(file.as_deref(), *seconds, metric.metric),
            text::recorded,
        ),
        Kept::Capture(chosen) => (capture(chosen), text::captured),
        Kept::Rules => (
            Saved::open().map(|saved| report::now(report::rules(&saved.settings))),
            text::rules,
        ),
        Kept::Recorder => (
            Saved::open().and_then(|saved| report::recorder(&saved, now)),
            text::recorder,
        ),
        Kept::Export {
            kind,
            duration,
            output,
            force,
            source,
        } => (export(*kind, *duration, output, *force, source), |value| {
            format!("Saved {}.\n", value["file"].as_str().unwrap_or(""))
        }),
    };
    shown(answer, as_json)
}

fn shown((value, text): Answer, as_json: bool) -> Result<String, String> {
    let value = value?;
    Ok(if as_json { json(&value) } else { text(&value) })
}

fn json(value: &Value) -> String {
    format!("{value:#}\n")
}

fn newer(install: bool) -> Result<Value, String> {
    let newer = update::check()?;
    if let (true, Some(version)) = (install, newer) {
        update::install(version, false)?;
    }
    Ok(report::now(serde_json::json!({
        "version": update::Version::current().to_string(),
        "newer_version": newer.map(|version| version.to_string()),
        "page": update::PAGE,
        "installing": install && newer.is_some(),
    })))
}

fn connected(filter: &str, top: usize, endpoints: bool) -> Result<Value, String> {
    let connections = connections()?;
    let page = first(top);
    Ok(report::connections(
        &connections,
        &running()?,
        filter,
        page,
        endpoints,
    ))
}

fn port_owner(port: u16) -> Result<Value, String> {
    Ok(report::port(&connections()?, &running()?, port))
}

fn all_services() -> Result<Vec<Service>, String> {
    resourcemon_collectors::services().ok_or(report::NO_SERVICES.into())
}

fn services(asked: &report::Services, top: usize) -> Result<Value, String> {
    let services = all_services()?;
    let live = live()?;
    let page = first(top);
    report::services(live.system.time, &services, list(&live), asked, page)
}

fn past_usage(
    hours: Option<u32>,
    days: u32,
    ending: Option<dates::Date>,
    chosen: &Programs,
    source: &Source,
) -> Result<Value, String> {
    let (saved, end) = source.open()?;
    let range = match hours {
        Some(hours) => dates::hours_until(end, hours),
        None => {
            let last = ending.or_else(|| dates::day(end));
            let last = last.unwrap_or_else(dates::today);
            dates::days(dates::days_before(last, days - 1), last)?
        }
    };
    report::saved_usage(&saved, range, &chosen.asked())
}

fn startup(filter: &str, windows_tasks: bool) -> Result<Value, String> {
    let startup = resourcemon_collectors::startup();
    let startup = startup.ok_or(report::NO_STARTUP)?;
    Ok(report::startup(&startup, filter, windows_tasks, first(0)))
}

fn found_hardware() -> Result<Value, String> {
    // One pass is enough here, because the answer has no rates.
    let now = SystemCollector::new()
        .map_err(|error| error.to_string())?
        .collect();
    let found = resourcemon_collectors::hardware();
    Ok(hardware::answer(&found, &now.info, &now.system))
}

fn network_reliability((from, to): (i64, i64)) -> Result<Value, String> {
    let saved = Saved::open()?;
    let answers = saved.reader()?.probes(from, to)?;
    Ok(report::network_reliability(
        &answers,
        &saved.settings,
        (from, to),
    ))
}

fn memory_growth() -> Result<Value, String> {
    let saved = Saved::open()?;
    let growing = saved.reader()?.growing()?;
    Ok(report::memory_growth(
        &growing,
        &running()?,
        &saved.settings,
        usize::MAX,
    ))
}

fn history(measure: usize, duration: Duration, source: &Source) -> Result<Value, String> {
    let (history, devices, _) = detail(duration, source)?;
    let range = (-duration.as_secs_f64(), 0.0);
    let value = report::history(&history, &devices, measure, range, first(0), "");
    Ok(report::now(value))
}

fn moment(chosen: &Moment) -> Result<Value, String> {
    let (history, devices, end) = detail(MAX_DETAIL, &chosen.source)?;
    let at = chosen.at.at.map(|at| seconds_since(at, end));
    let measure = chosen.metric.metric;
    let moment = report::moment(&history, &devices, measure, at, chosen.at.top);
    Ok(report::now(
        moment.ok_or("Nothing was recorded at that time.")?,
    ))
}

fn trends(measure: usize, duration: Duration, source: &Source) -> Result<Value, String> {
    let (saved, end) = source.open()?;
    let (from, to) = minutes(duration, end);
    let trends = saved.reader()?.trends(MEASURES[measure].0, from)?;
    let value = report::trends(measure, &trends, (from, to), to, usize::MAX);
    Ok(report::now(value))
}

/// The folder with incidents: another one that exists, or that of the app.
fn captures_folder(other: Option<&Path>) -> Result<PathBuf, String> {
    match other {
        Some(folder) if !folder.is_dir() => {
            Err(format!("There is no folder {}.", folder.display()))
        }
        Some(folder) => Ok(folder.to_owned()),
        None => Ok(Saved::open()?.captures()),
    }
}

fn incidents(folder: Option<&Path>) -> Result<Value, String> {
    let incidents = captures::list(&captures_folder(folder)?, usize::MAX)?;
    Ok(report::now(report::incidents(&incidents, usize::MAX)))
}

fn import(file: &Path) -> Result<Value, String> {
    let path = captures::import(file, &Saved::open()?.captures())?;
    // Not in the answer, because the folder can name the user.
    tell(format_args!("Saved {}", path.display()));
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    Ok(report::now(serde_json::json!({ "file": name })))
}

fn compare(first: &Path, second: &Path, metric: Option<usize>) -> Result<Value, String> {
    let recordings = [recording(first)?, recording(second)?];
    report::compare_incidents(recordings, metric).map(report::now)
}

fn record(file: Option<&Path>, seconds: u32, measure: usize) -> Result<Value, String> {
    let path = match file {
        Some(file) => recent::new_file(file)?.to_owned(),
        None => recent::new_path(&Saved::open()?.captures())?,
    };
    let (recent, last) = collect(seconds, |_, _| true)?;
    let value = recent::save(
        &recent.history,
        ALL,
        (measure, &devices(&last)),
        &last.info,
        INTERVAL,
        &path,
        resourcemon_collectors::events,
    )?;
    tell(format_args!("Saved {}", path.display()));
    Ok(report::now(value))
}

/// Whole minutes since 1970, up to and with the present one.
fn minutes(duration: Duration, now: SystemTime) -> (i64, i64) {
    let to = milliseconds(now) / 60_000 + 1;
    (to - (duration.as_secs().div_ceil(60)) as i64, to)
}

/// Readings of the last second. Rates need two passes.
fn live() -> Result<Snapshot, String> {
    let mut collector = SystemCollector::new().map_err(|error| error.to_string())?;
    collector.collect();
    thread::sleep(Duration::from_secs(1));
    Ok(collector.collect())
}

/// Adds up what programs use while this waits.
fn usage(seconds: u32, chosen: &Programs) -> Result<Value, String> {
    // A wrong name should not take a minute to notice.
    report::usage_sort(&chosen.sort)?;
    let (recent, live) = collect(seconds, |_, _| true)?;
    report::usage(
        &recent.meter.totals,
        live.processes.as_deref(),
        &chosen.asked(),
    )
}

/// Collects for some seconds, or until `each` returns false. The first pass is left out, because it has no rates.
fn collect(
    seconds: u32,
    mut each: impl FnMut(&mut Recent, &Snapshot) -> bool,
) -> Result<(Recent, Snapshot), String> {
    let mut collector = SystemCollector::new().map_err(|error| error.to_string())?;
    let mut recent = Recent::new(INTERVAL);
    let mut last = collector.collect();
    for _ in 0..seconds {
        thread::sleep(INTERVAL);
        last = collector.collect();
        recent.observe(&last);
        if !each(&mut recent, &last) {
            break;
        }
    }
    Ok((recent, last))
}

fn traffic(seconds: u32, asked: &UsageAsked) -> Result<Value, String> {
    let mut traffic = Traffic::default();
    // A wrong name should not take a minute to notice.
    report::traffic(&traffic, &[], 0.0, asked)?;
    if !cfg!(windows) {
        return Err(resourcemon_collectors::no_traffic().into());
    }
    let (_, last) = collect(seconds, |_, snapshot| {
        let processes = snapshot.processes.as_deref();
        traffic.observe(snapshot.system.elapsed, processes, INTERVAL);
        true
    })?;
    let mut value = report::traffic(&traffic, list(&last), last.system.elapsed, asked)?;
    if !traffic.known() {
        value["traffic_note"] = resourcemon_collectors::no_traffic().into();
    }
    Ok(value)
}

#[cfg(windows)]
fn background(change: Option<Background>) -> Result<Value, String> {
    use resourcemon_collectors::background::{Change, State, ask, read, state};
    let wanted = change.map(|change| match change {
        Background::Install => Change::Install,
        Background::Remove { with_history: true } => Change::RemoveWithHistory,
        Background::Remove { .. } => Change::Remove,
    });
    if let Some(wanted) = wanted {
        tell("Windows asks for the permission of an administrator.");
        ask(wanted).map_err(|error| {
            let error = error.trim_end().trim_end_matches('.');
            format!("The service was not changed: {error}.")
        })?;
    }
    let mut live = read();
    if wanted == Some(Change::Install) {
        // It answers a moment after it starts.
        for _ in 0..10 {
            if live.is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(500));
            live = read();
        }
    }
    let live = live.as_ref();
    Ok(report::now(serde_json::json!({
        "state": state().map(|state| match state {
            State::Missing => "missing",
            State::Stopped => "stopped",
            State::Running => "running",
        }),
        "answers": live.is_some(),
        "version": live.and_then(|live| live.version.clone()),
        "counts_traffic": live.map(|live| live.traffic.is_some()),
        "counts_disk_use": live.map(|live| live.disks.is_some()),
        "reads_processor": live.map(|live| live.processor.is_some()),
        "notes": live.map(|live| live.notes.clone()).unwrap_or_default(),
    })))
}

#[cfg(not(windows))]
fn background(_: Option<Background>) -> Result<Value, String> {
    Err("ResourceMon has a background service only on Windows.".into())
}

fn agent(name: &str) -> Result<Agent, String> {
    let found = Agent::ALL
        .into_iter()
        .find(|agent| agent_id(*agent) == name);
    found.ok_or_else(|| "it is claude-code, codex, lm-studio or jan".into())
}

fn agent_id(agent: Agent) -> &'static str {
    match agent {
        Agent::ClaudeCode => "claude-code",
        Agent::Codex => "codex",
        Agent::LmStudio => "lm-studio",
        Agent::Jan => "jan",
    }
}

fn mcp(change: Option<Mcp>) -> Result<Value, String> {
    let changed: Vec<(Agent, Result<(), String>)> = match change {
        None => Vec::new(),
        Some(Mcp::Add { agent: Some(agent) }) => vec![(agent, agent.add())],
        Some(Mcp::Remove { agent: Some(agent) }) => vec![(agent, agent.remove())],
        Some(Mcp::Add { agent: None }) => {
            let there = Agent::ALL.into_iter();
            let there = there.filter(|agent| agent.look().program.is_some());
            let added: Vec<_> = there.map(|agent| (agent, agent.add())).collect();
            if added.is_empty() {
                return Err("None of Claude Code, Codex, LM Studio and Jan was found.".into());
            }
            added
        }
        Some(Mcp::Remove { agent: None }) => {
            let ours = Agent::ALL.into_iter();
            let ours =
                ours.filter(|agent| matches!(agent.look().entry, Ok(Entry::Ours | Entry::Off)));
            ours.map(|agent| (agent, agent.remove())).collect()
        }
    };
    if changed.iter().any(|(_, done)| done.is_err()) {
        // What worked too, because it stays.
        let lines = changed.iter().map(|(agent, done)| match done {
            Ok(()) => format!("{}: done.", agent.name()),
            Err(problem) => format!("{problem}."),
        });
        return Err(lines.collect::<Vec<_>>().join("\n"));
    }
    let agents = Agent::ALL.map(|agent| {
        let found = agent.look();
        serde_json::json!({
            "agent": agent_id(agent),
            "name": agent.name(),
            "installed": found.program.is_some(),
            "server": match &found.entry {
                Ok(Entry::Missing) => Some("missing"),
                Ok(Entry::Ours) => Some("added"),
                Ok(Entry::Off) => Some("off"),
                Ok(Entry::Other(_)) => Some("another"),
                Err(_) => None,
            },
            "problem": found.entry.err(),
        })
    });
    Ok(report::now(serde_json::json!({ "agents": agents })))
}

fn sample(seconds: u32, pid: Option<u32>) -> Result<Value, String> {
    let mut process: Vec<(f64, ProcessSample)> = Vec::new();
    let (recent, last) = collect(seconds, |_, snapshot| {
        let found = list(snapshot)
            .iter()
            .find(|found| Some(found.key.pid) == pid);
        // The number can go to another process.
        let found = found.filter(|found| {
            process
                .first()
                .is_none_or(|(_, first)| first.key == found.key)
        });
        process.extend(found.map(|found| (snapshot.system.elapsed, found.clone())));
        pid.is_none() || !process.is_empty()
    })?;
    if pid.is_some() && process.is_empty() {
        return Err("There is no process with that number.".into());
    }
    let mut value = report::sample(&recent.history, &devices(&last), ALL, &process, None);
    value["requested_seconds"] = seconds.into();
    Ok(report::now(value))
}

/// Says what happens beside the answer. Nobody may be reading any more, which must not end the program as `eprintln` would.
fn tell(text: impl std::fmt::Display) {
    let _ = writeln!(io::stderr(), "{text}");
}

fn capture(chosen: &Capture) -> Result<Value, String> {
    let settings = Saved::open().map_or_else(|_| Monitoring::default(), |saved| saved.settings);
    let (metric, program, addresses) = (&chosen.metric, &chosen.program, settings.probed());
    let rule = recent::rule(metric, chosen.limit, chosen.hold, program, addresses)?;
    let folder = captures_folder(chosen.folder.as_deref())?;
    let watch = Watch::new(
        folder.clone(),
        &settings,
        rule,
        chosen.duration,
        chosen.most,
        Sources {
            services: resourcemon_collectors::services,
            events: resourcemon_collectors::events,
            ask: resourcemon_collectors::probe,
        },
    )?;
    let stopped = stopped().map_err(|error| error.to_string())?;
    let mut watch = Some(watch);
    let (mut told, mut noticed) = (0, 0);
    // The status tells only the last few captures.
    let mut problem = None;
    tell(format_args!(
        "Watching. Incidents go to {}. Ctrl+C stops and saves what there is.",
        folder.display()
    ));
    let (recent, _) = collect(u32::MAX, |recent, _| {
        if let Some(watch) = watch.take() {
            return recent.start_watch(watch).is_ok();
        }
        if stopped.load(Ordering::Relaxed) {
            recent.finish_watch("stopped");
        }
        let status = recent.watch_status();
        let seen = status["noticed"].as_u64().unwrap_or(0);
        if seen > noticed {
            noticed = seen;
            let reason = status["captures"][0]["reason"].as_str();
            tell(text::clean(reason.unwrap_or("Noticed")));
        }
        let mut captures = status["captures"].as_array().into_iter().flatten();
        let failed = captures.find_map(|capture| capture["problem"].as_str());
        problem = problem.take().or(failed.map(str::to_owned));
        let saved = status["saved"].as_u64().unwrap_or(0);
        if saved > told {
            told = saved;
            let file = status["captures"][0]["file"].as_str();
            tell(format_args!("Saved {}", file.unwrap_or("an incident")));
        }
        recent.is_watching()
    })?;
    let status = recent.watch_status();
    let mut captures = status["captures"].as_array().into_iter().flatten();
    // Those that are saved were told already.
    let last = captures.find_map(|capture| capture["problem"].as_str());
    match problem.as_deref().or(last) {
        Some(problem) => Err(format!("An incident was not saved: {problem}")),
        None => Ok(report::now(status)),
    }
}

/// Becomes true when someone stops this program. The second time ends it at once, with the usual code for that.
fn stopped() -> io::Result<Arc<AtomicBool>> {
    let stopped = Arc::new(AtomicBool::new(false));
    for signal in TERM_SIGNALS {
        flag::register_conditional_shutdown(*signal, 130, stopped.clone())?;
        flag::register(*signal, stopped.clone())?;
    }
    Ok(stopped)
}

/// The devices that the app shows, or its defaults when its settings cannot be read.
fn devices(live: &Snapshot) -> Devices {
    let settings = Saved::open().map_or_else(
        |error| {
            tell(error);
            Monitoring::default()
        },
        |saved| saved.settings,
    );
    Devices::new(&settings, &live.system)
}

fn section(part: &str) -> Result<Value, String> {
    let live = live()?;
    let snapshot = report::snapshot(&live.info, &live.system, &devices(&live));
    Ok(report::section(snapshot, part))
}

fn processes(live: &Snapshot, chosen: &Processes) -> Value {
    let mut query = ProcessQuery {
        filter: chosen.filter.clone(),
        ..Default::default()
    };
    query.set_sort(chosen.sort);
    let mut value = report::processes(live.system.time, list(live), &query, first(chosen.top));
    report::explain_traffic(&mut value, list(live), resourcemon_collectors::no_traffic);
    value
}

/// The first rows of a list, or all for zero.
fn first(top: usize) -> Page {
    Page {
        offset: 0,
        limit: if top == 0 { usize::MAX } else { top },
        top: 0,
    }
}

fn events(days: u32) -> Result<Events, String> {
    events_between(days * DAY, Duration::ZERO)
}

/// Both are how long ago.
fn events_between(since: Duration, until: Duration) -> Result<Events, String> {
    resourcemon_collectors::events(since, until).ok_or(report::ONLY_WINDOWS.into())
}

fn slowness(
    app: &str,
    at: Option<SystemTime>,
    file: Option<&Path>,
    now: SystemTime,
) -> Result<Value, String> {
    if !app.trim().is_empty() {
        return Err(
            "--app is only for freeze and crash. For a slow app use processes --filter.".into(),
        );
    }
    match (at, file) {
        (Some(at), _) => {
            let (since, until) = diagnosis::window(Some(at), now)?;
            let events = resourcemon_collectors::events(since, until);
            diagnosis::past_with_events(&Saved::open()?, at, now, events.as_ref())
        }
        (None, Some(file)) => diagnosis::incident(recording(file)?),
        (None, None) => {
            let (recent, last) = collect(diagnosis::LOOK, |_, _| true)?;
            let saved = Saved::open().ok();
            diagnosis::present(&recent.history, &devices(&last), &last, saved.as_ref())
        }
    }
}

fn failures(
    freezes: bool,
    app: &str,
    at: Option<SystemTime>,
    now: SystemTime,
) -> Result<Value, String> {
    let (since, until) = diagnosis::window(at, now)?;
    let events = events_between(since, until)?;
    let resources = |moment| match moment {
        // A freeze that goes on is not in the logs yet.
        _ if freezes && at.is_none() && app.trim().is_empty() => slowness(app, None, None, now),
        Some(moment) => diagnosis::past(&Saved::open()?, moment, now),
        None => Err("There is no moment to look at.".into()),
    };
    Ok(diagnosis::failures(freezes, app, at, &events, resources))
}

fn connections() -> Result<Connections, String> {
    resourcemon_collectors::connections().ok_or(report::NO_CONNECTIONS.into())
}

/// The processes of now, without their rates.
fn running() -> Result<Vec<ProcessSample>, String> {
    let mut collector = SystemCollector::new().map_err(|error| error.to_string())?;
    Ok(collector.collect().processes.unwrap_or_default())
}

fn status(chosen: &Processes, as_json: bool) -> Result<String, String> {
    let live = live()?;
    let devices = devices(&live);
    let processes = processes(&live, chosen);
    if as_json {
        let mut value = report::snapshot(&live.info, &live.system, &devices);
        for key in ["running", "matching", "processes"] {
            value[key] = processes[key].clone();
        }
        if let Some(note) = processes.get("traffic_note") {
            value["traffic_note"] = note.clone();
        }
        return Ok(json(&value));
    }
    let machine = text::machine(&live.info, &live.system, &devices);
    Ok(format!("{machine}\n{}", text::processes(&processes)))
}

/// The readings of some time until the end of a history, and that end.
fn detail(duration: Duration, source: &Source) -> Result<(History, Devices, SystemTime), String> {
    if duration > MAX_DETAIL {
        return Err("Detailed history covers at most one hour. Use trends for more.".into());
    }
    let (saved, end) = source.open()?;
    let since = end.checked_sub(duration).unwrap_or(SystemTime::UNIX_EPOCH);
    let (history, devices) = saved.detail(since, end)?;
    if history.is_empty() {
        return Err("The app saved no detailed history in this time.".into());
    }
    Ok((history, devices, end))
}

fn recording(file: &Path) -> Result<Recording, String> {
    captures::open(file)
        .map_err(|error| format!("{} could not be opened: {error}.", file.display()))
}

fn incident(file: &Path, metric: Option<usize>, chosen: &At) -> Result<Value, String> {
    let recording = recording(file)?;
    let (header, history, devices) = captures::review(recording);
    let (measure, moment) = report::subject(&header, metric);
    let at = match (chosen.at, history.latest()) {
        (Some(at), Some(last)) => {
            let time = last.time.ok_or("This incident has no times.")?;
            Some(last.elapsed + seconds_since(at, time))
        }
        _ => moment,
    };
    let moment = report::moment(&history, &devices, measure, at, chosen.top);
    let mut value = report::incident(&header);
    value["moment"] = moment.ok_or("The incident has no reading then.")?;
    value["windows_events"] = report::incident_events(&header, 100);
    Ok(report::now(value))
}

fn export(
    kind: Kind,
    duration: Duration,
    output: &Path,
    force: bool,
    source: &Source,
) -> Result<Value, String> {
    if output.exists() && !force {
        return Err(format!(
            "{} exists. Add --force to replace it.",
            output.display()
        ));
    }
    let live = [Kind::Processes, Kind::Services, Kind::Connections];
    if source.file.is_some() && live.contains(&kind) {
        return Err("This is read from the computer now, not from a file.".into());
    }
    let text = exported(kind, duration, source)?;
    settings::replace(output, text.as_bytes())
        .map_err(|error| format!("{} could not be written: {error}.", output.display()))?;
    let value = serde_json::json!({ "file": output.display().to_string() });
    Ok(report::now(value))
}

fn exported(kind: Kind, duration: Duration, source: &Source) -> Result<String, String> {
    let range = (-duration.as_secs_f64(), 0.0);
    Ok(match kind {
        Kind::Resources => {
            let (history, devices, _) = detail(duration, source)?;
            csv::resources(&history, &devices, range.0, range.1)
        }
        Kind::Programs => csv::programs(&detail(duration, source)?.0, range.0, range.1),
        Kind::Processes => {
            let live = live()?;
            csv::processes(list(&live), live.system.time)
        }
        Kind::Services => {
            let services = all_services()?;
            let live = live()?;
            csv::services(&services, list(&live), live.system.time)
        }
        Kind::Connections => {
            csv::connections(&connections()?, &running()?, Some(SystemTime::now()))
        }
        Kind::Usage => {
            let hours = duration.as_secs().div_ceil(3_600) as u32;
            let (saved, end) = source.open()?;
            let (from, to) = dates::hours_until(end, hours);
            let totals = saved.reader()?.usage(from, to)?;
            let hour = |hour: i64| Some(time(hour * 3_600_000));
            csv::usage(&totals, hour(from), hour(to))
        }
        Kind::Trends => {
            let (saved, end) = source.open()?;
            let reader = saved.reader()?;
            let from = minutes(duration, end).0;
            let all = MEASURES
                .iter()
                .map(|(key, _, _)| Ok((*key, reader.trends(key, from)?)));
            csv::trends(&all.collect::<Result<Vec<_>, String>>()?)
        }
    })
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn the_arguments_are_consistent() {
        Cli::command().debug_assert();
        let parse = |line: &str| Cli::try_parse_from(line.split(' '));
        assert!(parse("resourcemon history --metric cpu --duration 1h --json").is_ok());
        assert!(parse("resourcemon --json processes --sort gpu-memory --top 0").is_ok());
        assert!(parse("resourcemon history --metric temperature").is_err());
        assert!(parse("resourcemon moment --at yesterday").is_err());
        assert!(parse("resourcemon processes --sort size").is_err());
        assert!(parse("resourcemon capture --metric cpu --limit 90 --duration 1d").is_ok());
        assert!(parse("resourcemon capture --metric cpu --most 0").is_err());
        assert!(
            parse("resourcemon diagnose --at 2026-01-31T08:30:00Z --file a.rmincident").is_err()
        );
        assert!(parse("resourcemon record --seconds 301").is_err());
        assert!(parse("resourcemon").is_ok_and(|cli| cli.command.is_none()));
        assert!(parse("resourcemon watch --tab usage --sort io").is_ok());
    }

    #[test]
    fn durations_have_a_unit_and_a_limit() {
        assert_eq!(duration("90s"), Ok(Duration::from_secs(90)));
        assert_eq!(duration("7d"), Ok(Duration::from_secs(604_800)));
        for wrong in [
            "",
            "5",
            "0m",
            "-1h",
            "8d",
            "1w",
            "é",
            "99999999999999999999d",
        ] {
            assert!(duration(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn minutes_end_with_the_present_one() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(600);
        assert_eq!(minutes(Duration::from_secs(120), now), (9, 11));
    }
}
