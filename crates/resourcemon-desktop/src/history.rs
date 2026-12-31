//! The History window: a frozen copy of the recording to look through, longer trends, and saved incidents.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, TryRecvError},
    },
    time::{Duration, SystemTime},
};

use eframe::egui::{
    Align, Button, CentralPanel, Context, Frame, Key, KeyboardShortcut, Label, Layout, Modifiers,
    Panel, RichText, ScrollArea, Ui, ViewportId, vec2,
};
use egui_extras::{Column, TableBuilder};
use resourcemon_core::{
    Changed, DiskUse, DiskUser, Event, Events, History, Leaders, Periods, ProbeOutcome,
    ProbeReading, SortKey, SystemInfo, SystemSample, compare, disk_use, leaders,
};
use resourcemon_monitor::{measures, report::ONLY_WINDOWS};
use resourcemon_storage::{Header, Recording, Storage};

use crate::{
    app::{OPEN, Readings},
    background::Task,
    captures::{self, EXTENSION, Incident},
    chart::{Chart, ChartKind, Review, Titles},
    dialog, format, pictures,
    processes::recorded,
    reliability::{self, ReliabilityView},
    resources::{Devices, Resource},
    settings::Settings,
    theme,
    tour::{self, Tour},
    trends::{Opened, TrendView},
    widgets::{
        Draw, announced, chosen, drawn_button, picture_button, row_item, row_lines, select, tab,
        told_to_close,
    },
};
use crate::{lang::tr, tf};

pub const SAVE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::S);
/// The least size of the window. Its rows of buttons fit in every language.
pub const SMALLEST: [f32; 2] = [690.0, 520.0];
/// Programs in the comparison.
const COMPARED: usize = 10;
/// How many seconds an answer of an address may be older than the chosen moment.
const NEARBY: f64 = 30.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Detailed,
    Trends,
    Reliability,
    Incidents,
}

/// What the lower half of detailed history shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Below {
    Periods,
    Moment,
    Disk,
    Events,
}

/// What the window needs from the application.
pub struct Around<'a> {
    pub readings: &'a Readings,
    pub devices: &'a Devices,
    pub settings: &'a Settings,
    pub storage: Option<&'a Storage>,
    /// Where incidents are saved.
    pub folder: Option<&'a Path>,
}

/// What came of the work with files.
enum Done {
    Nothing,
    Saved(PathBuf),
    Opened(PathBuf, Box<Recording>),
}

pub struct HistoryWindow {
    /// Whether Ask AI can be asked, and a question for it.
    pub can_ask: bool,
    pub asked: Option<String>,
    /// Whether the log has room, and an incident to show in it.
    pub can_log: bool,
    pub logged: Option<Incident>,
    pub tab: Tab,
    history: History,
    info: Arc<SystemInfo>,
    devices: Devices,
    interval_ms: u32,
    /// The name of the file that the recording is from, and why it was saved. `None` for this machine's own readings.
    file: Option<(String, String)>,
    /// The peak that storage was asked for, and the time that was chosen, if that is not the peak itself.
    spike: Option<(Receiver<Option<Recording>>, Option<SystemTime>)>,
    review: Review,
    resource: Resource,
    below: Below,
    /// What Windows wrote down during the recording. Read when asked for, and never saved.
    events: Option<Result<Events, String>>,
    /// Where they are on the chart, with their names. Found once, as every sample is compared with every event.
    event_marks: Vec<(f64, &'static str)>,
    reading: Task<Events>,
    /// The comparison of a moment, which is too much work for every frame.
    compared: Option<(f64, Resource, Compared)>,
    trends: TrendView,
    reliability: ReliabilityView,
    incidents: Option<Vec<Incident>>,
    /// Whether the folder has to be read again.
    stale: bool,
    listing: Task<Vec<Incident>>,
    chosen: usize,
    files: Task<Done>,
    message: Option<String>,
}

struct Compared {
    whole: Periods,
    programs: Vec<(Arc<str>, Periods)>,
    leaders: Option<Leaders>,
}

pub fn id() -> ViewportId {
    ViewportId::from_hash_of("history")
}

impl HistoryWindow {
    pub fn new(around: &Around<'_>) -> Self {
        let trends = TrendView::new(around.settings.trend_days);
        let mut window = Self {
            can_ask: false,
            asked: None,
            can_log: false,
            logged: None,
            tab: Tab::Detailed,
            history: History::new(Duration::ZERO),
            info: Arc::default(),
            devices: Devices::default(),
            interval_ms: 1_000,
            file: None,
            spike: None,
            review: Review::default(),
            resource: Resource::Cpu,
            below: Below::Periods,
            events: None,
            event_marks: Vec::new(),
            reading: Task::default(),
            compared: None,
            trends,
            reliability: ReliabilityView::default(),
            incidents: None,
            stale: true,
            listing: Task::default(),
            chosen: 0,
            files: Task::default(),
            message: None,
        };
        window.freeze(around);
        window
    }

    /// Takes over the present recording. A chosen moment stays if it is still there.
    fn freeze(&mut self, around: &Around<'_>) {
        let chosen = self.review.selected().filter(|_| self.file.is_none());
        self.history = around.readings.history.clone();
        self.info = around.readings.info.clone();
        self.devices = around.devices.clone();
        // A file can be of a computer with more disks.
        if !self.devices.shown().any(|one| one == self.resource) {
            self.resource = Resource::Cpu;
        }
        self.interval_ms = around.settings.monitoring.interval_ms;
        self.file = None;
        self.restart(chosen);
        self.trends.refresh();
        self.reliability.refresh();
    }

    /// How many days the longer trends show.
    pub fn trend_days(&self) -> i64 {
        self.trends.days()
    }

    fn restart(&mut self, chosen: Option<f64>) {
        self.compared = None;
        self.events = None;
        self.event_marks.clear();
        self.reading = Task::default();
        if self.below == Below::Events && self.file.is_some() {
            self.below = Below::Periods;
        }
        self.review = Review::default();
        let seconds = self.seconds();
        self.review.pause(&mut self.history, seconds);
        let first = self.history.samples().next();
        let first = first.map_or(f64::INFINITY, |sample| sample.elapsed);
        match chosen.filter(|at| *at >= first) {
            Some(at) => self.review.select(at),
            None => self.find_peak(),
        }
    }

