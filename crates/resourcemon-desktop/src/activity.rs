//! The lists beside the processes: connections and others that are read only while someone looks.

use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use eframe::egui::{
    self, Align, Frame, Grid, Key, Label, Layout, Modal, RichText, ScrollArea, Sense, Stroke, Ui,
    vec2,
};
use egui_extras::{Column, TableBuilder};
use resourcemon_collectors::ServiceAction;
use resourcemon_core::{
    Connections, Endpoints, History, Moment, Moments, OTHERS, ProcessKey, ProcessSample, Program,
    Protocol, RUNNING, STOPPED, Service, ServiceGroup, SortKey, StartMode, Startup, StartupApp,
    StartupSource, SystemInfo, SystemSample, UsageMeter, UsageTotals, Used, by_program,
    service_groups,
};
use resourcemon_monitor::{dates, measures};
use resourcemon_storage::{Reader, USAGE_DAYS};
use serde::{Deserialize, Serialize};

use crate::{
    background::Task,
    chart::usage_text,
    format,
    processes::{open_location, pin},
    settings::ListChoices,
    theme,
    widgets::{
        Icons, actions_strip, actions_switch, default_button, dialog_open, nothing_matches,
        sort_heading,
    },
};
use crate::{
    lang::{mark, tr},
    tf,
};

const ROW: f32 = 36.0;
const NAME: f32 = 190.0;
/// Usage is saved once a minute.
const SAVED_USAGE_INTERVAL: Duration = Duration::from_secs(60);
/// The least time between two readings of what starts with Windows.
const STARTUP_INTERVAL: Duration = Duration::from_secs(30);
/// More would make the dialog slow, and nobody reads them.
const MAX_LISTED: usize = 500;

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
        (Self::Services, mark("Services")),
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
            Self::Services | Self::Startup => cfg!(windows),
            Self::Connections => cfg!(any(windows, target_os = "linux")),
        })
    }
}

