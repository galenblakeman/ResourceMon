//! The lists beside the processes: connections and others that are read only while someone looks.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    net::{IpAddr, SocketAddr},
    path::Path,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use eframe::egui::{
    self, Align, Frame, Key, Label, Layout, Rect, RichText, Sense, TextEdit, Ui, UiBuilder, vec2,
};
use egui_extras::{Column, TableBuilder};
use resourcemon_collectors::ServiceAction;
use resourcemon_core::{
    Connections, Endpoints, FAILED, History, Metric, Moment, Moments, OTHERS, ProcessKey,
    ProcessSample, Program, Protocol, RUNNING, STOPPED, Service, ServiceGroup, SortKey, StartMode,
    Startup, StartupApp, SystemInfo, SystemSample, TRAFFIC_SPAN, TRAFFIC_STEP, Traffic, Usage,
    UsageMeter, UsageTotals, Used, any_name, by_program, service_groups,
};
use resourcemon_monitor::{captures, dates, measures};
use resourcemon_storage::{Reader, USAGE_DAYS};
use serde::{Deserialize, Serialize};

use crate::{
    background::Task,
    chart::Titles,
    dialog, format, pictures,
    processes::{NO_LOCATION, Recent, branch, on_selection, open_location, pin, small_chart},
    resources::Resource,
    settings::ListChoices,
    theme,
    widgets::{
        Check, Icons, Ranked, actions_bar, actions_strip, actions_switch, common_actions,
        default_button, dialog_open, drawn_button, filters, focus_asks_for_menu, heading_notes,
        lines_below, menu_key, nothing_matches, pick, pinned_background, pinned_note, row_item,
        row_lines, row_menu, select, sort_heading,
    },
};
use crate::{
    lang::{mark, tr},
    tf,
};

/// macOS has jobs of launchd where Windows has services.
const JOBS: bool = cfg!(target_os = "macos");
/// macOS does not tell what belongs to a process alone.
const SERVICE_MEMORY: &str = if JOBS {
    mark("Memory")
} else {
    mark("Private memory")
};
const ROW: f32 = 36.0;
const NAME: f32 = 190.0;
/// With less room than this beside the filters, the counts get a row of their own.
const COUNTS: f32 = 160.0;
/// The width of the small charts.
const GRAPH: f32 = 90.0;
/// Seconds after which what programs used since the start is what starting cost.
const START_SECONDS: f64 = 120.0;
/// Programs whose windows or files are remembered.
const MAX_PROGRAMS: usize = 4_096;
/// Minutes over which traffic is added up, with 0 for since the start. Longer times than [`LIVE_MINUTES`] were saved.
const TRAFFIC_MINUTES: [(u32, &str); 7] = [
    (1, mark("Last 1 min")),
    (5, mark("Last 5 min")),
    (30, mark("Last 30 min")),
    (0, mark("Since start")),
    (12 * 60, mark("Last 12 hours")),
    (24 * 60, mark("Last 24 hours")),
    (7 * 24 * 60, mark("Last 7 days")),
];
const LIVE_MINUTES: u32 = 30;
/// Usage is saved once a minute.
const SAVED_USAGE_INTERVAL: Duration = Duration::from_secs(60);
/// Parts of the time, and remote addresses, in a copied traffic history.
const COPIED_ROWS: usize = 10;
/// The least time between two readings of what starts with Windows.
const STARTUP_INTERVAL: Duration = Duration::from_secs(30);
/// More would make the dialog slow, and nobody reads them.
const MAX_LISTED: usize = 500;

/// The name of the list of services. LnxMon calls it Jobs too.
pub const SERVICES: &str = if cfg!(windows) {
    mark("Services")
} else {
    mark("Jobs")
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tab {
    Processes,
    Services,
    Connections,
    Usage,
    Startup,
}

impl Tab {
    const ALL: [(Self, &str); 5] = [
        (Self::Processes, mark("Processes")),
        (Self::Services, SERVICES),
        (Self::Connections, mark("Connections")),
        (Self::Usage, mark("Usage")),
        (Self::Startup, mark("Startup apps")),
    ];

    /// What the list is for.
    pub fn help(self) -> &'static str {
        match self {
            Self::Processes => tr(
                "Compare running processes by CPU, memory, GPU and I/O. Search, group or pin processes to track what is busy.",
            ),
            Self::Services if cfg!(target_os = "linux") => tr(
                "Check systemd services and what their processes use. Start, stop or restart them.",
            ),
            Self::Services if JOBS => tr(
                "Compare the jobs of launchd, which runs the background programs of macOS, by status and resource use. Many run only when they are needed.",
            ),
            Self::Services => tr(
                "Check Windows service status and resource use, including hosting and worker processes. Start, stop or restart eligible live services.",
            ),
            Self::Connections => tr(
                "Compare programs by their TCP and UDP connections. Open Properties for addresses and states.",
            ),
            Self::Usage => tr(
                "Compare total CPU time, GPU time and I/O by program, including programs that have ended.",
            ),
            Self::Startup => tr("Show registered startup apps and their status."),
        }
    }

    /// Those that this system can fill, with their names.
    pub fn available() -> impl Iterator<Item = (Self, &'static str)> {
        Self::ALL.into_iter().filter(|(tab, _)| match tab {
            Self::Processes | Self::Usage => true,
            Self::Services | Self::Connections | Self::Startup => {
                cfg!(any(windows, target_os = "linux", target_os = "macos"))
            }
        })
    }
}

/// What was read for a list. `None` inside means that this system does not tell.
enum Found {
    Services(Option<Vec<Service>>),
    Connections(Option<Connections>),
    /// Or why it could not be read.
    Usage(Result<UsageTotals, String>),
    Traffic(Result<SavedTraffic, String>),
    Startup(Option<Startup>),
}

/// One list and what it shows.
struct List {
    page: ListPage,
    found: Option<Found>,
    items: Vec<Item>,
    note: String,
    task: Task<Found>,
    read_at: Option<Instant>,
}

impl List {
    fn new(page: ListPage) -> Self {
        Self {
            page,
            found: None,
            items: Vec::new(),
            note: tr("Reading…").into(),
            task: Task::default(),
            read_at: None,
        }
    }

    /// Forgets what was read, and what is being read, for something else.
    fn start_again(&mut self) {
        self.task = Task::default();
        (self.found, self.read_at) = (None, None);
        (self.items, self.note) = (Vec::new(), tr("Reading…").into());
    }
}

/// Which time the usage is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Period {
    Session,
    Hours(u32),
    Days(u32),
}

impl Period {
    const ALL: [(Self, &str); 6] = [
        (Self::Session, mark("Session")),
        (Self::Hours(12), mark("Last 12 hours")),
        (Self::Hours(24), mark("Last 24 hours")),
        (Self::Days(1), mark("Day")),
        (Self::Days(7), mark("7 days")),
        (Self::Days(30), mark("30 days")),
    ];

    /// Which saved hours, or `None` for what is only in memory.
    fn hours(self, ending: dates::Date) -> Option<Result<(i64, i64), String>> {
        match self {
            Self::Session => None,
            Self::Hours(hours) => Some(Ok(dates::last_hours(hours))),
            Self::Days(days) => Some(dates::days(dates::days_before(ending, days - 1), ending)),
        }
    }
}

/// What the lists need from the application.
pub struct Around<'a> {
    pub processes: &'a [ProcessSample],
    pub recent: &'a Recent,
    pub interval: Duration,
    /// Where usage is saved.
    pub folder: Option<&'a Path>,
}

/// A past moment to show.
#[derive(Clone, Copy)]
pub struct Recorded<'a> {
    pub history: &'a History,
    pub sample: &'a SystemSample,
    /// How long before it usage is added up.
    pub seconds: f64,
}

/// What the lists held when one sample was taken.
struct Past {
    /// The list, the sample and the choices above the list.
    about: (Tab, f64, f64, Option<&'static str>, bool, u32),
    /// `None` if it was not kept.
    found: Option<(Vec<Item>, String)>,
}

/// What was sent and received up to a moment.
struct Flow<'a> {
    traffic: &'a Traffic,
    until: f64,
    /// `None` for since the start.
    seconds: Option<f64>,
    /// Whether processes tell their present rates.
    live: bool,
}

/// What programs used while the computer started, if this program started with it.
#[derive(Default)]
struct StartLoad {
    since: Option<f64>,
    /// The name for each file that ran.
    files: HashMap<Arc<str>, Arc<str>>,
    /// By file, once the time is over.
    used: Option<HashMap<Arc<str>, Used>>,
}

impl StartLoad {
    fn observe(&mut self, elapsed: f64, processes: &[ProcessSample], totals: &UsageTotals) {
        if self.used.is_some() {
            return;
        }
        for process in processes {
            if let Some(program) = &process.program
                && self.files.len() < MAX_PROGRAMS
                && !self.files.contains_key(&program.path)
            {
                self.files
                    .insert(program.path.clone(), process.name.clone());
            }
        }
        if elapsed - *self.since.get_or_insert(elapsed) < START_SECONDS {
            return;
        }
        let files = std::mem::take(&mut self.files);
        let mut names: HashMap<Arc<str>, u32> = HashMap::new();
        for name in files.values() {
            *names.entry(name.clone()).or_default() += 1;
        }
        // Usage goes by name, so it cannot tell two files with the same one apart.
        let single = files.into_iter().filter(|(_, name)| names[name] == 1);
        let used = single.filter_map(|(file, name)| Some((file, *totals.programs.get(&name)?)));
        self.used = Some(used.collect());
    }

    fn of(&self, file: &str) -> Option<&Used> {
        let mut used = self.used.iter().flatten();
        let used = used.find(|(path, _)| path.eq_ignore_ascii_case(file));
        used.map(|(_, used)| used)
    }
}

/// Services and connections as they were read, for the moment that waits for them.
type Lists = (Option<Vec<Service>>, Option<Connections>);

/// The lists beside the processes.
pub struct Activity {
    services: List,
    connections: List,
    #[cfg(test)]
    pub(crate) scripted_connections: Option<Connections>,
    usage: List,
    startup: List,
    /// Only services in this state.
    state: Option<&'static str>,
    /// Whether services count the processes that they started.
    workers: bool,
    /// Whether the tasks of Windows itself are listed.
    windows_tasks: bool,
    /// One of [`STARTUP_STATES`].
    startup_state: usize,
    /// Since the start, or since it was reset.
    pub meter: UsageMeter,
    /// Whether the user is being asked about counting from now on.
    resetting: bool,
    /// What to do with a service, once the user agrees, and the process that runs it.
    asked: Option<(Service, ServiceAction, Option<ProcessKey>)>,
    acting: Task<()>,
    /// The service that is changing, and what to say about it.
    changing: Option<(String, &'static str)>,
    /// Why the last action failed.
    problem: Option<String>,
    /// How many programs keep taking more memory.
    pub growing: usize,
    period: Period,
    /// The last day of a period of days.
    ending: dates::Date,
    pub moments: Moments,
    /// The moment whose lists are still being read.
    waiting: Option<Moment>,
    reading: Task<Lists>,
    past: Option<Past>,
    /// While a past moment can be chosen, those that are kept stay.
    pub hold: bool,
    processors: usize,
    pub traffic: Traffic,
    /// One of [`TRAFFIC_MINUTES`].
    traffic_minutes: u32,
    /// The order of connections with live traffic while saved traffic shows, or the other way round.
    other_sort: Option<usize>,
    /// Of which sample the processes in the list of saved traffic are.
    saved_at: f64,
    no_traffic_hint: bool,
    /// Programs that had a window since the start.
    windowed: HashSet<Arc<str>>,
    /// Those of programs that ran since the start.
    pub titles: Titles,
    start_load: StartLoad,
    /// The time of the last sample.
    elapsed: f64,
    time: Option<SystemTime>,
    /// The last day while it is being typed.
    day: Option<String>,
}

impl Default for Activity {
    fn default() -> Self {
        Self {
            services: List::new(ListPage::new(SERVICE, &SERVICE_COLUMNS, 1).with_pins()),
            connections: List::new(
                ListPage::new(mark("Program"), &CONNECTION_COLUMNS, 4).with_pins(),
            ),
            #[cfg(test)]
            scripted_connections: None,
            usage: List::new(ListPage::new(mark("Program"), &USAGE_COLUMNS, 0)),
            startup: List::new(ListPage::new(mark("Name"), &STARTUP_COLUMNS, 0)),
            state: None,
            workers: true,
            windows_tasks: false,
            startup_state: 0,
            meter: UsageMeter::default(),
            resetting: false,
            asked: None,
            acting: Task::default(),
            changing: None,
            problem: None,
            growing: 0,
            period: Period::Session,
            ending: dates::today(),
            moments: Moments::default(),
            waiting: None,
            reading: Task::default(),
            past: None,
            hold: false,
            processors: 1,
            traffic: Traffic::default(),
            traffic_minutes: 5,
            other_sort: Some(0),
            saved_at: 0.0,
            no_traffic_hint: false,
            windowed: HashSet::new(),
            titles: Titles::new(),
            start_load: StartLoad::default(),
            elapsed: 0.0,
            time: None,
            day: None,
        }
    }
}

impl Activity {
    fn list(&mut self, tab: Tab) -> Option<&mut List> {
        match tab {
            Tab::Processes => None,
            Tab::Services => Some(&mut self.services),
            Tab::Connections => Some(&mut self.connections),
            Tab::Usage => Some(&mut self.usage),
            Tab::Startup => Some(&mut self.startup),
        }
    }

    pub fn can_ask(&mut self, tab: Tab, can_ask: bool) {
        if let Some(list) = self.list(tab) {
            list.page.can_ask = can_ask;
        }
    }

    /// What to search for in a list.
    pub fn set_filter(&mut self, tab: Tab, filter: &str) {
        if let Some(list) = self.list(tab) {
            filter.clone_into(&mut list.page.filter);
        }
    }

    pub fn restore(&mut self, lists: &ListChoices) {
        for (list, sort) in [
            (&mut self.services, lists.service_sort),
            (&mut self.connections, lists.connection_sort),
            (&mut self.usage, lists.usage_sort),
        ] {
            if sort <= list.page.columns.len() {
                list.page.sort = sort.checked_sub(1);
            }
        }
        let mut states = [RUNNING, STOPPED, FAILED].into_iter();
        self.state = states.find(|state| *state == lists.service_state);
        self.workers = lists.service_workers;
        self.startup_state = lists.startup_state.min(STARTUP_STATES.len() - 1);
        self.services.page.pinned_only = lists.services_pinned_only;
        self.connections.page.pinned_only = lists.connections_pinned_only;
        self.connections.page.apps_only = lists.connections_apps_only;
        self.usage.page.apps_only = lists.usage_apps_only;
        let known = TRAFFIC_MINUTES.iter().map(|(minutes, _)| *minutes);
        let mut known = known.filter(|minutes| *minutes == lists.traffic_minutes);
        self.traffic_minutes = known.next().unwrap_or(5);
        self.no_traffic_hint = lists.no_traffic_hint;
    }

    pub fn remember(&self, lists: &mut ListChoices) {
        let sort = |list: &List| list.page.sort.map_or(0, |column| column + 1);
        lists.service_sort = sort(&self.services);
        lists.connection_sort = if self.shows_saved_traffic() {
            self.other_sort.map_or(0, |column| column + 1)
        } else {
            sort(&self.connections)
        };
        lists.usage_sort = sort(&self.usage);
        self.state
            .unwrap_or_default()
            .clone_into(&mut lists.service_state);
        lists.service_workers = self.workers;
        lists.startup_state = self.startup_state;
        lists.services_pinned_only = self.services.page.pinned_only;
        lists.connections_pinned_only = self.connections.page.pinned_only;
        lists.connections_apps_only = self.connections.page.apps_only;
        lists.usage_apps_only = self.usage.page.apps_only;
        lists.traffic_minutes = self.traffic_minutes;
        lists.no_traffic_hint = self.no_traffic_hint;
    }

    /// Whether the bar below a list is only a strip.
    pub fn actions_hidden(&mut self, tab: Tab) -> Option<&mut bool> {
        self.list(tab).map(|list| &mut list.page.actions_hidden)
    }

    /// Selects a program in a list, and brings it into view.
    pub fn look_for(&mut self, tab: Tab, name: &str) {
        if tab == Tab::Connections && self.traffic_minutes > LIVE_MINUTES {
            self.traffic_minutes = 5;
        }
        if let Some(list) = self.list(tab) {
            list.page.pinned_only = false;
            list.page.apps_only = false;
            list.page.wanted = Some(name.to_owned());
            // It may be too new for what was read before.
            list.start_again();
        }
    }