    /// The length of the recording.
    fn seconds(&self) -> f64 {
        let first = self.history.samples().next();
        match (first, self.history.latest()) {
            (Some(first), Some(last)) => (last.elapsed - first.elapsed).max(1.0),
            _ => 1.0,
        }
    }

    fn find_peak(&mut self) {
        let value = |sample: &SystemSample| self.devices.value(self.resource, sample);
        let mut peak: Option<(f64, f64)> = None;
        for sample in self.history.samples() {
            if let Some(value) = value(sample)
                && peak.is_none_or(|(_, highest)| value > highest)
            {
                peak = Some((sample.elapsed, value));
            }
        }
        let latest = self.history.latest().map(|sample| sample.elapsed);
        if let Some(at) = peak.map(|(at, _)| at).or(latest) {
            self.review.select(at);
        }
    }

    /// Lets the user choose an incident file.
    pub fn open_file(&mut self, ctx: &Context, folder: Option<&Path>) {
        let folder = folder.map(Path::to_owned);
        self.tab = Tab::Detailed;
        self.message = None;
        self.files.with_dialog(ctx, move || {
            let mut dialog = rfd::FileDialog::new()
                .set_title(tr("Open incident"))
                .add_filter(
                    tr("Incidents"),
                    &[EXTENSION, resourcemon_monitor::winmon::EXTENSION],
                );
            if let Some(folder) = folder.filter(|folder| folder.is_dir()) {
                dialog = dialog.set_directory(folder);
            }
            match dialog.pick_file() {
                Some(path) => open(path),
                None => Ok(Done::Nothing),
            }
        });
    }

    /// Opens an incident file from the list.
    pub fn open_path(&mut self, ctx: &Context, path: PathBuf) {
        self.tab = Tab::Detailed;
        self.message = None;
        self.files.start(ctx, move || open(path));
    }

    /// Saves a part of the recording around the chosen moment, or all of it.
    fn save(&mut self, ctx: &Context, around: Option<f64>, folder: Option<&Path>) {
        let moment = self.review.selected();
        let (from, to) = match (around, moment) {
            (Some(seconds), Some(at)) => (at - seconds, at + seconds),
            _ => (f64::NEG_INFINITY, f64::INFINITY),
        };
        let samples = self.history.between(from, to);
        let samples: Vec<SystemSample> = samples.cloned().collect();
        let reason = match &self.file {
            Some((_, reason)) => reason.clone(),
            None => tr("Saved by hand").into(),
        };
        let when = moment.and_then(|at| self.history.nearest(at)?.time);
        let header = Header {
            saved: when,
            reason,
            resource: self.resource.key().into(),
            disks: self.devices.volumes(),
            moment,
            interval_ms: self.interval_ms,
            info: (*self.info).clone(),
            events: self.file.as_ref().and_then(|_| {
                let events = self.events.as_ref()?.as_ref().ok()?;
                part_of_events(events, &samples)
            }),
        };
        let from_file = self.file.is_some();
        let folder = folder.map(Path::to_owned);
        let stamp = format::stamp(when.unwrap_or_else(SystemTime::now));
        self.message = None;
        self.files.with_dialog(ctx, move || {
            let mut dialog = rfd::FileDialog::new()
                .set_title(tr("Save incident"))
                .set_file_name(format!("incident {stamp}.{EXTENSION}"))
                .add_filter(tr("Incidents"), &[EXTENSION]);
            if let Some(folder) = folder
                && std::fs::create_dir_all(&folder).is_ok()
            {
                dialog = dialog.set_directory(folder);
            }
            let Some(path) = dialog.save_file() else {
                return Ok(Done::Nothing);
            };
            let saved = if from_file {
                header.save(&path, &samples)
            } else {
                captures::save(
                    header,
                    &path,
                    &samples,
                    Some(resourcemon_collectors::events),
                )
            };
            saved.map_err(|error| tf!("The incident was not saved: {error}", error))?;
            Ok(Done::Saved(path))
        });
    }

    fn receive(&mut self) {
        match self.files.take() {
            Some(Ok(Done::Opened(path, recording))) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.load(name.into_owned(), *recording);
            }
            Some(Ok(Done::Saved(path))) => {
                self.message = Some(tf!("Saved {file}.", file = path.display()));
                self.stale = true;
            }
            Some(Err(error)) => self.message = Some(error),
            Some(Ok(Done::Nothing)) | None => {}
        }
        match self.listing.take() {
            Some(Ok(incidents)) => {
                let before = self.incidents.take().unwrap_or_default();
                let chosen = before.get(self.chosen).map(|incident| &incident.path);
                let again = incidents.iter().position(|one| Some(&one.path) == chosen);
                self.chosen = again.unwrap_or_default();
                self.incidents = Some(incidents);
                self.stale = false;
            }
            Some(Err(error)) => {
                self.incidents = Some(Vec::new());
                self.stale = false;
                self.message = Some(error);
            }
            None => {}
        }
    }

    /// Shows the seconds around a peak once they are read, or tells that nothing is left of that minute.
    fn receive_spike(&mut self, keeps: bool) {
        let Some((waiting, wanted)) = &self.spike else {
            return;
        };
        let wanted = *wanted;
        let found = match waiting.try_recv() {
            Ok(found) => found,
            Err(TryRecvError::Disconnected) => None,
            Err(TryRecvError::Empty) => return,
        };
        self.spike = None;
        let Some(recording) = found else {
            let text = if keeps {
                tr("That minute is no longer in the detailed history. Saved incidents may have it.")
            } else {
                tr(
                    "The detailed readings of that minute were not kept. Saved incidents may have them. For later \
                    peaks, turn on “Keep programs of spikes” in Preferences, History.",
                )
            };
            self.message = Some(text.into());
            return;
        };
        self.load(tr("Kept spike").into(), recording);
        if let Some(wanted) = wanted {
            self.show_nearest(wanted);
        }
        self.tab = Tab::Detailed;
    }

    fn load(&mut self, name: String, recording: Recording) {
        let (header, history, devices) = captures::review(recording);
        self.history = history;
        self.devices = devices;
        self.info = Arc::new(header.info);
        self.interval_ms = header.interval_ms;
        let known = Resource::ALL.into_iter();
        let shown: Vec<Resource> = self.devices.shown().collect();
        self.resource = known
            .filter(|resource| shown.contains(resource))
            .find(|resource| resource.key() == header.resource)
            .unwrap_or(Resource::Cpu);
        self.file = Some((name, header.reason));
        self.restart(header.moment);
        self.events = header.events.map(Ok);
        self.mark_events();
        self.review.focus();
    }

