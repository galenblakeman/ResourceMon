//! The interactive monitor in the terminal: the resources above, one of five lists below, and keys for everything.

use std::{
    borrow::Cow,
    collections::HashSet,
    fmt::Display,
    fs,
    io::{self, IsTerminal},
    path::{Path, PathBuf},
    sync::{Arc, atomic},
    time::Duration,
};

use clap::{Args, ValueEnum};
use ratatui::{
    Frame, Terminal,
    backend::Backend,
    crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    layout::{Alignment, Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span, Text},
    widgets::{
        Block, Cell, Clear, HighlightSpacing, Paragraph, Row, Sparkline, Table, TableState, Wrap,
    },
};
use resourcemon_collectors::SystemCollector;
use resourcemon_core::{
    Connections, Hardware, Moment, Moments, ProcessQuery, ProcessSample, RUNNING, STOPPED, Sampler,
    SamplerStatus, Service, Snapshot, SortKey, SystemSample, Traffic, UsageMeter, UsageTotals,
    View, any_name, arrange, missing_last,
};
use resourcemon_monitor::{
    Devices, Monitoring, Resource, format, hardware,
    recent::Recent,
    recorder::Recorder,
    report::{self, MAX_FILTER, Page, SERVICE_SORTS, SORTS, USAGE_SORTS, UsageAsked},
    saved::Saved,
    settings,
};

use resourcemon_storage::Storage;
use serde_json::{Value, json};

use crate::{INTERVAL, first, text};

/// What the monitor remembers, beside the settings of the app.
const REMEMBERED: &str = "terminal.json";

/// How far back the arrow keys can go, as in the app.
const HISTORY: Duration = Duration::from_secs(30 * 60);
/// The smallest terminal with charts beside each other.
const WIDE: (u16, u16) = (120, 24);
const SMALLEST: (u16, u16) = (60, 14);
/// More pins than anyone sets, so that a broken file cannot fill the memory.
const MAX_PINS: usize = 200;
/// Programs that had a window, for lists that show only those.
const MAX_APPS: usize = 4_096;
/// How many rows M shows, one after the other. Zero is all.
const TOPS: [usize; 6] = [0, 5, 10, 15, 20, 50];
/// For how many seconds before a past moment usage is added up.
const PERIODS: [u32; 3] = [60, 300, 1_800];
/// Ends the note of a list that would have traffic. The help says what is needed.
const NO_TRAFFIC: &str = ". No traffic counted (press `?`)";
/// For how many seconds traffic is added up, with `None` for since the start.
const TRAFFIC_PERIODS: [Option<f64>; 4] = [Some(60.0), Some(300.0), Some(1_800.0), None];
/// The first is by how many there are, and has no column. The others have the number of their column.
const CONNECTION_SORTS: [&str; 7] = [
    "connections",
    "tcp",
    "udp",
    "receive",
    "send",
    "received",
    "sent",
];

const RESOURCES: [(Resource, &str, Color); 5] = [
    (Resource::Cpu, "CPU", Color::Indexed(208)),
    (Resource::Memory, "Memory", Color::Indexed(75)),
    (Resource::Disk(0), "Disk", Color::Indexed(220)),
    (Resource::Network, "Network", Color::Indexed(170)),
    (Resource::Gpu, "GPU", Color::Indexed(80)),
];
/// Columns that a panel needs.
const PANEL: u16 = 24;
/// Keys, and nothing else that is text.
const ACCENT: Color = Color::Indexed(44);
const ON: Color = Color::Indexed(71);
const SELECTED: Color = Color::Indexed(117);
/// The left of the selected row, which also shows without colors.
const MARKER: &str = "> ";

/// Keys are between backticks, as [`Monitor::keyed`] takes them. Lines fit into 80 columns.
const HELP: &str = "\
`F1` to `F5`, `Tab`  Processes, Services, Connections, Usage, Hardware
`1` to `9`           Sort by the column with that number. Again: the
                     other way round for processes, and by the number
                     of all connections for those
`/`                  Search
`Enter`, `Esc`       In a search: keep the text, or go back to the one
                     before. Later, `Esc` clears it
`Up`, `Down`, `Page Up`, `Page Down`, `Home`, `End`
                     Choose a row
`Enter`              Details of the row, with all columns
`Left`, `Right`      Show columns that do not fit. Processes, in the tree:
                     close or open the branch where that is possible
`Space`              Pause, and go on
`[` and `]`          One reading back or forward
`{` and `}`, or `Alt+Left` and `Alt+Right`
                     One minute back or forward
`G`                  Processes: one row for each program
`T`                  Processes: each below the one that started it
`A`                  Processes, Connections, Usage: only programs
                     with a window
`P`                  Pin the program or service of the row
`N`                  Show only pinned ones
`M`                  How many rows: all, 5, 10, 15, 20 or 50. Pinned
                     ones come on top of that
`S`                  Services: all, running or stopped
`W`                  Services: with or without what they started
`R`                  Usage: start again from zero. Hardware: read again
`U`                  Usage of a past moment: of the minute, 5 or 30
                     minutes before. Connections: what was received
                     and sent in that time, or since the start
`Q`                  Quit

What programs receive and send is only known with the background service
for Windows. The app installs it in its Preferences, and so does the
command: resourcemon background install

The small charts show one reading for each column. Below each is its time
and its scale.

Nothing here changes the computer. Services and connections are kept for
two minutes, usage and the busiest processes for 30. The list, its order,
its pins and what it shows are remembered when you quit, but not searches.";

/// What is not given is as it was the last time.
#[derive(Args, Default)]
pub struct Watch {
    #[arg(long, value_enum)]
    tab: Option<Tab>,
    /// What the first list is sorted by. Processes: cpu, memory, gpu, io, threads, handles, gpu-memory, name or pid.
    /// Services: cpu, memory, io or name. Connections: connections, tcp, udp, or with the background service receive,
    /// send, received or sent. Usage: cpu-time, io, network, gpu-time, processes or last-active
    #[arg(long)]
    sort: Option<String>,
    /// Only rows with this in their name or process ID
    #[arg(long, default_value = "")]
    filter: String,
    /// One row for each program
    #[arg(long, conflicts_with = "tree", num_args = 0..=1, require_equals = true, default_missing_value = "true")]
    grouped: Option<bool>,
    /// Each process below the one that started it
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true")]
    tree: Option<bool>,
    /// Only programs with a window, in processes, connections or usage
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true")]
    apps_only: Option<bool>,
    /// How many rows to show. 0 shows all
    #[arg(long, value_parser = clap::value_parser!(u16).range(..=1_000))]
    top: Option<u16>,
    /// Do not remember what is changed this time
    #[arg(long)]
    no_save: bool,
    /// Forget pins and everything else that was remembered
    #[arg(long)]
    reset: bool,
    /// Without colors, as with the variable NO_COLOR
    #[arg(long)]
    no_color: bool,
    /// Also save history, trends and usage, as the app does while it is open. Its preferences choose which of them
    #[arg(long)]
    record: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
enum Tab {
    #[default]
    Processes,
    Services,
    Connections,
    Usage,
    Hardware,
}

impl Tab {
    const ALL: [(Self, &str); 5] = [
        (Self::Processes, "Processes"),
        (
            Self::Services,
            if cfg!(target_os = "macos") {
                "Jobs"
            } else {
                "Services"
            },
        ),
        (Self::Connections, "Connections"),
        (Self::Usage, "Usage"),
        (Self::Hardware, "Hardware"),
    ];
}

/// A row, and what stays the same about it while its readings change.
struct Entry {
    id: String,
    /// The program or service, for pins.
    program: Option<Arc<str>>,
    cells: Vec<String>,
}

/// What the present tab lists.
#[derive(Default)]
struct List {
    head: Vec<String>,
    /// Columns that begin at the left.
    left: usize,
    /// The column that it is sorted by.
    sorted: Option<usize>,
    rows: Vec<Entry>,
    note: String,
}

/// Where lists come from that are only read while someone looks.
#[derive(Clone, Copy)]
struct Sources {
    services: fn() -> Option<Vec<Service>>,
    connections: fn() -> Option<Connections>,
    hardware: fn() -> Hardware,
}

/// What stands still.
struct Paused {
    at: f64,
    meter: UsageMeter,
}

/// What the lists are made from, now or at a past moment.
struct Lists<'a> {
    services: Option<&'a [Service]>,
    connections: Option<&'a Connections>,
    processes: Cow<'a, [ProcessSample]>,
}

struct Monitor {
    settings: Monitoring,
    sources: Sources,
    color: bool,
    recent: Recent,
    /// The newest one, or the newest one before the pause.
    latest: Option<Snapshot>,
    /// The newest one during a pause.
    waiting: Option<Snapshot>,
    services: Option<Vec<Service>>,
    connections: Option<Connections>,
    moments: Moments,
    hardware: Vec<hardware::Section>,
    /// What each program received and sent.
    traffic: Traffic,
    paused: Option<Paused>,
    tab: Tab,
    query: ProcessQuery,
    /// The searches of the other tabs.
    filters: [String; 5],
    /// How many rows each tab shows. Zero is all.
    tops: [usize; 5],
    /// Tabs that show only what is pinned.
    pinned_only: [bool; 5],
    /// Tabs that show only programs with a window.
    apps_only: [bool; 5],
    /// Programs that had a window, as the lists name them. Empty where that is not known.
    windowed: HashSet<String>,
    pinned_services: HashSet<Arc<str>>,
    /// A place in [`PERIODS`].
    period: usize,
    /// A place in [`TRAFFIC_PERIODS`].
    traffic_period: usize,
    service_sort: usize,
    /// A place in [`CONNECTION_SORTS`].
    connection_sort: usize,
    usage_sort: usize,
    state: Option<&'static str>,
    workers: bool,
    list: List,
    selected: Option<String>,
    table: TableState,
    /// Columns after the name that are left out at the left.
    skipped: usize,
    /// The search before the one that is typed now.
    editing: Option<String>,
    /// A page over everything, with the first line that it shows.
    page: Option<(String, Text<'static>, u16)>,
    /// Rows that fit, from the last drawing.
    height: usize,
    /// Saves history, if that was asked for.
    recorder: Option<Recorder>,
}

/// Runs until someone quits.
pub fn run(chosen: &Watch) -> Result<String, String> {
    if !io::stdout().is_terminal() || !io::stdin().is_terminal() {
        return Err(
            "The monitor needs a terminal. For scripts use `resourcemon status` or another command; \
             `resourcemon help` lists them."
                .into(),
        );
    }
    let recorder = chosen.record.then(|| record(&Saved::open()?)).transpose()?;
    let (mut monitor, file) = open(chosen, Saved::open().ok())?;
    monitor.recorder = recorder;
    let before = monitor.choices();
    let ended = show(&mut monitor);
    monitor.stop_recording();
    let file = file.filter(|_| !chosen.no_save);
    let kept = file.map_or(Ok(()), |file| remember(&file, &before, &monitor.choices()));
    if let Err(error) = kept {
        eprintln!("What the monitor shows could not be remembered: {error}.");
    }
    ended.map(|()| String::new())
}

/// Measures, and has the terminal until someone quits.
fn show(monitor: &mut Monitor) -> Result<(), String> {
    let create = || SystemCollector::new().expect("this operating system is not supported");
    let sampler = Sampler::start(INTERVAL, create, || {}).map_err(|error| error.to_string())?;
    // This also gives the terminal back after a panic.
    let stopped = crate::stopped().map_err(|error| error.to_string())?;
    let mut terminal = ratatui::try_init().map_err(|error| error.to_string())?;
    let ended = monitor.run(&mut terminal, &sampler, || next_event(&stopped));
    ratatui::restore();
    ended
}

/// Waits a moment for a key or something else that happens to the terminal.
fn next_event(stopped: &atomic::AtomicBool) -> io::Result<Option<Event>> {
    // So that the terminal and the recording are left in order.
    if stopped.load(atomic::Ordering::Relaxed) {
        return Err(io::Error::other("The monitor was stopped."));
    }
    let ready = event::poll(Duration::from_millis(100))?;
    ready.then(event::read).transpose()
}

/// What saves history beside the app's own. Fails if it could not save anything.
fn record(saved: &Saved) -> Result<Recorder, String> {
    let settings = &saved.settings;
    let any = settings.keep_history || settings.keep_trends || settings.keep_usage;
    if !any && !settings.keep_spikes && !settings.keep_minutes {
        return Err(
            "Nothing is recorded, because the preferences of the app turn it all off.".into(),
        );
    }
    let storage = Storage::open(&saved.folder, saved.beside.clone(), || {});
    storage.keep(settings.kept());
    // It answers once the database is open, or not at all without one.
    if storage.growing().recv().is_err() {
        let problem = storage.notice();
        return Err(problem.unwrap_or("History could not be saved.".into()));
    }
    Ok(Recorder::new(storage))
}

/// The monitor as it was the last time, and the file that remembers it.
fn open(chosen: &Watch, saved: Option<Saved>) -> Result<(Monitor, Option<PathBuf>), String> {
    let file = saved.as_ref().map(|saved| saved.folder.join(REMEMBERED));
    if let Some(file) = file.as_deref().filter(|file| chosen.reset && file.exists()) {
        fs::remove_file(file).map_err(|error| format!("Nothing was forgotten: {error}."))?;
    }
    let remembered = file.as_deref().map(read).unwrap_or_default();
    let settings = saved.map(|saved| saved.settings).unwrap_or_default();
    let sources = Sources {
        services: resourcemon_collectors::services,
        connections: resourcemon_collectors::connections,
        hardware: resourcemon_collectors::hardware,
    };
    Ok((Monitor::new(chosen, &remembered, settings, sources)?, file))
}

/// Something else in the file than expected is as good as nothing.
fn read(file: &Path) -> Value {
    let text = fs::read_to_string(file).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or_default()
}

/// Saves only what was changed with a key, so that an option given once does not stay.
fn remember(file: &Path, before: &Value, after: &Value) -> io::Result<()> {
    let (Some(before), Some(after)) = (before.as_object(), after.as_object()) else {
        return Ok(());
    };
    // Another monitor may have saved something since.
    let mut all = read(file).as_object().cloned().unwrap_or_default();
    let changed = after
        .iter()
        .filter(|(key, value)| before.get(*key) != Some(*value));
    let changed: Vec<_> = changed
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    if changed.is_empty() {
        return Ok(());
    }
    all.extend(changed);
    settings::replace(file, Value::Object(all).to_string().as_bytes())
}

impl Monitor {
    fn new(
        chosen: &Watch,
        remembered: &Value,
        settings: Monitoring,
        sources: Sources,
    ) -> Result<Self, String> {
        let text = |key: &str| remembered[key].as_str().unwrap_or_default();
        let is = |key: &str| remembered[key].as_bool();
        let pins = |key: &str| -> HashSet<Arc<str>> {
            let names = remembered[key].as_array().into_iter().flatten();
            let names = names.filter_map(Value::as_str);
            names.take(MAX_PINS).map(Arc::from).collect()
        };
        let place = |names: &[&str], key: &str| {
            let found = names.iter().position(|name| *name == text(key));
            found.unwrap_or(0)
        };
        let view = match (chosen.grouped, chosen.tree, text("view")) {
            (Some(true), ..) => View::Grouped,
            (_, Some(true), _) => View::Tree,
            (None, _, "grouped") => View::Grouped,
            (_, None, "tree") => View::Tree,
            _ => View::Individual,
        };
        let sort = report::sort_key(text("sort")).unwrap_or(SortKey::Cpu);
        let tab = Tab::from_str(text("tab"), true).unwrap_or_default();
        let mut recent = Recent::new(INTERVAL);
        recent.history.set_span(HISTORY);
        let mut monitor = Self {
            settings,
            sources,
            color: !chosen.no_color && std::env::var_os("NO_COLOR").is_none_or(|no| no.is_empty()),
            recent,
            latest: None,
            waiting: None,
            services: None,
            connections: None,
            moments: Moments::default(),
            hardware: Vec::new(),
            traffic: Traffic::default(),
            paused: None,
            tab: chosen.tab.unwrap_or(tab),
            query: ProcessQuery {
                view,
                sort,
                descending: is("descending").unwrap_or(true),
                pinned: pins("pinned_programs"),
                ..Default::default()
            },
            filters: Default::default(),
            tops: std::array::from_fn(|tab| {
                let top = remembered["rows"][tab].as_u64().unwrap_or(0);
                top.min(1_000) as usize
            }),
            pinned_only: std::array::from_fn(|tab| remembered["pinned_only"][tab] == true),
            apps_only: std::array::from_fn(|tab| remembered["apps_only"][tab] == true),
            windowed: HashSet::new(),
            pinned_services: pins("pinned_services"),
            period: 0,
            // As in the app.
            traffic_period: 1,
            service_sort: place(&SERVICE_SORTS, "service_sort"),
            connection_sort: place(&CONNECTION_SORTS, "connection_sort"),
            usage_sort: place(&USAGE_SORTS, "usage_sort"),
            state: [RUNNING, STOPPED]
                .into_iter()
                .find(|state| *state == text("service_state")),
            workers: is("service_workers").unwrap_or(true),
            list: List::default(),
            selected: None,
            table: TableState::default(),
            skipped: 0,
            editing: None,
            page: None,
            height: 1,
            recorder: None,
        };
        *monitor.filter() = chosen.filter.chars().take(MAX_FILTER).collect();
        if let Some(only) = chosen.apps_only {
            if matches!(monitor.tab, Tab::Services | Tab::Hardware) {
                return Err("This list has no windows to choose by.".into());
            }
            monitor.apps_only[monitor.tab as usize] = only;
        }
        if let Some(top) = chosen.top {
            monitor.tops[monitor.tab as usize] = top.into();
        }
        if let Some(sort) = &chosen.sort {
            let place = |names: &[&str]| {
                let found = names.iter().position(|name| name == sort);
                found.ok_or_else(|| {
                    format!(
                        "This list cannot be sorted by that. Use {}.",
                        names.join(", ")
                    )
                })
            };
            match monitor.tab {
                Tab::Processes => {
                    let key = report::sort_key(sort)?;
                    monitor.query.set_sort(key);
                }
                Tab::Services => monitor.service_sort = place(&SERVICE_SORTS)?,
                Tab::Usage => monitor.usage_sort = place(&USAGE_SORTS)?,
                Tab::Connections => monitor.connection_sort = place(&CONNECTION_SORTS)?,
                Tab::Hardware => return Err("Hardware has only one order.".into()),
            }
        }
        Ok(monitor)
    }

