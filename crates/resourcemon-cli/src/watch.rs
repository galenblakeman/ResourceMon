//! The interactive monitor in the terminal: the resources above, one of four lists below, and keys for everything.

use std::{
    collections::HashSet,
    io::{self, IsTerminal},
    sync::Arc,
    time::Duration,
};

use clap::{Args, ValueEnum};
use ratatui::{
    DefaultTerminal, Frame,
    crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    layout::{Alignment, Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Cell, Clear, Paragraph, Row, Sparkline, Table, TableState, Wrap},
};
use resourcemon_collectors::SystemCollector;
use resourcemon_core::{
    Connections, Hardware, ProcessQuery, RUNNING, STOPPED, Sampler, SamplerStatus, Service,
    Snapshot, SortKey, SystemSample, UsageMeter, View, arrange,
};
use resourcemon_monitor::{
    Devices, Monitoring, Resource, format, hardware,
    recent::Recent,
    report::{self, Page, SERVICE_SORTS, SORTS, USAGE_SORTS, UsageAsked},
    saved::Saved,
};

use crate::{INTERVAL, first, text};

/// How far back the arrow keys can go, as in the app.
const HISTORY: Duration = Duration::from_secs(30 * 60);
/// The smallest terminal with charts beside each other.
const WIDE: (u16, u16) = (120, 24);
const SMALLEST: (u16, u16) = (60, 14);
const MAX_FILTER: usize = 256;

const RESOURCES: [(Resource, &str, Color); 5] = [
    (Resource::Cpu, "CPU", Color::Indexed(208)),
    (Resource::Memory, "Memory", Color::Indexed(75)),
    (Resource::Disk, "Disk", Color::Indexed(220)),
    (Resource::Network, "Network", Color::Indexed(170)),
    (Resource::Gpu, "GPU", Color::Indexed(80)),
];
const ACCENT: Color = Color::Indexed(44);

const HELP: &str = "\
F1 to F4, Tab    Processes, Services, Connections, Usage
1 to 9           Sort by the column with that number. Again: the other way round, for processes
/                Search. Enter keeps the text, Esc clears it
Up, Down, Page Up, Page Down, Home, End
                 Choose a row
Enter            Details of the row
Space            Pause, and go on
[ and ]          One reading back or forward. { and } move a minute
G                Processes: one row for each program
A                Processes: only those with a window
P, N             Pin the program of the row for now, and show only pinned ones
S                Services: all, running or stopped
W                Services: with or without the processes they started
R                Usage: start again from zero
H                What this computer is built from
Q                Quit

Nothing here changes the computer. Lists other than processes are not kept for the past.";