    /// Shows the window. Returns whether it stays open.
    /// `tour` is one whose step is about this window. Returns whether the window stays open.
    pub fn show(
        &mut self,
        ctx: &Context,
        around: &Around<'_>,
        mut tour: Option<&mut Tour>,
    ) -> bool {
        self.receive();
        self.receive_spike(around.settings.monitoring.keep_spikes);
        let title = tr("ResourceMon History");
        dialog::show(ctx, id(), title, [1_000.0, 760.0], SMALLEST, |ui| {
            let palette = theme::palette(ui);
            if let Some(tour) = &mut tour {
                tour.escape(ui.ctx());
            }
            let escape = ui.input(|input| input.key_pressed(Key::Escape))
                && !eframe::egui::Popup::is_any_open(ui.ctx());
            let mut open = !escape && !ui.input(told_to_close);
            self.keys(ui, around);
            Panel::bottom("close")
                .resizable(false)
                .frame(Frame::new().fill(palette.solid_header()).inner_margin(10))
                .show(ui, |ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let close = drawn_button(ui, true, tr("Close"), pictures::cancel);
                        open &= !close.clicked();
                        let text = self.message.as_deref().unwrap_or_default();
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(eframe::egui::Label::new(text).truncate());
                        });
                    });
                });
            let frame = Frame::new().fill(palette.surface).inner_margin(14);
            CentralPanel::default().frame(frame).show(ui, |ui| {
                self.heading(ui, around);
                match self.tab {
                    Tab::Detailed => self.detailed(ui),
                    Tab::Trends => {
                        let settings = &around.settings.monitoring;
                        let kept = [settings.keep_trends, settings.keep_minutes];
                        let opened = self.trends.show(ui, around.devices, around.storage, kept);
                        match opened {
                            Some(Opened::Minute(moment)) => {
                                self.open_moment(moment, around);
                            }
                            Some(Opened::Peak(moment)) => {
                                self.message = None;
                                let peak =
                                    |storage: &Storage| storage.spike(measures::time(moment));
                                self.spike = around.storage.map(|storage| (peak(storage), None));
                            }
                            None => {}
                        }
                    }
                    Tab::Reliability => self.reliability.show(ui),
                    Tab::Incidents => self.incidents(ui, around),
                }
            });
            if let Some(tour) = &mut tour {
                tour.show(ui, None);
            }
            open
        })
    }

    /// The keys are for the same as the buttons, and work where those are.
    fn keys(&mut self, ui: &Ui, around: &Around<'_>) {
        if self.files.running() || eframe::egui::Popup::is_any_open(ui.ctx()) {
            return;
        }
        let pressed = |shortcut| ui.input_mut(|input| input.consume_shortcut(shortcut));
        if self.can_save() && pressed(&SAVE) {
            self.save(ui.ctx(), Some(30.0), around.folder);
        } else if self.can_open() && pressed(&OPEN) {
            self.open_file(ui.ctx(), around.folder);
        }
    }

    fn can_save(&self) -> bool {
        self.tab == Tab::Detailed && !self.history.is_empty()
    }

    fn can_open(&self) -> bool {
        matches!(self.tab, Tab::Detailed | Tab::Incidents)
    }

    /// Loads what the tab shows again.
    fn refresh(&mut self, around: &Around<'_>) {
        match self.tab {
            Tab::Detailed => self.freeze(around),
            Tab::Trends => self.trends.refresh(),
            Tab::Reliability => self.reliability.refresh(),
            Tab::Incidents => self.stale = true,
        }
    }

    fn heading(&mut self, ui: &mut Ui, around: &Around<'_>) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("History")).font(theme::semibold(20.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let detailed = self.tab == Tab::Detailed;
                let (name, help) = if detailed && self.file.is_some() {
                    (
                        tr("Return to live"),
                        tr("Leave the file and load this machine's readings"),
                    )
                } else {
                    (tr("Refresh"), tr("Load the latest readings"))
                };
                let ready = !self.files.running();
                let refresh = drawn_button(ui, ready, name, pictures::refresh);
                if refresh.on_hover_text(help).clicked() {
                    self.refresh(around);
                }
                if self.can_open() {
                    let open = drawn_button(ui, ready, tr("Open incident…"), pictures::folder);
                    let hint = ui.ctx().format_shortcut(&OPEN);
                    if open.on_hover_text(hint).clicked() {
                        self.open_file(ui.ctx(), around.folder);
                    }
                }
                if !detailed {
                    return;
                }
                ui.add_enabled_ui(ready && !self.history.is_empty(), |ui| {
                    let draw = pictures::save;
                    let button =
                        picture_button(ui, tr("Save incident…"), draw, [false, true, false]);
                    eframe::egui::Popup::menu(&button).show(|ui| {
                        let mut range = None;
                        for (name, seconds) in [
                            (tr("30 seconds on each side"), Some(30.0)),
                            (tr("1 minute on each side"), Some(60.0)),
                            (tr("5 minutes on each side"), Some(300.0)),
                            (tr("The whole recording"), None),
                        ] {
                            let mut button = Button::new(name);
                            if seconds == Some(30.0) {
                                button = button.shortcut_text(ui.ctx().format_shortcut(&SAVE));
                            }
                            if chosen(ui, button) {
                                range = Some(seconds);
                            }
                        }
                        ui.separator();
                        let note = tr("The file contains the names of programs.");
                        ui.label(RichText::new(note).small().weak());
                        if let Some(range) = range {
                            self.save(ui.ctx(), range, around.folder);
                        }
                    });
                });
            });
        });
        let time = |sample: Option<&SystemSample>| {
            let time = sample.and_then(|sample| sample.time);
            time.map_or_else(|| format::MISSING.into(), format::date_and_time)
        };
        let (from, to) = (
            time(self.history.samples().next()),
            time(self.history.latest()),
        );
        let count = format::count(self.history.len() as u64);
        let coverage = match &self.file {
            Some((name, reason)) => {
                tf!(
                    "{name}: {reason}. {from} – {to} · {count} readings on {os}.",
                    name,
                    reason,
                    from,
                    to,
                    count,
                    os = self.info.os
                )
            }
            None => tf!(
                "Frozen recording: {from} – {to} · {count} readings. Collection goes on; Refresh loads the latest.",
                from,
                to,
                count
            ),
        };
        ui.label(RichText::new(coverage).weak());
        if let Some(problem) = around.storage.and_then(Storage::notice) {
            announced(&ui.label(RichText::new(problem).color(theme::palette(ui).critical)));
        }
        ui.horizontal(|ui| {
            for (tab_of, name) in [
                (Tab::Detailed, tr("Detailed history")),
                (Tab::Trends, tr("Longer trends")),
                (Tab::Incidents, tr("Saved incidents")),
                (Tab::Reliability, tr("Reliability")),
            ] {
                // Only Windows has these logs.
                if tab_of == Tab::Reliability && !cfg!(windows) {
                    continue;
                }
                let tab = tab(ui, name, self.tab == tab_of, 14.0);
                if self.tab == tab_of {
                    // What the tab shows can be nearer.
                    tour::place(ui.ctx(), tour::Place::InHistory, tab.rect);
                }
                if tab.clicked() {
                    self.tab = tab_of;
                }
            }
        });
        ui.add_space(6.0);
    }

    fn detailed(&mut self, ui: &mut Ui) {
        let palette = theme::palette(ui);
        ui.horizontal(|ui| {
            let resources: Vec<Resource> = self.devices.shown().collect();
            let name = self.devices.name(self.resource);
            select(ui, tr("Resource"), name, |ui| {
                for resource in resources {
                    let name = self.devices.name(resource);
                    ui.selectable_value(&mut self.resource, resource, name);
                }
            });
            let some = !self.history.is_empty();
            let peak = drawn_button(ui, some, tr("Find peak"), pictures::peak);
            tour::place(ui.ctx(), tour::Place::InHistory, peak.rect);
            if peak.clicked() {
                self.find_peak();
            }
            for (name, draw, step) in [
                (tr("Previous"), pictures::left as Draw, -1),
                (tr("Next"), pictures::right, 1),
            ] {
                let selected = self.review.selected();
                let other = selected.and_then(|at| {
                    let sample = self.history.step(at, step)?;
                    (sample.elapsed != self.history.nearest(at)?.elapsed).then_some(sample.elapsed)
                });
                let button = drawn_button(ui, other.is_some(), name, draw);
                if button.clicked()
                    && let Some(at) = other
                {
                    self.review.select(at);
                }
            }
            if !ui.ctx().text_edit_focused() && !eframe::egui::Popup::is_any_open(ui.ctx()) {
                let (home, end) =
                    ui.input(|input| (input.key_pressed(Key::Home), input.key_pressed(Key::End)));
                let mut samples = self.history.samples();
                let first = samples.next().filter(|_| home);
                if let Some(sample) = first.or(self.history.latest().filter(|_| end)) {
                    self.review.select(sample.elapsed);
                }
            }
        });
        if self.history.is_empty() {
            ui.add_space(24.0);
            ui.label(tr("There are no readings yet."));
            return;
        }
        // The logs of this computer say nothing about a file, which can come from another one.
        if cfg!(windows) && self.file.is_none() {
            self.read_events(ui.ctx());
        }
        let shown: Vec<Resource> = self.devices.shown().collect();
        let network = self.resource == Resource::Network;
        let unanswered = self.history.samples().filter(|_| network);
        let unanswered = unanswered.filter_map(|sample| {
            let probe = sample.probe?;
            (probe.outcome == ProbeOutcome::Timeout)
                .then(|| (sample.elapsed, answer(sample, probe)))
        });
        let mut marks: Vec<(f64, String)> = unanswered.collect();
        let events = self.event_marks.iter();
        marks.extend(events.map(|(at, name)| (*at, tr(name).to_owned())));
        let chart = Chart {
            history: &self.history,
            devices: &self.devices,
            palette: &palette,
            kind: ChartKind::Overlay,
            shown: &shown,
            focus: self.resource,
            sort: SortKey::Cpu,
            seconds: self.seconds(),
            marks: &marks,
            titles: &Titles::new(),
        };
        let height = (ui.available_height() * 0.38).clamp(110.0, 260.0);
        let size = vec2(ui.available_width(), height);
        if let Some(at) = chart.show(ui, size, &mut self.review) {
            self.review.select(at);
        }
        let selected = self.review.selected();
        let Some(sample) = selected.and_then(|at| self.history.nearest(at)) else {
            return;
        };
        let time = sample.time;
        let when = time.map_or_else(|| tr("The chosen moment").into(), format::date_and_time);
        ui.horizontal(|ui| {
            announced(&ui.label(RichText::new(&when).font(theme::semibold(14.0))));
            // A file can come from another computer.
            if self.can_ask
                && self.file.is_none()
                && drawn_button(ui, true, tr("Ask AI…"), pictures::chat).clicked()
            {
                let name = self.devices.name(self.resource);
                let value = self.devices.text(self.resource, sample);
                self.asked = Some(tf!(
                    "What was happening at {when}, when {name} was at {value}?",
                    when,
                    name,
                    value
                ));
            }
        });
        ui.horizontal_wrapped(|ui| {
            for resource in &shown {
                let mut value = self.devices.text(*resource, sample);
                if *resource == Resource::Network {
                    value = format!("{value} {}", self.devices.detail(*resource, sample));
                }
                let text = format!("{} {value}", self.devices.name(*resource));
                ui.label(RichText::new(text).color(palette.readout.of(*resource)));
            }
        });
        let before = self
            .history
            .between(sample.elapsed - NEARBY, sample.elapsed);
        let heard = before.rev().filter(|_| network);
        let heard = { heard }.find_map(|sample| Some(answer(sample, sample.probe?)));
        if let Some(text) = heard {
            ui.label(text);
        }
        if let Some(text) = stood_still(sample) {
            announced(&ui.label(RichText::new(text).color(palette.critical)));
        }
        ui.add(Label::new(started_and_ended(sample)).truncate());
        let disk = matches!(self.resource, Resource::Disk(_));
        if self.below == Below::Disk && !disk {
            self.below = Below::Periods;
        }
        ui.horizontal(|ui| {
            for (below, name) in [
                (Below::Periods, tr("Compare periods")),
                (Below::Moment, tr("Selected moment")),
                (Below::Disk, tr("Disk use by program")),
                (Below::Events, tr("Windows events")),
            ] {
                if below == Below::Disk && !disk {
                    continue;
                }
                // The logs of this computer say nothing about a file, which can come from another one.
                let logs = cfg!(windows) && self.file.is_none();
                if below == Below::Events && !logs && self.events.is_none() {
                    continue;
                }
                if tab(ui, name, self.below == below, 13.0).clicked() {
                    self.below = below;
                }
            }
        });
        if self.below == Below::Events {
            self.events(ui);
            return;
        }
        if self.below == Below::Disk {
            let disk = self.devices.disk(self.resource, sample);
            let used = disk.and_then(|disk| disk_use(&self.history, sample.elapsed, &disk.id));
            disk_users(ui, used.as_ref());
            return;
        }
        let key = self.resource.sort_key();
        if self.below == Below::Periods {
            let at = sample.elapsed;
            let current = |(moment, resource, _): &(f64, Resource, Compared)| {
                *moment == at && *resource == self.resource
            };
            if !self.compared.as_ref().is_some_and(current) {
                let value = |sample: &SystemSample| self.devices.value(self.resource, sample);
                let compared = Compared {
                    whole: Periods::new(&self.history, at, value),
                    programs: compare(&self.history, at, key, COMPARED),
                    leaders: leaders(&self.history, at, key),
                };
                self.compared = Some((at, self.resource, compared));
            }
            self.comparison(ui, key);
        } else {
            let when = time.map_or_else(|| tr("that moment").into(), format::time);
            recorded(ui, sample, key, &when);
        }
    }

    fn mark_events(&mut self) {
        let events = self.events.iter().flatten().flat_map(|events| &events.list);
        let marks = events
            .filter_map(|event| Some((moment(&self.history, event.time)?, event.kind.name())));
        self.event_marks = marks.collect();
    }

    fn read_events(&mut self, ctx: &Context) {
        if let Some(read) = self.reading.take() {
            self.events = Some(read);
            self.mark_events();
        }
        let first = self.history.samples().next();
        let first = first.and_then(|sample| sample.time);
        let last = self.history.latest().and_then(|sample| sample.time);
        if let (None, false, Some(first), Some(last)) =
            (&self.events, self.reading.running(), first, last)
        {
            let ago = |time: SystemTime| time.elapsed().unwrap_or_default();
            let (since, until) = (ago(first), ago(last));
            self.reading.start(ctx, move || {
                resourcemon_collectors::events(since, until).ok_or_else(|| tr(ONLY_WINDOWS).into())
            });
        }
    }

    fn events(&mut self, ui: &mut Ui) {
        let first = self.history.samples().next();
        let first = first.and_then(|sample| sample.time);
        let events = match &self.events {
            Some(Ok(events)) => events,
            Some(Err(problem)) => {
                ui.label(problem);
                return;
            }
            None => {
                ui.label(RichText::new(tr("Reading…")).weak());
                return;
            }
        };
        ui.label(RichText::new(reliability::coverage(events, first)).weak());
        if events.list.is_empty() {
            ui.label(tr("Nothing was found in the records that were read."));
            return;
        }
        let mut chosen = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for event in &events.list {
                if ui.link(line(event)).clicked() {
                    chosen = moment(&self.history, event.time);
                }
            }
        });
        if let Some(at) = chosen {
            self.review.select(at);
        }
    }

    fn comparison(&self, ui: &mut Ui, key: SortKey) {
        let Some((.., compared)) = &self.compared else {
            return;
        };
        if let Some(leaders) = &compared.leaders {
            let text = RichText::new(who(leaders, key)).font(theme::semibold(15.0));
            ui.add(Label::new(text).wrap());
        }
        let note = match key {
            SortKey::Io => tr(" Programs show their traffic with files, networks and devices."),
            _ => "",
        };
        let text = tf!(
            "Averages of 10 s before, during and after the moment, with the number of readings.{note}",
            note
        );
        ui.label(RichText::new(text).small().weak());
        let unit = self.devices.unit(self.resource);
        let mean = |periods: &Periods, index: usize, text: &dyn Fn(f64) -> String| {
            periods.0[index].map_or_else(
                || format::MISSING.into(),
                |mean| format!("{} ({})", text(mean.value), mean.samples),
            )
        };
        let change = |periods: &Periods, text: &dyn Fn(f64) -> String| {
            periods.change().map_or_else(
                || format::MISSING.into(),
                |change| format::change(change, '−', text),
            )
        };
        let machine = |value: f64| unit.text(value);
        let program = |value: f64| format::usage_text(key, Some(value));
        let right = Layout::right_to_left(Align::Center);
        let mut lines = Vec::new();
        let table = TableBuilder::new(ui)
            .id_salt("comparison")
            .auto_shrink(false)
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::remainder().clip(true))
            .columns(Column::exact(120.0), 4)
            .header(24.0, |mut header| {
                header.col(|ui| {
                    ui.strong(tr("Program"));
                });
                for name in [tr("Before"), tr("During"), tr("After"), tr("Change")] {
                    header.col(|ui| {
                        ui.with_layout(right, |ui| ui.strong(name));
                    });
                }
            })
            .body(|body| {
                body.rows(24.0, compared.programs.len() + 1, |mut row| {
                    let (name, periods, text): (String, &Periods, &dyn Fn(f64) -> String) =
                        match row.index() {
                            0 => {
                                let name = tf!(
                                    "{name}, whole machine",
                                    name = self.devices.name(self.resource)
                                );
                                (name, &compared.whole, &machine)
                            }
                            index => {
                                let (name, periods) = &compared.programs[index - 1];
                                (name.to_string(), periods, &program)
                            }
                        };
                    row.col(|ui| {
                        ui.add(Label::new(&name).truncate());
                    });
                    for index in 0..3 {
                        row.col(|ui| {
                            ui.with_layout(right, |ui| ui.label(mean(periods, index, text)));
                        });
                    }
                    row.col(|ui| {
                        ui.with_layout(right, |ui| ui.label(change(periods, text)));
                    });
                    row_item(&row.response(), None, &name, || {
                        vec![
                            (tr("Before"), mean(periods, 0, text)),
                            (tr("During"), mean(periods, 1, text)),
                            (tr("After"), mean(periods, 2, text)),
                            (tr("Change"), change(periods, text)),
                        ]
                    });
                    lines.push(row.response().rect.bottom());
                });
            });
        row_lines(ui, table.inner_rect, &lines);
    }

    /// Shows a moment in the present recording, or in the longer trends if it is older.
    pub fn show_moment(&mut self, around: &Around<'_>, milliseconds: i64, measure: usize) {
        self.freeze(around);
        self.trends.look_at(milliseconds, measure);
        if !self.open_moment(milliseconds, around) {
            self.tab = Tab::Trends;
        }
    }

    /// Shows a moment from the longer trends, if it is still in memory. Otherwise storage is asked whether it kept the
    /// peak there. Returns whether it is shown already.
    pub fn open_moment(&mut self, milliseconds: i64, around: &Around<'_>) -> bool {
        let wanted = measures::time(milliseconds);
        // It can be newer than what this window took over.
        if nearest(&self.history, wanted).is_none()
            && nearest(&around.readings.history, wanted).is_some()
        {
            self.freeze(around);
        }
        self.message = None;
        self.spike = None;
        if self.show_nearest(wanted) {
            self.tab = Tab::Detailed;
            return true;
        }
        let storage = around.storage;
        self.spike = storage.map(|storage| (storage.spike(wanted), Some(wanted)));
        false
    }

    /// Selects the sample of a time and the resource of the longer trends. Returns whether there is one.
    fn show_nearest(&mut self, wanted: SystemTime) -> bool {
        let Some(sample) = nearest(&self.history, wanted) else {
            return false;
        };
        self.review.select(sample.elapsed);
        let resource = self.trends.resource();
        if self.devices.shown().any(|shown| shown == resource) {
            self.resource = resource;
        }
        true
    }

    fn incidents(&mut self, ui: &mut Ui, around: &Around<'_>) {
        let Some(folder) = around.folder else {
            ui.label(tr("There is no folder to keep incidents in."));
            return;
        };
        if self.stale && !self.listing.running() {
            let folder = folder.to_owned();
            let list = move || captures::list(&folder, captures::KEPT);
            self.listing.start(ui.ctx(), list);
        }
        ui.label(RichText::new(tf!("In {folder}", folder = folder.display())).weak());
        let Some(incidents) = &self.incidents else {
            ui.label(tr("Reading…"));
            return;
        };
        if incidents.is_empty() {
            ui.add_space(24.0);
            ui.label(tr(
                "No incidents are saved. Automatic captures are set up in Preferences.",
            ));
            return;
        }
        let mut open = None;
        let height = (ui.available_height() - 40.0).max(60.0);
        ScrollArea::vertical()
            .auto_shrink(false)
            .max_height(height)
            .show_rows(ui, 24.0, incidents.len(), |ui, rows| {
                for index in rows {
                    let incident = &incidents[index];
                    let when = format::date_and_time(incident.time);
                    let text = format!("{when}   {}", incident.reason);
                    let button = Button::selectable(index == self.chosen, text)
                        .truncate()
                        .min_size(vec2(ui.available_width(), 24.0));
                    let button = ui.add(button);
                    if button.clicked() {
                        self.chosen = index;
                    }
                    let enter =
                        button.has_focus() && ui.input(|input| input.key_pressed(Key::Enter));
                    if button.double_clicked() || enter {
                        open = Some(incident.path.clone());
                    }
                }
            });
        let chosen = incidents.get(self.chosen);
        ui.horizontal(|ui| {
            if drawn_button(ui, !self.files.running(), tr("Open"), pictures::folder).clicked() {
                open = chosen.map(|incident| incident.path.clone());
            }
            let button = drawn_button(ui, self.can_log, tr("Show in log"), pictures::log);
            let no_room = tr("The window is too narrow for the log.");
            if button.on_disabled_hover_text(no_room).clicked() {
                self.logged = chosen.cloned();
            }
        });
        if let Some(path) = open {
            self.open_path(ui.ctx(), path);
        }
    }

    #[cfg(test)]
    pub fn show_network(&mut self, sample: SystemSample) {
        let at = sample.elapsed;
        self.history.push(sample, Duration::from_secs(1));
        self.resource = Resource::Network;
        self.restart(Some(at));
        self.review.focus();
    }

    #[cfg(test)]
    pub fn select(&mut self, at: f64) {
        self.review.select(at);
    }

    #[cfg(test)]
    pub fn selected(&self) -> Option<f64> {
        self.review.selected()
    }
}