    /// What is remembered. Of programs and services only the names of those that are pinned.
    fn choices(&self) -> Value {
        let pins = |names: &HashSet<Arc<str>>| {
            let mut names: Vec<_> = names.iter().map(|name| name.to_string()).collect();
            names.sort();
            names
        };
        let tab = self.tab.to_possible_value();
        let sort = SORTS.iter().find(|(_, key)| *key == self.query.sort);
        json!({
            "tab": tab.map(|tab| tab.get_name().to_owned()),
            "view": match self.query.view {
                View::Individual => "individual",
                View::Grouped => "grouped",
                View::Tree => "tree",
            },
            "sort": sort.map(|(name, _)| name),
            "descending": self.query.descending,
            "apps_only": self.apps_only,
            "service_sort": SERVICE_SORTS[self.service_sort],
            "service_state": self.state,
            "service_workers": self.workers,
            "connection_sort": CONNECTION_SORTS[self.connection_sort],
            "usage_sort": USAGE_SORTS[self.usage_sort],
            "rows": self.tops,
            "pinned_only": self.pinned_only,
            "pinned_programs": pins(&self.query.pinned),
            "pinned_services": pins(&self.pinned_services),
        })
    }

    /// Draws and follows keys until someone quits. `next` waits a moment for an event of the terminal.
    fn run<B: Backend<Error: Display>>(
        &mut self,
        terminal: &mut Terminal<B>,
        sampler: &Sampler,
        mut next: impl FnMut() -> io::Result<Option<Event>>,
    ) -> Result<(), String> {
        let mut changed = true;
        loop {
            if changed {
                let drawn = terminal.draw(|frame| self.draw(frame));
                drawn.map_err(|error| error.to_string())?;
            }
            changed = false;
            match next().map_err(|error| error.to_string())? {
                // Windows also tells when a key comes up again.
                Some(Event::Key(key)) if key.kind != KeyEventKind::Release => {
                    if !self.key(key) {
                        return Ok(());
                    }
                    changed = true;
                }
                Some(Event::Resize(..)) => changed = true,
                _ => {}
            }
            let mut waiting = Vec::new();
            let status = sampler.drain(|snapshot| waiting.push(snapshot));
            for snapshot in waiting {
                self.observe(snapshot);
                changed = true;
            }
            if status != SamplerStatus::Running {
                return Err("Collecting readings stopped unexpectedly.".into());
            }
        }
    }

    fn observe(&mut self, snapshot: Snapshot) {
        self.recent.observe(&snapshot);
        let processes = snapshot.processes.as_deref();
        self.traffic
            .observe(snapshot.system.elapsed, processes, INTERVAL);
        for process in processes.unwrap_or_default() {
            if process.windowed == Some(true) && self.windowed.len() < MAX_APPS {
                self.windowed.insert(text::clean(&process.name));
            }
        }
        self.save(&snapshot, false);
        if self.paused.is_none() {
            // Not during a pause, so that what is looked at stays.
            if self.moments.due(snapshot.system.elapsed) {
                let system = &snapshot.system;
                let processes = snapshot.processes.as_deref().unwrap_or_default();
                let mut moment = Moment::new(system.elapsed, system.time, processes);
                moment.services = (self.sources.services)().map(Into::into);
                moment.connections = (self.sources.connections)();
                self.moments.push(moment);
            }
            self.latest = Some(snapshot);
            self.read();
            self.refresh();
        } else {
            self.waiting = Some(snapshot);
        }
    }

    /// Saves what the preferences of the app choose. `now` also saves what would wait for the end of its minute.
    fn save(&mut self, snapshot: &Snapshot, now: bool) {
        let Some(recorder) = &mut self.recorder else {
            return;
        };
        let (settings, info) = (&self.settings, &snapshot.info);
        if !now {
            if settings.keep_trends {
                let devices = Devices::new(settings, &snapshot.system);
                recorder.observe(&snapshot.system, &devices, INTERVAL);
            }
            if settings.keep_usage {
                let processes = snapshot.processes.as_deref();
                recorder.count(&snapshot.system, processes, info, INTERVAL);
            }
            if settings.keep_minutes {
                recorder.rank(&snapshot.system, INTERVAL);
            }
            if settings.keep_spikes {
                let devices = Devices::new(settings, &snapshot.system);
                let processes = snapshot.processes.as_deref();
                recorder.watch(&self.recent.history, processes, info, &devices, INTERVAL);
            }
        } else {
            recorder.finish_spikes(&self.recent.history);
        }
        if settings.keep_history {
            recorder.save(&self.recent.history, info, INTERVAL, now);
        }
    }

    /// Saves the rest, and tells what went wrong.
    fn stop_recording(&mut self) {
        // The newest one waits during a pause.
        if let Some(last) = self.waiting.take().or(self.latest.take()) {
            self.save(&last, true);
        }
        if let Some(recorder) = self.recorder.take() {
            if let Some(problem) = recorder.storage.problem() {
                eprintln!("{problem}");
            }
            recorder.close();
        }
    }

    /// Reads what only the present tab shows. The first time, services take about a tenth of a second.
    fn read(&mut self) {
        match self.tab {
            Tab::Services => self.services = (self.sources.services)(),
            Tab::Connections => self.connections = (self.sources.connections)(),
            Tab::Hardware if self.hardware.is_empty() => self.read_hardware(),
            _ => {}
        }
    }

    /// shortcut: the lists stand still for the second that this takes. Read it on a thread if that ever matters.
    fn read_hardware(&mut self) {
        if let Some(latest) = &self.latest {
            let found = (self.sources.hardware)();
            let answer = hardware::answer(&found, &latest.info, &latest.system);
            self.hardware = hardware::sections(&answer);
        }
    }

    /// What was kept of the shown moment.
    fn lists(&self) -> Result<Lists<'_>, String> {
        if !self.is_past() {
            let latest = self.latest.as_ref();
            let processes = latest.and_then(|latest| latest.processes.as_deref());
            return Ok(Lists {
                services: self.services.as_deref(),
                connections: self.connections.as_ref(),
                processes: processes.unwrap_or_default().into(),
            });
        }
        let moment = self
            .shown()
            .and_then(|sample| self.moments.nearest(sample.elapsed));
        let moment = moment
            .ok_or("This list was not kept for that moment. It is kept for about two minutes.")?;
        Ok(Lists {
            services: moment.services.as_deref(),
            connections: moment.connections.as_ref(),
            processes: moment.processes().into(),
        })
    }

    /// Puts pinned rows first and leaves out what is not to be shown. Processes do that themselves.
    fn cut(&self, list: &mut List) {
        let tab = self.tab as usize;
        let pins = match self.tab {
            Tab::Services => &self.pinned_services,
            Tab::Connections => &self.query.pinned,
            Tab::Processes | Tab::Usage | Tab::Hardware => &HashSet::new(),
        };
        let pinned = |row: &Entry| row.program.as_ref().is_some_and(|name| pins.contains(name));
        let all = list.rows.len();
        if self.apps_only[tab] {
            // Where windows are not known, all programs stay, as in the app.
            let app =
                |row: &Entry| self.windowed.is_empty() || self.windowed.contains(&row.cells[0]);
            list.rows.retain(app);
            list.note += ", only apps";
        }
        let (mut rows, mut others): (Vec<_>, Vec<_>) =
            std::mem::take(&mut list.rows).into_iter().partition(pinned);
        for row in &mut rows {
            row.cells[0].insert_str(0, "* ");
        }
        if matches!(self.tab, Tab::Services | Tab::Connections) && self.pinned_only[tab] {
            others.clear();
            list.note += ", only pinned";
        }
        if self.tops[tab] > 0 && self.filters[tab].is_empty() {
            others.truncate(self.tops[tab]);
        }
        rows.append(&mut others);
        if rows.len() < all {
            list.note += &format!(", {} of {all} rows", rows.len());
        }
        list.rows = rows;
    }

    fn filter(&mut self) -> &mut String {
        &mut self.filters[self.tab as usize]
    }

    /// The reading that is shown: the newest, or the chosen one.
    fn shown(&self) -> Option<&SystemSample> {
        match &self.paused {
            Some(paused) => self.recent.history.nearest(paused.at),
            None => self.recent.history.latest(),
        }
    }

    /// Whether the lists of the pause are those of the chosen moment.
    fn is_past(&self) -> bool {
        let newest = self.latest.as_ref().and_then(|latest| latest.system.time);
        self.shown().is_some_and(|sample| sample.time != newest)
    }