    /// Whether a program was in the last lists of connections and of usage.
    pub fn knows(&self, name: &str, processes: &[ProcessSample]) -> [bool; 2] {
        let last = self
            .moments
            .between(f64::NEG_INFINITY, f64::INFINITY)
            .last();
        let connections = last.and_then(|moment| moment.connections.as_ref());
        let connected = connections.is_some_and(|connections| {
            let mut all = connections.list.iter();
            let pids: HashSet<u32> = processes
                .iter()
                .filter(|process| *process.name == *name)
                .map(|process| process.key.pid)
                .collect();
            all.any(|one| one.pid.is_some_and(|pid| pids.contains(&pid)))
        });
        [connected, self.meter.totals.programs.contains_key(name)]
    }

    pub fn set_pinned(&mut self, services: &[String], connections: &[String]) {
        self.services.page.pins = Some(services.iter().cloned().collect());
        self.connections.page.pins = Some(connections.iter().cloned().collect());
    }

    /// The names of the pinned services, and of the pinned programs with connections.
    pub fn pinned(&self) -> [Vec<String>; 2] {
        [&self.services, &self.connections].map(|list| {
            let mut pinned: Vec<String> = list.page.pins.iter().flatten().cloned().collect();
            pinned.sort_unstable();
            pinned
        })
    }

    /// Counts what programs use and keeps the lists of some moments, also while no list is shown.
    pub fn observe(
        &mut self,
        ctx: &egui::Context,
        sample: &SystemSample,
        processes: Option<&[ProcessSample]>,
        info: &SystemInfo,
        interval: Duration,
    ) {
        self.processors = info.logical_processors;
        self.elapsed = sample.elapsed;
        self.time = sample.time;
        self.meter
            .observe(sample, processes, info.logical_processors, interval);
        self.traffic.observe(sample.elapsed, processes, interval);
        let all = processes.unwrap_or_default();
        self.start_load
            .observe(sample.elapsed, all, &self.meter.totals);
        for process in all.iter().filter(|one| one.windowed == Some(true)) {
            if self.windowed.len() < MAX_PROGRAMS && !self.windowed.contains(&process.name) {
                self.windowed.insert(process.name.clone());
            }
        }
        for process in all {
            if self.titles.len() < MAX_PROGRAMS
                && !self.titles.contains_key(&process.name)
                && let Some(title) = process
                    .program
                    .as_ref()
                    .and_then(|one| one.title.as_deref())
            {
                self.titles.insert(process.name.clone(), title.into());
            }
        }
        let kept = [Tab::Services, Tab::Connections];
        if !Tab::available().any(|(tab, _)| kept.contains(&tab)) || self.hold {
            return;
        }
        if let Some(read) = self.reading.take()
            && let (Some(mut moment), Ok((services, connections))) = (self.waiting.take(), read)
        {
            moment.services = services.map(Into::into);
            moment.connections = connections;
            self.moments.push(moment);
        }
        if !self.reading.running() && self.moments.due(sample.elapsed) {
            let processes = processes.unwrap_or_default();
            self.waiting = Some(Moment::new(sample.elapsed, sample.time, processes));
            self.reading.start(ctx, || {
                Ok((
                    resourcemon_collectors::services(),
                    resourcemon_collectors::connections(),
                ))
            });
        }
    }

    /// Shows a list as it was at a past moment.
    pub fn show_past(
        &mut self,
        ui: &mut Ui,
        tab: Tab,
        recorded: Recorded,
        around: &Around,
        top: usize,
        icons: &mut Icons,
    ) -> Option<Event> {
        self.past_options(ui, tab);
        let about = (
            tab,
            recorded.sample.elapsed,
            recorded.seconds,
            self.state,
            self.workers,
            self.live_minutes(),
        );
        if self.past.as_ref().is_none_or(|past| past.about != about) {
            let found = self.recorded(tab, recorded, around);
            self.past = Some(Past { about, found });
        }
        let past = self.past.take()?;
        let mut event = None;
        if let Some((items, note)) = &past.found
            && let Some(list) = self.list(tab)
        {
            list.page.recorded = true;
            event = list.page.show(ui, items, top, icons, note);
            list.page.recorded = false;
            self.copy_traffic(ui, recorded.sample.elapsed, recorded.sample.time);
        } else {
            ui.label(match tab {
                Tab::Startup => tr("This list is not kept in history. Resume live to see it."),
                _ => {
                    tr("This list was not kept for that moment. It is kept for about two minutes.")
                }
            });
        }
        self.past = Some(past);
        event
    }

    fn past_options(&mut self, ui: &mut Ui, tab: Tab) {
        match tab {
            Tab::Services => {
                self.service_options(ui);
            }
            Tab::Connections => {
                self.switch_traffic(false);
                self.connection_options(ui, false);
            }
            Tab::Usage => {
                filters(ui, |ui| {
                    self.usage.page.sort_option(ui);
                    self.usage.page.apps_option(ui, &self.windowed);
                    self.usage.page.counts_here(ui);
                });
            }
            _ => {}
        }
        if tab == Tab::Connections {
            self.graph_traffic();
        } else {
            self.services.page.graph = None;
        }
    }

    fn recorded(
        &self,
        tab: Tab,
        recorded: Recorded,
        around: &Around,
    ) -> Option<(Vec<Item>, String)> {
        let Recorded {
            history,
            sample,
            seconds,
        } = recorded;
        let clock = |time: Option<SystemTime>| time.map(format::time).unwrap_or_default();
        if tab == Tab::Usage {
            let range = (sample.elapsed - seconds, sample.elapsed);
            let totals = self.recorded_usage(history, range, around.interval);
            let first = history.between(range.0, range.1).next()?;
            let about = tf!(
                "Recorded from {from} to {to}",
                from = clock(first.time),
                to = clock(sample.time)
            );
            let (mut items, note) = usage(&totals, around.processes, &about);
            mark_apps(&mut items, &self.windowed);
            return Some((items, note));
        }
        let moment = self.moments.nearest(sample.elapsed)?;
        let processes = &moment.processes();
        let (items, note) = match tab {
            Tab::Services => {
                let found = moment.services.as_deref()?;
                services(found, processes, self.state, self.workers, None)
            }
            Tab::Connections => {
                let found = moment.connections.as_ref()?;
                let (mut items, note) =
                    connections(found, processes, &self.flow(sample.elapsed, false));
                mark_apps(&mut items, &self.windowed);
                (items, note)
            }
            _ => return None,
        };
        let when = tf!("Recorded at {when}", when = clock(moment.time));
        Some((items, format!("{when}  ·  {note}")))
    }

    /// What programs used in a part of the history.
    pub fn recorded_usage(
        &self,
        history: &History,
        range: (f64, f64),
        interval: Duration,
    ) -> UsageTotals {
        UsageTotals::recorded(history, range, self.processors, interval)
    }

    /// Reads again when the last reading is older than `interval`, so nothing is read for a list that is not shown.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        tab: Tab,
        around: &Around,
        top: usize,
        icons: &mut Icons,
    ) -> Option<Event> {
        let (processes, interval) = (around.processes, around.interval);
        self.past = None;
        let changed = match tab {
            Tab::Services => self.service_options(ui),
            Tab::Startup => self.startup_options(ui),
            Tab::Usage => self.usage_options(ui),
            Tab::Connections => {
                let saved = self.traffic_minutes > LIVE_MINUTES;
                self.switch_traffic(saved);
                if !saved && self.traffic_hint(ui) {
                    return Some(Event::CountTraffic);
                }
                let changed = self.connection_options(ui, true);
                let saved = self.traffic_minutes > LIVE_MINUTES;
                self.switch_traffic(saved);
                if saved {
                    return self.show_saved_traffic(ui, around, top, icons, changed);
                }
                self.graph_traffic();
                changed
            }
            Tab::Processes => false,
        };
        if tab == Tab::Usage {
            return self.show_usage(ui, around, top, icons, changed);
        }
        let interval = match tab {
            // It rarely changes, and reading it opens hundreds of files.
            Tab::Startup => interval.max(STARTUP_INTERVAL),
            _ => interval,
        };
        let (state, workers, windows_tasks) = (self.state, self.workers, self.windows_tasks);
        let (_, startup_state) = STARTUP_STATES[self.startup_state];
        let top = if tab == Tab::Startup { 0 } else { top };
        self.services.page.graph = Some((Resource::Cpu, Recent::POINTS));
        self.services.page.busy = self.changing.clone();
        // Not through `list`, as the rows need the rest too.
        let flow = Flow {
            traffic: &self.traffic,
            until: self.elapsed,
            seconds: traffic_seconds(self.live_minutes()),
            live: true,
        };
        let list = match tab {
            Tab::Services => &mut self.services,
            Tab::Startup => &mut self.startup,
            _ => &mut self.connections,
        };
        let found = list.task.take();
        if found.is_some() || changed {
            if let Some(Ok(found)) = found {
                list.found = Some(found);
            }
            (list.items, list.note) = match &list.found {
                Some(Found::Services(Some(found))) => {
                    services(found, processes, state, workers, Some(around.recent))
                }
                Some(Found::Connections(Some(found))) => connections(found, processes, &flow),
                Some(Found::Startup(Some(found))) => startup(
                    found,
                    windows_tasks,
                    startup_state,
                    processes,
                    &self.start_load,
                ),
                _ => (
                    Vec::new(),
                    tr("This list is not available right now.").into(),
                ),
            };
            mark_apps(&mut list.items, &self.windowed);
        }
        if !list.task.running() && list.read_at.is_none_or(|at| at.elapsed() >= interval) {
            list.read_at = Some(Instant::now());
            let read_connections = resourcemon_collectors::connections;
            #[cfg(test)]
            let read_connections = {
                let scripted = self.scripted_connections.clone();
                move || scripted.or_else(read_connections)
            };
            list.task.start(ui.ctx(), move || {
                Ok(match tab {
                    Tab::Services => Found::Services(resourcemon_collectors::services()),
                    Tab::Startup => Found::Startup(resourcemon_collectors::startup()),
                    _ => Found::Connections(read_connections()),
                })
            });
        }
        let event = list.page.show(ui, &list.items, top, icons, &list.note);
        let event = match event {
            Some(Event::Service(service, action)) => {
                let host = service.pid.and_then(|pid| {
                    let host = processes.iter().find(|process| process.key.pid == pid);
                    host.map(|process| process.key)
                });
                self.asked = Some((service, action, host));
                None
            }
            event => event,
        };
        self.change_service(ui);
        self.copy_traffic(ui, self.elapsed, self.time);
        event
    }