/// What was read for a list. `None` inside means that this system does not tell.
enum Found {
    Services(Option<Vec<Service>>),
    Connections(Option<Connections>),
    /// Or why it could not be read.
    Usage(Result<UsageTotals, String>),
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
        (Self::Hours(12), mark("12 hours")),
        (Self::Hours(24), mark("24 hours")),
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
    about: (Tab, f64, Option<&'static str>, bool),
    /// `None` if it was not kept.
    found: Option<(Vec<Item>, String)>,
}

/// Services and connections as they were read, for the moment that waits for them.
type Lists = (Option<Vec<Service>>, Option<Connections>);

/// The lists beside the processes.
pub struct Activity {
    services: List,
    connections: List,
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
}

impl Default for Activity {
    fn default() -> Self {
        Self {
            services: List::new(ListPage::new(mark("Service"), &SERVICE_COLUMNS, 1).with_pins()),
            connections: List::new(
                ListPage::new(mark("Program"), &CONNECTION_COLUMNS, 0).with_pins(),
            ),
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
        let mut states = [RUNNING, STOPPED].into_iter();
        self.state = states.find(|state| *state == lists.service_state);
        self.workers = lists.service_workers;
        self.startup_state = lists.startup_state.min(STARTUP_STATES.len() - 1);
        self.services.page.pinned_only = lists.services_pinned_only;
        self.connections.page.pinned_only = lists.connections_pinned_only;
    }

    pub fn remember(&self, lists: &mut ListChoices) {
        let sort = |list: &List| list.page.sort.map_or(0, |column| column + 1);
        lists.service_sort = sort(&self.services);
        lists.connection_sort = sort(&self.connections);
        lists.usage_sort = sort(&self.usage);
        self.state
            .unwrap_or_default()
            .clone_into(&mut lists.service_state);
        lists.service_workers = self.workers;
        lists.startup_state = self.startup_state;
        lists.services_pinned_only = self.services.page.pinned_only;
        lists.connections_pinned_only = self.connections.page.pinned_only;
    }

    /// Whether the bar below a list is only a strip.
    pub fn actions_hidden(&mut self, tab: Tab) -> Option<&mut bool> {
        self.list(tab).map(|list| &mut list.page.actions_hidden)
    }

    /// Selects a program in a list, and brings it into view.
    pub fn look_for(&mut self, tab: Tab, name: &str) {
        if let Some(list) = self.list(tab) {
            list.page.pinned_only = false;
            list.page.wanted = Some(name.to_owned());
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
        self.meter
            .observe(sample, processes, info.logical_processors, interval);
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
        match tab {
            Tab::Services => {
                self.service_options(ui);
            }
            Tab::Connections => self.connections.page.pinned_option(ui),
            _ => {}
        }
        let about = (tab, recorded.sample.elapsed, self.state, self.workers);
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
            return Some(usage(&totals, around.processes, &about));
        }
        let moment = self.moments.nearest(sample.elapsed)?;
        let processes = &moment.processes();
        let (items, note) = match tab {
            Tab::Services => {
                let found = moment.services.as_deref()?;
                services(found, processes, self.state, self.workers)
            }
            Tab::Connections => connections(moment.connections.as_ref()?, processes),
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
                self.connections.page.pinned_option(ui);
                false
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
        let list = self.list(tab)?;
        let found = list.task.take();
        if found.is_some() || changed {
            if let Some(Ok(found)) = found {
                list.found = Some(found);
            }
            (list.items, list.note) = match &list.found {
                Some(Found::Services(Some(found))) => services(found, processes, state, workers),
                Some(Found::Connections(Some(found))) => connections(found, processes),
                Some(Found::Startup(Some(found))) => {
                    startup(found, windows_tasks, startup_state, processes)
                }
                _ => (
                    Vec::new(),
                    tr("This list is not available right now.").into(),
                ),
            };
        }
        if !list.task.running() && list.read_at.is_none_or(|at| at.elapsed() >= interval) {
            list.read_at = Some(Instant::now());
            list.task.start(ui.ctx(), move || {
                Ok(match tab {
                    Tab::Services => Found::Services(resourcemon_collectors::services()),
                    Tab::Startup => Found::Startup(resourcemon_collectors::startup()),
                    _ => Found::Connections(resourcemon_collectors::connections()),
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
        event
    }

    /// Asks before a service stops, changes it, and says so if that failed.
    fn change_service(&mut self, ui: &mut Ui) {
        if let Some(done) = self.acting.take() {
            self.services.read_at = None;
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
                    tr("Programs that need it can fail. Windows may ask for permission."),
                    tr("Stop service"),
                )),
                ServiceAction::Restart => Some((
                    tf!("Restart {service}?", service = service.title),
                    tr("Programs that need it can fail meanwhile. Windows may ask for permission."),
                    tr("Restart service"),
                )),
            };
            let mut go = question.is_none();
            let mut stay = false;
            if let Some((title, risk, button)) = question {
                let modal = Modal::new(egui::Id::unique("service question")).show(ui.ctx(), |ui| {
                    ui.set_width(420.0);
                    ui.label(RichText::new(title).font(theme::semibold(18.0)));
                    ui.add_space(8.0);
                    ui.label(risk);
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        stay = !default_button(ui, tr("Cancel")).clicked();
                        go = ui.button(button).clicked();
                    });
                });
                stay &= !modal.should_close();
            }
            if go {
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
            let modal = Modal::new(egui::Id::unique("service problem")).show(ui.ctx(), |ui| {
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
            list.task = Task::default();
            list.read_at = None;
            (list.items, list.note) = (Vec::new(), tr("Reading…").into());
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
            }
            return list.page.show(ui, &list.items, top, icons, &list.note);
        };
        if let Some(Ok(Found::Usage(found))) = list.task.take() {
            (list.items, list.note) = match found {
                Ok(totals) => usage(&totals, around.processes, tr("By whole hours")),
                Err(problem) => (Vec::new(), problem),
            };
        }
        if !list.task.running() && due(SAVED_USAGE_INTERVAL) {
            list.read_at = Some(Instant::now());
            let folder = around.folder.map(Path::to_owned);
            list.task.start(ui.ctx(), move || {
                let read = || {
                    let (from, to) = hours?;
                    let folder = folder.ok_or(tr("There is no folder for saved usage."))?;
                    let reader = Reader::open(&folder, crate::keeper::beside().as_deref())?;
                    let reader = reader.ok_or(tr("Nothing is saved yet."))?;
                    reader.usage(from, to)
                };
                Ok(Found::Usage(read()))
            });
        }
        list.page.show(ui, &list.items, top, icons, &list.note)
    }

    /// Returns whether they changed.
    fn usage_options(&mut self, ui: &mut Ui) -> bool {
        let before = (self.period, self.ending);
        let mut reset = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("Period")).strong());
            for (period, name) in Period::ALL {
                ui.selectable_value(&mut self.period, period, tr(name));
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
                let earlier = egui::Button::new(tr("Earlier"));
                if ui.add_enabled(*ending > oldest, earlier).clicked() {
                    *ending = ending.saturating_sub(day);
                }
                ui.label(tf!("until {ending}", ending));
                if ui
                    .add_enabled(*ending < today, egui::Button::new(tr("Later")))
                    .clicked()
                {
                    *ending = ending.saturating_add(day);
                }
            }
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
            let modal = Modal::new(egui::Id::unique("reset usage")).show(ui.ctx(), |ui| {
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
        let changed = ui.horizontal(|ui| {
            let before = self.startup_state;
            ui.label(RichText::new(tr("Status")).strong());
            for (index, (name, _)) in STARTUP_STATES.iter().enumerate() {
                ui.selectable_value(&mut self.startup_state, index, tr(name));
            }
            let mut changed = ui.checkbox(&mut self.windows_tasks, tr("Include tasks of Windows"));
            if self.startup_state != before {
                changed.mark_changed();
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
            changed.changed()
        });
        changed.inner
    }

    /// Returns whether they changed.
    fn service_options(&mut self, ui: &mut Ui) -> bool {
        let before = (self.state, self.workers);
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("Status")).strong());
            for (state, name) in [
                (None, tr("All")),
                (Some(RUNNING), tr("Running")),
                (Some(STOPPED), tr("Stopped")),
            ] {
                ui.selectable_value(&mut self.state, state, name);
            }
            ui.checkbox(&mut self.workers, tr("Include worker processes"))
                .on_hover_text(tr("Also count the processes that a service started"));
            self.services.page.pinned_option(ui);
        });
        before != (self.state, self.workers)
    }
}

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
}

/// What the page cannot do itself.
pub enum Event {
    ShowInProcesses(Arc<str>),
    /// The wanted item is not among as many rows as the list may have.
    ShowAll,
    Service(Service, ServiceAction),
    PopOut(Arc<str>, Option<ProcessKey>),
    /// What to ask Ask AI about.
    Ask(String),
}

/// `live` tells whether this is how the service is now.
fn service_menu(ui: &mut Ui, service: &Service, live: bool) -> Option<Event> {
    let (stopped, running) = (live && service.state == STOPPED, live && service.stoppable);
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
        let itself = self.services.is_empty() && !self.key.is_empty();
        let services = self.services.iter().map(|service| service.name.as_str());
        services.chain(itself.then_some(self.key.as_str()))
    }
}