    /// Makes the rows again, and finds the selected one among them.
    fn refresh(&mut self) {
        let list = match self.tab {
            Tab::Processes if self.is_past() => self.past(),
            Tab::Processes => Ok(self.processes()),
            Tab::Services => self.services(),
            Tab::Connections => self.connections(),
            Tab::Usage => self.usage(),
            Tab::Hardware => Ok(self.hardware()),
        };
        self.list = list.unwrap_or_else(|note| List {
            note,
            ..Default::default()
        });
        if !matches!(self.tab, Tab::Processes | Tab::Hardware) {
            let mut list = std::mem::take(&mut self.list);
            self.cut(&mut list);
            self.list = list;
        }
        let rows = &self.list.rows;
        let place = |id: &String| rows.iter().position(|row| row.id == *id);
        let Some(selected) = &self.selected else {
            // Until someone chooses a row it is the first one, whichever that is now. Following it would leave the top.
            self.table.select((!rows.is_empty()).then_some(0));
            return;
        };
        // What ended leaves the selection where it was.
        let place = place(selected).or(self.table.selected()).unwrap_or(0);
        self.select(place);
    }

    fn select(&mut self, place: usize) {
        let place = place.min(self.list.rows.len().saturating_sub(1));
        let row = self.list.rows.get(place);
        self.selected = row.map(|row| row.id.clone());
        self.table.select(row.map(|_| place));
    }

    fn processes(&self) -> List {
        let latest = self.latest.as_ref();
        let Some(processes) = latest.and_then(|latest| latest.processes.as_deref()) else {
            return List {
                note: "Processes could not be read.".into(),
                ..Default::default()
            };
        };
        let mut query = self.query.clone();
        query
            .filter
            .clone_from(&self.filters[Tab::Processes as usize]);
        query.pinned_only = self.pinned_only[Tab::Processes as usize];
        query.windowed_only = self.apps_only[Tab::Processes as usize];
        query.top = Some(self.tops[Tab::Processes as usize]).filter(|top| *top > 0);
        let arranged = arrange(processes, &query);
        let grouped = query.view == View::Grouped;
        let rows = arranged.shown.iter().map(|row| {
            let process = &processes[row.members[0]];
            let pinned = if query.pinned.contains(&process.name) {
                "* "
            } else {
                ""
            };
            let branch = match row.open {
                Some(true) => "- ",
                Some(false) => "+ ",
                None if query.view == View::Tree => "  ",
                None => "",
            };
            // Deeper ones would leave no room for the name.
            let indent = "  ".repeat(row.depth.min(8));
            let mut name = format!("{indent}{branch}{pinned}{}", text::clean(&process.name));
            if row.members.len() > 1 {
                name += &format!(" ×{}", row.members.len());
            }
            let mut cells = vec![name];
            if !grouped {
                cells.push(process.key.pid.to_string());
            }
            cells.extend(
                SORTS[..8]
                    .iter()
                    .map(|(_, key)| format::usage_text(*key, key.value(&row.usage))),
            );
            Entry {
                id: if grouped {
                    process.name.to_string()
                } else {
                    format!("{} {}", process.key.pid, process.key.started)
                },
                program: Some(process.name.clone()),
                cells,
            }
        });
        let rows: Vec<Entry> = rows.collect();
        let all = if grouped {
            let names = processes.iter().map(|process| &process.name);
            names.collect::<HashSet<_>>().len()
        } else {
            processes.len()
        };
        let note = format!("{} of {all} processes", rows.len());
        let mut list = self.process_list(rows, grouped, note);
        // Below the pinned ones that run, as in the app.
        let mut shown = arranged.shown.iter();
        let first = shown.position(|row| {
            row.depth == 0 && !query.pinned.contains(&processes[row.members[0]].name)
        });
        let first = first.unwrap_or(list.rows.len());
        let ended = arranged.ended.iter().map(|name| {
            let mut cells = vec![format!("* {}", text::clean(name))];
            cells.resize(list.head.len(), format::MISSING.into());
            // The sorted column is never left out, and the end of a long name is.
            cells[list.sorted.unwrap_or(0).max(1)] = "not running".into();
            Entry {
                id: name.to_string(),
                program: Some(name.clone()),
                cells,
            }
        });
        let ended: Vec<_> = ended.collect();
        list.rows.splice(first..first, ended);
        if query.windowed_only {
            list.note += ", only apps";
        }
        if query.pinned_only {
            list.note += ", only pinned";
        }
        if let Some(top) = query.top.filter(|_| arranged.others.is_some()) {
            list.note += &format!(", top {top}");
        }
        if query.sort == SortKey::Network && !self.traffic.known() {
            list.note += NO_TRAFFIC;
        }
        list
    }

    fn process_list(&self, rows: Vec<Entry>, grouped: bool, note: String) -> List {
        let mut head = vec!["Name".to_owned()];
        if !grouped {
            head.push("PID".into());
        }
        let names = [
            "CPU", "Memory", "GPU", "I/O", "Network", "Threads", "Handles", "GPU mem",
        ];
        let names = names.iter().enumerate();
        head.extend(names.map(|(place, name)| format!("{} {name}", place + 1)));
        head[0] = "9 Name".into();
        let sorted = match self.query.sort {
            SortKey::Name => Some(0),
            SortKey::Pid => (!grouped).then_some(1),
            key => {
                let place = SORTS.iter().position(|(_, known)| *known == key);
                place.map(|place| place + head.len() - 8)
            }
        };
        List {
            left: 1,
            head,
            sorted,
            rows,
            note: if grouped {
                note.replace("processes", "rows, processes together")
            } else {
                note
            },
        }
    }

    /// The busiest programs of a past reading. Others were not kept.
    fn past(&self) -> Result<List, String> {
        let sample = self.shown().ok_or("Nothing was recorded then.")?;
        let filter = self.filters[Tab::Processes as usize].trim().to_lowercase();
        let tab = Tab::Processes as usize;
        let (only_pinned, only_apps) = (self.pinned_only[tab], self.apps_only[tab]);
        let pinned = |app: &resourcemon_core::App| self.query.pinned.contains(&app.name);
        let mut apps: Vec<_> = sample.apps.top.iter().collect();
        apps.retain(|app| {
            any_name(&filter, |part| app.name.to_lowercase().contains(part))
                && (!only_pinned || pinned(app))
                // Where windows are not known, all programs stay, as in the other lists.
                && (!only_apps
                    || self.windowed.is_empty()
                    || self.windowed.contains(&text::clean(&app.name)))
        });
        let (sort, descending) = (self.query.sort, self.query.descending);
        if sort == SortKey::Name {
            apps.sort_by_cached_key(|app| app.name.to_lowercase());
            if descending {
                apps.reverse();
            }
        } else {
            apps.sort_by(|a, b| missing_last(a.value(sort), b.value(sort), descending));
        }
        apps.sort_by_key(|app| !pinned(app));
        if self.tops[tab] > 0 && filter.is_empty() {
            apps.truncate(apps.partition_point(|app| pinned(app)) + self.tops[tab]);
        }
        let rows = apps.into_iter().map(|app| {
            let mut name = text::clean(&app.name);
            if pinned(app) {
                name.insert_str(0, "* ");
            }
            if app.processes > 1 {
                name += &format!(" ×{}", app.processes);
            }
            let values = SORTS[..8]
                .iter()
                .map(|(_, key)| format::usage_text(*key, app.value(*key)));
            Entry {
                id: app.name.to_string(),
                program: Some(app.name.clone()),
                cells: std::iter::once(name).chain(values).collect(),
            }
        });
        let rows = rows.collect();
        let mut list = self.process_list(rows, true, String::new());
        list.note = "The busiest programs then. Others were not kept.".into();
        if only_apps {
            list.note += " Only apps.";
        }
        if only_pinned {
            list.note += " Only pinned.";
        }
        Ok(list)
    }

    fn all() -> Page {
        first(0)
    }

    fn services(&self) -> Result<List, String> {
        let lists = self.lists()?;
        let services = lists.services.ok_or(report::NO_SERVICES)?;
        let asked = report::Services {
            sort: SERVICE_SORTS[self.service_sort],
            filter: &self.filters[Tab::Services as usize],
            state: self.state,
            workers: self.workers,
        };
        let answer = report::services(None, services, &lists.processes, &asked, Self::all())?;
        let rows = text::service_rows(&answer).into_iter().map(|cells| Entry {
            // The name of the first service.
            id: cells[1].clone(),
            program: Some(cells[1].as_str().into()),
            cells,
        });
        let head = [
            "4 Service",
            "Name",
            "State",
            "Start",
            "PID",
            "1 CPU",
            "2 Memory",
            "3 I/O",
        ];
        let state = self
            .state
            .map_or(String::new(), |state| format!(", only {state}"));
        let workers = if self.workers {
            ""
        } else {
            ", without started processes"
        };
        Ok(List {
            head: head.map(String::from).into(),
            left: 4,
            sorted: Some([5, 6, 7, 0][self.service_sort]),
            rows: rows.collect(),
            note: format!(
                "{} services, {} running{state}{workers}",
                answer["services"], answer["running"]
            ),
        })
    }

    fn connections(&self) -> Result<List, String> {
        let lists = self.lists()?;
        let connections = lists
            .connections
            .ok_or("Connections cannot be read on this system yet.")?;
        let filter = &self.filters[Tab::Connections as usize];
        let answer = report::connections(connections, &lists.processes, filter, Self::all(), false);
        let known = self.traffic.known();
        let live = (!self.is_past()).then_some(&*lists.processes);
        let until = self.shown().map_or(0.0, |sample| sample.elapsed);
        let seconds = TRAFFIC_PERIODS[self.traffic_period];
        let programs = answer["programs"].as_array().into_iter().flatten();
        let rows = programs.zip(text::connection_rows(&answer));
        let mut rows: Vec<([Option<f64>; 6], Entry)> = rows
            .map(|(program, mut cells)| {
                let name = program["name"].as_str();
                let flow = name.map_or([None; 4], |name| {
                    self.traffic.of(name, live, until, seconds)
                });
                // The processes can be many, so they come last and give way first.
                let pids = cells.remove(1);
                if known {
                    let bytes = |bytes: Option<f64>| format::bytes(bytes.map(|bytes| bytes as u64));
                    cells.extend(flow[..2].iter().map(|rate| format::rate(*rate)));
                    cells.extend(flow[2..].iter().map(|total| bytes(*total)));
                }
                cells.push(pids);
                let [receive, send, received, sent] = flow;
                let counts = [program["tcp"].as_f64(), program["udp"].as_f64()];
                let values = [counts[0], counts[1], receive, send, received, sent];
                let entry = Entry {
                    id: cells[0].clone(),
                    // Whole, because it is compared with the names of processes.
                    program: name.map(Into::into),
                    cells,
                };
                (values, entry)
            })
            .collect();
        let sorted = Some(self.connection_sort).filter(|sort| *sort > 0 && (known || *sort < 3));
        if let Some(sort) = sorted {
            let value = |values: &[Option<f64>; 6]| values[sort - 1].unwrap_or(-1.0);
            rows.sort_by(|(a, _), (b, _)| value(b).total_cmp(&value(a)));
        }
        let mut head = vec!["Program", "1 TCP", "2 UDP"];
        if known {
            head.extend(["3 Receive/s", "4 Send/s", "5 Received", "6 Sent"]);
        }
        head.push("PID");
        let mut note = format!("{} TCP, {} UDP", answer["tcp"], answer["udp"]);
        if let Some(total) = self.traffic.total(None, until, seconds) {
            let [received, sent] = total.map(|bytes| format::bytes(Some(bytes as u64)));
            let time = seconds.map_or("since the start".into(), |seconds| {
                let covered = self.traffic.covered(until, seconds);
                format!("in {}", format::spent(Some(covered)))
            });
            note += &format!(", ↓{received} ↑{sent} {time}");
        } else if !known {
            note += NO_TRAFFIC;
        }
        Ok(List {
            head: head.into_iter().map(String::from).collect(),
            left: 1,
            sorted,
            rows: rows.into_iter().map(|(_, entry)| entry).collect(),
            note,
        })
    }

    fn usage(&self) -> Result<List, String> {
        let meter = self
            .paused
            .as_ref()
            .map_or(&self.recent.meter, |paused| &paused.meter);
        let asked = UsageAsked {
            sort: USAGE_SORTS[self.usage_sort],
            filter: &self.filters[Tab::Usage as usize],
            page: Self::all(),
        };
        let latest = self.latest.as_ref();
        let mut processes = latest.and_then(|latest| latest.processes.as_deref());
        let mut totals = Cow::Borrowed(&meter.totals);
        let past = self.shown().filter(|_| self.is_past());
        if let Some(sample) = past {
            processes = None;
            let range = (
                sample.elapsed - f64::from(PERIODS[self.period]),
                sample.elapsed,
            );
            let processors = latest.map_or(1, |latest| latest.info.logical_processors);
            let history = &self.recent.history;
            totals = Cow::Owned(UsageTotals::recorded(history, range, processors, INTERVAL));
        }
        let answer = report::usage(&totals, processes, &asked)?;
        let rows = text::usage_rows(&answer).into_iter().map(|cells| Entry {
            id: cells[0].clone(),
            program: None,
            cells,
        });
        let head = [
            "Program",
            "1 CPU time",
            "Share",
            "2 I/O",
            "3 Network",
            "4 GPU time",
            "5 Processes",
            "6 Last active",
        ];
        let seconds = answer["observed_seconds"].as_f64();
        let mut note = if past.is_some() {
            format!(
                "Added up for the {} until then. Only the busiest programs were kept",
                format::spent(seconds)
            )
        } else {
            format!("Added up for {}", format::spent(seconds))
        };
        if asked.sort == "network" && !self.traffic.known() {
            note += NO_TRAFFIC;
        }
        Ok(List {
            head: head.map(String::from).into(),
            left: 1,
            sorted: Some([1, 3, 4, 5, 6, 7][self.usage_sort]),
            rows: rows.collect(),
            note,
        })
    }