/// The reading closest to a time of the clock.
fn moment(history: &History, time: SystemTime) -> Option<f64> {
    let apart = |sample: &SystemSample| {
        let apart = sample.time?.duration_since(time);
        Some(apart.unwrap_or_else(|error| error.duration()))
    };
    let timed = history
        .samples()
        .filter_map(|sample| Some((apart(sample)?, sample.elapsed)));
    timed.min_by_key(|(apart, _)| *apart).map(|(_, at)| at)
}

fn line(event: &Event) -> String {
    let mut line = format!("{}  {}", format::time(event.time), tr(event.kind.name()));
    let details = reliability::details(event);
    for part in [&details, &format!("{} {}", event.source, event.id)] {
        if !part.is_empty() {
            line += " · ";
            line += part;
        }
    }
    line
}

/// What an address said when a sample was taken.
fn answer(sample: &SystemSample, probe: ProbeReading) -> String {
    let address = tf!("Address {number}", number = probe.target);
    let when = sample.time.map(format::time).unwrap_or_default();
    match probe.outcome {
        ProbeOutcome::Reply(milliseconds) => tf!(
            "{address} answered after {time} ms at {when}",
            address,
            time = format!("{milliseconds:.0}"),
            when
        ),
        ProbeOutcome::Timeout => tf!("{address} did not answer at {when}", address, when),
        ProbeOutcome::Unavailable => {
            tf!("{address} could not be reached at {when}", address, when)
        }
    }
}