    /// Asks before a service stops, changes it, and says so if that failed.
    fn change_service(&mut self, ui: &mut Ui) {
        if let Some(done) = self.acting.take() {
            self.services.read_at = None;
            self.changing = None;
            self.problem = done.err();
        }
        if self.acting.running() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Progress);
            // Asking for a second one has to wait.
            self.asked = None;
        } else if let Some((service, action, host)) = self.asked.take() {
            let question = match action {
                ServiceAction::Start => None,
                ServiceAction::Stop => Some((
                    tf!("Stop {service}?", service = service.title),
                    if cfg!(windows) {
                        tr("Programs that need it can fail. Windows may ask for permission.")
                    } else {
                        tr("Programs that need it can fail. You may be asked for a password.")
                    },
                    tr("Stop service"),
                )),
                ServiceAction::Restart => Some((
                    tf!("Restart {service}?", service = service.title),
                    if cfg!(windows) {
                        tr(
                            "Programs that need it can fail meanwhile. Windows may ask for permission.",
                        )
                    } else {
                        tr(
                            "Programs that need it can fail meanwhile. You may be asked for a password.",
                        )
                    },
                    tr("Restart service"),
                )),
            };
            let mut go = question.is_none();
            let mut stay = false;
            if let Some((title, risk, button)) = question {
                let modal = dialog::modal(ui.ctx(), egui::Id::unique("service question")).show(
                    ui.ctx(),
                    |ui| {
                        ui.set_width(420.0);
                        ui.label(RichText::new(title).font(theme::semibold(18.0)));
                        ui.add_space(8.0);
                        ui.label(risk);
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            stay = !default_button(ui, tr("Cancel")).clicked();
                            go = ui.button(button).clicked();
                        });
                    },
                );
                stay &= !modal.should_close();
            }
            if go {
                let state = match action {
                    ServiceAction::Start => tr("Starting"),
                    ServiceAction::Stop => tr("Stopping"),
                    ServiceAction::Restart => tr("Restarting"),
                };
                self.changing = Some((service.name.clone(), state));
                self.acting.start(ui.ctx(), move || {
                    let done = resourcemon_collectors::change_service(&service.name, action, host);
                    let service = &service.title;
                    done.map_err(|reason| match action {
                        ServiceAction::Start => {
                            tf!("{service} was not started: {reason}.", service, reason)
                        }
                        ServiceAction::Stop => {
                            tf!("{service} was not stopped: {reason}.", service, reason)
                        }
                        ServiceAction::Restart => {
                            tf!("{service} was not restarted: {reason}.", service, reason)
                        }
                    })
                });
            } else if stay {
                self.asked = Some((service, action, host));
            }
        }
        if let Some(problem) = &self.problem {
            let modal =
                dialog::modal(ui.ctx(), egui::Id::unique("service problem")).show(ui.ctx(), |ui| {
                    ui.set_width(420.0);
                    ui.label(problem);
                    ui.add_space(10.0);
                    default_button(ui, tr("Close")).clicked()
                });
            if modal.inner || modal.should_close() {
                self.problem = None;
            }
        }
    }

    fn show_usage(
        &mut self,
        ui: &mut Ui,
        around: &Around,
        top: usize,
        icons: &mut Icons,
        changed: bool,
    ) -> Option<Event> {
        let list = &mut self.usage;
        if changed {
            // What is still being read belongs to another period.
            list.start_again();
        }
        let due = |interval| {
            let read_at = list.read_at;
            read_at.is_none_or(|at| at.elapsed() >= interval)
        };
        let Some(hours) = self.period.hours(self.ending) else {
            if due(around.interval) {
                list.read_at = Some(Instant::now());
                let since = self.meter.since.map(format::date_and_time);
                let since = tf!("Since {time}", time = since.unwrap_or_default());
                (list.items, list.note) = usage(&self.meter.totals, around.processes, &since);
                mark_apps(&mut list.items, &self.windowed);
            }
            return list.page.show(ui, &list.items, top, icons, &list.note);
        };
        if let Some(Ok(Found::Usage(found))) = list.task.take() {
            (list.items, list.note) = match found {
                Ok(totals) => usage(&totals, around.processes, tr("By whole hours")),
                Err(problem) => (Vec::new(), problem),
            };
            mark_apps(&mut list.items, &self.windowed);
        }
        if !list.task.running() && due(SAVED_USAGE_INTERVAL) {
            list.read_at = Some(Instant::now());
            let folder = around.folder.map(Path::to_owned);
            list.task.start(ui.ctx(), move || {
                let read = || {
                    let (from, to) = hours?;
                    saved_usage(folder.as_deref())?.usage(from, to)
                };
                Ok(Found::Usage(read()))
            });
        }
        list.page.show(ui, &list.items, top, icons, &list.note)
    }

    /// Whether the list has the columns of saved traffic.
    fn shows_saved_traffic(&self) -> bool {
        self.connections.page.bars
    }

    /// The time for live traffic, also while saved traffic is chosen.
    fn live_minutes(&self) -> u32 {
        if self.traffic_minutes > LIVE_MINUTES {
            5
        } else {
            self.traffic_minutes
        }
    }

    /// Makes the list one of saved traffic, or one of connections.
    fn switch_traffic(&mut self, saved: bool) {
        if saved == self.shows_saved_traffic() {
            return;
        }
        let list = &mut self.connections;
        list.page.bars = saved;
        list.page.columns = if saved {
            &SAVED_TRAFFIC_COLUMNS
        } else {
            &CONNECTION_COLUMNS
        };
        std::mem::swap(&mut list.page.sort, &mut self.other_sort);
        list.start_again();
    }

    fn show_saved_traffic(
        &mut self,
        ui: &mut Ui,
        around: &Around,
        top: usize,
        icons: &mut Icons,
        changed: bool,
    ) -> Option<Event> {
        let list = &mut self.connections;
        if changed {
            list.start_again();
        }
        let found = list.task.take().and_then(Result::ok);
        // The names, the icons and what is running follow the processes.
        if found.is_some() || self.saved_at.to_bits() != self.elapsed.to_bits() {
            self.saved_at = self.elapsed;
            list.found = found.or(list.found.take());
            if let Some(Found::Traffic(found)) = &list.found {
                (list.items, list.note) = match found {
                    Ok(saved) => {
                        list.page.graph = Some((Resource::Network, saved.known.len()));
                        saved_traffic(saved, around.processes)
                    }
                    Err(problem) => (Vec::new(), problem.clone()),
                };
                mark_apps(&mut list.items, &self.windowed);
            }
        }
        // At the first start, the file may only just be made.
        let interval = match list.found {
            Some(Found::Traffic(Err(_))) => Duration::from_secs(5),
            _ => SAVED_USAGE_INTERVAL,
        };
        let read_at = list.read_at;
        if !list.task.running() && read_at.is_none_or(|at| at.elapsed() >= interval) {
            list.read_at = Some(Instant::now());
            let folder = around.folder.map(Path::to_owned);
            let hours = self.traffic_minutes / 60;
            list.task.start(ui.ctx(), move || {
                let reader = saved_usage(folder.as_deref());
                let found = reader.and_then(|reader| {
                    SavedTraffic::read(dates::last_hours(hours), |hour| {
                        reader.usage(hour, hour + 1)
                    })
                });
                Ok(Found::Traffic(found))
            });
        }
        list.page.show(ui, &list.items, top, icons, &list.note)
    }

    /// Returns whether they changed.
    fn usage_options(&mut self, ui: &mut Ui) -> bool {
        let before = (self.period, self.ending);
        let mut reset = false;
        filters(ui, |ui| {
            self.usage.page.sort_option(ui);
            self.usage.page.apps_option(ui, &self.windowed);
            let periods = Period::ALL.map(|(period, name)| (period, tr(name)));
            pick(ui, tr("Period"), &mut self.period, &periods);
            if matches!(self.period, Period::Days(_)) && !matches!(before.0, Period::Days(_)) {
                self.ending = dates::today();
            }
            if self.period == Period::Session {
                let button = ui.button(tr("Reset"));
                let button = button.on_hover_text(tr("Counts from now on. What is saved stays."));
                self.resetting |= button.clicked();
            } else if matches!(self.period, Period::Days(_)) {
                let today = dates::today();
                let oldest = dates::days_before(today, USAGE_DAYS - 1);
                let (day, ending) = (std::time::Duration::from_secs(86_400), &mut self.ending);
                *ending = (*ending).clamp(oldest, today);
                if drawn_button(ui, *ending > oldest, tr("Earlier"), pictures::left).clicked() {
                    *ending = ending.saturating_sub(day);
                }
                let help = tr("Period ending on");
                let mut text = self.day.take().unwrap_or_else(|| ending.to_string());
                let edit = TextEdit::singleline(&mut text).id_salt("last day");
                let edit = ui.add(edit.char_limit(10).desired_width(100.0));
                let edit = edit.accessible_name(help).on_hover_text(help);
                // What is no date goes back to the one before.
                if edit.has_focus() {
                    self.day = Some(text);
                } else if edit.lost_focus()
                    && let Ok(day) = dates::date(&text)
                {
                    *ending = day.clamp(oldest, today);
                }
                if drawn_button(ui, *ending < today, tr("Later"), pictures::right).clicked() {
                    *ending = ending.saturating_add(day);
                }
            }
            self.usage.page.counts_here(ui);
        });
        if self.growing > 0 {
            ui.label(match self.growing {
                1 => tr("The memory of one process kept growing. See Tools, Memory growth.").into(),
                count => tf!(
                    "The memory of {count} processes kept growing. See Tools, Memory growth.",
                    count
                ),
            });
        }
        if self.resetting {
            let modal =
                dialog::modal(ui.ctx(), egui::Id::unique("reset usage")).show(ui.ctx(), |ui| {
                    ui.set_width(380.0);
                    ui.label(tr(
                        "Clear all usage totals and start counting again from now?",
                    ));
                    ui.label(RichText::new(tr("Counts from now on. What is saved stays.")).weak());
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        let cancel = default_button(ui, tr("Cancel")).clicked();
                        reset = ui.button(tr("Reset")).clicked();
                        cancel || reset
                    })
                    .inner
                });
            self.resetting = !(modal.inner || modal.should_close());
        }
        if reset {
            self.meter = UsageMeter::default();
        }
        reset || before != (self.period, self.ending)
    }

    /// Returns whether they changed.
    fn startup_options(&mut self, ui: &mut Ui) -> bool {
        // Someone may come back from the settings of Windows.
        let back = |event: &egui::Event| matches!(event, egui::Event::WindowFocused(true));
        if ui.input(|input| input.events.iter().any(back)) {
            self.startup.read_at = None;
        }
        filters(ui, |ui| {
            let before = (self.startup_state, self.windows_tasks);
            let states = STARTUP_STATES.iter().enumerate();
            let states: Vec<_> = states.map(|(index, (name, _))| (index, tr(name))).collect();
            pick(ui, tr("Status"), &mut self.startup_state, &states);
            let count = match &self.startup.found {
                Some(Found::Startup(Some(startup))) => windows_tasks(startup),
                _ => 0,
            };
            if count > 0 {
                let (name, help) = if JOBS {
                    (
                        tf!("Items of macOS ({count})", count),
                        tr("Also list what macOS starts for itself."),
                    )
                } else {
                    (
                        tf!("Windows tasks ({count})", count),
                        tr(
                            "Also list the scheduled tasks that Windows runs for itself at sign-in or startup.",
                        ),
                    )
                };
                ui.add(Check::new(&mut self.windows_tasks, &name))
                    .on_hover_text(help);
            }
            #[cfg(target_os = "macos")]
            if ui
                .button(tr("Open Login Items"))
                .on_hover_text(tr(
                    "macOS does not tell programs which apps are in Login Items. This opens the settings where these and background items are switched on and off.",
                ))
                .clicked()
            {
                crate::processes::open(
                    "x-apple.systempreferences:com.apple.LoginItems-Settings.extension",
                );
            }
            #[cfg(windows)]
            if ui
                .button(tr("Change in Windows"))
                .on_hover_text(tr(
                    "Opens the settings where startup apps are switched on and off",
                ))
                .clicked()
            {
                crate::processes::open("ms-settings:startupapps");
            }
            self.startup.page.counts_here(ui);
            before != (self.startup_state, self.windows_tasks)
        })
    }

    fn flow(&self, until: f64, live: bool) -> Flow<'_> {
        Flow {
            traffic: &self.traffic,
            until,
            seconds: traffic_seconds(self.live_minutes()),
            live,
        }
    }

    /// Copies what the menu of a connection was asked for, up to a moment.
    fn copy_traffic(&mut self, ui: &Ui, until: f64, time: Option<SystemTime>) {
        let page = &mut self.connections.page;
        let asked = std::mem::take(&mut page.copy_traffic);
        if let Some(item) = self.connections.page.selected.as_ref().filter(|_| asked) {
            let time = time.unwrap_or_else(SystemTime::now);
            let flow = self.flow(until, false);
            ui.ctx().copy_text(flow.history(item, &self.moments, time));
        }
    }

    /// Whether to open what is needed to count traffic.
    fn traffic_hint(&mut self, ui: &mut Ui) -> bool {
        if !cfg!(windows) || self.traffic.known() || self.no_traffic_hint {
            return false;
        }
        let mut set_up = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr("Traffic monitoring is off")).strong());
            ui.weak(tr("See receive and send rates for each app."));
            set_up = ui.button(tr("Set up…")).clicked();
            self.no_traffic_hint = ui.button(tr("Hide")).clicked();
        });
        set_up
    }

    /// Returns whether they changed. Saved traffic can only be chosen while the list is `live`.
    fn connection_options(&mut self, ui: &mut Ui, live: bool) -> bool {
        let before = if live {
            self.traffic_minutes
        } else {
            self.live_minutes()
        };
        let mut minutes = before;
        let known = self.traffic.known() || self.shows_saved_traffic();
        self.connections.page.hidden = if known { 0 } else { 4 };
        // Only Windows can count it, so elsewhere there is nothing to switch on.
        let counted = self.traffic.known();
        self.connections.page.traffic = (counted || cfg!(windows)).then_some(counted);
        filters(ui, |ui| {
            self.connections.page.sort_option(ui);
            self.connections.page.apps_option(ui, &self.windowed);
            self.connections.page.pinned_option(ui);
            if known {
                let mut all = TRAFFIC_MINUTES.iter();
                let chosen = all.find(|(minutes, _)| *minutes == before);
                let chosen = chosen.map_or("", |(_, name)| tr(name));
                select(ui, tr("Traffic period"), chosen.into(), |ui| {
                    let (saved, now): (Vec<_>, Vec<_>) = TRAFFIC_MINUTES
                        .into_iter()
                        .partition(|(time, _)| *time > LIVE_MINUTES);
                    for (time, name) in now {
                        ui.selectable_value(&mut minutes, time, tr(name));
                    }
                    if live {
                        ui.separator();
                        ui.weak(tr("Background")).on_hover_text(tr(SAVED_HELP));
                        for (time, name) in saved {
                            ui.selectable_value(&mut minutes, time, tr(name));
                        }
                    }
                });
            }
            self.connections.page.counts_here(ui);
        });
        if minutes != before {
            self.traffic_minutes = minutes;
        }
        minutes != before
    }

    fn graph_traffic(&mut self) {
        let seconds = traffic_seconds(self.live_minutes()).unwrap_or(TRAFFIC_SPAN);
        let points = (seconds / TRAFFIC_STEP) as usize;
        let known = self.traffic.known();
        self.connections.page.graph = known.then_some((Resource::Network, points));
    }

    /// Returns whether they changed.
    fn service_options(&mut self, ui: &mut Ui) -> bool {
        let before = (self.state, self.workers);
        filters(ui, |ui| {
            self.services.page.sort_option(ui);
            ui.add(Check::new(&mut self.workers, tr("Workers")))
                .on_hover_text(if JOBS {
                    tr("Also count the processes that a job started")
                } else {
                    tr("Also count the processes that a service started")
                });
            self.services.page.pinned_option(ui);
            let states = [
                (None, tr("All")),
                (Some(RUNNING), tr("Running")),
                (Some(STOPPED), tr("Stopped")),
                (Some(FAILED), tr("Failed")),
            ];
            // Only systemd tells which of them failed.
            let known = if cfg!(target_os = "linux") { 4 } else { 3 };
            pick(ui, tr("Status"), &mut self.state, &states[..known]);
            self.services.page.counts_here(ui);
        });
        before != (self.state, self.workers)
    }
}

fn saved_usage(folder: Option<&Path>) -> Result<Reader, String> {
    let folder = folder.ok_or(tr("There is no folder for saved usage."))?;
    let reader = Reader::open(folder, crate::keeper::beside().as_deref())?;
    Ok(reader.ok_or(tr("Nothing is saved yet."))?)
}

fn traffic_seconds(minutes: u32) -> Option<f64> {
    (minutes > 0).then(|| f64::from(minutes) * 60.0)
}

/// Notes which of these are programs that had a window. As long as nothing is known about windows, all count.
fn mark_apps(items: &mut [Item], windowed: &HashSet<Arc<str>>) {
    for item in items {
        item.windowed = windowed.is_empty() || windowed.contains(&*item.key);
    }
}

/// The name of a column, its width, and what its numbers mean if that is not plain.
type Heading = (&'static str, f32, &'static str);

/// A value in a column.
#[derive(Clone, Default)]
pub struct Cell {
    pub text: String,
    /// What the column is sorted by. Unavailable readings are the smallest.
    pub order: f64,
}

#[derive(Clone, Default)]
pub struct Item {
    /// Stays the same when the list is read again.
    pub key: String,
    pub name: String,
    pub detail: String,
    pub program: Option<Arc<Program>>,
    /// The name of the process to look for in the process list.
    pub process: Option<Arc<str>>,
    /// The one process that this is about, where others have the same name.
    pub host: Option<ProcessKey>,
    /// One for each column.
    pub cells: Vec<Cell>,
    /// Those that can be started or stopped here.
    pub services: Vec<Service>,
    pub properties: Vec<(String, String)>,
    /// For its small chart, the newest last.
    pub graph: Vec<f32>,
    /// Whether the program had a window.
    pub windowed: bool,
    /// What it consists of, which it shows when it is open.
    pub children: Vec<Item>,
    /// Whether it is a part of another one.
    pub child: bool,
}

/// What the page cannot do itself.
pub enum Event {
    /// With the one process that it is about, if there is one.
    ShowInProcesses(Arc<str>, Option<ProcessKey>),
    /// The wanted item is not among as many rows as the list may have.
    ShowAll,
    Service(Service, ServiceAction),
    PopOut(Arc<str>, Option<ProcessKey>),
    /// What to ask Ask AI about.
    Ask(String),
    /// Opens a new capture rule about this name.
    Watch(Metric, String),
    /// Opens the settings of the service that counts traffic.
    CountTraffic,
}

/// `live` tells whether this is how the service is now.
fn service_menu(ui: &mut Ui, service: &Service, live: bool) -> Option<Event> {
    let (stopped, running) = (live && service.startable(), live && service.stoppable);
    let mut event = None;
    for (name, enabled, action) in [
        (tr("Start service"), stopped, ServiceAction::Start),
        (tr("Stop service…"), running, ServiceAction::Stop),
        (tr("Restart service…"), running, ServiceAction::Restart),
    ] {
        if ui.add_enabled(enabled, egui::Button::new(name)).clicked() {
            event = Some(Event::Service(service.clone(), action));
            ui.close();
        }
    }
    event
}

impl Item {
    /// What a pin remembers: every service of a process, or the item itself.
    fn pin_names(&self) -> impl Iterator<Item = &str> {
        let itself = self.services.is_empty() && !self.key.is_empty() && !self.child;
        let services = self.services.iter().map(|service| service.name.as_str());
        services.chain(itself.then_some(self.key.as_str()))
    }
}

pub struct ListPage {
    first: &'static str,
    columns: &'static [Heading],
    /// So many of the first columns have nothing to show.
    hidden: usize,
    pub filter: String,
    /// `None` sorts by name.
    sort: Option<usize>,
    selected: Option<Item>,
    properties: bool,
    /// Whether traffic is counted. `None` for a list without it.
    traffic: Option<bool>,
    /// Whether to copy the traffic history of the selected item.
    copy_traffic: bool,
    /// Names of those that come first. `None` for a list without pins.
    pins: Option<HashSet<String>>,
    pinned_only: bool,
    /// Only programs that had a window.
    apps_only: bool,
    /// The keys of those that show their parts.
    open: HashSet<String>,
    /// The color of the small charts, and for how many values they have room.
    graph: Option<(Resource, usize)>,
    /// Whether the small charts are bars, each chart with its own scale.
    bars: bool,
    /// The service that is changing, and what to say about it.
    busy: Option<(String, &'static str)>,
    /// The item to select and bring into view once it is there.
    wanted: Option<String>,
    actions_hidden: bool,
    /// Whether a key asked for the menu of the selected row, until that is drawn.
    menu_asked: bool,
    /// The rest of the row of filters, for the counts.
    room: Option<Rect>,
    /// Whether this is about a past moment.
    recorded: bool,
    can_ask: bool,
}

impl ListPage {
    /// Sorts by one of the columns at first.
    pub fn new(first: &'static str, columns: &'static [Heading], sort: usize) -> Self {
        Self {
            first,
            columns,
            hidden: 0,
            filter: String::new(),
            sort: Some(sort),
            selected: None,
            properties: false,
            traffic: None,
            copy_traffic: false,
            pins: None,
            pinned_only: false,
            apps_only: false,
            open: HashSet::new(),
            graph: None,
            bars: false,
            busy: None,
            wanted: None,
            actions_hidden: false,
            menu_asked: false,
            room: None,
            recorded: false,
            can_ask: false,
        }
    }

    fn with_pins(mut self) -> Self {
        self.pins = Some(HashSet::new());
        self
    }

    fn pinned_option(&mut self, ui: &mut Ui) {
        ui.add(Check::new(&mut self.pinned_only, tr("Pinned only")));
    }

    /// Keeps what is left of the row of filters for the counts, which are known only later.
    fn counts_here(&mut self, ui: &Ui) {
        self.room = Some(ui.available_rect_before_wrap());
    }