    fn hardware(&self) -> List {
        let filter = self.filters[Tab::Hardware as usize].trim().to_lowercase();
        let sections = self.hardware.iter().filter(|section| {
            let text = format!("{} {}", section.title, section.summary);
            text.to_lowercase().contains(&filter)
        });
        let rows = sections.map(|section| Entry {
            id: section.title.into(),
            program: None,
            cells: vec![section.title.into(), text::clean(&section.summary)],
        });
        List {
            head: ["Part", "What it is"].map(String::from).into(),
            left: 2,
            rows: rows.collect(),
            note: "As it is now, without serial numbers".into(),
            ..Default::default()
        }
    }

    /// Handles a key. Returns false to quit.
    fn key(&mut self, key: KeyEvent) -> bool {
        // Windows reports AltGr as both, and many keyboards need it for letters.
        let control = key.modifiers.contains(KeyModifiers::CONTROL)
            && !key.modifiers.contains(KeyModifiers::ALT);
        if control && key.code == KeyCode::Char('c') {
            return false;
        }
        let minute = match key.code {
            KeyCode::Left => Some(-60),
            KeyCode::Right => Some(60),
            _ => None,
        };
        if self.editing.is_some() {
            self.edit(key.code, control);
        } else if self.page.is_some() {
            self.turn(key.code);
        } else if let Some(steps) = minute.filter(|_| key.modifiers.contains(KeyModifiers::ALT)) {
            self.pause(steps);
            self.refresh();
        } else {
            return self.command(key.code);
        }
        true
    }

    fn edit(&mut self, key: KeyCode, control: bool) {
        match key {
            KeyCode::Enter => self.editing = None,
            KeyCode::Esc => *self.filter() = self.editing.take().unwrap_or_default(),
            KeyCode::Backspace => {
                self.filter().pop();
            }
            KeyCode::Char(c) if !control && !c.is_control() => {
                if self.filter().chars().count() < MAX_FILTER {
                    self.filter().push(c);
                }
            }
            _ => return,
        }
        self.refresh();
    }