pub struct ListPage {
    first: &'static str,
    columns: &'static [(&'static str, f32)],
    pub filter: String,
    /// `None` sorts by name.
    sort: Option<usize>,
    selected: Option<Item>,
    properties: bool,
    /// Names of those that come first. `None` for a list without pins.
    pins: Option<HashSet<String>>,
    pinned_only: bool,
    /// The item to select and bring into view once it is there.
    wanted: Option<String>,
    actions_hidden: bool,
    /// Whether this is about a past moment.
    recorded: bool,
    can_ask: bool,
}

impl ListPage {
    /// Sorts by one of the columns at first.
    pub fn new(first: &'static str, columns: &'static [(&'static str, f32)], sort: usize) -> Self {
        Self {
            first,
            columns,
            filter: String::new(),
            sort: Some(sort),
            selected: None,
            properties: false,
            pins: None,
            pinned_only: false,
            wanted: None,
            actions_hidden: false,
            recorded: false,
            can_ask: false,
        }
    }

    fn with_pins(mut self) -> Self {
        self.pins = Some(HashSet::new());
        self
    }

    fn pinned_option(&mut self, ui: &mut Ui) {
        ui.checkbox(&mut self.pinned_only, tr("Pinned only"));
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
        let has = |text: &str| text.to_lowercase().contains(&filter);
        let mut shown: Vec<&Item> = items
            .iter()
            .filter(|item| {
                filter.is_empty()
                    || has(&item.name)
                    || has(&item.detail)
                    || item.properties.iter().any(|(_, value)| has(value))
            })
            .filter(|item| !self.pinned_only || self.is_pinned(item))
            .collect();
        shown.sort_by(|a, b| {
            let by_name = || a.name.to_lowercase().cmp(&b.name.to_lowercase());
            let Some(column) = self.sort else {
                return by_name();
            };
            let order = |item: &Item| item.cells.get(column).map_or(-1.0, |cell| cell.order);
            order(b).total_cmp(&order(a)).then_with(by_name)
        });
        shown.sort_by_cached_key(|item| !self.is_pinned(item));
        if top > 0 {
            shown.truncate(shown.partition_point(|item| self.is_pinned(item)) + top);
        }
        shown
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        items: &[Item],
        top: usize,
        icons: &mut Icons,
        note: &str,
    ) -> Option<Event> {
        let shown = self.arrange(items, top);
        let note = tf!(
            "{note}  ·  {count} shown",
            note,
            count = format::count(shown.len() as u64)
        );
        ui.add(Label::new(RichText::new(note).small().weak()).truncate());
        if let Some(selected) = &mut self.selected
            && let Some(latest) = items.iter().find(|item| item.key == selected.key)
        {
            *selected = latest.clone();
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
                .show(ui, |ui| event = self.action_bar(ui, &selected, icons));
        }
        if shown.is_empty() && !items.is_empty() {
            nothing_matches(ui);
        } else {
            event = self.table(ui, &shown, icons, moved).or(event);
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
        if pressed(Key::Enter) && current.is_some() {
            self.properties = true;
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

    fn table(
        &mut self,
        ui: &mut Ui,
        shown: &[&Item],
        icons: &mut Icons,
        scroll_to: Option<usize>,
    ) -> Option<Event> {
        let mut columns = self.columns.len();
        while columns > 1 {
            let widths = self.columns[..columns].iter();
            let used: f32 = widths.map(|(_, width)| width + 8.0).sum();
            if used + NAME <= ui.available_width() {
                break;
            }
            columns -= 1;
        }
        // The one that the list is sorted by stays.
        let mut columns: Vec<usize> = (0..columns).collect();
        if let (Some(sort), Some(last)) = (self.sort, columns.last_mut())
            && sort > *last
        {
            *last = sort;
        }
        let right = Layout::right_to_left(Align::Center);
        let mut event = None;
        let mut table = TableBuilder::new(ui)
            .id_salt(self.first)
            .sense(Sense::click())
            .cell_layout(Layout::left_to_right(Align::Center))
            .auto_shrink(false)
            .min_scrolled_height(0.0)
            .column(Column::remainder().clip(true));
        for index in &columns {
            table = table.column(Column::exact(self.columns[*index].1));
        }
        if let Some(row) = scroll_to {
            table = table.scroll_to_row(row, None);
        }
        table
            .header(26.0, |mut header| {
                header.col(|ui| {
                    if sort_heading(ui, tr(self.first), self.sort.is_none().then_some(false)) {
                        self.sort = None;
                    }
                });
                for &index in &columns {
                    let (name, _) = self.columns[index];
                    header.col(|ui| {
                        ui.with_layout(right, |ui| {
                            let sorted = (self.sort == Some(index)).then_some(true);
                            if sort_heading(ui, tr(name), sorted) {
                                self.sort = Some(index);
                            }
                        });
                    });
                }
            })
            .body(|body| {
                body.rows(ROW, shown.len(), |mut line| {
                    let item = shown[line.index()];
                    let selected = self.selected.as_ref();
                    line.set_selected(selected.is_some_and(|selected| selected.key == item.key));
                    line.col(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.add_space(4.0);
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
                            ui.add(Label::new(&item.name).selectable(false).truncate());
                            let detail = RichText::new(&item.detail).size(10.0);
                            ui.add(Label::new(detail).selectable(false).truncate());
                        });
                    });
                    for cell in columns.iter().filter_map(|index| item.cells.get(*index)) {
                        line.col(|ui| {
                            ui.with_layout(right, |ui| {
                                ui.add(Label::new(&cell.text).selectable(false).truncate());
                            });
                        });
                    }
                    let response = line.response();
                    if response.clicked() || response.secondary_clicked() {
                        self.selected = Some(item.clone());
                    }
                    self.properties |= response.double_clicked();
                    response.context_menu(|ui| {
                        if let Some(selected) = self.selected.clone() {
                            event = self.menu(ui, &selected, true).or(event.take());
                        }
                    });
                });
            });
        event
    }

    /// `whole` is without what has a button beside it.
    fn menu(&mut self, ui: &mut Ui, item: &Item, whole: bool) -> Option<Event> {
        let mut event = None;
        if whole && ui.button(tr("Properties")).clicked() {
            self.properties = true;
            ui.close();
        }
        if whole && ui.button(tr("Copy details")).clicked() {
            ui.ctx().copy_text(as_text(item));
            ui.close();
        }
        if let Some(program) = &item.program
            && ui.button(tr("Open file location")).clicked()
        {
            open_location(&program.path);
            ui.close();
        }
        if let Some(name) = &item.process
            && ui.button(tr("Show in Processes")).clicked()
        {
            event = Some(Event::ShowInProcesses(name.clone()));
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
        if !item.services.is_empty() {
            ui.separator();
        }
        for service in &item.services {
            if item.services.len() == 1 {
                event = service_menu(ui, service, !self.recorded).or(event);
            } else {
                ui.menu_button(&service.title, |ui| {
                    event = service_menu(ui, service, !self.recorded).or(event.take());
                });
            }
        }
        event
    }

    fn action_bar(&mut self, ui: &mut Ui, item: &Item, icons: &mut Icons) -> Option<Event> {
        if self.actions_hidden {
            actions_strip(ui, &item.name, &item.detail, &mut self.actions_hidden);
            return None;
        }
        let palette = theme::palette(ui);
        let mut event = None;
        ui.add_space(4.0);
        let frame = Frame::new()
            .fill(palette.card)
            .stroke(Stroke::new(1.0, palette.border))
            .corner_radius(4)
            .inner_margin(egui::Margin::symmetric(12, 6));
        let bar = frame.show(ui, |ui| {
            ui.set_height(34.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                actions_switch(ui, &mut self.actions_hidden);
                ui.menu_button(tr("More"), |ui| event = self.menu(ui, item, false));
                if ui.button(tr("Copy details")).clicked() {
                    ui.ctx().copy_text(as_text(item));
                }
                self.properties |= ui.button(tr("Properties")).clicked();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    icons.show(ui, item.program.as_deref(), 24.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let title = RichText::new(&item.name).font(theme::semibold(14.0));
                        ui.add(Label::new(title).truncate());
                        ui.add(Label::new(RichText::new(&item.detail).small().weak()).truncate());
                    });
                });
            });
        });
        let area = bar.response.rect;
        let strip = egui::Rect::from_min_size(area.min, vec2(3.0, area.height()));
        ui.painter().rect_filled(strip, 1, palette.accent);
        event
    }

    fn dialog(&mut self, ui: &mut Ui) {
        let Some(item) = self.selected.as_ref().filter(|_| self.properties) else {
            self.properties = false;
            return;
        };
        let modal = Modal::new(egui::Id::unique(("properties", self.first)));
        let modal = modal.show(ui.ctx(), |ui| {
            ui.set_width(460.0);
            ui.label(RichText::new(&item.name).font(theme::semibold(18.0)));
            ui.add_space(8.0);
            ScrollArea::vertical().max_height(480.0).show(ui, |ui| {
                let grid = Grid::new("properties").num_columns(2).spacing([18.0, 5.0]);
                grid.show(ui, |ui| {
                    for (name, value) in &item.properties {
                        ui.label(RichText::new(name).weak());
                        ui.add(Label::new(value).wrap());
                        ui.end_row();
                    }
                });
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button(tr("Copy")).clicked() {
                    ui.ctx().copy_text(as_text(item));
                }
                default_button(ui, tr("Close")).clicked()
            })
            .inner
        });
        if modal.inner || modal.should_close() {
            self.properties = false;
        }
    }
}