fn open(path: PathBuf) -> Result<Done, String> {
    let recording = captures::open(&path).map_err(|error| {
        tf!(
            "{file} could not be opened: {error}.",
            file = path.display(),
            error
        )
    })?;
    if recording.samples.is_empty() {
        return Err(tf!("{file} has no readings.", file = path.display()));
    }
    Ok(Done::Opened(path, Box::new(recording)))
}

fn disk_users(ui: &mut Ui, used: Option<&DiskUse>) {
    let Some(used) = used else {
        ui.label(tr(
            "Not known for this moment. Windows tells only the background service who uses a disk.",
        ));
        return;
    };
    let note = tr(
        "Averages of 10 s around the moment. Only what reached the disk counts. What Windows writes later on behalf of \
        programs counts for System.",
    );
    ui.label(RichText::new(note).small().weak());
    let user = |user: &DiskUser| {
        let rates = [user.read, user.write].map(|rate| Some(f64::from(rate)));
        (user.name.to_string(), rates[0], rates[1])
    };
    let mut rows: Vec<(String, Option<f64>, Option<f64>)> = used.users.iter().map(user).collect();
    let (read, write) = used.rest();
    rows.push((tr("Others").into(), read, write));
    rows.push((tr("Whole disk").into(), used.read, used.write));
    let right = Layout::right_to_left(Align::Center);
    let mut lines = Vec::new();
    let table = TableBuilder::new(ui)
        .id_salt("disk users")
        .auto_shrink(false)
        .cell_layout(Layout::left_to_right(Align::Center))
        .column(Column::remainder().clip(true))
        .columns(Column::exact(120.0), 2)
        .header(24.0, |mut header| {
            header.col(|ui| {
                ui.strong(tr("Program"));
            });
            for name in [tr("Read"), tr("Write")] {
                header.col(|ui| {
                    ui.with_layout(right, |ui| ui.strong(name));
                });
            }
        })
        .body(|body| {
            body.rows(24.0, rows.len(), |mut row| {
                let (name, read, write) = &rows[row.index()];
                row.col(|ui| {
                    ui.add(eframe::egui::Label::new(name).truncate());
                });
                for value in [read, write] {
                    row.col(|ui| {
                        ui.with_layout(right, |ui| ui.label(format::rate(*value)));
                    });
                }
                row_item(&row.response(), None, name, || {
                    vec![
                        (tr("Read"), format::rate(*read)),
                        (tr("Write"), format::rate(*write)),
                    ]
                });
                lines.push(row.response().rect.bottom());
            });
        });
    row_lines(ui, table.inner_rect, &lines);
}