    fn turn(&mut self, key: KeyCode) {
        let Some((_, text, line)) = &mut self.page else {
            return;
        };
        let last = u16::try_from(text.lines.len().saturating_sub(1)).unwrap_or(u16::MAX);
        *line = match key {
            KeyCode::Up => line.saturating_sub(1),
            KeyCode::Down => line.saturating_add(1),
            KeyCode::PageUp => line.saturating_sub(10),
            KeyCode::PageDown => line.saturating_add(10),
            KeyCode::Home => 0,
            KeyCode::End => last,
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q' | '?') => {
                self.page = None;
                return;
            }
            _ => return,
        }
        .min(last);
    }

    fn command(&mut self, key: KeyCode) -> bool {
        let place = self.table.selected().unwrap_or(0);
        match key {
            KeyCode::Char('q' | 'Q') => return false,
            KeyCode::F(number @ 1..=5) => self.open(Tab::ALL[usize::from(number) - 1].0),
            KeyCode::Tab => self.open(Tab::ALL[(self.tab as usize + 1) % 5].0),
            KeyCode::BackTab => self.open(Tab::ALL[(self.tab as usize + 4) % 5].0),
            KeyCode::Up => self.select(place.saturating_sub(1)),
            KeyCode::Down => self.select(place + 1),
            KeyCode::PageUp => self.select(place.saturating_sub(self.height)),
            KeyCode::PageDown => self.select(place + self.height),
            KeyCode::Home => self.select(0),
            KeyCode::End => self.select(usize::MAX),
            KeyCode::Enter => self.details(),
            KeyCode::Left if self.skipped > 0 => self.skipped -= 1,
            KeyCode::Left => _ = self.branch(false),
            // Drawing takes back what is too much.
            KeyCode::Right if !self.branch(true) => self.skipped += 1,
            KeyCode::Esc if !self.filter().is_empty() => {
                self.filter().clear();
                self.refresh();
            }
            KeyCode::Char(c) => self.letter(c.to_ascii_lowercase()),
            _ => {}
        }
        true
    }

    /// Opens or closes the branch of the selected process. Returns whether that changed something.
    fn branch(&mut self, open: bool) -> bool {
        if self.tab != Tab::Processes || self.query.view != View::Tree || self.is_past() {
            return false;
        }
        let latest = self.latest.as_ref();
        let processes = latest.and_then(|latest| latest.processes.as_deref());
        let processes = processes.unwrap_or_default();
        let id = |process: &ProcessSample| format!("{} {}", process.key.pid, process.key.started);
        let row = self.table.selected().and_then(|at| self.list.rows.get(at));
        let selected = |process: &&ProcessSample| row.is_some_and(|row| row.id == id(process));
        let Some(key) = processes.iter().find(selected).map(|process| process.key) else {
            return false;
        };
        // Those that ended are forgotten here, so that this does not grow.
        let closed = &mut self.query.closed;
        closed.retain(|key| processes.iter().any(|process| process.key == *key));
        let changed = if open {
            closed.remove(&key)
        } else {
            closed.insert(key)
        };
        self.refresh();
        changed
    }

    fn letter(&mut self, c: char) {
        let known = self.common_letter(c)
            || self.row_letter(c)
            || match self.tab {
                Tab::Processes => self.process_letter(c),
                Tab::Services => self.service_letter(c),
                Tab::Connections => self.connection_letter(c),
                Tab::Usage => self.usage_letter(c),
                Tab::Hardware if c == 'r' => {
                    self.read_hardware();
                    true
                }
                Tab::Hardware => false,
            };
        if known {
            self.refresh();
        }
    }

    /// Keys of every list. Returns whether this is one, as those below.
    fn common_letter(&mut self, c: char) -> bool {
        match c {
            '?' => {
                let help: Vec<_> = HELP.lines().map(|line| self.keyed(line)).collect();
                self.page = Some(("Keys".into(), help.into(), 0));
            }
            '/' => self.editing = Some(self.filter().clone()),
            ' ' => {
                if self.paused.take().is_none() {
                    self.pause(0);
                } else {
                    self.recent.history.hold(None);
                    if let Some(newest) = self.waiting.take() {
                        self.latest = Some(newest);
                        self.read();
                    }
                }
            }
            '[' => self.pause(-1),
            ']' => self.pause(1),
            '{' => self.pause(-60),
            '}' => self.pause(60),
            _ => return false,
        }
        true
    }

    /// Pins, apps, and how many rows there are.
    fn row_letter(&mut self, c: char) -> bool {
        let tab = self.tab as usize;
        let can_pin = !matches!(self.tab, Tab::Usage | Tab::Hardware);
        match c {
            'n' if can_pin => self.pinned_only[tab] ^= true,
            'p' if can_pin => self.toggle_pin(),
            'a' if !matches!(self.tab, Tab::Services | Tab::Hardware) => {
                self.apps_only[tab] ^= true
            }
            'm' if self.tab != Tab::Hardware => {
                let top = &mut self.tops[tab];
                let place = TOPS.iter().position(|known| known == top);
                *top = TOPS[place.map_or(0, |place| place + 1) % TOPS.len()];
            }
            _ => return false,
        }
        true
    }

    fn toggle_pin(&mut self) {
        let place = self.table.selected();
        let row = place.and_then(|place| self.list.rows.get(place));
        let pinned = match self.tab {
            Tab::Services => &mut self.pinned_services,
            _ => &mut self.query.pinned,
        };
        if let Some(program) = row.and_then(|row| row.program.clone())
            && !pinned.remove(&program)
            && pinned.len() < MAX_PINS
        {
            pinned.insert(program);
        }
    }

    fn process_letter(&mut self, c: char) -> bool {
        let other = |view, now| if now == view { View::Individual } else { view };
        match c {
            '1'..='9' => self.query.sort_by(SORTS[c as usize - '1' as usize].1),
            'g' => self.query.view = other(View::Grouped, self.query.view),
            't' => self.query.view = other(View::Tree, self.query.view),
            _ => return false,
        }
        true
    }

    fn service_letter(&mut self, c: char) -> bool {
        match c {
            '1'..='4' => self.service_sort = c as usize - '1' as usize,
            's' => {
                self.state = match self.state {
                    None => Some(RUNNING),
                    Some(RUNNING) => Some(STOPPED),
                    Some(_) => None,
                };
            }
            'w' => self.workers ^= true,
            _ => return false,
        }
        true
    }

    fn connection_letter(&mut self, c: char) -> bool {
        match c {
            '1'..='6' => {
                let sort = c as usize - '0' as usize;
                self.connection_sort = if sort == self.connection_sort {
                    0
                } else {
                    sort
                };
                // The first row by number is often the last by traffic, and following it would hide the others.
                self.selected = None;
                self.table = TableState::default();
            }
            'u' => self.traffic_period = (self.traffic_period + 1) % TRAFFIC_PERIODS.len(),
            _ => return false,
        }
        true
    }

    fn usage_letter(&mut self, c: char) -> bool {
        match c {
            '1'..='6' => self.usage_sort = c as usize - '1' as usize,
            'u' => self.period = (self.period + 1) % PERIODS.len(),
            'r' => self.recent.meter = UsageMeter::default(),
            _ => return false,
        }
        true
    }

    fn open(&mut self, tab: Tab) {
        if self.tab != tab {
            self.tab = tab;
            self.skipped = 0;
            self.selected = None;
            self.table = TableState::default();
            // Also at a past moment, because hardware has none, and someone can go on to the present.
            self.read();
            self.refresh();
        }
    }

    /// Stands still at the present reading, or some readings from it.
    fn pause(&mut self, steps: isize) {
        let Some(at) = self.shown().map(|sample| sample.elapsed) else {
            return;
        };
        let at = self
            .recent
            .history
            .step(at, steps)
            .map_or(at, |sample| sample.elapsed);
        // Otherwise a long pause would lose what it shows.
        self.recent.history.hold(Some(at - HISTORY.as_secs_f64()));
        match &mut self.paused {
            Some(paused) => paused.at = at,
            None => {
                let meter = self.recent.meter.clone();
                self.paused = Some(Paused { at, meter });
            }
        }
    }

    fn details(&mut self) {
        let place = self.table.selected();
        let Some(row) = place.and_then(|place| self.list.rows.get(place)) else {
            return;
        };
        let lists = self.lists().unwrap_or(Lists {
            services: None,
            connections: None,
            processes: Cow::default(),
        });
        let processes = &*lists.processes;
        let mut lines: Vec<String> = self
            .list
            .head
            .iter()
            .zip(&row.cells)
            .map(|(head, cell)| format!("{:14}{cell}", without_number(head)))
            .collect();
        match self.tab {
            Tab::Processes if self.is_past() => {}
            Tab::Processes
                if !processes
                    .iter()
                    .any(|process| Some(&process.name) == row.program.as_ref()) => {}
            Tab::Processes if self.query.view == View::Grouped => {
                let same = processes
                    .iter()
                    .filter(|process| Some(&process.name) == row.program.as_ref());
                let pids: Vec<String> = same.map(|process| process.key.pid.to_string()).collect();
                lines.push(format!("{:14}{}", "PIDs", pids.join(", ")));
            }
            Tab::Processes => {
                let (pid, token) = row.id.split_once(' ').unwrap_or_default();
                let pid = pid.parse().unwrap_or(0);
                match report::details(None, processes, pid, Some(token)) {
                    Ok(answer) => lines.extend(text::process_lines(&answer["process"])),
                    Err(error) => lines.push(error),
                }
            }
            Tab::Services => {
                let services = lists.services.unwrap_or_default();
                if let Some(service) = services.iter().find(|one| text::clean(&one.name) == row.id)
                    && let Some(pid) = service.pid
                {
                    let same = services.iter().filter(|one| one.pid == Some(pid));
                    lines.push(String::new());
                    lines.push("Services in this process:".into());
                    lines.extend(same.map(|one| {
                        format!("  {} ({})", text::clean(&one.title), text::clean(&one.name))
                    }));
                }
            }
            Tab::Connections => {
                if let Some(connections) = lists.connections {
                    let answer = report::connections(connections, processes, "", Self::all(), true);
                    lines.push(String::new());
                    lines.extend(text::endpoint_lines(&answer, &row.id));
                }
            }
            Tab::Usage => {}
            Tab::Hardware => {
                let section = self.hardware.iter().find(|one| one.title == row.id);
                lines = section.map_or(Vec::new(), |section| {
                    let lines = section.lines.iter();
                    let lines = lines.map(|(name, line)| format!("{}  {line}", text::clean(name)));
                    std::iter::once(section.summary.clone())
                        .chain(lines)
                        .collect()
                });
            }
        }
        self.page = Some((row.cells[0].clone(), lines.join("\n").into(), 0));
    }

    fn style(&self, color: Color) -> Style {
        if self.color {
            Style::new().fg(color)
        } else {
            Style::new()
        }
    }

    /// Text with its keys, which are between backticks, in brackets and in their color. A mark that something is
    /// on is written in the same way.
    fn keyed(&self, text: &str) -> Line<'static> {
        let parts = text.split('`').enumerate().map(|(place, part)| {
            if place % 2 == 0 {
                Span::raw(part.to_owned())
            } else {
                let color = if part == "√" { ON } else { ACCENT };
                Span::styled(format!("[{part}]"), self.style(color))
            }
        });
        parts.collect::<Vec<_>>().into()
    }

    fn selection(&self) -> Style {
        if self.color {
            Style::new().fg(Color::Indexed(16)).bg(SELECTED)
        } else {
            Style::new().add_modifier(Modifier::REVERSED)
        }
    }

    /// The keys that choose what the list shows, with their state. Those at the end give way first.
    fn filters_line(&self, width: usize) -> Line<'static> {
        let mark = |on: bool| if on { "`√`" } else { "[ ]" };
        let tab = self.tab as usize;
        let top = match self.tops[tab] {
            0 => "all".into(),
            top => top.to_string(),
        };
        let mut parts = vec![format!("`M` Top {top}")];
        if !matches!(self.tab, Tab::Services | Tab::Hardware) {
            parts.push(format!("`A` Apps {}", mark(self.apps_only[tab])));
        }
        match self.tab {
            Tab::Services => {
                parts.push(format!("`S` State {}", self.state.unwrap_or("all")));
                parts.push(format!("`W` Workers {}", mark(self.workers)));
            }
            Tab::Connections if self.traffic.known() => {
                let period = TRAFFIC_PERIODS[self.traffic_period];
                let period =
                    period.map_or("all".into(), |seconds| format!("{} min", seconds / 60.0));
                parts.push(format!("`U` Period {period}"));
            }
            Tab::Usage if self.is_past() => {
                parts.push(format!("`U` Period {} min", PERIODS[self.period] / 60));
            }
            Tab::Processes | Tab::Connections | Tab::Usage => {}
            Tab::Hardware => return Line::default(),
        }
        if self.tab != Tab::Usage {
            parts.push(format!("`N` Pinned {}", mark(self.pinned_only[tab])));
        }
        if self.tab == Tab::Processes {
            let view = self.query.view;
            parts.push(format!("`G` Group {}", mark(view == View::Grouped)));
            parts.push(format!("`T` Tree {}", mark(view == View::Tree)));
        }
        if self.tab != Tab::Usage {
            parts.push("`P` Pin".into());
        }
        self.keyed(&line_of(parts.iter().map(String::as_str), width))
    }

    /// The keys at the bottom. Those at the end give way first.
    fn keys_line(&self, width: usize) -> Line<'static> {
        if self.editing.is_some() {
            return self.keyed("`Enter` Keep the search  `Esc` Go back");
        }
        let hints: &[&str] = match self.tab {
            Tab::Processes => &["`Space` Pause", "`1-9` Sort", "`[` `]` Step"],
            Tab::Services => &["`Space` Pause", "`1-4` Sort", "`[` `]` Step"],
            Tab::Connections if self.traffic.known() => {
                &["`Space` Pause", "`1-6` Sort", "`[` `]` Step"]
            }
            Tab::Connections => &["`Space` Pause", "`1-2` Sort", "`[` `]` Step"],
            Tab::Usage => &["`Space` Pause", "`R` Reset", "`1-6` Sort", "`[` `]` Step"],
            Tab::Hardware => &["`R` Read again"],
        };
        let always = ["`?` Keys", "`Q` Quit", "`/` Search", "`Enter` Details"];
        self.keyed(&line_of(always.iter().chain(hints).copied(), width))
    }

    fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        if area.width < SMALLEST.0 || area.height < SMALLEST.1 {
            let (width, height) = SMALLEST;
            let text = format!("The monitor needs {width} columns and {height} rows. `Q` quits.");
            frame.render_widget(
                Paragraph::new(self.keyed(&text)).wrap(Wrap::default()),
                area,
            );
            return;
        }
        let wide = area.width >= WIDE.0 && area.height >= WIDE.1;
        // The list needs the rows of a small terminal.
        let room = if wide {
            area.width / PANEL
        } else {
            RESOURCES.len() as u16 + area.height.saturating_sub(WIDE.1)
        };
        let shown = self.resources(room.into());
        let searching = self.editing.is_some() || !self.filter().is_empty();
        let rows = [
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(if wide { 7 } else { shown.len() as u16 }),
            Constraint::Length((self.tab != Tab::Hardware).into()),
            Constraint::Length(searching.into()),
            Constraint::Min(3),
            Constraint::Length(1),
            Constraint::Length(1),
        ];
        let [title, tabs, resources, filters, search, list, note, keys] =
            Layout::vertical(rows).areas(area);
        self.draw_title(frame, title);
        self.draw_tabs(frame, tabs);
        if wide {
            self.draw_panels(frame, resources, &shown);
        } else {
            self.draw_lines(frame, resources, &shown);
        }
        frame.render_widget(self.filters_line(area.width.into()), filters);
        if searching {
            let end = if self.editing.is_some() { "_" } else { "" };
            let text = format!("Search: {}{end}", self.filter());
            frame.render_widget(Paragraph::new(text), search);
        }
        let more = match self.draw_list(frame, list) {
            _ if self.list.rows.is_empty() => String::new(),
            0 => String::new(),
            1 => " 1 more column: `Left` `Right`".into(),
            hidden => format!(" {hidden} more columns: `Left` `Right`"),
        };
        let widths = [Constraint::Fill(1), Constraint::Length(more.len() as u16)];
        let [note, more_at] = Layout::horizontal(widths).areas(note);
        frame.render_widget(self.keyed(&self.list.note), note);
        frame.render_widget(self.keyed(&more), more_at);
        frame.render_widget(self.keys_line(area.width.into()), keys);
        self.draw_page(frame, area);
    }

    fn draw_title(&self, frame: &mut Frame, area: Rect) {
        let mut name = concat!("ResourceMon ", env!("CARGO_PKG_VERSION")).to_owned();
        if let Some(recorder) = &self.recorder {
            name += match recorder.storage.problem() {
                Some(_) => ", recording failed",
                None => ", recording",
            };
        }
        let time = self
            .shown()
            .and_then(|sample| sample.time)
            .map(format::time);
        let time = time.unwrap_or_default();
        let (state, color) = match &self.paused {
            Some(paused) => {
                let newest = self
                    .recent
                    .history
                    .latest()
                    .map_or(paused.at, |last| last.elapsed);
                let ago = format::length(newest - paused.at);
                (format!("PAUSED {time}, {ago} ago"), Color::Indexed(178))
            }
            None if self.latest.is_none() => ("Starting".into(), ACCENT),
            None => (format!("LIVE {time}"), ON),
        };
        frame.render_widget(Paragraph::new(name), area);
        let state = Paragraph::new(state).style(self.style(color).add_modifier(Modifier::BOLD));
        frame.render_widget(state.alignment(Alignment::Right), area);
    }

    /// The value, the line below it, and how full its gauge is.
    fn reading(&self, resource: Resource) -> (String, String, Option<f64>) {
        let Some(sample) = self.shown() else {
            return (format::MISSING.into(), String::new(), None);
        };
        let devices = Devices::new(&self.settings, sample);
        let value = devices.value(resource, sample);
        let share = value.map(|value| (value / self.top(&devices, resource)).clamp(0.0, 1.0));
        (
            devices.text(resource, sample),
            devices.detail(resource, sample),
            share,
        )
    }

    /// The volume or adapter that a reading is of.
    fn device(&self, resource: Resource) -> Option<String> {
        let sample = self.shown()?;
        let devices = Devices::new(&self.settings, sample);
        let id = match resource {
            Resource::Disk(_) => &devices.disk(resource, sample)?.id,
            Resource::Network => &devices.network(sample)?.id,
            _ => return None,
        };
        Some(text::clean(id.trim_end_matches('\\')))
    }

    /// The top of a scale for the last minute.
    fn top(&self, devices: &Devices, resource: Resource) -> f64 {
        let now = self.shown().map_or(0.0, |sample| sample.elapsed);
        let samples = self.recent.history.between(now - 60.0, now);
        let values = samples.filter_map(|sample| devices.value(resource, sample));
        devices.unit(resource).axis_top(values.fold(0.0, f64::max))
    }

    /// What the top shows, with as many of the other disks of the app as there is room for.
    fn resources(&self, room: usize) -> Vec<(Resource, &'static str, Color)> {
        let mut resources = RESOURCES.to_vec();
        if let Some(sample) = self.shown() {
            let devices = Devices::new(&self.settings, sample);
            let others = devices
                .shown()
                .filter(|one| matches!(one, Resource::Disk(1..)));
            let others = others.take(room.saturating_sub(RESOURCES.len()));
            let (_, name, color) = RESOURCES[2];
            resources.splice(3..3, others.map(|disk| (disk, name, color)));
        }
        resources
    }

    fn draw_panels(
        &self,
        frame: &mut Frame,
        area: Rect,
        resources: &[(Resource, &'static str, Color)],
    ) {
        let areas = Layout::horizontal(vec![Constraint::Fill(1); resources.len()]).split(area);
        for (&(resource, name, color), &area) in resources.iter().zip(areas.iter()) {
            let style = self.style(color);
            let device = self.device(resource);
            let name = device.map_or(name.into(), |device| format!("{name} ({device})"));
            let block = Block::bordered()
                .title(name)
                .title_bottom(self.scale(resource, area.width.saturating_sub(2)))
                .border_style(style)
                .title_style(style);
            let inner = block.inner(area);
            frame.render_widget(block, area);
            let [value_at, bar, detail_at, chart] = Layout::vertical([
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Min(1),
            ])
            .areas(inner);
            let (value, detail, share) = self.reading(resource);
            let bold = style.add_modifier(Modifier::BOLD);
            frame.render_widget(Paragraph::new(value).style(bold), value_at);
            frame.render_widget(
                Paragraph::new(gauge(share, bar.width.into())).style(style),
                bar,
            );
            frame.render_widget(Paragraph::new(detail), detail_at);
            let values = self.last(resource, chart.width.into());
            frame.render_widget(
                Sparkline::default().data(values).max(1_000).style(style),
                chart,
            );
        }
    }

    /// What the chart covers: a second for each column, and from zero to where.
    fn scale(&self, resource: Resource, columns: u16) -> String {
        let Some(sample) = self.shown() else {
            return String::new();
        };
        let devices = Devices::new(&self.settings, sample);
        let scale = devices.unit(resource).scale(self.top(&devices, resource));
        format!("{columns}s, {scale}")
    }

    /// The last seconds, one for each column, in thousandths of the scale. Missing ones stay missing.
    fn last(&self, resource: Resource, columns: usize) -> Vec<Option<u64>> {
        let Some(sample) = self.shown() else {
            return Vec::new();
        };
        let devices = Devices::new(&self.settings, sample);
        let (now, top) = (sample.elapsed, self.top(&devices, resource));
        let mut values = vec![None; columns];
        for sample in self.recent.history.between(now - columns as f64 + 0.5, now) {
            let back = ((now - sample.elapsed) / INTERVAL.as_secs_f64()).round() as usize;
            if let Some(place) = (columns.saturating_sub(1)).checked_sub(back)
                && let Some(value) = devices.value(resource, sample)
            {
                values[place] = Some((value / top * 1_000.0).clamp(0.0, 1_000.0) as u64);
            }
        }
        values
    }

    fn draw_lines(
        &self,
        frame: &mut Frame,
        area: Rect,
        resources: &[(Resource, &'static str, Color)],
    ) {
        let lines = resources.iter().map(|&(resource, name, color)| {
            let (value, detail, share) = self.reading(resource);
            Line::from(vec![
                Span::styled(format!("{name:8} "), self.style(color)),
                Span::styled(gauge(share, 16), self.style(color)),
                // The name comes last, so that it gives way first.
                Span::raw(format!(" {value:>11}  {detail}")),
                Span::raw(
                    self.device(resource)
                        .map_or(String::new(), |device| format!("  {device}")),
                ),
            ])
        });
        frame.render_widget(Paragraph::new(lines.collect::<Vec<_>>()), area);
    }

    fn draw_tabs(&self, frame: &mut Frame, area: Rect) {
        // Where the names do not fit, the keys still do.
        let names = area.width >= 76;
        let mut line = Line::default();
        for (place, (tab, name)) in Tab::ALL.iter().enumerate() {
            let chosen = *tab == self.tab;
            // Also marked without colors.
            line.push_span(if chosen { ">" } else { " " });
            line.extend(self.keyed(&format!("`F{}`", place + 1)));
            if chosen {
                let style = self.selection().add_modifier(Modifier::BOLD);
                line.push_span(Span::styled(format!(" {name} "), style));
            } else if names {
                line.push_span(format!(" {name} "));
            }
        }
        frame.render_widget(line, area);
    }

    /// Returns how many columns do not fit.
    fn draw_list(&mut self, frame: &mut Frame, area: Rect) -> usize {
        self.height = usize::from(area.height).saturating_sub(1).max(1);
        let searched = !self.filter().trim().is_empty();
        let list = &self.list;
        let (columns, skipped) = fit(list, usize::from(area.width) - MARKER.len(), self.skipped);
        self.skipped = skipped;
        let hidden = list.head.len() - columns.len();
        // Without columns, the note says why there is no list.
        if list.rows.is_empty() && !list.head.is_empty() {
            let text = if searched {
                "Nothing matches the search. `Esc` clears it."
            } else {
                "Nothing to show."
            };
            let below = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]);
            let [_, below] = below.areas(area);
            frame.render_widget(self.keyed(text), below);
        }
        let cell = |place: usize, line: Line<'static>| {
            let align = if place < list.left {
                Alignment::Left
            } else {
                Alignment::Right
            };
            Cell::from(line.alignment(align))
        };
        // Only what is visible becomes text on the screen, so only that is prepared.
        let selected = self.table.selected().unwrap_or(0);
        let offset = self.table.offset();
        let offset = offset
            // A search can leave fewer rows than were above.
            .min(list.rows.len().saturating_sub(self.height))
            .min(selected)
            .max((selected + 1).saturating_sub(self.height));
        *self.table.offset_mut() = offset;
        let visible = offset..offset + self.height;
        let rows = list.rows.iter().enumerate().map(|(place, row)| {
            if visible.contains(&place) {
                Row::new(
                    columns
                        .iter()
                        .map(|(at, _)| cell(*at, row.cells[*at].clone().into())),
                )
            } else {
                Row::default()
            }
        });
        let head = columns.iter().map(|(at, _)| {
            let sorted = list.sorted == Some(*at);
            let mark = if sorted { "▼" } else { "" };
            let mark = if sorted && self.tab == Tab::Processes && !self.query.descending {
                "▲"
            } else {
                mark
            };
            let style = if sorted {
                Style::new().add_modifier(Modifier::BOLD)
            } else {
                Style::new()
            };
            let name = without_number(&list.head[*at]);
            let number = list.head[*at].trim_end_matches(name).to_owned();
            let number = Span::styled(number, self.style(ACCENT));
            cell(*at, vec![number, format!("{name}{mark}").into()].into()).style(style)
        });
        let widths = columns.iter().map(|(at, width)| match at {
            0 => Constraint::Min(*width as u16),
            _ => Constraint::Length(*width as u16),
        });
        let table = Table::new(rows, widths)
            .header(Row::new(head).style(Style::new().add_modifier(Modifier::UNDERLINED)))
            .column_spacing(2)
            .highlight_symbol(MARKER)
            .highlight_spacing(HighlightSpacing::Always)
            .row_highlight_style(self.selection());
        frame.render_stateful_widget(table, area, &mut self.table);
        hidden
    }

    fn draw_page(&self, frame: &mut Frame, area: Rect) {
        let Some((title, text, line)) = &self.page else {
            return;
        };
        let [area] = Layout::horizontal([Constraint::Max(110)]).areas(area);
        let area = area.inner(ratatui::layout::Margin::new(2, 1));
        frame.render_widget(Clear, area);
        let block = Block::bordered()
            .title(title.as_str())
            .title_bottom(self.keyed("`Esc` Close  `Up` `Down` Scroll"))
            .title_style(Color::Reset);
        let page = Paragraph::new(text.clone())
            .wrap(Wrap { trim: false })
            .block(block)
            .scroll((*line, 0));
        frame.render_widget(page, area);
    }
}