fn as_text(item: &Item) -> String {
    let lines = item.properties.iter();
    let lines = lines.map(|(name, value)| format!("{name}: {value}\n"));
    format!("{}\n{}", item.name, lines.collect::<String>())
}

const CONNECTION_COLUMNS: [(&str, f32); 2] = [("TCP", 70.0), ("UDP", 70.0)];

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
    note
}

/// The connections of each program.
fn connections(connections: &Connections, processes: &[ProcessSample]) -> (Vec<Item>, String) {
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
        let cells = [Protocol::Tcp, Protocol::Udp].map(|protocol| {
            let count = program.count(protocol);
            let text = format::count(count as u64);
            properties.push((protocol.name().to_owned(), text.clone()));
            Cell {
                text,
                order: count as f64,
            }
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
            host: None,
            cells: cells.into(),
            services: Vec::new(),
            properties,
        }
    };
    let items = programs.into_iter().map(item).collect();
    (items, connection_note(connections))
}

const SERVICE_COLUMNS: [(&str, f32); 4] = [
    (mark("Status"), 80.0),
    ("CPU", 66.0),
    (mark("Private memory"), 112.0),
    ("I/O", 84.0),
];

/// Services, those in one process together.
fn services(
    services: &[Service],
    processes: &[ProcessSample],
    state: Option<&str>,
    workers: bool,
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
        items.push(service(group, processes));
    }
    let running = services.iter().filter(|one| one.state == RUNNING).count();
    let mut note = tf!(
        "Services {count}  ·  Running {running}",
        count = format::count(services.len() as u64),
        running = format::count(running as u64)
    );
    if shared > 0 {
        note += &tf!(
            "  ·  {shared} rows are processes with several services",
            shared
        );
    }
    (items, note)
}