/// The sample of a time, or one that is seconds away.
fn nearest(history: &History, wanted: SystemTime) -> Option<&SystemSample> {
    let away = |sample: &&SystemSample| {
        let time = sample.time.unwrap_or(SystemTime::UNIX_EPOCH);
        let after = time.duration_since(wanted);
        after.unwrap_or_else(|error| error.duration())
    };
    let nearest = history.samples().min_by_key(away);
    nearest.filter(|sample| away(sample) < Duration::from_secs(10))
}

/// The events in the time of some samples.
fn part_of_events(events: &Events, samples: &[SystemSample]) -> Option<Events> {
    let mut events = events.clone();
    let (first, last) = (samples.first()?.time?, samples.last()?.time?);
    events
        .list
        .retain(|event| (first..=last).contains(&event.time));
    Some(events)
}

/// Names the program that used most and the one that rose most, in one or two sentences.
fn who(leaders: &Leaders, key: SortKey) -> String {
    let value = |periods: &Periods, index: usize| {
        let mean = periods.0[index]?;
        Some(format::usage_text(key, Some(mean.value)))
    };
    let (program, periods) = &leaders.most;
    let during = value(periods, 1).unwrap_or_default();
    // A rise that the texts round to nothing is none.
    let rose = leaders.rose.as_ref();
    let rose = rose.filter(|(_, periods)| value(periods, 0) != value(periods, 1));
    let most = tf!("{program} used most: {during}.", program, during);
    let Some((name, periods)) = rose else {
        return most;
    };
    let before = value(periods, 0);
    if name == program {
        return match before {
            Some(before) => tf!(
                "{program} used most and rose most: from {before} to {during}.",
                program,
                before,
                during
            ),
            None => tf!(
                "{program} used most: {during}. It was not among the busiest programs before.",
                program,
                during
            ),
        };
    }
    let (program, during) = (name, value(periods, 1).unwrap_or_default());
    let rose = match before {
        Some(before) => tf!(
            "{program} rose most: from {before} to {during}.",
            program,
            before,
            during
        ),
        None => tf!(
            "{program} rose most: to {during}. It was not among the busiest programs before.",
            program,
            during
        ),
    };
    format!("{most} {rose}")
}