/// The columns that fit, with their widths, and how many are left out before them. That is at most `skip`, and no more
/// than it takes to see the last one. The name and the sorted one always stay.
fn fit(list: &List, width: usize, skip: usize) -> (Vec<(usize, usize)>, usize) {
    const NAME: usize = 18;
    let widest = |at: usize| {
        let cells = list
            .rows
            .iter()
            .map(|row| Span::raw(&*row.cells[at]).width());
        // Room for the mark of the order.
        cells
            .max()
            .unwrap_or(0)
            .max(Span::raw(&*list.head[at]).width() + 1)
    };
    let mut columns: Vec<(usize, usize)> =
        (0..list.head.len()).map(|at| (at, widest(at))).collect();
    if let Some(first) = columns.first_mut() {
        first.1 = first.1.min(NAME);
    }
    let moves = |(at, _): &(usize, usize)| *at != 0 && Some(*at) != list.sorted;
    let from = |skip: usize| {
        let mut left = skip;
        let mut shown = columns.clone();
        shown.retain(|column| {
            let skipped = left > 0 && moves(column);
            left -= usize::from(skipped);
            !skipped
        });
        let mut whole = true;
        while shown.iter().map(|(_, width)| width + 2).sum::<usize>() > width + 2 {
            let Some(give) = shown.iter().rposition(moves) else {
                break;
            };
            shown.remove(give);
            whole = false;
        }
        (shown, whole)
    };
    let last = columns.iter().filter(|column| moves(column)).count();
    let skip = skip.min(last.saturating_sub(1));
    let enough = (0..skip).find(|skip| from(*skip).1);
    let skip = enough.unwrap_or(skip);
    (from(skip).0, skip)
}

/// As many of the parts as fit, with nothing cut off.
fn line_of<'a>(parts: impl Iterator<Item = &'a str>, width: usize) -> String {
    let mut line = String::new();
    for part in parts {
        let gap = if line.is_empty() { "" } else { "  " };
        if line.chars().count() + gap.len() + part.chars().count() > width {
            break;
        }
        line += gap;
        line += part;
    }
    line
}

fn gauge(share: Option<f64>, width: usize) -> String {
    let full = share.map_or(0, |share| (share * width as f64).round() as usize);
    let (full, empty) = (full.min(width), width - full.min(width));
    format!("{}{}", "█".repeat(full), "░".repeat(empty))
}