    /// Only where some system told which programs have windows.
    fn apps_option(&mut self, ui: &mut Ui, windowed: &HashSet<Arc<str>>) {
        if !windowed.is_empty() {
            ui.add(Check::new(&mut self.apps_only, tr("Apps only")))
                .on_hover_text(tr(
                    "Only programs that had a window since ResourceMon started",
                ));
        }
    }

    /// The column that decides the order. One that is hidden waits until it is back.
    fn sorted(&self) -> Option<usize> {
        self.sort.map(|sort| sort.max(self.hidden))
    }

    /// The columns to sort by, which a narrow list may not show, and the name.
    fn sort_option(&mut self, ui: &mut Ui) {
        let columns = self.columns.iter().enumerate().skip(self.hidden);
        let columns = columns.map(|(index, (name, ..))| (Some(index), tr(name)));
        let choices: Vec<_> = columns.chain([(None, tr("Name"))]).collect();
        let before = self.sorted();
        let mut sort = before;
        pick(ui, tr("Sort by"), &mut sort, &choices);
        if sort != before {
            self.sort = sort;
        }
    }

    fn is_pinned(&self, item: &Item) -> bool {
        let pins = self.pins.as_ref();
        pins.is_some_and(|pins| item.pin_names().any(|name| pins.contains(name)))
    }

    fn toggle_pin(&mut self, item: &Item) {
        let pinned = self.is_pinned(item);
        let Some(pins) = &mut self.pins else {
            return;
        };
        for name in item.pin_names() {
            if pinned {
                pins.remove(name);
            } else {
                pins.insert(name.to_owned());
            }
        }
    }

    /// Which items to show, in order.
    fn arrange<'a>(&self, items: &'a [Item], top: usize) -> Vec<&'a Item> {
        let filter = self.filter.trim().to_lowercase();
        let mut shown: Vec<&Item> = items
            .iter()
            .filter(|item| {
                any_name(&filter, |part| {
                    let has = |text: &str| text.to_lowercase().contains(part);
                    has(&item.name)
                        || has(&item.detail)
                        || item.properties.iter().any(|(_, value)| has(value))
                })
            })
            .filter(|item| !self.pinned_only || self.is_pinned(item))
            .filter(|item| !self.apps_only || item.windowed)
            .collect();
        shown.sort_by_cached_key(|item| item.name.to_lowercase());
        if let Some(column) = self.sorted() {
            let order = |item: &Item| item.cells.get(column).map_or(-1.0, |cell| cell.order);
            shown.sort_by(|a, b| order(b).total_cmp(&order(a)));
        }
        shown.sort_by_cached_key(|item| !self.is_pinned(item));
        if top > 0 {
            shown.truncate(shown.partition_point(|item| self.is_pinned(item)) + top);
        }
        shown
    }

    pub fn show<'a>(
        &mut self,
        ui: &mut Ui,
        items: &'a [Item],
        top: usize,
        icons: &mut Icons,
        note: &str,
    ) -> Option<Event> {
        let shown = self.arrange(items, top);
        let count = shown.len();
        let pinned = shown.partition_point(|item| self.is_pinned(item));
        let mut others = shown;
        let with_parts = |items: Vec<&'a Item>| {
            let rows = items.into_iter().flat_map(|item| {
                let open = self.open.contains(&item.key);
                let parts = item.children.iter().filter(move |_| open);
                std::iter::once(item).chain(parts)
            });
            rows.collect::<Vec<_>>()
        };
        let rest = with_parts(others.split_off(pinned));
        let mut shown = with_parts(others);
        let ranked = Ranked::new(shown.len(), shown.len() + rest.len(), self.pinned_only);
        shown.extend(rest);
        let note = tf!(
            "{note}  ·  {count} shown",
            note,
            count = format::count(count as u64)
        );
        let note = Label::new(RichText::new(note).small().weak()).truncate();
        if let Some(room) = self.room.take().filter(|room| room.width() >= COUNTS) {
            let right = Layout::right_to_left(Align::Center);
            ui.new_child(UiBuilder::new().max_rect(room).layout(right))
                .add(note);
        } else {
            ui.add(note);
        }
        if let Some(selected) = &self.selected {
            let mut all = items
                .iter()
                .flat_map(|item| std::iter::once(item).chain(&item.children));
            let same = all.clone().find(|item| item.key == selected.key);
            // A service that stops leaves the row of its process, and gets one of its own.
            let same = same.or_else(|| {
                let [service] = &*selected.services else {
                    return None;
                };
                all.find(|item| matches!(&*item.services, [one] if one.name == service.name))
            });
            if let Some(latest) = same {
                self.selected = Some(latest.clone());
            } else if !items.is_empty() && !selected.services.is_empty() {
                // It would still offer to stop a service that has stopped.
                self.selected = None;
            }
        }
        let mut moved = self.keyboard(ui, &shown);
        let mut event = None;
        if let Some(wanted) = self.wanted.take_if(|_| !items.is_empty()) {
            moved = shown.iter().position(|item| item.key == wanted);
            if let Some(at) = moved {
                self.selected = Some(shown[at].clone());
            } else if top > 0 && items.iter().any(|item| item.key == wanted) {
                self.wanted = Some(wanted);
                event = Some(Event::ShowAll);
            }
        }
        if let Some(selected) = self.selected.clone() {
            egui::Panel::bottom(egui::Id::unique(("selected", self.first)))
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::new())
                .show(ui, |ui| {
                    event = self.action_bar(ui, &selected, icons).or(event.take());
                });
        }
        if shown.is_empty() && !items.is_empty() {
            nothing_matches(ui);
        } else {
            event = self
                .table(ui, &shown, icons, moved, (pinned, ranked))
                .or(event);
        }
        self.dialog(ui);
        event
    }

    fn keyboard(&mut self, ui: &Ui, shown: &[&Item]) -> Option<usize> {
        let busy = ui.memory(|memory| memory.focused().is_some()) || dialog_open(ui.ctx());
        if busy || shown.is_empty() || egui::Popup::is_any_open(ui.ctx()) {
            return None;
        }
        let pressed = |key| ui.input(|input| input.key_pressed(key));
        let (up, down) = (pressed(Key::ArrowUp), pressed(Key::ArrowDown));
        let key = self.selected.as_ref().map(|selected| &selected.key);
        let current = shown.iter().position(|item| Some(&item.key) == key);
        self.menu_asked = current.is_some() && (self.menu_asked || ui.input_mut(menu_key));
        if self.menu_asked {
            return current;
        }
        if pressed(Key::Enter) && current.is_some() {
            self.properties = true;
            return None;
        }
        let (left, right) = (pressed(Key::ArrowLeft), pressed(Key::ArrowRight));
        if left != right
            && let Some(item) = current.map(|at| shown[at])
            && !item.children.is_empty()
            && self.open.contains(&item.key) == left
        {
            self.toggle_branch(&item.key);
            return None;
        }
        if up == down {
            return None;
        }
        let next = match current {
            Some(row) if up => row.saturating_sub(1),
            Some(row) => (row + 1).min(shown.len() - 1),
            None => 0,
        };
        self.selected = Some(shown[next].clone());
        Some(next)
    }

    fn toggle_branch(&mut self, key: &str) {
        if !self.open.remove(key) {
            self.open.insert(key.to_owned());
        }
    }

    fn table(
        &mut self,
        ui: &mut Ui,
        shown: &[&Item],
        icons: &mut Icons,
        scroll_to: Option<usize>,
        (pinned, ranked): (usize, Ranked),
    ) -> Option<Event> {
        let mut columns = self.columns.len();
        let width = |columns: usize| {
            let widths = self.columns[self.hidden..columns].iter();
            widths.map(|(_, width, _)| width + 8.0).sum::<f32>() + NAME
        };
        let room = ui.available_width();
        while columns > self.hidden + 1 && width(columns) > room {
            columns -= 1;
        }
        let graph = self.graph.filter(|_| {
            let some = shown.iter().any(|item| !item.graph.is_empty());
            some && width(self.columns.len()) + GRAPH + 8.0 <= room
        });
        let tree = shown.iter().any(|item| !item.children.is_empty());
        // The one that the list is sorted by stays.
        let mut columns: Vec<usize> = (self.hidden..columns).collect();
        if let (Some(sort), Some(last)) = (self.sorted(), columns.last_mut())
            && sort > *last
        {
            *last = sort;
        }
        let right = Layout::right_to_left(Align::Center);
        let mut event = None;
        let color = graph.map(|(resource, _)| theme::palette(ui).readout.of(resource));
        let below = ui.painter().add(egui::Shape::Noop);
        let mut pinned_area = Rect::NOTHING;
        let mut table = TableBuilder::new(ui)
            .id_salt(self.first)
            .sense(Sense::click())
            .cell_layout(Layout::left_to_right(Align::Center))
            .auto_shrink(false)
            .min_scrolled_height(0.0)
            .column(Column::remainder().clip(true));
        if graph.is_some() {
            table = table.column(Column::exact(GRAPH));
        }
        // All small charts have the same scale, so that they can be compared.
        let (mut peak, mut charts) = (1.0_f32, Vec::new());
        for index in &columns {
            table = table.column(Column::exact(self.columns[*index].1));
        }
        if let Some(row) = scroll_to {
            table = table.scroll_to_row(ranked.place(row), None);
        }
        let (mut lines, mut chosen) = (Vec::new(), None);
        let table = table
            .header(26.0, |mut header| {
                header.col(|ui| {
                    if sort_heading(
                        ui,
                        tr(self.first),
                        self.sort.is_none().then_some(false),
                        "",
                    ) {
                        self.sort = None;
                    }
                    heading_notes(ui, pinned_note(ui, pinned));
                });
                if let Some((resource, _)) = graph {
                    header.col(|ui| {
                        let help = match resource {
                            _ if self.bars => tr(BARS_HELP),
                            Resource::Network => tr(
                                "Traffic in both directions over the chosen time. All rows have one scale.",
                            ),
                            _ => tr("CPU of the last readings. All rows have one scale."),
                        };
                        ui.label(tr("History")).on_hover_text(help);
                    });
                }
                for &index in &columns {
                    let (name, _, help) = self.columns[index];
                    header.col(|ui| {
                        ui.with_layout(right, |ui| {
                            let sorted = (self.sorted() == Some(index)).then_some(true);
                            if sort_heading(ui, tr(name), sorted, tr(help)) {
                                self.sort = Some(index);
                            }
                        });
                    });
                }
            })
            .body(|body| {
                let heights = ranked.heights(shown.len(), ROW);
                body.heterogeneous_rows(heights, |mut line| {
                    let Some(at) = ranked.at(line.index()) else {
                        let name = self.sorted().map_or(mark("Name"), |sort| self.columns[sort].0);
                        ranked.line(&mut line, tr(name));
                        lines.push(line.response().rect.bottom());
                        return;
                    };
                    let item = shown[at];
                    let selected = self.selected.as_ref();
                    let is_selected = selected.is_some_and(|selected| selected.key == item.key);
                    line.set_selected(is_selected);
                    line.col(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.add_space(4.0);
                        if tree {
                            ui.add_space(if item.child { 14.0 } else { 0.0 });
                            let parts = !item.children.is_empty();
                            if branch(ui, parts.then(|| self.open.contains(&item.key)), &item.name) {
                                self.toggle_branch(&item.key);
                            }
                        }
                        if self.pins.is_some() {
                            if item.pin_names().next().is_none() {
                                // As wide as a pin and the space after it.
                                ui.add_space(20.0);
                            } else if pin(ui, self.is_pinned(item), &item.name) {
                                self.toggle_pin(item);
                            }
                        }
                        icons.show(ui, item.program.as_deref(), 20.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.add_space(2.0);
                            let name = theme::snug(ui, &*item.name, 14.0);
                            ui.add(Label::new(name).selectable(false).truncate());
                            let detail = theme::snug(ui, &*item.detail, 10.0);
                            ui.add(Label::new(detail).selectable(false).truncate());
                        });
                    });
                    if let Some(color) = color {
                        line.col(|ui| {
                            let area = ui.max_rect().shrink2(vec2(4.0, 6.0));
                            let color = on_selection(ui).unwrap_or(color);
                            peak = item.graph.iter().copied().fold(peak, f32::max);
                            charts.push((ui.painter().with_clip_rect(area), color, &item.graph));
                        });
                    }
                    for index in &columns {
                        // Only services have a state, which is in the first column.
                        let state = self.state(item).filter(|_| *index == 0);
                        let text = match (state, item.cells.get(*index)) {
                            (Some((state, _)), _) => state,
                            (None, Some(cell)) => &*cell.text,
                            (None, None) => format::MISSING,
                        };
                        line.col(|ui| {
                            let palette = theme::palette(ui);
                            let color =
                                state.map(|(_, running)| match (running, ranked.is_pinned(at)) {
                                    (true, true) => palette.header_accent,
                                    (true, false) => palette.accent_text,
                                    (false, true) => palette.header_weak,
                                    (false, false) => palette.weak,
                                });
                            let color = on_selection(ui).or(color).unwrap_or(palette.text);
                            let text = RichText::new(text).color(color);
                            ui.with_layout(right, |ui| {
                                ui.add(Label::new(text).selectable(false).truncate());
                            });
                        });
                    }
                    let response = line.response();
                    let name = format!("{} · {}", item.name, item.detail);
                    row_item(&response, Some(is_selected), &name, || {
                        let cells = columns.iter().filter_map(|index| {
                            let state = self.state(item).filter(|_| *index == 0);
                            let text = match state {
                                Some((state, _)) => state,
                                None => &item.cells.get(*index)?.text,
                            };
                            Some((tr(self.columns[*index].0), text.to_owned()))
                        });
                        cells.collect()
                    });
                    lines.push(response.rect.bottom());
                    if is_selected {
                        chosen = Some(response.rect.bottom());
                    }
                    if ranked.is_pinned(at) {
                        pinned_area |= response.rect;
                    }
                    let asked = is_selected && std::mem::take(&mut self.menu_asked)
                        || focus_asks_for_menu(&response);
                    if response.clicked() || response.secondary_clicked() || asked {
                        self.selected = Some(item.clone());
                    }
                    self.properties |= response.double_clicked();
                    row_menu(&response, asked, |ui| {
                        if let Some(selected) = self.selected.clone() {
                            event = self.menu(ui, &selected, true).or(event.take());
                        }
                    });
                });
            });
        pinned_background(ui, below, table.inner_rect, pinned_area);
        row_lines(ui, table.inner_rect, &lines);
        let accent = theme::palette(ui).accent;
        lines_below(ui, table.inner_rect, chosen.as_slice(), accent);
        if let Some((_, points)) = graph {
            for (painter, color, values) in charts {
                if self.bars {
                    small_bars(&painter, values, color);
                } else {
                    small_chart(&painter, values, points, peak, color);
                }
            }
        }
        event
    }

    /// `whole` is without what has a button beside it.
    fn menu(&mut self, ui: &mut Ui, item: &Item, whole: bool) -> Option<Event> {
        self.look_closer(ui, item, whole);
        let mut event = self.process_entries(ui, item);
        let watched = match item.services.as_slice() {
            [service] => Some((Metric::ServiceStop, service.name.clone())),
            [] => item
                .process
                .as_ref()
                .map(|name| (Metric::ProgramExit, name.to_string())),
            _ => None,
        };
        if let Some((metric, name)) = watched
            && captures::is_measured(metric)
            && ui.button(tr("Add auto capture rule…")).clicked()
        {
            event = Some(Event::Watch(metric, name));
            ui.close();
        }
        if self.pins.is_some() && item.pin_names().next().is_some() {
            let name = if self.is_pinned(item) {
                tr("Unpin")
            } else {
                tr("Pin")
            };
            if ui.button(name).clicked() {
                self.toggle_pin(item);
                ui.close();
            }
        }
        // Only services of Windows can be started and stopped here.
        let services = if JOBS { &[][..] } else { &item.services };
        if !services.is_empty() {
            ui.separator();
        }
        let live = !self.recorded && self.busy.is_none();
        for service in services {
            if services.len() == 1 {
                event = service_menu(ui, service, live).or(event);
            } else {
                ui.menu_button(&service.title, |ui| {
                    event = service_menu(ui, service, live).or(event.take());
                });
            }
        }
        event
    }

    /// Entries that need nothing from the application.
    fn look_closer(&mut self, ui: &mut Ui, item: &Item, whole: bool) {
        if whole && ui.button(tr("Properties")).clicked() {
            self.properties = true;
            ui.close();
        }
        if whole && ui.button(tr("Copy details")).clicked() {
            ui.ctx().copy_text(as_text(item));
            ui.close();
        }
        // Saved traffic has no addresses, and its hours are in Properties.
        if let Some(counted) = self.traffic.filter(|_| !self.bars) {
            let button = egui::Button::new(tr("Copy traffic history"));
            let mut button = ui.add_enabled(counted && item.process.is_some(), button);
            if !counted {
                button = button.on_disabled_hover_text(tr("Traffic monitoring is off"));
            }
            if button.clicked() {
                self.copy_traffic = true;
                ui.close();
            }
        }
        let location = egui::Button::new(tr("Open file location"));
        if ui
            .add_enabled(item.program.is_some(), location)
            .on_disabled_hover_text(tr(NO_LOCATION))
            .clicked()
            && let Some(program) = &item.program
        {
            open_location(&program.path);
            ui.close();
        }
    }

    fn process_entries(&self, ui: &mut Ui, item: &Item) -> Option<Event> {
        let mut event = None;
        if let Some(name) = &item.process
            && ui.button(tr("Show in Processes")).clicked()
        {
            event = Some(Event::ShowInProcesses(name.clone(), item.host));
            ui.close();
        }
        if let Some(name) = item.process.as_ref().filter(|_| !self.recorded) {
            if ui.button(tr("Pop-out monitor")).clicked() {
                event = Some(Event::PopOut(name.clone(), item.host));
                ui.close();
            }
            if self.can_ask && ui.button(tr("Ask AI…")).clicked() {
                event = Some(Event::Ask(item.name.clone()));
                ui.close();
            }
        }
        event
    }

    /// What a service does now, and whether it just runs. `None` for anything else.
    fn state<'a>(&'a self, item: &'a Item) -> Option<(&'a str, bool)> {
        let first = item.services.first()?;
        let changing = self.busy.as_ref().filter(|(name, _)| {
            let mut services = item.services.iter();
            services.any(|service| service.name == *name)
        });
        Some(match changing {
            Some((_, state)) => (state, false),
            None => (&item.cells.first()?.text, first.state == RUNNING),
        })
    }

    fn action_bar(&mut self, ui: &mut Ui, item: &Item, icons: &mut Icons) -> Option<Event> {
        if self.actions_hidden {
            actions_strip(ui, &item.name, &item.detail, &mut self.actions_hidden);
            return None;
        }
        let mut event = None;
        actions_bar(ui, |ui| {
            actions_switch(ui, &mut self.actions_hidden);
            ui.separator();
            let [copy, properties] = common_actions(ui, |ui| event = self.menu(ui, item, false));
            if copy {
                ui.ctx().copy_text(as_text(item));
            }
            self.properties |= properties;
            let palette = theme::palette(ui);
            let status = self.state(item).map(|(state, running)| {
                let color = if running {
                    palette.header_accent
                } else {
                    palette.header_weak
                };
                (state, color)
            });
            let program = item.program.as_deref();
            icons.show_named(ui, program, &item.name, &item.detail, status);
        });
        event
    }

    fn dialog(&mut self, ui: &mut Ui) {
        let Some(item) = self.selected.as_ref().filter(|_| self.properties) else {
            self.properties = false;
            return;
        };
        let modal = dialog::modal(ui.ctx(), egui::Id::unique(("properties", self.first)));
        let modal = modal.show(ui.ctx(), |ui| {
            ui.set_width(460.0);
            dialog::properties(ui, &item.name, &item.properties, || as_text(item))
        });
        if modal.inner || modal.should_close() {
            self.properties = false;
        }
    }
}