/// What did not go on at a moment: the readings before it, or programs.
fn stood_still(sample: &SystemSample) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(seconds) = sample.stalled {
        parts.push(tf!(
            "There were no readings for {seconds} s before this. The computer stood still, or only ResourceMon did.",
            seconds = format!("{seconds:.0}")
        ));
    }
    if let Some(hung) = sample.hung.as_ref().filter(|hung| !hung.is_empty()) {
        parts.push(tf!(
            "Not responding: {programs}",
            programs = hung.join(", ")
        ));
    }
    (!parts.is_empty()).then(|| parts.join("  "))
}

/// Which processes started and ended since the reading before a moment.
fn started_and_ended(sample: &SystemSample) -> String {
    let Some(changes) = &sample.changes else {
        return tr("Which processes started or ended is not known for this moment.").into();
    };
    let list = |changed: &Changed| {
        let named = changed.named.iter();
        let mut named: Vec<_> = named.map(|(name, pid)| format!("{name} ({pid})")).collect();
        if changed.others > 0 {
            named.push(tf!("and {more} more", more = changed.others));
        }
        if named.is_empty() {
            format::MISSING.into()
        } else {
            named.join(", ")
        }
    };
    let (started, ended) = (list(&changes.started), list(&changes.ended));
    format!("{}: {started}  ·  {}: {ended}", tr("Started"), tr("Ended"))
}

#[cfg(test)]
mod tests {
    use egui_kittest::{Harness, kittest::Queryable};
    use resourcemon_core::{Changes, EventKind};

    use super::*;