fn service(group: &ServiceGroup, processes: &[ProcessSample]) -> Item {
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
        add(
            tr("Service"),
            format!("{} ({})", service.title, service.name),
        );
        add(tr("Status"), tr(service.state).to_owned());
        add(tr("Starts"), start(service));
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
    detail += &tf!(" · starts {start}", start = start(first));
    let mut cells = vec![Cell {
        text: tr(first.state).to_owned(),
        order: f64::from(u8::from(first.state != STOPPED)),
    }];
    for key in [SortKey::Cpu, SortKey::Memory, SortKey::Io] {
        let value = key.value(&group.usage);
        let text = usage_text(key, value);
        let name = match key {
            SortKey::Memory => tr("Private memory"),
            key => key_name(key),
        };
        add(name, text.clone());
        let order = value.unwrap_or(-1.0);
        cells.push(Cell { text, order });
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
    }
}

const USAGE_COLUMNS: [(&str, f32); 7] = [
    (mark("CPU time"), 84.0),
    (mark("Share"), 60.0),
    ("I/O", 80.0),
    (mark("Network"), 80.0),
    (mark("GPU time"), 84.0),
    (mark("Processes"), 74.0),
    (mark("Last active"), 80.0),
];

fn usage(totals: &UsageTotals, processes: &[ProcessSample], about: &str) -> (Vec<Item>, String) {
    let mut running: HashMap<&str, (usize, &ProcessSample)> = HashMap::new();
    for process in processes {
        running.entry(&process.name).or_insert((0, process)).0 += 1;
    }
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
        (format::spent(Some(used.cpu)), used.cpu),
        (share_text, used.cpu),
        (format::bytes(Some(used.io as u64)), used.io),
        (
            format::bytes(used.network().map(|bytes| bytes as u64)),
            used.network().unwrap_or(-1.0),
        ),
        (format::spent(used.gpu), used.gpu.unwrap_or(-1.0)),
        (format::count(used.processes.into()), used.processes.into()),
        (last_text(false), used.last.map_or(-1.0, |last| last as f64)),
    ];
    let count = running.map_or(0, |(count, _)| count);
    let names = USAGE_COLUMNS.iter().map(|(name, _)| tr(name).to_owned());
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
        host: None,
        cells: values.map(|(text, order)| Cell { text, order }).into(),
        services: Vec::new(),
        properties,
    }
}