fn without_number(head: &str) -> &str {
    head.trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ')
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use ratatui::backend::TestBackend;
    use resourcemon_core::{
        Apps, Collector, Connection, ProcessKey, ProcessSample, Protocol, SystemInfo, Usage,
    };

    use super::*;

    fn process(pid: u32, name: &str, cpu: f32) -> ProcessSample {
        ProcessSample {
            key: ProcessKey { pid, started: 1 },
            name: name.into(),
            windowed: Some(pid == 1),
            usage: Usage {
                cpu: Some(cpu),
                memory: Some(1 << 20),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn snapshot(second: u32, processes: Vec<ProcessSample>) -> Snapshot {
        let mut system = SystemSample {
            elapsed: second.into(),
            time: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(second.into())),
            apps: Apps::new(&processes),
            ..Default::default()
        };
        system.cpu.total = Some(second as f32);
        Snapshot {
            info: SystemInfo::default().into(),
            system,
            processes: Some(processes),
        }
    }

    fn monitor(chosen: &Watch) -> Monitor {
        let service = |name: &str, pid| Service {
            name: name.into(),
            title: name.to_uppercase(),
            state: if pid == Some(1) { RUNNING } else { STOPPED },
            pid,
            start: None,
            triggered: false,
            stoppable: true,
        };
        // Functions, so that nothing of this machine is read.
        fn services() -> Option<Vec<Service>> {
            None
        }
        let sources = Sources {
            services,
            connections: || None,
            hardware: Hardware::default,
        };
        let nothing = Value::Null;
        let mut monitor = Monitor::new(chosen, &nothing, Monitoring::default(), sources).unwrap();
        monitor.services = Some(vec![service("on", Some(1)), service("off", None)]);
        monitor
    }

    fn press(monitor: &mut Monitor, keys: &str) {
        for c in keys.chars() {
            let code = match c {
                '\n' => KeyCode::Enter,
                '\u{1b}' => KeyCode::Esc,
                '↓' => KeyCode::Down,
                '←' => KeyCode::Left,
                '→' => KeyCode::Right,
                c => KeyCode::Char(c),
            };
            assert!(monitor.key(KeyEvent::from(code)));
        }
    }

    fn screen(monitor: &mut Monitor, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| monitor.draw(frame)).unwrap();
        terminal.backend().to_string()
    }

    #[test]
    fn someone_who_stops_the_program_ends_the_monitor() {
        let ended = next_event(&atomic::AtomicBool::new(true)).unwrap_err();
        assert_eq!(ended.to_string(), "The monitor was stopped.");
    }

    #[test]
    fn the_selection_follows_its_process() {
        let mut monitor = monitor(&Watch::default());
        monitor.observe(snapshot(
            1,
            vec![process(1, "a", 5.0), process(2, "b", 3.0)],
        ));
        press(&mut monitor, "↓");
        assert_eq!(monitor.selected.as_deref(), Some("2 1"));
        monitor.observe(snapshot(
            2,
            vec![process(1, "a", 5.0), process(2, "b", 9.0)],
        ));
        assert_eq!(
            (monitor.table.selected(), monitor.selected.as_deref()),
            (Some(0), Some("2 1"))
        );
        monitor.observe(snapshot(3, vec![process(1, "a", 5.0)]));
        assert_eq!(monitor.selected.as_deref(), Some("1 1"));
        monitor.observe(snapshot(4, Vec::new()));
        assert_eq!(monitor.selected, None);
    }

    #[test]
    fn it_opens_at_the_top_and_a_search_shows_all_that_it_found() {
        let mut monitor = monitor(&Watch::default());
        let many = |busy: u32| {
            let cpu = |pid| if pid == busy { 9.0 } else { 0.0 };
            let name = |pid| format!("p{pid}{}", if pid % 10 == 0 { "ten" } else { "" });
            let all = 1..=100;
            all.map(|pid| process(pid, &name(pid), cpu(pid))).collect()
        };
        monitor.observe(snapshot(1, many(1)));
        monitor.observe(snapshot(2, many(77)));
        assert_eq!(monitor.table.selected(), Some(0));
        assert!(screen(&mut monitor, 80, 24).contains("p77"));
        monitor.select(usize::MAX);
        screen(&mut monitor, 80, 24);
        press(&mut monitor, "/ten");
        let found = screen(&mut monitor, 80, 24);
        assert_eq!(found.matches("0ten").count(), 10, "{found}");
    }

    struct Script(u32);

    impl Collector for Script {
        fn collect(&mut self) -> Snapshot {
            self.0 += 1;
            assert!(self.0 < 4, "the collector of this test fails");
            snapshot(self.0, vec![process(1, "a", 5.0)])
        }
    }

    #[test]
    fn it_runs_until_someone_quits_or_readings_end() {
        let hour = Duration::from_secs(3_600);
        let sampler = Sampler::start(hour, || Script(0), || {}).unwrap();
        let mut one = monitor(&Watch::default());
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        let mut release = KeyEvent::from(KeyCode::Char('q'));
        release.kind = KeyEventKind::Release;
        let press = |c| Event::Key(KeyEvent::from(KeyCode::Char(c)));
        let mut events = vec![
            press('q'),
            Event::Resize(100, 30),
            Event::Key(release),
            press('g'),
        ];
        let ended = one.run(&mut terminal, &sampler, || Ok(events.pop()));
        assert_eq!(ended, Ok(()));
        assert!(events.is_empty(), "the key that came up did not quit");
        assert!(one.query.view == View::Grouped);

        let failed = one.run(&mut terminal, &sampler, || Err(io::Error::other("gone")));
        assert_eq!(failed, Err("gone".into()));
        let short = Duration::from_millis(1);
        let sampler = Sampler::start(short, || Script(0), || {}).unwrap();
        let mut two = monitor(&Watch::default());
        let ended = two.run(&mut terminal, &sampler, || {
            std::thread::sleep(short);
            Ok(None)
        });
        assert!(ended.unwrap_err().contains("stopped unexpectedly"));
        assert_eq!(two.list.rows.len(), 1, "what came before stays");
    }

    #[test]
    fn it_opens_as_it_was_and_can_forget_that() {
        let folder = tempfile::tempdir().unwrap();
        let saved = || Saved::at(&folder.path().join("settings.toml")).ok();
        let file = folder.path().join(REMEMBERED);
        fs::write(&file, r#"{"view": "tree"}"#).unwrap();
        let (one, remembering) = open(&Watch::default(), saved()).unwrap();
        assert!(one.query.view == View::Tree);
        assert_eq!(remembering.as_ref(), Some(&file));
        let reset = Watch {
            reset: true,
            ..Default::default()
        };
        let (one, _) = open(&reset, saved()).unwrap();
        assert!(one.query.view == View::Individual && !file.exists());
        open(&reset, saved()).unwrap();
        assert!(open(&Watch::default(), None).unwrap().1.is_none());
        let wrong = Watch {
            sort: Some("size".into()),
            ..Default::default()
        };
        assert!(open(&wrong, saved()).is_err());
    }

    #[test]
    fn each_list_has_its_own_letters() {
        let mut one = monitor(&Watch::default());
        one.observe(snapshot(1, vec![process(1, "a", 5.0)]));
        press(&mut one, "t");
        assert!(one.query.view == View::Tree);
        press(&mut one, "tuw");
        assert!(one.query.view == View::Individual && one.workers);
        assert_eq!(one.period, 0, "that is a letter of another list");

        one.key(KeyEvent::from(KeyCode::F(2)));
        press(&mut one, "3w");
        assert_eq!((one.service_sort, one.workers), (2, false));
        for state in [Some(RUNNING), Some(STOPPED), None] {
            press(&mut one, "s");
            assert_eq!(one.state, state);
        }

        one.key(KeyEvent::from(KeyCode::F(4)));
        press(&mut one, "2unp");
        assert_eq!((one.usage_sort, one.period), (1, 1));
        assert_eq!(one.pinned_only, [false; 5], "usage has no pins");
        for top in [5, 10, 15, 20, 50, 0] {
            press(&mut one, "m");
            assert_eq!(one.tops[Tab::Usage as usize], top);
        }
        assert!(
            one.recent.meter.totals.seconds > 0.0 || !one.recent.meter.totals.programs.is_empty()
        );
        press(&mut one, "r");
        assert!(one.recent.meter.totals.programs.is_empty());

        one.key(KeyEvent::from(KeyCode::F(5)));
        one.hardware.clear();
        press(&mut one, "mn");
        assert!(one.hardware.is_empty());
        press(&mut one, "r");
        assert!(!one.hardware.is_empty(), "it was read again");
        press(&mut one, "?");
        assert_eq!(one.page.as_ref().unwrap().0, "Keys");
    }

    #[test]
    fn hardware_is_a_list_with_details() {
        let mut monitor = monitor(&Watch::default());
        monitor.key(KeyEvent::from(KeyCode::F(5)));
        assert!(monitor.list.rows.is_empty(), "nothing was read yet");
        monitor.observe(snapshot(1, Vec::new()));
        let text = screen(&mut monitor, 100, 30);
        assert!(text.contains("Motherboard") && text.contains("not available on this system"));
        press(&mut monitor, "\n");
        assert!(monitor.page.is_some());
        press(&mut monitor, "q/mother");
        assert_eq!(monitor.list.rows.len(), 1);
    }

    #[test]
    fn a_list_that_opens_at_a_past_moment_is_read() {
        fn services() -> Option<Vec<Service>> {
            Some(Vec::new())
        }
        let mut monitor = monitor(&Watch::default());
        (monitor.sources.services, monitor.services) = (services, None);
        monitor.observe(snapshot(1, Vec::new()));
        monitor.observe(snapshot(2, Vec::new()));
        press(&mut monitor, "[");
        monitor.key(KeyEvent::from(KeyCode::F(5)));
        assert!(!monitor.list.rows.is_empty(), "hardware is always the same");
        monitor.key(KeyEvent::from(KeyCode::F(2)));
        press(&mut monitor, "]");
        assert!(!monitor.list.note.contains(report::NO_SERVICES));
    }

    #[test]
    fn long_lines_of_a_page_are_wrapped() {
        let mut monitor = monitor(&Watch::default());
        let many = (1_001..=1_040).map(|pid| process(pid, "browser", 1.0));
        monitor.observe(snapshot(1, many.collect()));
        press(&mut monitor, "g\n");
        let text = screen(&mut monitor, 80, 40);
        assert!(text.contains("1001") && text.contains("1040"), "{text}");
    }

    #[test]
    fn a_search_takes_letters_that_are_otherwise_keys() {
        let mut monitor = monitor(&Watch::default());
        monitor.observe(snapshot(
            1,
            vec![process(1, "quick", 5.0), process(2, "b", 3.0)],
        ));
        press(&mut monitor, "/q");
        assert_eq!(monitor.list.rows.len(), 1);
        press(&mut monitor, "\n");
        assert!(
            !monitor.key(KeyEvent::from(KeyCode::Char('q'))),
            "now it quits"
        );
        press(&mut monitor, "/x\u{1b}");
        assert_eq!(monitor.filter(), "q", "the search before");
        press(&mut monitor, "\u{1b}");
        assert_eq!(monitor.list.rows.len(), 2);
        press(&mut monitor, "/");
        let alt_gr = KeyModifiers::CONTROL | KeyModifiers::ALT;
        monitor.key(KeyEvent::new(KeyCode::Char('ł'), alt_gr));
        monitor.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
        assert_eq!(monitor.filter(), "ł");
    }

    #[test]
    fn connections_and_usage_can_be_only_of_apps() {
        let mut monitor = monitor(&Watch {
            tab: Some(Tab::Connections),
            apps_only: Some(true),
            ..Default::default()
        });
        monitor.sources.connections = connections;
        let names = |monitor: &Monitor| -> Vec<String> {
            let rows = monitor.list.rows.iter();
            rows.map(|row| row.cells[0].clone()).collect()
        };
        let hidden = |number| ProcessSample {
            windowed: None,
            ..process(number, &format!("p{number}"), 1.0)
        };
        monitor.observe(snapshot(1, vec![hidden(1), hidden(2)]));
        assert_eq!(names(&monitor).len(), 2, "nobody knows about windows");
        monitor.observe(snapshot(
            2,
            vec![process(1, "p1", 1.0), process(2, "p2", 1.0)],
        ));
        assert_eq!(names(&monitor), ["p1"]);
        assert!(monitor.list.note.contains(", only apps, 1 of 2 rows"));
        monitor.key(KeyEvent::from(KeyCode::F(4)));
        assert_eq!(names(&monitor).len(), 2, "each list has its own choice");
        press(&mut monitor, "a");
        assert_eq!(names(&monitor), ["p1"]);
        monitor.key(KeyEvent::from(KeyCode::F(2)));
        press(&mut monitor, "a");
        assert_eq!(monitor.apps_only, [false, false, true, true, false]);
        let wrong = Watch {
            tab: Some(Tab::Services),
            apps_only: Some(true),
            ..Default::default()
        };
        let sources = monitor.sources;
        assert!(Monitor::new(&wrong, &Value::Null, Monitoring::default(), sources).is_err());
    }

    #[test]
    fn charts_tell_their_device_and_scale() {
        use resourcemon_core::{DiskSample, NetworkSample};
        let mut monitor = monitor(&Watch::default());
        let mut first = snapshot(1, Vec::new());
        first.system.disks = vec![DiskSample {
            id: "C:\\".into(),
            ..Default::default()
        }];
        first.system.networks = vec![NetworkSample {
            id: "Ethernet".into(),
            receive: Some(1_500_000.0),
            ..Default::default()
        }];
        monitor.observe(first);
        let wide = screen(&mut monitor, 125, 30);
        for text in [
            "Disk (C:)",
            "Network (Ethernet)",
            "23s, 0–100%",
            "23s, 0–2 MB/s",
        ] {
            assert!(wide.contains(text), "{text}: {wide}");
        }
        let narrow = screen(&mut monitor, 80, 24);
        assert!(
            narrow.contains("  C:") && narrow.contains("  Ethernet"),
            "{narrow}"
        );
    }

    #[test]
    fn other_disks_come_where_there_is_room() {
        let mut monitor = monitor(&Watch::default());
        monitor.settings.third_disk = "E:\\".into();
        let mut first = snapshot(1, Vec::new());
        first.system.disks = ["C:\\", "D:\\", "E:\\"]
            .map(|id| resourcemon_core::DiskSample {
                id: id.into(),
                ..Default::default()
            })
            .into();
        monitor.observe(first);
        for (width, height, disks) in [
            (120, 24, 1),
            (144, 24, 2),
            (168, 24, 3),
            (80, 24, 1),
            (80, 25, 2),
            (80, 40, 3),
        ] {
            let text = screen(&mut monitor, width, height);
            let found = ["C:", "D:", "E:"].map(|id| text.contains(id));
            let expected = [0, 1, 2].map(|at| at < disks);
            assert_eq!(found, expected, "{width} x {height}: {text}");
            assert!(text.contains("GPU") && text.contains("Network"), "{text}");
        }
    }

    #[test]
    fn it_records_what_the_preferences_choose() {
        let folder = tempfile::tempdir().unwrap();
        let mut saved = Saved::at(&folder.path().join("settings.toml")).unwrap();
        let off = Monitoring {
            keep_trends: false,
            keep_usage: false,
            keep_spikes: false,
            keep_minutes: false,
            ..Monitoring::default()
        };
        let on = std::mem::replace(&mut saved.settings, off);
        assert!(record(&saved).is_err(), "nothing is to be kept");
        saved.settings = on;
        saved.settings.keep_history = true;
        let mut one = monitor(&Watch::default());
        one.settings = saved.settings.clone();
        one.recorder = Some(record(&saved).unwrap());
        let second = record(&saved).err().unwrap();
        assert!(second.contains("another ResourceMon"), "{second}");
        let start = SystemTime::now() - Duration::from_secs(150);
        let at = |second: u32| {
            let mut snapshot = snapshot(second, vec![process(1, "a", 5.0)]);
            snapshot.system.time = Some(start + Duration::from_secs(second.into()));
            snapshot
        };
        for second in 1..=130 {
            one.observe(at(second));
        }
        press(&mut one, " ");
        one.observe(at(131));
        assert!(screen(&mut one, 80, 24).contains(", recording "));
        one.stop_recording();
        let reader = saved.reader().unwrap();
        let samples = reader.restore(start, SystemTime::now()).unwrap().samples;
        assert_eq!(
            samples.len(),
            131,
            "also the one that came during the pause"
        );
        assert!(reader.trends("cpu_percent", 0).unwrap().len() >= 2);
        let used = reader.usage(0, i64::MAX).unwrap();
        assert!(used.programs.contains_key("a"));
        let minutes = reader.minutes(0, i64::MAX).unwrap();
        assert!(minutes.len() >= 2);
        assert_eq!(&*minutes[0].programs[0].name, "a");
    }

    #[test]
    fn a_pause_stands_still_and_goes_back_in_time() {
        let mut monitor = monitor(&Watch::default());
        for second in 1..=5 {
            monitor.observe(snapshot(
                second,
                vec![process(second, &format!("p{second}"), 1.0)],
            ));
        }
        press(&mut monitor, " ");
        monitor.observe(snapshot(6, vec![process(6, "p6", 1.0)]));
        assert_eq!(monitor.list.rows[0].cells[0], "p5");
        press(&mut monitor, "[[");
        assert_eq!(monitor.shown().unwrap().elapsed, 3.0);
        assert_eq!(monitor.list.rows[0].cells[0], "p3");
        assert!(screen(&mut monitor, 100, 30).contains("PAUSED"));
        monitor.key(KeyEvent::from(KeyCode::F(2)));
        assert!(
            monitor.list.note.contains(report::NO_SERVICES),
            "none were kept"
        );
        monitor.key(KeyEvent::from(KeyCode::F(4)));
        let names: Vec<_> = monitor.list.rows.iter().map(|row| &row.cells[0]).collect();
        assert_eq!(names, ["p1", "p2", "p3"], "until then");
        monitor.key(KeyEvent::from(KeyCode::F(1)));
        press(&mut monitor, " ");
        assert_eq!(monitor.list.rows[0].cells[0], "p6");
        for second in 7..=90 {
            monitor.observe(snapshot(second, Vec::new()));
        }
        press(&mut monitor, " ");
        for second in 91..=90 + 2 * HISTORY.as_secs() as u32 {
            monitor.observe(snapshot(second, Vec::new()));
        }
        assert_eq!(monitor.shown().unwrap().elapsed, 90.0, "also a long one");
        let minute = |code| KeyEvent::new(code, KeyModifiers::ALT);
        monitor.key(minute(KeyCode::Left));
        assert_eq!(monitor.shown().unwrap().elapsed, 30.0);
        monitor.key(minute(KeyCode::Right));
        assert_eq!(monitor.shown().unwrap().elapsed, 90.0);
    }

    #[test]
    fn a_past_list_keeps_the_choices_of_the_present_one() {
        let mut monitor = monitor(&Watch::default());
        let processes = [("a", 5.0), ("b", 3.0), ("c", 1.0)];
        let processes = processes.iter().zip(1..);
        let processes = processes.map(|((name, cpu), pid)| process(pid, name, *cpu));
        monitor.observe(snapshot(1, processes.collect()));
        monitor.observe(snapshot(2, Vec::new()));
        let names = |monitor: &Monitor| -> Vec<String> {
            let rows = monitor.list.rows.iter();
            rows.map(|row| row.cells[0].clone()).collect()
        };
        press(&mut monitor, "[");
        assert_eq!(names(&monitor), ["a", "b", "c"]);
        press(&mut monitor, "1");
        assert_eq!(names(&monitor), ["c", "b", "a"]);
        monitor.filters[Tab::Processes as usize] = "a, C".into();
        monitor.refresh();
        assert_eq!(names(&monitor), ["c", "a"]);
        monitor.filters[Tab::Processes as usize].clear();
        monitor.query.pinned.insert("b".into());
        monitor.tops[0] = 1;
        monitor.refresh();
        assert_eq!(names(&monitor), ["* b", "c"]);
        press(&mut monitor, "n");
        assert_eq!(names(&monitor), ["* b"]);
        monitor.windowed.insert("a".into());
        press(&mut monitor, "na");
        assert_eq!(names(&monitor), ["a"]);
    }

    #[test]
    fn processes_can_be_grouped_pinned_and_sorted() {
        let mut monitor = monitor(&Watch::default());
        let processes = vec![
            process(1, "a", 5.0),
            process(2, "b", 3.0),
            process(3, "b", 3.0),
        ];
        monitor.observe(snapshot(1, processes));
        press(&mut monitor, "g");
        assert_eq!(monitor.list.rows[0].cells[0], "b ×2");
        assert!(monitor.list.note.starts_with("2 of 2 rows"));
        press(&mut monitor, "g8");
        assert_eq!(monitor.list.rows[0].cells[0], "a");
        press(&mut monitor, "↓pn");
        assert_eq!(monitor.list.rows.len(), 2, "both that are named b");
        press(&mut monitor, "na");
        assert_eq!(monitor.list.rows.len(), 1);
    }

    #[test]
    fn it_tells_what_it_leaves_out() {
        let mut monitor = monitor(&Watch::default());
        let processes = vec![process(1, "a", 5.0), process(2, "b", 3.0)];
        monitor.observe(snapshot(1, processes));
        let text = screen(&mut monitor, 80, 24);
        assert!(
            text.contains("2 of 2 processes ") && text.contains(" more columns: [Left] [Right]")
        );
        assert!(!screen(&mut monitor, 200, 24).contains(" more column"));
        press(&mut monitor, "pna");
        let text = screen(&mut monitor, 80, 24);
        assert!(
            text.contains("1 of 2 processes, only apps, only pinned"),
            "{text}"
        );
        press(&mut monitor, "↓pna");
        monitor.tops[0] = 1;
        monitor.refresh();
        assert_eq!(monitor.list.note, "1 of 2 processes, top 1");
        press(&mut monitor, "/none");
        let text = screen(&mut monitor, 80, 24);
        assert!(text.contains("Nothing matches the search.") && !text.contains(" more column"));
        press(&mut monitor, "\u{1b}n");
        let text = screen(&mut monitor, 80, 24);
        assert!(
            text.contains("Nothing to show.") && text.contains("only pinned"),
            "{text}"
        );
    }

    #[test]
    fn columns_that_do_not_fit_can_be_scrolled_to() {
        let mut monitor = monitor(&Watch::default());
        monitor.observe(snapshot(1, vec![process(1, "a", 5.0)]));
        let text = screen(&mut monitor, 80, 24);
        assert!(text.contains("PID") && !text.contains("GPU mem"), "{text}");
        press(&mut monitor, &"→".repeat(50));
        let text = screen(&mut monitor, 80, 24);
        assert!(text.contains("GPU mem") && !text.contains("PID"), "{text}");
        assert!(text.contains("9 Name") && text.contains("1 CPU"), "{text}");
        let end = monitor.skipped;
        press(&mut monitor, "←");
        assert!(!screen(&mut monitor, 80, 24).contains("GPU mem"));
        assert_eq!(monitor.skipped, end - 1, "one step back is one column");
        assert!(screen(&mut monitor, 200, 24).contains("PID"));
        assert_eq!(monitor.skipped, 0, "everything fits");
    }

    #[test]
    fn a_pinned_program_stays_when_it_has_ended() {
        let mut monitor = monitor(&Watch::default());
        let [a, b] = [process(1, "a", 5.0), process(2, "b", 3.0)];
        monitor.observe(snapshot(1, vec![a.clone(), b]));
        press(&mut monitor, "↓p");
        for keys in ["", "g", "gt"] {
            press(&mut monitor, keys);
            monitor.observe(snapshot(2, vec![a.clone()]));
            assert_eq!(monitor.list.rows[0].cells[0], "* b");
            assert!(monitor.list.note.starts_with("1 of 1 "));
            let text = screen(&mut monitor, 80, 24);
            assert!(text.contains("not running"), "{text}");
        }
        monitor.select(0);
        press(&mut monitor, "\n");
        let text = screen(&mut monitor, 80, 24);
        assert!(text.contains("not running") && text.contains("[Esc] Close"));
        press(&mut monitor, "\u{1b}p");
        assert_eq!(monitor.list.rows.len(), 1, "it can be unpinned");
    }

    #[test]
    fn past_services_come_back_and_pinned_ones_come_first() {
        let mut monitor = monitor(&Watch {
            tab: Some(Tab::Services),
            ..Default::default()
        });
        fn services() -> Option<Vec<Service>> {
            let names = ["one", "two", "three"].into_iter().zip(1..);
            let services = names.map(|(name, pid)| Service {
                name: name.into(),
                title: name.into(),
                state: RUNNING,
                pid: Some(pid),
                start: None,
                triggered: false,
                stoppable: false,
            });
            Some(services.collect())
        }
        monitor.sources.services = services;
        monitor.observe(snapshot(1, vec![process(1, "old", 5.0)]));
        monitor.observe(snapshot(2, vec![process(1, "new", 50.0)]));
        let first = |monitor: &Monitor| monitor.list.rows[0].cells.clone();
        assert_eq!(first(&monitor)[5], "50.0%");
        press(&mut monitor, " [");
        assert_eq!(first(&monitor)[5], "5.0%");
        press(&mut monitor, " ");
        monitor.select(2);
        let last = monitor.selected.clone().unwrap();
        press(&mut monitor, "p");
        assert_eq!(first(&monitor)[0], format!("* {last}"));
        monitor.tops[Tab::Services as usize] = 1;
        monitor.refresh();
        assert_eq!(monitor.list.rows.len(), 2, "one beside the pinned one");
        press(&mut monitor, "n");
        assert_eq!(monitor.list.rows.len(), 1);
        assert_eq!(monitor.choices()["pinned_services"], json!([last]));
    }

    fn connections() -> Option<Connections> {
        let one = |pid, protocol| Connection {
            protocol,
            local: ([127, 0, 0, 1], 80).into(),
            remote: None,
            state: None,
            pid: Some(pid),
        };
        let list = [(1, Protocol::Tcp), (1, Protocol::Tcp), (2, Protocol::Udp)];
        Some(Connections {
            list: list.map(|(pid, protocol)| one(pid, protocol)).into(),
            ipv4: true,
            ipv6: true,
            own_only: false,
        })
    }

    #[test]
    fn connections_tell_what_was_received_and_sent() {
        let mut monitor = monitor(&Watch {
            tab: Some(Tab::Connections),
            sort: Some("sent".into()),
            ..Default::default()
        });
        monitor.sources.connections = connections;
        let first = |monitor: &Monitor| monitor.list.rows[0].cells.clone();
        monitor.observe(snapshot(
            0,
            vec![process(1, "many", 1.0), process(2, "busy", 1.0)],
        ));
        assert_eq!(monitor.list.head, ["Program", "1 TCP", "2 UDP", "PID"]);
        assert_eq!(first(&monitor), ["many", "2", "0", "1"], "as nobody counts");
        assert!(monitor.list.note.ends_with(NO_TRAFFIC));
        monitor.key(KeyEvent::from(KeyCode::F(1)));
        assert!(!monitor.list.note.contains(NO_TRAFFIC));
        press(&mut monitor, "5");
        assert!(
            monitor.list.note.ends_with(NO_TRAFFIC),
            "it is sorted by that"
        );
        monitor.key(KeyEvent::from(KeyCode::F(3)));
        for second in 1..=400 {
            let mut busy = process(2, "busy", 1.0);
            busy.usage.received = Some(1024.0);
            busy.usage.sent = Some(if second > 390 { 0.0 } else { 2048.0 });
            monitor.observe(snapshot(second, vec![process(1, "many", 1.0), busy]));
        }
        let cells = first(&monitor);
        assert_eq!(cells[..5], ["busy", "0", "1", "1.0 KB/s", "0 B/s"]);
        assert_eq!(monitor.list.sorted, Some(6));
        assert!(
            monitor.list.note.contains("in 4 min 56 s"),
            "{}",
            monitor.list.note
        );
        assert!(screen(&mut monitor, 80, 24).contains("[U] Period 5 min  [N]"));
        press(&mut monitor, "uu");
        assert!(screen(&mut monitor, 80, 24).contains("[U] Period all  [N]"));
        assert_eq!(first(&monitor)[5], "400.0 KiB");
        assert!(monitor.list.note.ends_with("since the start"));
        press(&mut monitor, " [[[[[[[[[[[[[[[");
        assert_eq!(first(&monitor)[4], "2.0 KB/s", "as it was then");
        press(&mut monitor, " 1");
        assert_eq!(first(&monitor)[0], "many");
        press(&mut monitor, "2");
        assert_eq!(first(&monitor)[0], "busy");
        press(&mut monitor, "2");
        assert_eq!(
            (first(&monitor)[0].as_str(), monitor.list.sorted),
            ("many", None)
        );
        press(&mut monitor, "3");
        assert_eq!(monitor.choices()["connection_sort"], "receive");
        assert_eq!(
            monitor.table.selected(),
            Some(0),
            "a new order begins at its top"
        );
    }

    #[test]
    fn the_tree_has_branches_that_close() {
        let mut monitor = monitor(&Watch {
            tree: Some(true),
            ..Default::default()
        });
        let mut child = process(2, "child", 9.0);
        child.parent = Some(1);
        let processes = vec![process(1, "parent", 1.0), child, process(3, "other", 5.0)];
        monitor.observe(snapshot(1, processes));
        let names = |monitor: &Monitor| -> Vec<String> {
            let rows = monitor.list.rows.iter();
            rows.map(|row| row.cells[0].clone()).collect()
        };
        assert_eq!(names(&monitor), ["- parent", "    child", "  other"]);
        press(&mut monitor, "←");
        assert_eq!(names(&monitor), ["+ parent", "  other"]);
        press(&mut monitor, "→");
        assert_eq!(names(&monitor).len(), 3);
        press(&mut monitor, "t");
        assert_eq!(names(&monitor), ["child", "other", "parent"]);
    }

    #[test]
    fn only_what_a_key_changed_is_remembered() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("new").join(REMEMBERED);
        let start = |chosen: &Watch| {
            let sources = monitor(&Watch::default()).sources;
            Monitor::new(chosen, &read(&file), Monitoring::default(), sources).unwrap()
        };
        let once = Watch {
            sort: Some("memory".into()),
            ..Default::default()
        };
        let mut first = start(&once);
        let before = first.choices();
        remember(&file, &before, &first.choices()).unwrap();
        assert!(!file.exists(), "nothing was changed");
        first.observe(snapshot(1, vec![process(1, "secret", 1.0)]));
        press(&mut first, "ta/secret\n");
        assert!(first.key(KeyEvent::from(KeyCode::F(2))));
        press(&mut first, "4sw");
        remember(&file, &before, &first.choices()).unwrap();
        assert!(!fs::read_to_string(&file).unwrap().contains("secret"));
        first.key(KeyEvent::from(KeyCode::F(1)));
        press(&mut first, "pm");
        remember(&file, &before, &first.choices()).unwrap();

        let second = start(&Watch::default());
        assert!(second.tab == Tab::Services && second.query.view == View::Tree);
        assert!(second.apps_only[0] && !second.workers);
        assert!(second.query.pinned.contains("secret"), "a pin stays");
        assert_eq!(second.tops, [5, 0, 0, 0, 0]);
        assert_eq!((second.service_sort, second.state), (3, Some(RUNNING)));
        assert_eq!(second.query.sort, SortKey::Cpu, "that was only an option");
        let other = start(&Watch {
            tab: Some(Tab::Processes),
            tree: Some(false),
            apps_only: Some(false),
            ..Default::default()
        });
        assert!(other.tab == Tab::Processes && other.query.view == View::Individual);
        assert_eq!(other.apps_only, [false; 5]);

        fs::write(&file, r#"{"tab": 5, "sort": "none", "view": []}"#).unwrap();
        assert!(start(&Watch::default()).tab == Tab::Processes);
        fs::write(&file, "broken").unwrap();
        assert!(start(&Watch::default()).query.descending);
    }

    #[test]
    fn only_keys_have_the_color_of_keys() {
        let mut monitor = monitor(&Watch::default());
        monitor.color = true;
        monitor.observe(snapshot(
            1,
            vec![process(1, "a", 5.0), process(2, "b", 3.0)],
        ));
        press(&mut monitor, "↓a");
        press(&mut monitor, "a");
        let draw = |monitor: &mut Monitor, width, height| {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| monitor.draw(frame)).unwrap();
            let buffer = terminal.backend().buffer().clone();
            let rows = buffer.content.chunks(usize::from(width));
            // Each row, and what of it has the color of keys.
            let rows = rows.map(|row| {
                let text: String = row.iter().map(|cell| cell.symbol()).collect();
                let keys = row.iter().filter(|cell| cell.fg == ACCENT);
                let keys: String = keys.map(|cell| cell.symbol()).collect();
                (text, keys, row[0].bg)
            });
            rows.collect::<Vec<_>>()
        };
        let rows = draw(&mut monitor, 80, 24);
        let at = |start: &str| {
            let found = rows.iter().position(|(text, ..)| text.starts_with(start));
            found.unwrap_or_else(|| panic!("no row starts with {start}: {rows:?}"))
        };
        let (tabs, meters, filters) = (at(">[F1] Processes"), at("CPU"), at("[M] Top all"));
        let (head, chosen, keys) = (at("  9 Name"), at("> a"), at("[?] Keys"));
        assert!(tabs < meters && meters < filters && filters < head && head < chosen);
        assert_eq!(rows[tabs].1, "[F1][F2][F3][F4][F5]");
        assert_eq!(rows[filters].1, "[M][A][N][G][T][P]");
        assert!(rows[head].1.starts_with("9 1 2 "), "{}", rows[head].1);
        assert_eq!(rows[keys].1, "[?][Q][/][Enter][Space][1-9]");
        assert_eq!((rows[chosen].1.as_str(), rows[chosen].2), ("", SELECTED));
        assert_eq!(rows[chosen + 1].2, Color::Reset);
        assert_eq!(draw(&mut monitor, 60, 14)[1].1, "[F1][F2][F3][F4][F5]");

        monitor.key(KeyEvent::from(KeyCode::F(3)));
        press(&mut monitor, "a");
        let rows = draw(&mut monitor, 80, 24);
        let filters = |text: &str| rows.iter().any(|(row, ..)| row.starts_with(text));
        assert!(filters(
            "[M] Top all  [A] Apps [√]  [N] Pinned [ ]  [P] Pin"
        ));
        monitor.key(KeyEvent::from(KeyCode::F(1)));

        press(&mut monitor, "g?");
        let rows = draw(&mut monitor, 80, 60);
        let sort = rows.iter().find(|(text, ..)| text.contains("Sort by the"));
        assert_eq!(sort.unwrap().1, "[1][9]");
        let last = rows.iter().any(|(text, ..)| text.contains("not searches."));
        assert!(last, "the widest line fits");

        press(&mut monitor, "q");
        monitor.color = false;
        let rows = draw(&mut monitor, 80, 24);
        assert!(rows.iter().all(|(_, keys, _)| keys.is_empty()));
        assert!(rows.iter().any(|(text, ..)| text.starts_with("> a")));
        assert!(rows.iter().any(|(text, ..)| text.contains("[G] Group [√]")));
    }

    #[test]
    fn every_size_and_tab_can_be_drawn() {
        for (tab, _) in Tab::ALL {
            let mut monitor = monitor(&Watch {
                tab: Some(tab),
                ..Default::default()
            });
            for (width, height) in [(1, 1), (60, 14), (80, 24), (120, 24), (250, 70)] {
                screen(&mut monitor, width, height);
            }
            monitor.latest = Some(snapshot(1, vec![process(1, "a", 5.0)]));
            monitor
                .recent
                .observe(&snapshot(1, vec![process(1, "a", 5.0)]));
            monitor.read();
            monitor.refresh();
            for (width, height) in [(1, 1), (60, 14), (80, 24), (120, 24), (250, 70)] {
                let text = screen(&mut monitor, width, height);
                assert!(
                    width == 1 || text.contains("[?] Keys  [Q] Quit  [/] Search"),
                    "{text}"
                );
            }
            press(&mut monitor, "\n");
            assert_eq!(monitor.page.is_some(), !monitor.list.rows.is_empty());
            screen(&mut monitor, 80, 24);
        }
        let mut monitor = monitor(&Watch::default());
        monitor.observe(snapshot(1, vec![process(1, "a", 5.0)]));
        let text = screen(&mut monitor, 80, 24);
        assert!(
            text.contains("5.0%") && text.contains("GPU") && text.contains("–"),
            "{text}"
        );
    }
}