/// Fills the painter's area with a bar for each value, the oldest at the left. Nothing is a thin line, and what is not
/// known leaves a gap.
fn small_bars(painter: &egui::Painter, values: &[f32], color: egui::Color32) {
    let area = painter.clip_rect().shrink(1.0);
    let step = area.width() / values.len().max(1) as f32;
    let peak = values.iter().copied().fold(1.0, f32::max);
    for (index, value) in values.iter().enumerate().filter(|(_, one)| one.is_finite()) {
        let left = area.left() + step * index as f32;
        let height = (area.height() * value / peak).max(1.0);
        let bar = Rect::from_min_max(
            egui::pos2(left, area.bottom() - height),
            egui::pos2(left + (step - 1.0).max(1.0), area.bottom()),
        );
        let color = if *value > 0.0 {
            color
        } else {
            color.gamma_multiply(0.4)
        };
        painter.rect_filled(bar, 0, color);
    }
}

fn as_text(item: &Item) -> String {
    format!("{}\n{}", item.name, dialog::as_text(&item.properties))
}

const TRAFFIC_HELP: &str = mark(
    "Traffic of the program, not of one connection. Only the background service can count it.",
);
/// The first four only where traffic is counted.
const CONNECTION_COLUMNS: [Heading; 6] = [
    (mark("Receive/s"), 84.0, TRAFFIC_HELP),
    (mark("Send/s"), 84.0, TRAFFIC_HELP),
    (mark("Received"), 84.0, TRAFFIC_HELP),
    (mark("Sent"), 84.0, TRAFFIC_HELP),
    ("TCP", 60.0, ""),
    ("UDP", 60.0, ""),
];

const SAVED_TRAFFIC_COLUMNS: [Heading; 3] = [
    (mark("Received"), 84.0, SAVED_HELP),
    (mark("Sent"), 84.0, SAVED_HELP),
    (mark("Share"), 60.0, ""),
];
const SAVED_HELP: &str = mark(
    "App traffic that background collection recorded, including while ResourceMon was closed.",
);
const BARS_HELP: &str = mark(
    "Received and sent traffic in hourly bars, or six-hour bars for seven days. Each app has its own scale. A thin line means no traffic. A gap means nothing was recorded.",
);

/// What programs sent and received in some whole hours, as it was saved.
struct SavedTraffic {
    /// The first hour, counted since 1970.
    from: i64,
    /// Hours in a bar.
    step: usize,
    /// Whether traffic was counted in the time of each bar.
    known: Vec<bool>,
    /// Of the hours in which traffic was counted.
    totals: UsageTotals,
    /// Bytes in both directions in the time of each bar.
    bars: HashMap<Arc<str>, Vec<f32>>,
}

impl SavedTraffic {
    fn read(
        (from, to): (i64, i64),
        mut usage: impl FnMut(i64) -> Result<UsageTotals, String>,
    ) -> Result<Self, String> {
        let step = if to - from > 24 { 6 } else { 1 };
        let hours = usize::try_from(to - from).unwrap_or_default();
        let mut saved = Self {
            from,
            step,
            known: vec![false; hours.div_ceil(step)],
            totals: UsageTotals::default(),
            bars: HashMap::new(),
        };
        for (at, hour) in (from..to).enumerate() {
            let used = usage(hour)?;
            let counted = used.programs.iter();
            let counted = counted.filter_map(|(name, used)| Some((name, used.network()?)));
            for (name, bytes) in counted {
                saved.known[at / step] = true;
                if bytes > 0.0 {
                    let none = || vec![0.0; saved.known.len()];
                    let bars = saved.bars.entry(name.clone()).or_insert_with(none);
                    bars[at / step] += bytes as f32;
                }
            }
            if used.programs.values().any(|used| used.network().is_some()) {
                saved.totals.add(used);
            }
        }
        for bars in saved.bars.values_mut() {
            for (bar, known) in bars.iter_mut().zip(&saved.known) {
                if !known {
                    *bar = f32::NAN;
                }
            }
        }
        Ok(saved)
    }

    /// When most was sent and received, and how much.
    fn busiest(&self, bars: &[f32]) -> Option<String> {
        let known = bars.iter().enumerate().filter(|(_, bar)| **bar > 0.0);
        let (at, bytes) = known.max_by(|a, b| a.1.total_cmp(b.1))?;
        let start = |bar: usize| {
            let hour = self.from + (bar * self.step) as i64;
            measures::time(hour * 3_600_000)
        };
        Some(format!(
            "{} {} – {}, {}",
            format::day(start(at)),
            format::hour(start(at)),
            format::hour(start(at + 1)),
            format::bytes(Some(*bytes as u64))
        ))
    }
}

fn saved_traffic(saved: &SavedTraffic, processes: &[ProcessSample]) -> (Vec<Item>, String) {
    let running = running(processes);
    let used = saved.totals.programs.iter();
    let used: Vec<_> = used
        .filter(|(name, _)| saved.bars.contains_key(*name))
        .collect();
    let sum = |bytes: fn(&Used) -> Option<f64>| -> f64 {
        used.iter().filter_map(|(_, used)| bytes(used)).sum()
    };
    let (received, sent) = (sum(|used| used.received), sum(|used| used.sent));
    if used.is_empty() {
        let none = tr("Background collection recorded no app traffic for this period.");
        return (Vec::new(), none.into());
    }
    let bytes = |value: Option<f64>| format::bytes(value.map(|bytes| bytes as u64));
    let items = used.iter().map(|(name, used)| {
        let share = used
            .network()
            .map(|bytes| bytes / (received + sent) * 100.0);
        let values = [
            (bytes(used.received), used.received),
            (bytes(used.sent), used.sent),
            (format::percent(share.map(|share| share as f32)), share),
        ];
        let bars = &saved.bars[*name];
        let mut properties = vec![(tr("Process").to_owned(), name.to_string())];
        for ((title, ..), (text, _)) in SAVED_TRAFFIC_COLUMNS.iter().zip(&values) {
            properties.push((tr(title).to_owned(), text.clone()));
        }
        properties.extend(saved.busiest(bars).map(|when| (tr("Busiest").into(), when)));
        Item {
            cells: values
                .map(|(text, value)| Cell {
                    text,
                    order: value.unwrap_or(-1.0),
                })
                .into(),
            properties,
            graph: bars.clone(),
            ..used_by(name, used, None, running.get(&***name).copied())
        }
    });
    let note = tf!(
        "  ·  Received {received}, sent {sent} in {time}",
        received = bytes(Some(received)),
        sent = bytes(Some(sent)),
        time = format::spent(Some(saved.totals.seconds))
    );
    (items.collect(), note.trim_start_matches("  ·  ").to_owned())
}

impl Flow<'_> {
    /// The rates and the bytes of a program, received and sent.
    fn of(&self, name: Option<&str>, processes: &[ProcessSample]) -> [Option<f64>; 4] {
        let Some(name) = name else { return [None; 4] };
        let live = self.live.then_some(processes);
        self.traffic.of(name, live, self.until, self.seconds)
    }

    /// What one program or all received and sent, and how much of the time is known.
    fn note(&self, name: Option<&str>) -> Option<String> {
        let total = self.traffic.total(name, self.until, self.seconds)?;
        let [received, sent] = total.map(|bytes| format::bytes(Some(bytes as u64)));
        Some(match self.seconds {
            Some(seconds) => tf!(
                "  ·  Received {received}, sent {sent} in {time}",
                received,
                sent,
                time = format::spent(Some(self.traffic.covered(self.until, seconds)))
            ),
            None => tf!(
                "  ·  Received {received}, sent {sent} since the start",
                received,
                sent
            ),
        })
    }

    /// The traffic of a program over the time, and whom it was connected to, for pasting elsewhere. `time` is that of
    /// `until`.
    fn history(&self, item: &Item, moments: &Moments, time: SystemTime) -> String {
        let name = item.process.as_deref().unwrap_or_default();
        let clock = |elapsed: f64| {
            let before = Duration::try_from_secs_f64(self.until - elapsed).unwrap_or_default();
            format::date_and_time(time - before)
        };
        let mut text = format!("{} · {}\n", item.name, tr("Traffic history"));
        if let Some(program) = &item.program {
            text += &format!("{}\n", program.path);
        }
        text += &format!("{}\n{}\n", item.detail, clock(self.until));
        if let Some(note) = self.note(Some(name)) {
            text += &format!("{}\n", note.trim_start_matches("  ·  "));
        }

        let span = self.seconds.unwrap_or(TRAFFIC_SPAN);
        let width = (span / COPIED_ROWS as f64 / TRAFFIC_STEP).ceil() * TRAFFIC_STEP;
        let parts = (0..(span / width) as u32).rev().map(|part| {
            let end = self.until - f64::from(part) * width;
            let seconds = self.traffic.covered(end, width);
            let bytes = self.traffic.total(Some(name), end, Some(width));
            let bytes = bytes.filter(|_| seconds > 0.0);
            (
                end - width,
                bytes.map(|bytes| bytes.map(|one| one / seconds)),
            )
        });
        let titles = [tr("Time"), tr("Receive/s"), tr("Send/s")];
        text += &format!("\n{}\n", titles.join("\t"));
        for (start, rates) in parts.skip_while(|(_, rates)| rates.is_none()) {
            let [received, sent] = [0, 1].map(|at| format::rate(rates.map(|rates| rates[at])));
            text += &format!("{}\t{received}\t{sent}\n", clock(start));
        }

        let addresses = remote_addresses(name, moments, self.until);
        if addresses.is_empty() {
            return text;
        }
        let about = tr(
            "Remote addresses of up to two minutes, most connections first. The system does not count the traffic of each.",
        );
        let titles = [
            tr("Address"),
            tr("Port"),
            tr("Connections"),
            tr("First seen"),
            tr("Last seen"),
        ];
        text += &format!("\n{about}\n{}\n", titles.join("\t"));
        for (address, seen) in addresses.iter().take(COPIED_ROWS) {
            let ports = seen.ports.iter().take(3).map(u16::to_string);
            let mut ports = ports.collect::<Vec<_>>().join(", ");
            if seen.ports.len() > 3 {
                ports += ", …";
            }
            let count = format::count(seen.connections.len() as u64);
            let (first, last) = (clock(seen.first), clock(seen.last));
            text += &format!("{address}\t{ports}\t{count}\t{first}\t{last}\n");
        }
        let others = addresses.iter().skip(COPIED_ROWS);
        let others: usize = others.map(|(_, seen)| seen.connections.len()).sum();
        if others > 0 {
            text += &format!("{}\t\t{}\n", tr("Others"), format::count(others as u64));
        }
        text
    }
}

/// The connections of a program to one address.
struct Seen {
    ports: BTreeSet<u16>,
    connections: HashSet<(SocketAddr, SocketAddr)>,
    first: f64,
    last: f64,
}

/// Whom a program was connected to in the moments that are kept, those with the most connections first.
fn remote_addresses(name: &str, moments: &Moments, until: f64) -> Vec<(IpAddr, Seen)> {
    let mut addresses = HashMap::new();
    for moment in moments.between(f64::NEG_INFINITY, until) {
        let Some(found) = &moment.connections else {
            continue;
        };
        let programs = by_program(&found.list, &moment.processes());
        let own = programs
            .iter()
            .filter(|one| one.name.as_deref() == Some(name));
        for one in own.flat_map(|program| &program.connections) {
            let Some(remote) = one.remote else { continue };
            let seen = addresses.entry(remote.ip()).or_insert_with(|| Seen {
                ports: BTreeSet::new(),
                connections: HashSet::new(),
                first: moment.elapsed,
                last: moment.elapsed,
            });
            seen.ports.insert(remote.port());
            seen.connections.insert((one.local, remote));
            seen.last = moment.elapsed;
        }
    }
    let mut addresses: Vec<_> = addresses.into_iter().collect();
    addresses.sort_by_key(|(address, seen)| (std::cmp::Reverse(seen.connections.len()), *address));
    addresses
}

fn connection_note(connections: &Connections) -> String {
    let count = |protocol| {
        let all = connections.list.iter();
        format::count(all.filter(|one| one.protocol == protocol).count() as u64)
    };
    let mut note = format!(
        "TCP {}  ·  UDP {}",
        count(Protocol::Tcp),
        count(Protocol::Udp)
    );
    for (complete, name) in [(connections.ipv4, "IPv4"), (connections.ipv6, "IPv6")] {
        if !complete {
            note += &tf!("  ·  {name} could not be read completely", name);
        }
    }
    if connections.own_only {
        note += tr("  ·  only of your own programs");
    }
    note
}