    #[test]
    fn a_part_of_a_recording_has_only_its_own_events() {
        let time = |second| SystemTime::UNIX_EPOCH + Duration::from_secs(second);
        let sample = |clock: Option<u64>| SystemSample {
            time: clock.map(time),
            ..Default::default()
        };
        let events = Events {
            list: [9, 10, 20, 21]
                .map(|at| Event {
                    time: time(at),
                    kind: EventKind::Disk,
                    source: "disk".into(),
                    id: 7,
                    failure: None,
                })
                .into(),
            ..Default::default()
        };
        let part = |samples: &[SystemSample]| part_of_events(&events, samples);
        let kept = part(&[sample(Some(10)), sample(None), sample(Some(20))]).unwrap();
        let kept: Vec<_> = kept.list.iter().map(|event| event.time).collect();
        assert_eq!(kept, [time(10), time(20)]);
        assert!(part(&[]).is_none());
        assert!(
            part(&[sample(None), sample(Some(20))]).is_none(),
            "nobody knows when"
        );
    }

    #[test]
    fn a_disk_that_only_the_file_had_goes_with_it() {
        let around = Around {
            readings: &Readings {
                info: Arc::default(),
                history: History::new(Duration::from_secs(60)),
                processes: None,
            },
            devices: &Devices::default(),
            settings: &Settings::default(),
            storage: None,
            folder: None,
        };
        let mut window = HistoryWindow::new(&around);
        window.resource = Resource::Disk(2);
        window.freeze(&around);
        assert_eq!(window.resource, Resource::Cpu);
        window.resource = Resource::Memory;
        window.freeze(&around);
        assert_eq!(window.resource, Resource::Memory);
    }

    #[test]
    fn a_moment_tells_what_stood_still_only_if_something_did() {
        let mut sample = SystemSample::default();
        assert_eq!(stood_still(&sample), None);
        sample.hung = Some([].into());
        assert_eq!(stood_still(&sample), None, "all responded");
        sample.stalled = Some(9.2);
        sample.hung = Some(["editor.exe".into()].into());
        let text = stood_still(&sample).unwrap();
        assert!(text.starts_with("There were no readings for 9 s before this."));
        assert!(text.ends_with("Not responding: editor.exe"));
    }

    #[test]
    fn a_sentence_names_who_used_most_and_who_rose_most() {
        let mean =
            |value: Option<f64>| value.map(|value| resourcemon_core::Mean { value, samples: 9 });
        let program = |name: &str, before, during| {
            let periods = Periods([mean(before), mean(Some(during)), None]);
            (Arc::<str>::from(name), periods)
        };
        let steady = program("steady.exe", Some(60.0), 60.0);
        let busy = program("busy.exe", Some(10.0), 50.0);
        let new = program("new.exe", None, 80.0);
        for (most, rose, expected) in [
            (&steady, None, "steady.exe used most: 60.0%."),
            (
                &steady,
                Some(&busy),
                "steady.exe used most: 60.0%. busy.exe rose most: from 10.0% to 50.0%.",
            ),
            (
                &busy,
                Some(&busy),
                "busy.exe used most and rose most: from 10.0% to 50.0%.",
            ),
            (
                &new,
                Some(&new),
                "new.exe used most: 80.0%. It was not among the busiest programs before.",
            ),
            (
                &steady,
                Some(&program("late.exe", None, 5.0)),
                "steady.exe used most: 60.0%. late.exe rose most: to 5.0%. It was not among the busiest programs before.",
            ),
            (
                &steady,
                Some(&program("still.exe", Some(1.0), 1.01)),
                "steady.exe used most: 60.0%.",
            ),
        ] {
            let leaders = Leaders {
                most: most.clone(),
                rose: rose.cloned(),
            };
            assert_eq!(who(&leaders, SortKey::Cpu), expected);
        }
    }

    #[test]
    fn no_change_differs_from_one_that_is_not_known() {
        let text = |changes| {
            started_and_ended(&SystemSample {
                changes,
                ..Default::default()
            })
        };
        assert!(text(None).contains("not known"));
        let nothing = text(Some(Changes::default()));
        assert_eq!(nothing, "Started: –  ·  Ended: –");
        let started = Changed {
            named: [("a.exe".into(), 7), ("b.exe".into(), 9)].into(),
            others: 3,
        };
        let changes = Changes {
            started,
            ..Default::default()
        };
        let some = text(Some(changes));
        assert_eq!(
            some,
            "Started: a.exe (7), b.exe (9), and 3 more  ·  Ended: –"
        );
    }

    #[test]
    fn who_used_a_disk_is_listed_with_the_rest() {
        let used = DiskUse {
            users: vec![DiskUser {
                name: "copy.exe".into(),
                read: 3e6,
                write: 0.0,
            }],
            read: Some(5e6),
            write: Some(1e6),
            samples: 10,
        };
        let mut ready = false;
        let mut harness = Harness::new_ui_state(
            move |ui, used: &mut Option<DiskUse>| {
                if !std::mem::replace(&mut ready, true) {
                    crate::theme::install_fonts(ui.ctx());
                    return;
                }
                disk_users(ui, used.as_ref());
            },
            Some(used),
        );
        harness.run_steps(3);
        for label in ["copy.exe", "Others", "Whole disk"] {
            harness.get_by_role_and_label(eframe::egui::Role::ListItem, label);
        }
        assert_eq!(
            harness.query_all_by_label(&format::rate(Some(1e6))).count(),
            2
        );
        *harness.state_mut() = None;
        harness.run_steps(2);
        harness.get_by_label_contains("Not known for this moment.");
    }

    #[test]
    fn an_event_belongs_to_the_nearest_reading() {
        let time = |second| SystemTime::UNIX_EPOCH + Duration::from_secs(second);
        let mut history = History::new(Duration::from_secs(100));
        assert_eq!(moment(&history, time(1_000)), None);
        for (elapsed, clock) in [(1.0, Some(1_000)), (2.0, None), (3.0, Some(1_002))] {
            let sample = SystemSample {
                elapsed,
                time: clock.map(time),
                ..Default::default()
            };
            history.push(sample, Duration::from_secs(1));
        }
        assert_eq!(moment(&history, time(900)), Some(1.0));
        assert_eq!(moment(&history, time(1_002)), Some(3.0));
        let event = Event {
            time: time(1_002),
            kind: EventKind::Disk,
            source: "disk".into(),
            id: 7,
            failure: None,
        };
        assert!(line(&event).ends_with("Disk error · disk 7"));
    }
}