const STARTUP_COLUMNS: [(&str, f32); 2] = [(mark("State"), 80.0), (mark("Starts from"), 190.0)];

/// Which startup apps to show, and what Windows says about those.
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
) -> (Vec<Item>, String) {
    let shown = startup.apps.iter();
    let shown = shown.filter(|app| windows_tasks || app.source != StartupSource::WindowsTask);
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
    let shown = apps.into_iter();
    let shown = shown.filter(|app| state.is_none_or(|state| app.enabled == state));
    (shown.map(|app| startup_app(app, processes)).collect(), note)
}

fn startup_app(app: &StartupApp, processes: &[ProcessSample]) -> Item {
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
    let publisher = program.and_then(|program| program.publisher.as_deref());
    let version = program.and_then(|program| program.version.as_deref());
    let properties = [
        (tr("State"), state.to_owned()),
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
        services: Vec::new(),
        key: format!("{} {} {}", app.source.name(), app.name, app.command),
        name: app.name.clone(),
        detail: publisher.unwrap_or_default().to_owned(),
        program: app.program.clone(),
        process: process.map(|process| process.name.clone()),
        host: None,
        cells: vec![
            cell(state, order),
            // In the order in which the places are declared.
            cell(tr(app.source.name()), f64::from(app.source as u8)),
        ],
        properties: properties
            .map(|(name, value)| (name.to_owned(), value))
            .into(),
    }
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
    use super::*;
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };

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
        let (items, note) = services(&all, &[], None, true);
        assert_eq!(items[0].name, "The a and 1 more");
        assert_eq!(items[0].cells[2].text, format::MISSING);
        assert_eq!(items[1].detail, "c · starts automatic, or by an event");
        assert!(note.contains("Running 2"), "{note}");
        assert_eq!(services(&all, &[], Some(STOPPED), true).0.len(), 1);
    }

    #[test]
    fn usage_names_programs_that_run_and_those_that_ended() {
        let used = |cpu, last| Used {
            cpu,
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
        let (items, note) = startup(&found, false, None, &[]);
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
        assert_eq!(startup(&found, true, None, &[]).0.len(), 2);
        for (state, name) in [(Some(false), "b"), (None, "a")] {
            let (items, note) = startup(&found, true, Some(state), &[]);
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
        let mut page = ListPage::new("Name", &[("Value", 50.0)], 0).with_pins();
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
    }
}