/// The connections of each program.
fn connections(
    connections: &Connections,
    processes: &[ProcessSample],
    flow: &Flow,
) -> (Vec<Item>, String) {
    let programs = by_program(&connections.list, processes);
    let item = |program: Endpoints| {
        let mut members = processes.iter();
        let member = members.find(|process| {
            program.pids.contains(&process.key.pid) && Some(&process.name) == program.name.as_ref()
        });
        let pids: Vec<String> = program.pids.iter().map(u32::to_string).collect();
        let pids = pids.join(", ");
        let mut properties = vec![
            (
                tr("Process").to_owned(),
                text_or_unknown(program.name.as_deref()),
            ),
            ("PID".to_owned(), text_or_unknown(Some(&pids))),
        ];
        let mut cells = Vec::with_capacity(CONNECTION_COLUMNS.len());
        let values = flow.of(program.name.as_deref(), processes);
        for (index, value) in values.into_iter().enumerate() {
            let text = match index {
                0 | 1 => format::rate(value),
                _ => format::bytes(value.map(|bytes| bytes as u64)),
            };
            if flow.traffic.known() {
                properties.push((tr(CONNECTION_COLUMNS[index].0).to_owned(), text.clone()));
            }
            let order = value.unwrap_or(-1.0);
            cells.push(Cell { text, order });
        }
        for protocol in [Protocol::Tcp, Protocol::Udp] {
            let count = program.count(protocol);
            let text = format::count(count as u64);
            properties.push((protocol.name().to_owned(), text.clone()));
            cells.push(Cell {
                text,
                order: count as f64,
            });
        }
        let graph = program.name.as_deref().map(|name| {
            let seconds = flow.seconds.unwrap_or(TRAFFIC_SPAN);
            flow.traffic.rates(name, flow.until, seconds)
        });
        for one in program.connections.iter().take(MAX_LISTED) {
            let mut text = one.local.to_string();
            if let Some(remote) = one.remote {
                text += &tf!(" with {remote}", remote);
            }
            if let Some(state) = one.state {
                text += &format!(", {}", tr(state));
            }
            properties.push((one.protocol.name().to_owned(), text));
        }
        let more = program.connections.len().saturating_sub(MAX_LISTED);
        if more > 0 {
            properties.push((tr("More").to_owned(), format::count(more as u64)));
        }
        Item {
            key: program.name.as_deref().unwrap_or_default().to_owned(),
            name: member.map_or_else(
                || tr("Closed, or owner not known").to_owned(),
                |member| member.title().to_owned(),
            ),
            detail: if pids.is_empty() {
                String::new()
            } else {
                format!("PID {pids}")
            },
            program: member.and_then(|member| member.program.clone()),
            process: program.name,
            cells,
            properties,
            graph: graph.unwrap_or_default(),
            ..Default::default()
        }
    };
    let items = programs.into_iter().map(item).collect();
    let mut note = connection_note(connections);
    note.extend(flow.note(None));
    (items, note)
}

const SERVICE: &str = if JOBS { mark("Job") } else { mark("Service") };
const SERVICE_COLUMNS: [Heading; 4] = [
    (mark("Status"), 80.0, ""),
    ("CPU", 66.0, CPU_HELP),
    (SERVICE_MEMORY, 112.0, ""),
    ("I/O", 84.0, IO_HELP),
];
pub const CPU_HELP: &str = mark("Share of all processors together.");
pub const IO_HELP: &str = mark("Read and write bytes, including file, network and device I/O.");

/// Services, those in one process together.
fn services(
    services: &[Service],
    processes: &[ProcessSample],
    state: Option<&str>,
    workers: bool,
    recent: Option<&Recent>,
) -> (Vec<Item>, String) {
    let groups = service_groups(services, processes, workers);
    let mut shared = 0;
    let mut items = Vec::new();
    for group in &groups {
        let mut states = group.services.iter().map(|service| service.state);
        if state.is_some_and(|state| !states.any(|one| one == state)) {
            continue;
        }
        shared += usize::from(group.services.len() > 1);
        items.push(service(group, processes, recent));
    }
    let running = services.iter().filter(|one| one.state == RUNNING).count();
    let count = format::count(services.len() as u64);
    let running = format::count(running as u64);
    let mut note = if JOBS {
        tf!("Jobs {count}  ·  Running {running}", count, running)
    } else {
        tf!("Services {count}  ·  Running {running}", count, running)
    };
    if shared > 0 {
        note += &tf!(
            "  ·  {shared} rows are processes with several services",
            shared
        );
    }
    (items, note)
}

/// A state is written small in sentences and by the command line, but not where it stands alone.
fn capital(word: &str) -> String {
    let mut letters = word.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

fn service(group: &ServiceGroup, processes: &[ProcessSample], recent: Option<&Recent>) -> Item {
    let first = &group.services[0];
    let start = |service: &Service| {
        let events = if service.triggered {
            tr(", or by an event")
        } else {
            ""
        };
        let start = service.start.map(StartMode::name);
        start.map_or(tr("not known").to_owned(), |start| {
            format!("{}{events}", tr(start))
        })
    };
    let host = group.processes.first().map(|at| &processes[*at]);
    let mut properties = Vec::new();
    let mut add = |name: &str, value: String| properties.push((name.to_owned(), value));
    for service in &group.services {
        add(tr(SERVICE), format!("{} ({})", service.title, service.name));
        add(tr("Status"), capital(tr(service.state)));
        if !JOBS {
            add(tr("Starts"), start(service));
        }
    }
    if let Some(host) = host {
        add(
            tr("Process"),
            format!("{} (PID {})", host.name, host.key.pid),
        );
        for at in group.processes.iter().skip(1).take(MAX_LISTED) {
            let worker = &processes[*at];
            add(
                tr("Worker"),
                format!("{} (PID {})", worker.title(), worker.key.pid),
            );
        }
    }
    let mut detail = match (first.pid, host) {
        (Some(pid), Some(host)) => format!("{} · PID {pid}", host.name),
        (Some(pid), None) => format!("PID {pid}"),
        (None, _) => first.name.clone(),
    };
    let starts = |service| {
        if JOBS {
            String::new()
        } else {
            tf!(" · starts {start}", start = start(service))
        }
    };
    detail += &starts(first);
    let mut cells = vec![Cell {
        text: capital(tr(first.state)),
        order: f64::from(u8::from(!first.startable())),
    }];
    let of = |usage: &Usage| {
        [SortKey::Cpu, SortKey::Memory, SortKey::Io].map(|key| {
            let value = key.value(usage);
            let text = format::usage_text(key, value);
            let order = value.unwrap_or(-1.0);
            Cell { text, order }
        })
    };
    let names = [
        key_name(SortKey::Cpu),
        tr(SERVICE_MEMORY),
        key_name(SortKey::Io),
    ];
    for (name, cell) in names.into_iter().zip(of(&group.usage)) {
        add(name, cell.text.clone());
        cells.push(cell);
    }
    let graph = |places: &[usize]| {
        let keys = places.iter().map(|at| processes[*at].key);
        recent.map_or_else(Vec::new, |recent| recent.values(SortKey::Cpu, keys))
    };
    let mut children = Vec::new();
    if group.services.len() > 1 {
        let mut services: Vec<&Service> = group.services.iter().collect();
        services.sort_by_cached_key(|service| service.title.to_lowercase());
        children.extend(services.into_iter().map(|service| Item {
            key: format!("service {}", service.name),
            name: service.title.clone(),
            detail: format!("{}{}", service.name, starts(service)),
            process: host.map(|host| host.name.clone()),
            host: host.map(|host| host.key),
            // What the process uses cannot be told apart by service.
            cells: vec![Cell {
                text: capital(tr(service.state)),
                order: 0.0,
            }],
            services: vec![service.clone()],
            properties: vec![
                (
                    tr(SERVICE).to_owned(),
                    format!("{} ({})", service.title, service.name),
                ),
                (tr("Status").to_owned(), capital(tr(service.state))),
                (tr("Starts").to_owned(), start(service)),
            ],
            child: true,
            ..Default::default()
        }));
    }
    if group.processes.len() > 1 {
        children.extend(group.processes.iter().take(MAX_LISTED).map(|at| {
            let process = &processes[*at];
            // The memory column is about private memory, which is not in what a process reports as its usage.
            let usage = Usage {
                memory: if JOBS {
                    process.usage.memory
                } else {
                    process.private
                },
                ..process.usage.clone()
            };
            let mut cells = vec![Cell::default()];
            cells.extend(of(&usage));
            let numbers = names.into_iter().zip(&cells[1..]);
            let numbers = numbers.map(|(name, cell)| (name.to_owned(), cell.text.clone()));
            let about = format!("{} (PID {})", process.name, process.key.pid);
            let mut properties = vec![(tr("Process").to_owned(), about)];
            properties.extend(numbers);
            Item {
                key: format!("process {} {}", process.key.pid, process.key.started),
                name: process.title().to_owned(),
                detail: format!("{} · PID {}", process.name, process.key.pid),
                program: process.program.clone(),
                process: Some(process.name.clone()),
                host: Some(process.key),
                graph: graph(&[*at]),
                cells,
                properties,
                child: true,
                ..Default::default()
            }
        }));
    }
    Item {
        // The process can be another one after a restart.
        key: first.name.clone(),
        name: match group.services.len() {
            1 => first.title.clone(),
            count => tf!(
                "{title} and {count} more",
                title = first.title,
                count = count - 1
            ),
        },
        detail,
        program: host.and_then(|host| host.program.clone()),
        process: host.map(|host| host.name.clone()),
        host: host.map(|host| host.key),
        services: group.services.clone(),
        cells,
        properties,
        graph: graph(&group.processes),
        children,
        ..Default::default()
    }
}

const USAGE_COLUMNS: [Heading; 7] = [
    (
        mark("CPU time"),
        84.0,
        mark(
            "Processor time across all its processes. With several busy cores it grows faster than the clock.",
        ),
    ),
    (
        mark("Share"),
        60.0,
        mark("Its part of all the time that the processor was busy."),
    ),
    ("I/O", 80.0, IO_HELP),
    (mark("Network"), 80.0, TRAFFIC_HELP),
    (
        mark("GPU time"),
        84.0,
        mark("Time its busiest GPU engine was busy."),
    ),
    (
        mark("Processes"),
        74.0,
        mark("How many of its processes ran in this time."),
    ),
    (mark("Last active"), 80.0, ""),
];

/// How many processes each program has, and one of them.
fn running(processes: &[ProcessSample]) -> HashMap<&str, (usize, &ProcessSample)> {
    let mut running: HashMap<&str, (usize, &ProcessSample)> = HashMap::new();
    for process in processes {
        running.entry(&process.name).or_insert((0, process)).0 += 1;
    }
    running
}

fn usage(totals: &UsageTotals, processes: &[ProcessSample], about: &str) -> (Vec<Item>, String) {
    let running = running(processes);
    let programs = totals.programs.iter();
    let items = programs.map(|(name, used)| {
        let running = running.get(&**name).copied();
        used_by(name, used, totals.share(used), running)
    });
    let note = tf!(
        "{about}, observed for {time}  ·  Busy {busy}  ·  Not attributed {rest}",
        about,
        time = format::spent(Some(totals.seconds)),
        busy = format::spent(Some(totals.busy)),
        rest = format::spent(Some(totals.unattributed()))
    );
    (items.collect(), note)
}

fn used_by(
    name: &Arc<str>,
    used: &Used,
    share: Option<f64>,
    running: Option<(usize, &ProcessSample)>,
) -> Item {
    let last = used.last.map(measures::time);
    let recent = last.is_some_and(dates::is_today);
    let last_text = |full: bool| match last {
        None => format::MISSING.to_owned(),
        Some(last) if full => format::date_and_time(last),
        Some(last) if recent => format::time(last),
        Some(last) => format::day(last),
    };
    let share_text = format::percent(share.map(|share| share as f32));
    let values = [
        (format::spent(used.cpu), used.cpu.unwrap_or(-1.0)),
        (share_text, used.cpu.unwrap_or(-1.0)),
        (
            format::bytes(used.io.map(|bytes| bytes as u64)),
            used.io.unwrap_or(-1.0),
        ),
        (
            format::bytes(used.network().map(|bytes| bytes as u64)),
            used.network().unwrap_or(-1.0),
        ),
        (format::spent(used.gpu), used.gpu.unwrap_or(-1.0)),
        (format::count(used.processes.into()), used.processes.into()),
        (last_text(false), used.last.map_or(-1.0, |last| last as f64)),
    ];
    let count = running.map_or(0, |(count, _)| count);
    let names = USAGE_COLUMNS.iter().map(|(name, ..)| tr(name).to_owned());
    let mut properties: Vec<_> = names
        .zip(values.iter().map(|(text, _)| text.clone()))
        .collect();
    properties[6].1 = last_text(true);
    properties.insert(0, (tr("Process").to_owned(), name.to_string()));
    properties.push((tr("Running").to_owned(), format::count(count as u64)));
    Item {
        key: name.to_string(),
        name: running.map_or(&**name, |(_, one)| one.title()).to_owned(),
        detail: match count {
            _ if **name == *OTHERS => String::new(),
            0 => tr("not running").to_owned(),
            count => tf!("{name} · {count} running", name, count),
        },
        program: running.and_then(|(_, one)| one.program.clone()),
        process: running.map(|_| name.clone()),
        cells: values.map(|(text, order)| Cell { text, order }).into(),
        properties,
        ..Default::default()
    }
}

const STARTUP_COLUMNS: [Heading; 3] = [
    (mark("State"), 80.0, ""),
    (
        mark("Observed load"),
        170.0,
        mark(
            "What the app used in the first two minutes after ResourceMon started. That is its cost at sign-in if both start then.",
        ),
    ),
    (mark("Starts from"), 190.0, ""),
];

/// Which startup apps to show, and what the system says about those.
pub const STARTUP_STATES: [(&str, Option<Option<bool>>); 4] = [
    (mark("All"), None),
    (mark("Enabled"), Some(Some(true))),
    (mark("Disabled"), Some(Some(false))),
    (mark("Not known"), Some(None)),
];

fn startup(
    startup: &Startup,
    windows_tasks: bool,
    state: Option<Option<bool>>,
    processes: &[ProcessSample],
    load: &StartLoad,
) -> (Vec<Item>, String) {
    let shown = startup.apps.iter();
    let shown = shown.filter(|app| windows_tasks || !app.source.is_of_system());
    let apps: Vec<&StartupApp> = shown.collect();
    let count = |state| {
        let some = apps.iter().filter(|app| app.enabled == state).count();
        format::count(some as u64)
    };
    let mut note = tf!(
        "Enabled {count}  ·  Disabled {disabled}",
        count = count(Some(true)),
        disabled = count(Some(false))
    );
    for source in &startup.incomplete {
        note += &tf!(
            "  ·  {name} could not be read completely",
            name = tr(source.name())
        );
    }
    if JOBS {
        note += tr("  ·  Login Items are not listed");
    }
    let shown = apps.into_iter();
    let shown = shown.filter(|app| state.is_none_or(|state| app.enabled == state));
    let item = |app| startup_app(app, processes, load);
    (shown.map(item).collect(), note)
}

fn startup_app(app: &StartupApp, processes: &[ProcessSample], load: &StartLoad) -> Item {
    // Only when it runs, and from the same file.
    let process = processes.iter().find(|process| {
        let paths = process.program.as_ref().zip(app.program.as_ref());
        paths.is_some_and(|(one, other)| one.path.eq_ignore_ascii_case(&other.path))
    });
    let (state, order) = match app.enabled {
        Some(true) => (tr("enabled"), 2.0),
        None => (tr("not known"), 1.0),
        Some(false) => (tr("disabled"), 0.0),
    };
    let program = app.program.as_deref();
    let used = program.and_then(|program| load.of(&program.path));
    let load = used.map_or(format::MISSING.to_owned(), |used| {
        let (time, bytes) = (used.cpu, used.io.map(|bytes| bytes as u64));
        format!("CPU {} · I/O {}", format::spent(time), format::bytes(bytes))
    });
    let publisher = program.and_then(|program| program.publisher.as_deref());
    let version = program.and_then(|program| program.version.as_deref());
    let properties = [
        (tr("State"), state.to_owned()),
        (tr("Observed load"), load.clone()),
        (tr("Starts from"), tr(app.source.name()).to_owned()),
        (tr("Publisher"), text_or_unknown(publisher)),
        (tr("Version"), text_or_unknown(version)),
        (
            tr("File"),
            text_or_unknown(program.map(|program| &*program.path)),
        ),
        (tr("Command"), text_or_unknown(Some(&app.command))),
    ];
    let cell = |text: &str, order| Cell {
        text: text.to_owned(),
        order,
    };
    Item {
        key: format!("{} {} {}", app.source.name(), app.name, app.command),
        name: app.name.clone(),
        detail: publisher.unwrap_or_default().to_owned(),
        program: app.program.clone(),
        process: process.map(|process| process.name.clone()),
        cells: vec![
            cell(state, order),
            cell(&load, used.and_then(|used| used.cpu).unwrap_or(-1.0)),
            // In the order in which the places are declared.
            cell(tr(app.source.name()), f64::from(app.source as u8)),
        ],
        properties: properties
            .map(|(name, value)| (name.to_owned(), value))
            .into(),
        ..Default::default()
    }
}

fn windows_tasks(startup: &Startup) -> usize {
    let tasks = startup.apps.iter();
    let tasks = tasks.filter(|app| app.source.is_of_system());
    tasks.count()
}

fn key_name(key: SortKey) -> &'static str {
    match key {
        SortKey::Cpu => "CPU",
        SortKey::Memory => tr("Memory"),
        _ => "I/O",
    }
}