#[derive(Args, Default)]
pub struct Watch {
    #[arg(long, value_enum, default_value_t)]
    tab: Tab,
    /// What the first list is sorted by. Processes: cpu, memory, gpu, io, threads, handles, gpu-memory, name or pid.
    /// Services: cpu, memory, io or name. Usage: cpu-time, io, gpu-time, processes or last-active
    #[arg(long)]
    sort: Option<String>,
    /// Only rows with this in their name or process ID
    #[arg(long, default_value = "")]
    filter: String,
    /// One row for each program
    #[arg(long)]
    grouped: bool,
    /// Only processes with a window
    #[arg(long)]
    apps_only: bool,
    /// Without colors, as with the variable NO_COLOR
    #[arg(long)]
    no_color: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
enum Tab {
    #[default]
    Processes,
    Services,
    Connections,
    Usage,
}

impl Tab {
    const ALL: [(Self, &str); 4] = [
        (Self::Processes, "Processes"),
        (Self::Services, "Services"),
        (Self::Connections, "Connections"),
        (Self::Usage, "Usage"),
    ];
}

/// A row, and what stays the same about it while its readings change.
struct Entry {
    id: String,
    /// The program, for pins.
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
    paused: Option<Paused>,
    tab: Tab,
    query: ProcessQuery,
    /// The searches of the other tabs.
    filters: [String; 4],
    service_sort: usize,
    usage_sort: usize,
    state: Option<&'static str>,
    workers: bool,
    list: List,
    selected: Option<String>,
    table: TableState,
    editing: bool,
    /// A page over everything, with the first line that it shows.
    page: Option<(String, String, u16)>,
    /// Rows that fit, from the last drawing.
    height: usize,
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
    let settings = Saved::open().map_or_else(|_| Monitoring::default(), |saved| saved.settings);
    let sources = Sources {
        services: resourcemon_collectors::services,
        connections: resourcemon_collectors::connections,
        hardware: resourcemon_collectors::hardware,
    };
    let mut monitor = Monitor::new(chosen, settings, sources)?;
    let create = || SystemCollector::new().expect("this operating system is not supported");
    let sampler = Sampler::start(INTERVAL, create, || {}).map_err(|error| error.to_string())?;
    // This also gives the terminal back after a panic.
    let mut terminal = ratatui::try_init().map_err(|error| error.to_string())?;
    let ended = monitor.run(&mut terminal, &sampler);
    ratatui::restore();
    ended.map(|()| String::new())
}

impl Monitor {
    fn new(chosen: &Watch, settings: Monitoring, sources: Sources) -> Result<Self, String> {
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
            paused: None,
            tab: chosen.tab,
            query: ProcessQuery {
                view: if chosen.grouped {
                    View::Grouped
                } else {
                    View::Individual
                },
                windowed_only: chosen.apps_only,
                ..Default::default()
            },
            filters: Default::default(),
            service_sort: 0,
            usage_sort: 0,
            state: None,
            workers: true,
            list: List::default(),
            selected: None,
            table: TableState::default(),
            editing: false,
            page: None,
            height: 1,
        };
        *monitor.filter() = chosen.filter.chars().take(MAX_FILTER).collect();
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
            match chosen.tab {
                Tab::Processes => {
                    monitor.query.sort = SortKey::Pid;
                    monitor.query.sort_by(report::sort_key(sort)?);
                }
                Tab::Services => monitor.service_sort = place(&SERVICE_SORTS)?,
                Tab::Usage => monitor.usage_sort = place(&USAGE_SORTS)?,
                Tab::Connections => return Err("Connections have only one order.".into()),
            }
        }
        Ok(monitor)
    }

    fn run(&mut self, terminal: &mut DefaultTerminal, sampler: &Sampler) -> Result<(), String> {
        let mut changed = true;
        loop {
            if changed {
                let drawn = terminal.draw(|frame| self.draw(frame));
                drawn.map_err(|error| error.to_string())?;
            }
            changed = false;
            let wait = Duration::from_millis(100);
            if event::poll(wait).map_err(|error| error.to_string())? {
                match event::read().map_err(|error| error.to_string())? {
                    // Windows also tells when a key comes up again.
                    Event::Key(key) if key.kind != KeyEventKind::Release => {
                        if !self.key(key) {
                            return Ok(());
                        }
                        changed = true;
                    }
                    Event::Resize(..) => changed = true,
                    _ => {}
                }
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
        if self.paused.is_none() {
            self.latest = Some(snapshot);
            self.read();
            self.refresh();
        } else {
            self.waiting = Some(snapshot);
        }
    }

    /// Reads what only the present tab shows. The first time, services take about a tenth of a second.
    fn read(&mut self) {
        match self.tab {
            Tab::Services => self.services = (self.sources.services)(),
            Tab::Connections => self.connections = (self.sources.connections)(),
            _ => {}
        }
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
            _ if self.is_past() => Ok(List {
                note: "This list is not kept for the past. Space goes back to now.".into(),
                ..Default::default()
            }),
            Tab::Processes => Ok(self.processes()),
            Tab::Services => self.services(),
            Tab::Connections => self.connections(),
            Tab::Usage => self.usage(),
        };
        self.list = list.unwrap_or_else(|note| List {
            note,
            ..Default::default()
        });
        let rows = &self.list.rows;
        let place = |id: &String| rows.iter().position(|row| row.id == *id);
        let place = self.selected.as_ref().and_then(place);
        // What ended leaves the selection where it was.
        let place = place.or(self.table.selected()).unwrap_or(0);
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
        let rows = arrange(processes, &query).shown;
        let grouped = query.view == View::Grouped;
        let rows = rows.iter().map(|row| {
            let process = &processes[row.members[0]];
            let pinned = if query.pinned.contains(&process.name) {
                "* "
            } else {
                ""
            };
            let mut name = format!("{pinned}{}", text::clean(&process.name));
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
                    .map(|(_, key)| amount(*key, key.value(&row.usage))),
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
        let note = format!("{} of {} processes", rows.len(), processes.len());
        self.process_list(rows, grouped, note)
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
        let mut apps: Vec<_> = sample.apps.top.iter().collect();
        apps.retain(|app| app.name.to_lowercase().contains(&filter));
        let value = |app: &resourcemon_core::App| app.value(self.query.sort).unwrap_or(-1.0);
        if self.query.sort == SortKey::Name {
            apps.sort_by_cached_key(|app| app.name.to_lowercase());
        } else {
            apps.sort_by(|a, b| value(b).total_cmp(&value(a)));
        }
        let rows = apps.into_iter().map(|app| {
            let mut name = text::clean(&app.name);
            if app.processes > 1 {
                name += &format!(" ×{}", app.processes);
            }
            let values = SORTS[..8]
                .iter()
                .map(|(_, key)| amount(*key, app.value(*key)));
            Entry {
                id: app.name.to_string(),
                program: Some(app.name.clone()),
                cells: std::iter::once(name).chain(values).collect(),
            }
        });
        let rows = rows.collect();
        let mut list = self.process_list(rows, true, String::new());
        list.note = "The busiest programs then. Others were not kept.".into();
        Ok(list)
    }

    fn all() -> Page {
        first(0)
    }

    fn services(&self) -> Result<List, String> {
        let services = self.services.as_ref();
        let services = services.ok_or("This system has no Windows services.")?;
        let latest = self.latest.as_ref();
        let processes = latest.and_then(|latest| latest.processes.as_deref());
        let asked = report::Services {
            sort: SERVICE_SORTS[self.service_sort],
            filter: &self.filters[Tab::Services as usize],
            state: self.state,
            workers: self.workers,
        };
        let processes = processes.unwrap_or_default();
        let answer = report::services(None, services, processes, &asked, Self::all())?;
        let rows = text::service_rows(&answer).into_iter().map(|cells| Entry {
            // The name of the first service.
            id: cells[1].clone(),
            program: None,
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
        let connections = self.connections.as_ref();
        let connections = connections.ok_or("Connections cannot be read on this system yet.")?;
        let filter = &self.filters[Tab::Connections as usize];
        let latest = self.latest.as_ref();
        let processes = latest.and_then(|latest| latest.processes.as_deref());
        let processes = processes.unwrap_or_default();
        let answer = report::connections(connections, processes, filter, Self::all(), false);
        let rows = text::connection_rows(&answer)
            .into_iter()
            .map(|cells| Entry {
                id: cells[0].clone(),
                program: None,
                cells,
            });
        Ok(List {
            head: ["Program", "PID", "TCP", "UDP"].map(String::from).into(),
            left: 2,
            sorted: None,
            rows: rows.collect(),
            note: format!("{} TCP and {} UDP in all", answer["tcp"], answer["udp"]),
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
        let processes = latest.and_then(|latest| latest.processes.as_deref());
        let answer = report::usage(&meter.totals, processes, &asked)?;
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
        Ok(List {
            head: head.map(String::from).into(),
            left: 1,
            sorted: Some([1, 3, 4, 5, 6, 7][self.usage_sort]),
            rows: rows.collect(),
            note: format!("Added up for {}", format::spent(seconds)),
        })
    }

    /// Handles a key. Returns false to quit.
    fn key(&mut self, key: KeyEvent) -> bool {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        if control && key.code == KeyCode::Char('c') {
            return false;
        }
        if self.editing {
            self.edit(key.code, control);
        } else if self.page.is_some() {
            self.turn(key.code);
        } else {
            return self.command(key.code);
        }
        true
    }

    fn edit(&mut self, key: KeyCode, control: bool) {
        match key {
            KeyCode::Enter => self.editing = false,
            KeyCode::Esc => {
                self.editing = false;
                self.filter().clear();
            }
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
        let last = u16::try_from(text.lines().count().saturating_sub(1)).unwrap_or(u16::MAX);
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
            KeyCode::F(number @ 1..=4) => self.open(Tab::ALL[usize::from(number) - 1].0),
            KeyCode::Tab => self.open(Tab::ALL[(self.tab as usize + 1) % 4].0),
            KeyCode::BackTab => self.open(Tab::ALL[(self.tab as usize + 3) % 4].0),
            KeyCode::Up => self.select(place.saturating_sub(1)),
            KeyCode::Down => self.select(place + 1),
            KeyCode::PageUp => self.select(place.saturating_sub(self.height)),
            KeyCode::PageDown => self.select(place + self.height),
            KeyCode::Home => self.select(0),
            KeyCode::End => self.select(usize::MAX),
            KeyCode::Enter => self.details(),
            KeyCode::Esc if !self.filter().is_empty() => {
                self.filter().clear();
                self.refresh();
            }
            KeyCode::Char(c) => self.letter(c.to_ascii_lowercase()),
            _ => {}
        }
        true
    }

    /// shortcut: the list stands still for the second that this takes. Read it on a thread if that ever matters.
    fn hardware(&mut self) {
        if let Some(latest) = &self.latest {
            let found = (self.sources.hardware)();
            let answer = hardware::answer(&found, &latest.info, &latest.system);
            let text = hardware::as_text(&hardware::sections(&answer));
            self.page = Some(("Hardware".into(), text, 0));
        }
    }

    fn letter(&mut self, c: char) {
        match (c, self.tab) {
            ('?', _) => self.page = Some(("Keys".into(), HELP.into(), 0)),
            ('h', _) => self.hardware(),
            ('/', _) => self.editing = true,
            (' ', _) => {
                if self.paused.take().is_none() {
                    self.pause(0);
                } else if let Some(newest) = self.waiting.take() {
                    self.latest = Some(newest);
                    self.read();
                }
            }
            ('[', _) => self.pause(-1),
            (']', _) => self.pause(1),
            ('{', _) => self.pause(-60),
            ('}', _) => self.pause(60),
            ('1'..='9', Tab::Processes) => {
                let key = SORTS[c as usize - '1' as usize].1;
                self.query.sort_by(key);
            }
            ('1'..='4', Tab::Services) => self.service_sort = c as usize - '1' as usize,
            ('1'..='6', Tab::Usage) => self.usage_sort = c as usize - '1' as usize,
            ('g', Tab::Processes) => {
                self.query.view = match self.query.view {
                    View::Grouped => View::Individual,
                    _ => View::Grouped,
                };
            }
            ('a', Tab::Processes) => self.query.windowed_only ^= true,
            ('n', Tab::Processes) => self.query.pinned_only ^= true,
            ('p', Tab::Processes) => {
                let row = self
                    .table
                    .selected()
                    .and_then(|place| self.list.rows.get(place));
                let pinned: &mut HashSet<Arc<str>> = &mut self.query.pinned;
                if let Some(program) = row.and_then(|row| row.program.clone())
                    && !pinned.remove(&program)
                {
                    pinned.insert(program);
                }
            }
            ('s', Tab::Services) => {
                self.state = match self.state {
                    None => Some(RUNNING),
                    Some(RUNNING) => Some(STOPPED),
                    Some(_) => None,
                };
            }
            ('w', Tab::Services) => self.workers ^= true,
            ('r', Tab::Usage) => self.recent.meter = UsageMeter::default(),
            _ => return,
        }
        self.refresh();
    }

    fn open(&mut self, tab: Tab) {
        if self.tab != tab {
            self.tab = tab;
            self.selected = None;
            self.table = TableState::default();
            if self.paused.is_none() || !self.is_past() {
                self.read();
            }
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
        let latest = self.latest.as_ref();
        let processes = latest.and_then(|latest| latest.processes.as_deref());
        let processes = processes.unwrap_or_default();
        let mut lines: Vec<String> = self
            .list
            .head
            .iter()
            .zip(&row.cells)
            .map(|(head, cell)| format!("{:14}{cell}", without_number(head)))
            .collect();
        match self.tab {
            _ if self.is_past() => {}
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
                if let Some(service) = self
                    .services
                    .iter()
                    .flatten()
                    .find(|one| text::clean(&one.name) == row.id)
                    && let Some(pid) = service.pid
                {
                    let same = self
                        .services
                        .iter()
                        .flatten()
                        .filter(|one| one.pid == Some(pid));
                    lines.push(String::new());
                    lines.push("Services in this process:".into());
                    lines.extend(same.map(|one| {
                        format!("  {} ({})", text::clean(&one.title), text::clean(&one.name))
                    }));
                }
            }
            Tab::Connections => {
                if let Some(connections) = &self.connections {
                    let answer = report::connections(connections, processes, "", Self::all(), true);
                    lines.push(String::new());
                    lines.extend(text::endpoint_lines(&answer, &row.id));
                }
            }
            Tab::Usage => {}
        }
        self.page = Some((row.cells[0].clone(), lines.join("\n"), 0));
    }

    fn style(&self, color: Color) -> Style {
        if self.color {
            Style::new().fg(color)
        } else {
            Style::new()
        }
    }

    fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        if area.width < SMALLEST.0 || area.height < SMALLEST.1 {
            let (width, height) = SMALLEST;
            let text = format!("The monitor needs {width} columns and {height} rows. Q quits.");
            frame.render_widget(Paragraph::new(text).wrap(Wrap::default()), area);
            return;
        }
        let wide = area.width >= WIDE.0 && area.height >= WIDE.1;
        let searching = self.editing || !self.filter().is_empty();
        let rows = [
            Constraint::Length(1),
            Constraint::Length(if wide { 7 } else { 5 }),
            Constraint::Length(1),
            Constraint::Length(searching.into()),
            Constraint::Min(3),
            Constraint::Length(1),
            Constraint::Length(1),
        ];
        let [title, resources, tabs, search, list, note, keys] = Layout::vertical(rows).areas(area);
        self.draw_title(frame, title);
        if wide {
            self.draw_panels(frame, resources);
        } else {
            self.draw_lines(frame, resources);
        }
        self.draw_tabs(frame, tabs);
        if searching {
            let end = if self.editing { "_" } else { "" };
            let text = format!("Search: {}{end}", self.filter());
            frame.render_widget(Paragraph::new(text).style(self.style(ACCENT)), search);
        }
        self.draw_list(frame, list);
        frame.render_widget(Paragraph::new(self.list.note.as_str()), note);
        let hints = match (self.editing, self.tab) {
            (true, _) => "Enter keeps the search  Esc clears it",
            (_, Tab::Processes) => {
                "? Keys  / Search  Enter Details  Space Pause  [ ] Step  G Group  A Apps  P Pin  Q Quit"
            }
            (_, Tab::Services) => {
                "? Keys  / Search  Enter Details  Space Pause  S Status  W Workers  Q Quit"
            }
            (_, Tab::Usage) => "? Keys  / Search  Enter Details  Space Pause  R Reset  Q Quit",
            _ => "? Keys  / Search  Enter Details  Space Pause  Q Quit",
        };
        frame.render_widget(Paragraph::new(hints).style(self.style(ACCENT)), keys);
        self.draw_page(frame, area);
    }

    fn draw_title(&self, frame: &mut Frame, area: Rect) {
        let name = concat!("ResourceMon ", env!("CARGO_PKG_VERSION"));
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
            None => (format!("LIVE {time}"), Color::Indexed(71)),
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

    /// The top of a scale for the last minute.
    fn top(&self, devices: &Devices, resource: Resource) -> f64 {
        let now = self.shown().map_or(0.0, |sample| sample.elapsed);
        let samples = self.recent.history.between(now - 60.0, now);
        let values = samples.filter_map(|sample| devices.value(resource, sample));
        devices.unit(resource).axis_top(values.fold(0.0, f64::max))
    }

    fn draw_panels(&self, frame: &mut Frame, area: Rect) {
        let areas: [Rect; 5] = Layout::horizontal([Constraint::Fill(1); 5]).areas(area);
        for ((resource, name, color), area) in RESOURCES.into_iter().zip(areas) {
            let style = self.style(color);
            let block = Block::bordered()
                .title(name)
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

    fn draw_lines(&self, frame: &mut Frame, area: Rect) {
        let lines = RESOURCES.map(|(resource, name, color)| {
            let (value, detail, share) = self.reading(resource);
            Line::from(vec![
                Span::styled(format!("{name:8} "), self.style(color)),
                Span::styled(gauge(share, 16), self.style(color)),
                Span::raw(format!(" {value:>11}  {detail}")),
            ])
        });
        frame.render_widget(Paragraph::new(lines.to_vec()), area);
    }

    fn draw_tabs(&self, frame: &mut Frame, area: Rect) {
        let tabs = Tab::ALL.iter().enumerate().map(|(place, (tab, name))| {
            let chosen = *tab == self.tab;
            // Also marked without colors.
            let text = format!("{}F{} {name}  ", if chosen { ">" } else { " " }, place + 1);
            let style = if chosen {
                self.style(ACCENT).add_modifier(Modifier::BOLD)
            } else {
                Style::new()
            };
            Span::styled(text, style)
        });
        frame.render_widget(Paragraph::new(Line::from(tabs.collect::<Vec<_>>())), area);
    }

    fn draw_list(&mut self, frame: &mut Frame, area: Rect) {
        self.height = usize::from(area.height).saturating_sub(1).max(1);
        let list = &self.list;
        let columns = fit(list, area.width.into());
        let cell = |place: usize, text: &str| {
            let align = if place < list.left {
                Alignment::Left
            } else {
                Alignment::Right
            };
            Cell::from(Line::from(text.to_owned()).alignment(align))
        };
        // Only what is visible becomes text on the screen, so only that is prepared.
        let selected = self.table.selected().unwrap_or(0);
        let offset = self.table.offset();
        let offset = offset
            .min(selected)
            .max((selected + 1).saturating_sub(self.height));
        *self.table.offset_mut() = offset;
        let visible = offset..offset + self.height;
        let rows = list.rows.iter().enumerate().map(|(place, row)| {
            if visible.contains(&place) {
                Row::new(columns.iter().map(|(at, _)| cell(*at, &row.cells[*at])))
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
                self.style(ACCENT).add_modifier(Modifier::BOLD)
            } else {
                Style::new()
            };
            cell(*at, &format!("{}{mark}", list.head[*at])).style(style)
        });
        let widths = columns.iter().map(|(at, width)| match at {
            0 => Constraint::Min(*width as u16),
            _ => Constraint::Length(*width as u16),
        });
        let table = Table::new(rows, widths)
            .header(Row::new(head).style(Style::new().add_modifier(Modifier::UNDERLINED)))
            .column_spacing(2)
            .row_highlight_style(Style::new().add_modifier(Modifier::REVERSED));
        frame.render_stateful_widget(table, area, &mut self.table);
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
            .title_bottom("Esc closes")
            .border_style(self.style(ACCENT));
        let page = Paragraph::new(text.as_str())
            .block(block)
            .scroll((*line, 0));
        frame.render_widget(page, area);
    }
}

/// The columns that fit, with their widths. Those further right give way first, but never the sorted one.
fn fit(list: &List, width: usize) -> Vec<(usize, usize)> {
    const NAME: usize = 18;
    let widest = |at: usize| {
        let cells = list.rows.iter().map(|row| row.cells[at].chars().count());
        // Room for the mark of the order.
        cells
            .max()
            .unwrap_or(0)
            .max(list.head[at].chars().count() + 1)
    };
    let mut columns: Vec<(usize, usize)> =
        (0..list.head.len()).map(|at| (at, widest(at))).collect();
    if let Some(first) = columns.first_mut() {
        first.1 = first.1.min(NAME);
    }
    while columns.iter().map(|(_, width)| width + 2).sum::<usize>() > width + 2 {
        let give = columns
            .iter()
            .rposition(|(at, _)| *at != 0 && Some(*at) != list.sorted);
        let Some(give) = give else { break };
        columns.remove(give);
    }
    columns
}

fn gauge(share: Option<f64>, width: usize) -> String {
    let full = share.map_or(0, |share| (share * width as f64).round() as usize);
    let (full, empty) = (full.min(width), width - full.min(width));
    format!("{}{}", "█".repeat(full), "░".repeat(empty))
}

fn amount(key: SortKey, value: Option<f64>) -> String {
    match key {
        SortKey::Cpu | SortKey::Gpu => format::percent(value.map(|value| value as f32)),
        SortKey::Memory | SortKey::GpuMemory => format::bytes(value.map(|value| value as u64)),
        SortKey::Io | SortKey::Network => format::rate(value),
        _ => value.map_or(format::MISSING.into(), |value| format::count(value as u64)),
    }
}

fn without_number(head: &str) -> &str {
    head.trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ')
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use ratatui::{Terminal, backend::TestBackend};
    use resourcemon_core::{Apps, ProcessKey, ProcessSample, SystemInfo, Usage};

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
        let mut monitor = Monitor::new(chosen, Monitoring::default(), sources).unwrap();
        monitor.services = Some(vec![service("on", Some(1)), service("off", None)]);
        monitor
    }

    fn press(monitor: &mut Monitor, keys: &str) {
        for c in keys.chars() {
            let code = match c {
                '\n' => KeyCode::Enter,
                '\u{1b}' => KeyCode::Esc,
                '↓' => KeyCode::Down,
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
    fn hardware_is_a_page_over_the_lists() {
        let mut monitor = monitor(&Watch::default());
        press(&mut monitor, "h");
        assert!(monitor.page.is_none(), "nothing was read yet");
        monitor.observe(snapshot(1, Vec::new()));
        press(&mut monitor, "h");
        let screen = screen(&mut monitor, 100, 30);
        assert!(screen.contains("Motherboard: not available on this system"));
        press(&mut monitor, "q");
        assert!(monitor.page.is_none());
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
        press(&mut monitor, "\u{1b}");
        assert_eq!(monitor.list.rows.len(), 2);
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
        assert!(monitor.list.rows.is_empty() && monitor.list.note.contains("not kept"));
        monitor.key(KeyEvent::from(KeyCode::F(1)));
        press(&mut monitor, " ");
        assert_eq!(monitor.list.rows[0].cells[0], "p6");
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
        press(&mut monitor, "g8");
        assert_eq!(monitor.list.rows[0].cells[0], "a");
        press(&mut monitor, "↓pn");
        assert_eq!(monitor.list.rows.len(), 2, "both that are named b");
        press(&mut monitor, "na");
        assert_eq!(monitor.list.rows.len(), 1);
    }

    #[test]
    fn every_size_and_tab_can_be_drawn() {
        for tab in [Tab::Processes, Tab::Services, Tab::Connections, Tab::Usage] {
            let mut monitor = monitor(&Watch {
                tab,
                ..Default::default()
            });
            for (width, height) in [(1, 1), (60, 14), (80, 24), (120, 24), (250, 70)] {
                screen(&mut monitor, width, height);
            }
            monitor.latest = Some(snapshot(1, vec![process(1, "a", 5.0)]));
            monitor
                .recent
                .observe(&snapshot(1, vec![process(1, "a", 5.0)]));
            monitor.refresh();
            for (width, height) in [(1, 1), (60, 14), (80, 24), (120, 24), (250, 70)] {
                screen(&mut monitor, width, height);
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