fn text_or_unknown(text: Option<&str>) -> String {
    let text = text.filter(|text| !text.is_empty());
    text.unwrap_or(tr("Not known")).to_owned()
}

#[cfg(test)]
mod tests {
    use resourcemon_core::StartupSource;

    use super::*;
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };

    #[test]
    fn services_follow_the_processes_and_startup_is_last() {
        let names: Vec<_> = Tab::available().map(|(_, name)| name).collect();
        let expected: &[&str] = if cfg!(windows) {
            &[
                "Processes",
                "Services",
                "Connections",
                "Usage",
                "Startup apps",
            ]
        } else {
            &["Processes", "Jobs", "Connections", "Usage", "Startup apps"]
        };
        assert_eq!(names, expected);
    }

    /// A service that does not exist, so that no mistake here can change a real one.
    #[test]
    fn a_service_stops_only_after_a_question() {
        let service = Service {
            name: "ResourceMonNoSuchService".into(),
            title: "Example".into(),
            state: RUNNING,
            pid: Some(1),
            start: None,
            triggered: false,
            stoppable: true,
        };
        let mut harness = Harness::new_ui_state(
            |ui, (activity, service, live): &mut (Activity, Service, bool)| {
                if ui.ctx().cumulative_pass_nr() == 0 {
                    theme::install_fonts(ui.ctx());
                    return;
                }
                if let Some(Event::Service(service, action)) = service_menu(ui, service, *live) {
                    activity.asked = Some((service, action, None));
                }
                activity.change_service(ui);
            },
            (Activity::default(), service, false),
        );
        let stop = harness.get_by_label("Stop service…");
        assert!(stop.accesskit_node().is_disabled(), "it is long ago");
        harness.state_mut().2 = true;
        harness.run();
        let start = harness.get_by_label("Start service");
        assert!(start.accesskit_node().is_disabled(), "it runs already");
        harness.get_by_label("Restart service…").click();
        harness.run();
        harness.get_by_label("Restart Example?");
        harness.get_by_label("Cancel").click();
        harness.run();
        assert!(harness.query_by_label("Restart Example?").is_none());
        assert!(!harness.state().0.acting.running());
        harness.state_mut().0.problem = Some("Example was not stopped.".into());
        harness.run();
        harness.get_by_label("Close").click();
        harness.run();
        assert!(harness.state().0.problem.is_none());
    }

    /// The slash makes the name invalid, so each request is refused before anything runs.
    #[test]
    fn a_refused_service_action_is_explained_and_a_second_one_waits() {
        let service = Service {
            name: "ResourceMon/NoSuchService".into(),
            title: "Example".into(),
            state: RUNNING,
            pid: Some(1),
            start: None,
            triggered: false,
            stoppable: true,
        };
        let mut harness = Harness::new_ui_state(
            |ui, activity: &mut Activity| {
                if ui.ctx().cumulative_pass_nr() == 0 {
                    theme::install_fonts(ui.ctx());
                    return;
                }
                activity.change_service(ui);
            },
            Activity::default(),
        );
        let wait = |harness: &mut Harness<Activity>| {
            for _ in 0..500 {
                // Work that ends during the frames asks for more of them.
                let _ = harness.try_run();
                if !harness.state().acting.running() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("it took too long");
        };
        for (action, question, problem) in [
            (ServiceAction::Start, None, "Example was not started: "),
            (
                ServiceAction::Stop,
                Some(("Stop Example?", "Stop service")),
                "Example was not stopped: ",
            ),
            (
                ServiceAction::Restart,
                Some(("Restart Example?", "Restart service")),
                "Example was not restarted: ",
            ),
        ] {
            harness.state_mut().asked = Some((service.clone(), action, None));
            if let Some((title, button)) = question {
                harness.run();
                harness.get_by_label(title);
                assert!(!harness.state().acting.running(), "nobody agreed yet");
                harness.get_by_label(button).click();
            }
            harness.step();
            wait(&mut harness);
            harness.run();
            harness.get_by_label_contains(problem);
            assert!(harness.state().changing.is_none());
            harness.get_by_label("Close").click();
            harness.run();
            assert!(harness.query_by_label_contains(problem).is_none());
        }

        let (finish, finished) = std::sync::mpsc::channel();
        let ctx = harness.ctx.clone();
        let activity = harness.state_mut();
        activity.services.read_at = Some(Instant::now());
        activity.acting.start(&ctx, move || {
            finished.recv().map_err(|error| error.to_string())
        });
        activity.asked = Some((service, ServiceAction::Stop, None));
        harness.run();
        assert!(harness.query_by_label("Stop Example?").is_none());
        assert!(harness.state().asked.is_none(), "it does not come later");
        finish.send(()).unwrap();
        wait(&mut harness);
        assert!(harness.state().problem.is_none());
        assert!(harness.state().services.read_at.is_none(), "read again");
    }

    fn item(name: &str, order: f64) -> Item {
        Item {
            key: name.into(),
            name: name.into(),
            cells: vec![Cell {
                text: String::new(),
                order,
            }],
            properties: vec![("Port".into(), format!("80{order}"))],
            ..Default::default()
        }
    }

    #[test]
    fn services_in_one_process_are_one_row() {
        let make = |name: &str, pid| Service {
            name: name.into(),
            title: format!("The {name}"),
            state: if pid == Some(5) { RUNNING } else { STOPPED },
            pid,
            start: Some(StartMode::Automatic),
            triggered: true,
            stoppable: true,
        };
        let all = [make("a", Some(5)), make("b", Some(5)), make("c", None)];
        let (items, note) = services(&all, &[], None, true, None);
        assert_eq!(items[0].name, "The a and 1 more");
        assert_eq!(items[0].cells[2].text, format::MISSING);
        assert_eq!(items[0].cells[0].text, "Running");
        let starts = if JOBS {
            ""
        } else {
            " · starts automatic, or by an event"
        };
        assert_eq!(items[1].detail, format!("c{starts}"));
        assert!(note.contains("Running 2"), "{note}");
        assert_eq!(services(&all, &[], Some(STOPPED), true, None).0.len(), 1);
    }

    #[test]
    fn the_selected_service_is_followed_when_it_stops_and_left_when_it_is_filtered_out() {
        let make = |name: &str, state, pid| Service {
            name: name.into(),
            title: format!("The {name}"),
            state,
            pid,
            start: None,
            triggered: false,
            stoppable: state == RUNNING,
        };
        let running = [make("a", RUNNING, Some(5)), make("b", RUNNING, Some(5))];
        let stopped = [make("a", RUNNING, Some(5)), make("b", STOPPED, None)];
        let page = ListPage::new("Service", &SERVICE_COLUMNS, 1).with_pins();
        let items = |all: &[Service], state| services(all, &[], state, true, None).0;
        let mut harness = Harness::builder()
            .with_size(vec2(1_000.0, 500.0))
            .build_ui_state(
                |ui, (page, items): &mut (ListPage, Vec<Item>)| {
                    if ui.ctx().cumulative_pass_nr() == 0 {
                        theme::install_fonts(ui.ctx());
                        return;
                    }
                    page.show(ui, items, 0, &mut Icons::default(), "");
                },
                (page, items(&running, None)),
            );
        let (page, shown) = harness.state_mut();
        page.selected = Some(shown[0].children[1].clone());
        *shown = items(&stopped, None);
        harness.run_steps(3);
        let selected = harness.state().0.selected.as_ref().unwrap();
        assert_eq!((&*selected.key, selected.services[0].state), ("b", STOPPED));
        harness.state_mut().1 = items(&stopped, Some(RUNNING));
        harness.run_steps(3);
        assert!(harness.state().0.selected.is_none());
    }

    #[test]
    fn a_shared_process_opens_to_its_services() {
        let make = |name: &str| Service {
            name: name.into(),
            title: format!("The {name}"),
            state: RUNNING,
            pid: Some(5),
            start: None,
            triggered: false,
            stoppable: true,
        };
        let (items, _) = services(&[make("a"), make("b")], &[], None, true, None);
        let page = ListPage::new("Service", &SERVICE_COLUMNS, 1).with_pins();
        let mut harness = Harness::builder()
            .with_size(vec2(1_000.0, 500.0))
            .build_ui_state(
                move |ui, (page, event): &mut (ListPage, Option<Event>)| {
                    if ui.ctx().cumulative_pass_nr() == 0 {
                        theme::install_fonts(ui.ctx());
                        return;
                    }
                    let shown = page.show(ui, &items, 0, &mut Icons::default(), "");
                    *event = shown.or(event.take());
                },
                (page, None),
            );
        harness.run_steps(3);
        assert!(harness.query_by_label("The b").is_none());
        harness.get_by_label("The a and 1 more").click();
        harness.run();
        harness.key_press(Key::ArrowRight);
        harness.run();
        harness.get_by_label("The b");
        harness.key_press(Key::ArrowLeft);
        harness.run();
        assert!(harness.query_by_label("The b").is_none());
        harness.get_by_label_contains("Open branch: ").click();
        harness.run();
        harness.get_by_label("The b").click();
        harness.run();
        harness.get_by_label("More").click();
        harness.run();
        // One service has its own menu, not that of all in the process. Jobs cannot be stopped here.
        let stop = harness.query_by_label("Stop service…");
        assert_eq!(stop.is_none(), JOBS);
        // Only Windows tells when a service stops.
        if captures::is_measured(Metric::ServiceStop) {
            harness.get_by_label("Add auto capture rule…").click();
            harness.run();
            let event = harness.state_mut().1.take();
            assert!(matches!(event, Some(Event::Watch(Metric::ServiceStop, name)) if name == "b"));
        } else {
            assert!(harness.query_by_label("Add auto capture rule…").is_none());
            harness.key_press(Key::Escape);
            harness.run();
        }

        // While one changes, its rows say so, and nothing else can be asked for.
        harness.state_mut().0.busy = Some(("b".into(), "Stopping"));
        harness.run();
        assert_eq!(
            harness.query_all_by_label("Stopping").count(),
            3,
            "both rows and the bar below"
        );
        harness.get_by_label("More").click();
        harness.run();
        let stop = harness.query_by_label("Stop service…");
        assert!(stop.is_none_or(|stop| stop.accesskit_node().is_disabled()));
    }

    #[test]
    fn connections_show_traffic_where_it_is_counted() {
        let mut process = ProcessSample {
            name: "a.exe".into(),
            windowed: Some(true),
            ..Default::default()
        };
        process.key.pid = 7;
        let found = Connections {
            list: vec![resourcemon_core::Connection {
                pid: Some(7),
                ..connection()
            }],
            ..Default::default()
        };
        let mut activity = Activity::default();
        let second = Duration::from_secs(1);
        let mut count = |activity: &mut Activity, elapsed: f64, rate: Option<f64>| {
            process.usage.received = rate;
            let sample = SystemSample {
                elapsed,
                ..Default::default()
            };
            let ctx = egui::Context::default();
            let all = std::slice::from_ref(&process);
            let info = SystemInfo::default();
            activity.observe(&ctx, &sample, Some(all), &info, second);
            let (mut items, note) = connections(&found, all, &activity.flow(elapsed, true));
            mark_apps(&mut items, &activity.windowed);
            (items.remove(0), note)
        };
        let (item, _) = count(&mut activity, 0.0, None);
        assert_eq!(item.cells[2].text, format::MISSING, "not zero");
        assert!(item.graph.is_empty() && item.windowed);
        for elapsed in 1..10 {
            count(&mut activity, elapsed.into(), Some(1_024.0));
        }
        let (item, note) = count(&mut activity, 10.0, Some(1_024.0));
        assert_eq!(item.cells[0].text, "1.0 KB/s");
        assert_eq!(item.cells[2].text, "10.0 KiB");
        assert_eq!(item.cells[3].text, "0 B");
        assert_eq!(item.graph.len(), 3);
        assert!(
            note.contains("Received 10.0 KiB, sent 0 B in 10.0 s"),
            "{note}"
        );
        // Ten seconds ago there was less.
        let past = activity.flow(4.0, false).of(Some("a.exe"), &[]);
        assert_eq!(past[2], Some(4.0 * 1_024.0));
    }

    #[test]
    fn a_traffic_history_tells_rates_and_addresses() {
        let mut process = ProcessSample {
            name: "a.exe".into(),
            ..Default::default()
        };
        process.key.pid = 7;
        process.usage.received = Some(1_024.0);
        let all = std::slice::from_ref(&process);
        let mut activity = Activity::default();
        for elapsed in 0..60 {
            let second = Duration::from_secs(1);
            activity.traffic.observe(elapsed.into(), Some(all), second);
        }
        let to = |remote: &str| resourcemon_core::Connection {
            pid: Some(7),
            remote: Some(remote.parse().unwrap()),
            ..connection()
        };
        for (elapsed, list) in [
            (50.0, vec![to("192.0.2.1:443"), to("192.0.2.2:443")]),
            (55.0, vec![to("192.0.2.2:443"), to("192.0.2.2:80")]),
            // After the moment that is copied.
            (65.0, vec![to("192.0.2.3:443")]),
        ] {
            let mut moment = Moment::new(elapsed, None, all);
            let connections = Connections {
                list,
                ..Default::default()
            };
            moment.connections = Some(connections);
            activity.moments.push(moment);
        }
        let item = Item {
            process: Some("a.exe".into()),
            detail: "PID 7".into(),
            ..item("A program", 1.0)
        };
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(86_400);
        let text = activity
            .flow(59.0, false)
            .history(&item, &activity.moments, time);
        assert!(
            text.starts_with("A program · Traffic history\nPID 7\n"),
            "{text}"
        );
        assert!(text.contains("Received 60.0 KiB, sent 0 B in"), "{text}");
        assert_eq!(text.matches("\t1.0 KB/s\t0 B/s\n").count(), 2, "{text}");
        let two = text.find("192.0.2.2\t80, 443\t2\t").expect(&text);
        let one = text.find("192.0.2.1\t443\t1\t").expect(&text);
        assert!(two < one && !text.contains("192.0.2.3"), "{text}");
    }

    fn connection() -> resourcemon_core::Connection {
        resourcemon_core::Connection {
            protocol: Protocol::Tcp,
            local: "127.0.0.1:80".parse().unwrap(),
            remote: None,
            state: None,
            pid: None,
        }
    }

    #[test]
    fn a_column_without_readings_does_not_sort() {
        let mut page = ListPage::new("Program", &CONNECTION_COLUMNS, 0);
        page.hidden = 4;
        assert_eq!(page.sorted(), Some(4));
        page.hidden = 0;
        assert_eq!(page.sorted(), Some(0), "the choice is back");
    }

    #[test]
    fn the_load_of_the_start_is_kept_by_file() {
        let process = |name: &str, path: &str| ProcessSample {
            name: name.into(),
            program: Some(Arc::new(Program {
                path: path.into(),
                ..Default::default()
            })),
            ..Default::default()
        };
        let all = [
            process("a.exe", "C:\\a.exe"),
            process("b.exe", "C:\\1\\b.exe"),
            process("b.exe", "C:\\2\\b.exe"),
        ];
        let mut totals = UsageTotals::default();
        for name in ["a.exe", "b.exe"] {
            totals.programs.entry(name.into()).or_default().cpu = Some(3.0);
        }
        let mut load = StartLoad::default();
        load.observe(5.0, &all, &totals);
        load.observe(124.0, &all, &totals);
        assert!(load.of("C:\\a.exe").is_none(), "it is not over");
        load.observe(125.0, &all, &totals);
        assert_eq!(load.of("c:\\A.exe").unwrap().cpu, Some(3.0));
        assert!(load.of("C:\\1\\b.exe").is_none(), "it may be the other one");
        totals.programs.get_mut("a.exe").unwrap().cpu = Some(9.0);
        load.observe(300.0, &all, &totals);
        assert_eq!(load.of("C:\\a.exe").unwrap().cpu, Some(3.0));
    }

    #[test]
    fn usage_names_programs_that_run_and_those_that_ended() {
        let used = |cpu, last| Used {
            cpu: Some(cpu),
            processes: 3,
            last,
            ..Default::default()
        };
        let programs = [("a.exe", used(30.0, Some(0))), ("b.exe", used(90.0, None))];
        let totals = UsageTotals {
            seconds: 60.0,
            busy: 200.0,
            programs: programs.map(|(name, used)| (name.into(), used)).into(),
        };
        let running = ProcessSample {
            name: "a.exe".into(),
            ..Default::default()
        };
        let (mut items, note) = usage(&totals, &[running.clone(), running], "Now");
        items.sort_by(|a, b| a.key.cmp(&b.key));
        assert_eq!(items[0].detail, "a.exe · 2 running");
        assert_eq!(
            (&*items[1].detail, &items[1].process),
            ("not running", &None)
        );
        let texts: Vec<_> = items[1].cells.iter().map(|cell| &*cell.text).collect();
        assert_eq!(texts[..2], ["1 min 30 s", "45.0%"]);
        assert_eq!([texts[3], texts[4], texts[6]], [format::MISSING; 3]);
        assert!(note.contains("Not attributed 1 min 20 s"), "{note}");
        assert!(Period::Session.hours(dates::today()).is_none());
        for (period, _) in &Period::ALL[1..] {
            assert!(period.hours(dates::today()).unwrap().is_ok());
        }
    }

    #[test]
    fn a_period_of_days_begins_with_today() {
        let long_ago = dates::days_before(dates::today(), 5);
        let page = Activity {
            ending: long_ago,
            ..Default::default()
        };
        let mut harness = Harness::new_ui_state(
            |ui, page: &mut Activity| {
                page.usage_options(ui);
            },
            page,
        );
        let choose = |harness: &mut Harness<Activity>, period| {
            harness
                .get_by_role_and_label(egui::accesskit::Role::ComboBox, "Period")
                .click();
            harness.run();
            harness.get_by_label(period).click();
            harness.run();
        };
        choose(&mut harness, "Day");
        assert_eq!(harness.state().ending, dates::today());
        // Between periods of days the chosen one stays.
        harness.state_mut().ending = long_ago;
        choose(&mut harness, "7 days");
        assert_eq!(harness.state().ending, long_ago);
    }

    #[test]
    fn saved_traffic_tells_none_from_not_counted() {
        let hour = |received: Option<f64>| UsageTotals {
            seconds: 3_600.0,
            programs: [
                ("a.exe", received),
                ("b.exe", received.map(|bytes| bytes * 3.0)),
                ("quiet.exe", received.map(|_| 0.0)),
            ]
            .map(|(name, received)| {
                let used = Used {
                    received,
                    sent: received.map(|_| 0.0),
                    ..Default::default()
                };
                (name.into(), used)
            })
            .into(),
            ..Default::default()
        };
        let read = |hours: i64| {
            SavedTraffic::read((100, 100 + hours), |at| {
                Ok(match at {
                    100 => hour(Some(1_024.0)),
                    101 => hour(Some(0.0)),
                    // Nobody counted.
                    102 => hour(None),
                    _ => UsageTotals::default(),
                })
            })
            .unwrap()
        };
        let saved = read(12);
        assert_eq!(saved.known.len(), 12);
        let (mut items, note) = saved_traffic(&saved, &[]);
        items.sort_by(|a, b| a.key.cmp(&b.key));
        assert_eq!(items.len(), 2, "without the quiet one");
        let texts = items[0].cells.iter().map(|cell| &*cell.text);
        assert_eq!(texts.collect::<Vec<_>>(), ["1.0 KiB", "0 B", "25.0%"]);
        assert_eq!(items[0].graph[..2], [1_024.0, 0.0]);
        assert!(items[0].graph[2..].iter().all(|bar| bar.is_nan()));
        assert!(
            items[0]
                .properties
                .iter()
                .any(|(name, _)| name == "Busiest")
        );
        assert_eq!(note, "Received 4.0 KiB, sent 0 B in 2 h 00 min");
        assert_eq!(read(168).known.len(), 28, "bars of six hours");
        let nothing = SavedTraffic::read((0, 12), |_| Ok(hour(None))).unwrap();
        assert!(saved_traffic(&nothing, &[]).0.is_empty());
        assert!(SavedTraffic::read((0, 12), |_| Err("no".into())).is_err());
    }

    #[test]
    fn tasks_of_windows_are_listed_only_when_asked() {
        let app = |name: &str, source, enabled| StartupApp {
            name: name.into(),
            source,
            enabled,
            command: "a.exe -x".into(),
            program: None,
        };
        let found = Startup {
            apps: vec![
                app("a", StartupSource::UserRun, None),
                app("b", StartupSource::WindowsTask, Some(false)),
            ],
            incomplete: vec![StartupSource::Task],
        };
        let (items, note) = startup(&found, false, None, &[], &StartLoad::default());
        assert_eq!((items.len(), &*items[0].cells[0].text), (1, "not known"));
        assert!(
            note.contains("Disabled 0") && note.contains("scheduled task could"),
            "{note}"
        );
        assert!(
            items[0]
                .properties
                .contains(&("Command".into(), "a.exe -x".into()))
        );
        assert_eq!(
            startup(&found, true, None, &[], &StartLoad::default())
                .0
                .len(),
            2
        );
        for (state, name) in [(Some(false), "b"), (None, "a")] {
            let (items, note) = startup(&found, true, Some(state), &[], &StartLoad::default());
            assert_eq!((items.len(), &*items[0].name), (1, name));
            assert!(note.contains("Disabled 1"), "all are counted: {note}");
        }
    }

    #[test]
    fn the_lists_of_a_past_moment_come_back() {
        let mut history = History::new(Duration::from_secs(600));
        let process = ProcessSample {
            key: ProcessKey { pid: 7, started: 1 },
            name: "host.exe".into(),
            private: Some(1 << 20),
            usage: resourcemon_core::Usage {
                cpu: Some(10.0),
                ..Default::default()
            },
            ..Default::default()
        };
        for second in 0..200_u32 {
            let mut sample = SystemSample {
                elapsed: second.into(),
                time: Some(SystemTime::now()),
                apps: resourcemon_core::Apps::new(std::slice::from_ref(&process)),
                ..Default::default()
            };
            sample.cpu.total = Some(50.0);
            history.push(sample, Duration::from_secs(1));
        }
        let service = Service {
            name: "host".into(),
            title: "The host".into(),
            state: RUNNING,
            pid: Some(7),
            start: None,
            triggered: false,
            stoppable: true,
        };
        let mut activity = Activity::default();
        let mut moment = Moment::new(150.0, None, &[process]);
        moment.services = Some([service].into());
        activity.moments.push(moment);
        let around = Around {
            processes: &[],
            recent: &Recent::default(),
            interval: Duration::from_secs(1),
            folder: None,
        };
        let at = |tab, second: f64| {
            let recorded = Recorded {
                history: &history,
                sample: history.nearest(second).unwrap(),
                seconds: 60.0,
            };
            activity.recorded(tab, recorded, &around)
        };
        let (items, _) = at(Tab::Services, 152.0).unwrap();
        assert_eq!(
            (&*items[0].name, &*items[0].cells[2].text),
            ("The host", "1.0 MiB")
        );
        assert!(at(Tab::Services, 60.0).is_none(), "too long ago");
        assert!(at(Tab::Connections, 150.0).is_none(), "could not be read");
        assert!(at(Tab::Startup, 150.0).is_none());
        let (items, _) = at(Tab::Usage, 60.0).unwrap();
        assert_eq!(items[0].key, "host.exe");

        let mut icons = Icons::default();
        let mut harness = Harness::new_ui_state(
            |ui, (tab, second): &mut (Tab, f64)| {
                if ui.ctx().cumulative_pass_nr() == 0 {
                    theme::install_fonts(ui.ctx());
                    return;
                }
                let recorded = Recorded {
                    history: &history,
                    sample: history.nearest(*second).unwrap(),
                    seconds: 60.0,
                };
                activity.show_past(ui, *tab, recorded, &around, 0, &mut icons);
            },
            (Tab::Services, 152.0),
        );
        for (tab, second, text) in [
            (Tab::Services, 152.0, "The host"),
            (Tab::Services, 60.0, "This list was not kept"),
            (Tab::Connections, 152.0, "This list was not kept"),
            (Tab::Usage, 60.0, "host.exe"),
            (Tab::Startup, 152.0, "This list is not kept in history"),
        ] {
            *harness.state_mut() = (tab, second);
            harness.run_steps(3);
            let found = harness.query_all_by_label_contains(text).count();
            assert!(found > 0, "{tab:?} at {second}: no {text:?}");
        }
        drop(harness);
        // The time that is added up can change while the moment stays.
        let ctx = egui::Context::default();
        for seconds in [60.0, 30.0] {
            let mut output = ctx.run_ui(Default::default(), |ui| {
                let recorded = Recorded {
                    history: &history,
                    sample: history.nearest(100.0).unwrap(),
                    seconds,
                };
                activity.show_past(ui, Tab::Usage, recorded, &around, 0, &mut icons);
            });
            output.textures_delta.clear();
            assert_eq!(activity.past.as_ref().unwrap().about.2, seconds);
        }
        assert!(
            !activity.services.page.recorded,
            "live lists are not affected"
        );
    }

    #[test]
    fn a_menu_offers_only_what_fits_the_item() {
        let program = Item {
            process: Some("a.exe".into()),
            host: Some(ProcessKey { pid: 1, started: 1 }),
            ..item("A program", 1.0)
        };
        let mut page = ListPage::new("Name", &[("Value", 50.0, "")], 0).with_pins();
        page.can_ask = true;
        let mut harness = Harness::new_ui_state(
            |ui, (page, item, event): &mut (ListPage, Item, Option<Event>)| {
                if let Some(chosen) = page.menu(ui, item, true) {
                    *event = Some(chosen);
                }
            },
            (page, program, None),
        );
        let click = |harness: &mut Harness<'_, (ListPage, Item, Option<Event>)>, name: &str| {
            harness.get_by_label(name).click();
            harness.run();
            harness.state_mut().2.take()
        };
        let event = click(&mut harness, "Show in Processes");
        assert!(
            matches!(event, Some(Event::ShowInProcesses(name, Some(host)))
            if &*name == "a.exe" && host.pid == 1)
        );
        let event = click(&mut harness, "Pop-out monitor");
        assert!(matches!(event, Some(Event::PopOut(_, Some(host))) if host.pid == 1));
        let event = click(&mut harness, "Ask AI…");
        assert!(matches!(event, Some(Event::Ask(about)) if about == "A program"));
        let event = click(&mut harness, "Add auto capture rule…");
        assert!(matches!(event, Some(Event::Watch(Metric::ProgramExit, name)) if name == "a.exe"));
        assert!(click(&mut harness, "Pin").is_none());
        harness.get_by_label("Unpin");
        assert!(!harness.state().0.properties);
        click(&mut harness, "Properties");
        assert!(harness.state().0.properties);
        let location = harness.get_by_label("Open file location");
        assert!(location.accesskit_node().is_disabled(), "not known");
        assert!(harness.query_by_label("Copy traffic history").is_none());
        harness.state_mut().0.traffic = Some(false);
        harness.run();
        let copy = harness.get_by_label("Copy traffic history");
        assert!(copy.accesskit_node().is_disabled(), "nobody counts");
        harness.state_mut().0.traffic = Some(true);
        harness.run();
        click(&mut harness, "Copy traffic history");
        assert!(harness.state().0.copy_traffic);

        harness.state_mut().0.recorded = true;
        harness.run();
        harness.get_by_label("Show in Processes");
        assert!(harness.query_by_label("Pop-out monitor").is_none());
        assert!(harness.query_by_label("Ask AI…").is_none());
        let service = |name: &str| Service {
            name: name.into(),
            title: format!("The {name}"),
            state: RUNNING,
            pid: Some(1),
            start: None,
            triggered: false,
            stoppable: true,
        };
        harness.state_mut().1.services = vec![service("one")];
        harness.run();
        let stop = harness.query_by_label("Stop service…");
        assert_eq!(stop.is_none(), JOBS);
        let disabled = stop.is_none_or(|stop| stop.accesskit_node().is_disabled());
        assert!(disabled, "that was in the past");
        if captures::is_measured(Metric::ServiceStop) {
            let event = click(&mut harness, "Add auto capture rule…");
            assert!(
                matches!(event, Some(Event::Watch(Metric::ServiceStop, name)) if name == "one")
            );
        } else {
            assert!(harness.query_by_label("Add auto capture rule…").is_none());
        }
        harness.state_mut().1.services.push(service("two"));
        harness.run();
        let two = harness.query_by_label_contains("The two");
        assert_eq!(two.is_none(), JOBS);
        assert!(harness.query_by_label("Add auto capture rule…").is_none());
    }

    #[test]
    fn pinned_items_come_first_and_do_not_count_as_top() {
        let shared = |name: &str| Service {
            name: name.into(),
            title: name.into(),
            state: RUNNING,
            pid: Some(1),
            start: None,
            triggered: false,
            stoppable: false,
        };
        let mut host = item("host", 1.0);
        host.services = vec![shared("one"), shared("two")];
        let unknown = Item {
            key: String::new(),
            ..item("unknown", 9.0)
        };
        let items = [item("a", 5.0), item("b", 4.0), host, unknown];
        let mut page = ListPage::new("Name", &[("Value", 50.0, "")], 0).with_pins();
        let names = |page: &ListPage| {
            let shown = page.arrange(&items, 1);
            shown
                .iter()
                .map(|item| item.name.clone())
                .collect::<Vec<_>>()
        };
        page.toggle_pin(&items[2]);
        page.toggle_pin(&items[3]);
        assert_eq!(
            names(&page),
            ["host", "unknown"],
            "nobody can pin what has no name"
        );
        assert_eq!(page.pins.as_ref().unwrap().len(), 2);
        page.pinned_only = true;
        assert_eq!(names(&page), ["host"]);
        // One of its services is enough, such as after the others moved to another process.
        page.pins.as_mut().unwrap().remove("one");
        assert_eq!(names(&page), ["host"]);
        page.toggle_pin(&items[2]);
        assert!(names(&page).is_empty());
    }

    #[test]
    fn items_are_sorted_searched_and_limited() {
        let items = [item("b", 1.0), item("A", 1.0), item("c", 5.0)];
        let mut page = ListPage::new("Program", &CONNECTION_COLUMNS, 0);
        let names = |page: &ListPage, top| {
            let shown = page.arrange(&items, top).into_iter();
            shown.map(|item| item.name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(names(&page, 0), ["c", "A", "b"]);
        assert_eq!(names(&page, 1), ["c"]);
        page.sort = None;
        assert_eq!(names(&page, 0), ["A", "b", "c"]);
        page.filter = " 805 ".into();
        assert_eq!(names(&page, 0), ["c"]);
        page.filter = "805, a".into();
        assert_eq!(names(&page, 0), ["A", "c"]);
    }

    #[test]
    fn a_narrow_list_keeps_the_column_it_is_sorted_by() {
        const COLUMNS: [Heading; 3] = [
            ("One", 100.0, "What one means"),
            ("Two", 100.0, ""),
            ("Three", 100.0, ""),
        ];
        let shown = |width: f32, sort: usize| {
            let items = [Item {
                cells: vec![Cell::default(), Cell::default(), Cell::default()],
                ..item("a", 1.0)
            }];
            let page = ListPage::new("Name", &COLUMNS, sort);
            let show = move |ui: &mut Ui, (page, icons): &mut (ListPage, Icons)| {
                page.show(ui, &items, 0, icons, "");
            };
            let mut harness = Harness::builder()
                .with_size(egui::vec2(width, 400.0))
                .build_ui_state(show, (page, Icons::default()));
            harness.run();
            harness
        };
        let narrow = shown(440.0, 2);
        assert!(narrow.query_by_label("Three").is_some());
        assert!(narrow.query_by_label("Two").is_none());
        let mut wide = shown(900.0, 2);
        assert!(wide.query_by_label("Two").is_some());
        wide.get_by_label("One").hover();
        wide.run_steps(60);
        wide.get_by_label_contains("What one means");
    }
}
