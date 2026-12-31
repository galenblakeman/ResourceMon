//! The log beside the dashboard, like the end of a file that grows: lines of averages, and what happened between
//! them. It is only in memory, because History keeps the readings. Saved incidents have a line each, which opens them.

use std::{
    collections::{HashSet, VecDeque},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use eframe::egui::{
    self, Align, Align2, CentralPanel, Color32, CursorIcon, FontId, Frame, Layout, Margin, Painter,
    Panel, Pos2, Rect, RichText, Role, ScrollArea, Sense, Stroke, Ui, UiBuilder, WidgetInfo, pos2,
    vec2,
};
use resourcemon_core::{ProbeOutcome, SystemSample, milliseconds};
use resourcemon_monitor::{
    Monitoring,
    dates::{self, Date},
    measures,
};
use resourcemon_storage::{Logged, MAX_LOGGED};

use crate::{
    background::Task,
    captures::{self, Captures, Incident, Outcome},
    format,
    lang::tr,
    pictures,
    resources::{Devices, Resource, Unit},
    settings::{Entry, LogHeight, LogOptions},
    tf, theme,
    widgets::{Check, Draw, button_width, picture_button, small_button},
};

/// Seconds between two looks into the folder with incidents, where other programs save too.
const LOOK: f64 = 10.0;
/// Lines of averages, which cover more than two hours at first. Events have room of their own, so that they stay longer.
const MOST: usize = 1_000;
/// How far below its limit a reading is normal again, so that one around the limit does not fill the log.
pub const BELOW: f64 = 5.0;
const ROW: f32 = 20.0;
/// How often a line is drawn while it is typed.
const FRAME: Duration = Duration::from_millis(33);
/// The same while it only fades, and for how many seconds the row of an event and new text do.
const FADE: Duration = Duration::from_millis(66);
const FLASH: f64 = 1.0;
const AFTERGLOW: f64 = 1.5;
/// How often in a second a sign changes that is not decoded yet.
const CHANGES: f64 = 15.0;
/// Lines that wait to be typed. Those before them are there at once, so that the log does not fall behind.
const BEHIND: u64 = 3;
const RESOURCES: usize = Resource::ALL.len();

/// What stands before an event.
#[derive(Clone, Copy, PartialEq)]
enum Sign {
    Up,
    Down,
    Cancel,
    Capture,
    Save,
}

impl Sign {
    /// With the names that saved events have.
    const ALL: [(Self, &str, Draw); 5] = [
        (Self::Up, "up", pictures::up),
        (Self::Down, "down", pictures::down),
        (Self::Cancel, "cancel", pictures::cancel),
        (Self::Capture, "capture", pictures::capture),
        (Self::Save, "save", pictures::save),
    ];
}

/// Whose color an event has.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Tone {
    Of(Resource),
    Warning,
    Accent,
}

impl Tone {
    /// The name that a saved event has.
    fn key(self) -> &'static str {
        match self {
            Self::Of(resource) => resource.key(),
            Self::Warning => "warning",
            Self::Accent => "accent",
        }
    }

    fn find(key: &str) -> Self {
        let resource = Resource::ALL.into_iter().find(|one| one.key() == key);
        match resource {
            Some(resource) => Self::Of(resource),
            None if key == "warning" => Self::Warning,
            None => Self::Accent,
        }
    }
}

enum Kind {
    /// The averages since the last such line, in the order of [`Resource::ALL`].
    Status([Option<f64>; RESOURCES]),
    Event {
        sign: Sign,
        tone: Tone,
        text: String,
        /// Its file, which may not be there yet or any more.
        incident: Option<PathBuf>,
    },
}

struct Line {
    elapsed: f64,
    time: Option<SystemTime>,
    /// The local day.
    day: Option<Date>,
    kind: Kind,
}

/// What a row of the list shows.
enum Row<'a> {
    /// The day of the lines below it.
    Day(SystemTime),
    /// With its number since the start.
    Line(u64, &'a Line),
}

impl Line {
    fn new(elapsed: f64, time: Option<SystemTime>, kind: Kind) -> Self {
        Self {
            elapsed,
            time,
            day: time.and_then(dates::day),
            kind,
        }
    }

    /// As it is saved. Without a time nobody could tell later when it was.
    fn logged(&self) -> Option<Logged> {
        let Kind::Event {
            sign,
            tone,
            text,
            incident,
        } = &self.kind
        else {
            return None;
        };
        let sign = Sign::ALL.iter().find(|(one, ..)| one == sign)?.1;
        let file = incident.as_deref().and_then(Path::file_name);
        Some(Logged {
            time: milliseconds(self.time?),
            sign: sign.into(),
            tone: tone.key().into(),
            text: text.clone(),
            file: file.map(|name| name.to_string_lossy().into()),
        })
    }

    fn incident(&self) -> Option<&Path> {
        match &self.kind {
            Kind::Event { incident, .. } => incident.as_deref(),
            Kind::Status(_) => None,
        }
    }

    fn is_event(&self) -> bool {
        matches!(self.kind, Kind::Event { .. })
    }
}

/// Whether something holds. It changes only once the opposite lasted for some seconds.
#[derive(Default)]
struct Turn {
    on: bool,
    /// Since when it is the opposite.
    since: Option<f64>,
    began: f64,
}

enum Change {
    Began,
    /// After so many seconds.
    Ended(f64),
}

impl Turn {
    fn see(&mut self, now: f64, on: bool, hold: f64) -> Option<Change> {
        if on == self.on {
            self.since = None;
            return None;
        }
        let since = *self.since.get_or_insert(now);
        if now - since < hold {
            return None;
        }
        (self.on, self.since) = (on, None);
        if on {
            self.began = since;
            Some(Change::Began)
        } else {
            Some(Change::Ended(since - self.began))
        }
    }
}

/// What is known about one resource.
#[derive(Default)]
struct State {
    /// Another device has another name, and then begins again.
    name: String,
    /// Whether there was a reading. A computer without a graphics card does not lose any.
    known: bool,
    missing: Turn,
    high: Turn,
    highest: f64,
    sum: f64,
    count: u32,
}

/// Where the log is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// The height that there is room for, which the user may have chosen differently.
    pub height: LogHeight,
    /// The width beside the gauges or the chart, and the most that it can have there.
    pub width: f32,
    pub widest: f32,
    /// What it takes from the width of a strip of gauges.
    pub of_strip: f32,
    /// Which heights there is room for, in the order of [`LogHeight::ALL`].
    pub fits: [bool; 3],
}

/// What was asked for in the panel.
pub enum Asked {
    Close,
    Height(LogHeight),
    /// To show this moment, by its elapsed seconds and its time.
    Moment(f64, Option<SystemTime>),
    Incident(PathBuf),
}

/// Looks for incidents that the log does not know, whoever saved them.
#[derive(Default)]
pub struct Finder {
    found: Task<(HashSet<PathBuf>, Vec<Incident>)>,
    next: f64,
}

impl Finder {
    /// `rules` is whether the log tells what rules saved.
    pub fn look(
        &mut self,
        ctx: &egui::Context,
        log: &mut Log,
        folder: &Path,
        latest: &SystemSample,
        rules: bool,
    ) {
        // A folder that cannot be read now may be there again later.
        if let Some(Ok((files, mut new))) = self.found.take() {
            new.retain(|incident| rules || !captures::is_automatic(&incident.path));
            log.files = files;
            log.add_incidents(new, latest);
        }
        if !self.found.running() && latest.elapsed >= self.next {
            self.next = latest.elapsed + LOOK;
            let (folder, known) = (folder.to_owned(), log.files.clone());
            self.found
                .start(ctx, move || captures::look(&folder, &known));
        }
    }
}

#[derive(Default)]
pub struct Log {
    lines: VecDeque<Line>,
    /// How many of them are events.
    events: usize,
    /// Events to save, if they are kept.
    unsaved: Vec<Logged>,
    keep: bool,
    states: [State; RESOURCES],
    /// Whether each address does not answer.
    silent: Vec<(String, Turn)>,
    /// Since when the next line of averages counts.
    since: Option<f64>,
    /// How many captures there were.
    captured: u64,
    /// The numbers of captures that are not saved yet.
    waiting: Vec<u64>,
    /// The incident files that are there. A line whose file is not leads to its moment.
    pub files: HashSet<PathBuf>,
    /// The incident whose line to show.
    reveal: Option<PathBuf>,
    events_only: bool,
    /// Lines and events since the start, and how many of them were there when the end was last in view.
    added: [u64; 2],
    seen: [u64; 2],
    /// How many lines are typed out, since the start, and when the next one began.
    typed: u64,
    began: Option<f64>,
    /// The lines that fade, and since when.
    fresh: Vec<(u64, f64)>,
    /// Whether to go to the end.
    pub follow: bool,
    /// The moment of the line below the pointer.
    pub pointed: Option<f64>,
}

impl Log {
    fn add(&mut self, elapsed: f64, time: Option<SystemTime>, kind: Kind) {
        let line = Line::new(elapsed, time, kind);
        let is_event = line.is_event();
        self.make_room(is_event);
        self.added[0] += 1;
        self.added[1] += u64::from(is_event);
        if self.keep {
            self.unsaved.extend(line.logged());
        }
        self.lines.push_back(line);
    }

    /// Makes room for one more line, and counts it.
    fn make_room(&mut self, is_event: bool) {
        let (count, most) = if is_event {
            (self.events, MAX_LOGGED)
        } else {
            (self.lines.len() - self.events, MOST)
        };
        // shortcut: a view that is scrolled up moves by a line once this is full; keep its place if someone reads that long.
        if count >= most {
            // The numbers of the lines after it count from the end, so they stay.
            let oldest = self.lines.iter().position(|one| one.is_event() == is_event);
            oldest.and_then(|oldest| self.lines.remove(oldest));
        } else {
            self.events += usize::from(is_event);
        }
    }

    /// Adds incidents that no line tells of yet, each where it happened. They are not saved, because their files are.
    pub fn add_incidents(&mut self, incidents: Vec<Incident>, latest: &SystemSample) {
        for incident in incidents {
            self.add_incident(incident, latest);
        }
    }

    fn add_incident(&mut self, incident: Incident, latest: &SystemSample) {
        let told = |line: &Line| line.incident() == Some(&incident.path);
        let Some(now) = latest.time.filter(|_| !self.lines.iter().any(told)) else {
            return;
        };
        let ago = milliseconds(now) - milliseconds(incident.time);
        let elapsed = latest.elapsed - ago as f64 / 1_000.0;
        let kind = Kind::Event {
            sign: Sign::Capture,
            tone: Tone::Accent,
            text: incident.reason,
            incident: Some(incident.path),
        };
        self.make_room(true);
        let before = |line: &Line| line.time.is_some_and(|time| time <= incident.time);
        let place = self.lines.iter().rposition(before).map_or(0, |at| at + 1);
        let number = self.added[0] - self.lines.len() as u64 + place as u64 + 1;
        // Nobody missed what happened before the start.
        let earlier = elapsed < 0.0;
        if earlier || number <= self.seen[0] {
            self.seen = self.seen.map(|seen| seen + 1);
        }
        self.typed += u64::from(earlier || number <= self.typed);
        for (other, _) in &mut self.fresh {
            *other += u64::from(*other >= number);
        }
        self.added = self.added.map(|added| added + 1);
        let line = Line::new(elapsed, Some(incident.time), kind);
        self.lines.insert(place, line);
    }

    /// Goes to the line of an incident, which gets one if it has none.
    pub fn reveal(&mut self, incident: Incident, latest: &SystemSample) {
        self.reveal = Some(incident.path.clone());
        self.files.insert(incident.path.clone());
        self.add_incident(incident, latest);
    }

    /// The events since the last time, to save them.
    pub fn unsaved(&mut self) -> Vec<Logged> {
        std::mem::take(&mut self.unsaved)
    }

    /// Puts the events of earlier runs before all others. Incidents are in `folder`.
    pub fn restore(&mut self, events: Vec<Logged>, started: SystemTime, folder: Option<&Path>) {
        let room = MAX_LOGGED.saturating_sub(self.events);
        let first = events.len().saturating_sub(room);
        let count = events.len() - first;
        for one in events.into_iter().skip(first).rev() {
            let elapsed = (one.time - milliseconds(started)) as f64 / 1_000.0;
            let sign = Sign::ALL.iter().find(|(_, key, _)| *key == one.sign);
            let file = one
                .file
                .as_deref()
                .and_then(|file| Path::new(file).file_name());
            let kind = Kind::Event {
                sign: sign.map_or(Sign::Capture, |(sign, ..)| *sign),
                tone: Tone::find(&one.tone),
                text: one.text,
                incident: folder.zip(file).map(|(folder, file)| folder.join(file)),
            };
            let time = Some(measures::time(one.time));
            self.lines.push_front(Line::new(elapsed, time, kind));
        }
        self.events += count;
        // Nobody missed them.
        let more = count as u64;
        for number in self.added.iter_mut().chain(&mut self.seen) {
            *number += more;
        }
        self.typed += more;
        for (number, _) in &mut self.fresh {
            *number += more;
        }
    }

    /// Drops all events, because the user deleted them.
    pub fn forget_events(&mut self) {
        self.lines.retain(|line| !line.is_event());
        self.events = 0;
        self.unsaved.clear();
        // Incidents are still in their folder, so their lines come back.
        self.files.clear();
        self.fresh.clear();
        (self.typed, self.began) = (self.added[0], None);
        self.seen = self.added;
    }

    fn tell(&mut self, sample: &SystemSample, sign: Sign, tone: Tone, text: String) {
        let kind = Kind::Event {
            sign,
            tone,
            text,
            incident: None,
        };
        self.add(sample.elapsed, sample.time, kind);
    }

    /// Takes in one new sample, what addresses answered since the last one, and what the rules noticed.
    pub fn observe(
        &mut self,
        sample: &SystemSample,
        devices: &Devices,
        answers: &[(String, ProbeOutcome)],
        captures: &Captures,
        settings: &Monitoring,
        options: &LogOptions,
    ) {
        self.keep = settings.keep_events;
        let shown: Vec<Resource> = devices.shown().collect();
        for (place, resource) in Resource::ALL.into_iter().enumerate() {
            if shown.contains(&resource) {
                self.look_at(place, resource, sample, devices, options);
            }
        }
        if options.addresses {
            self.hear(sample, answers, settings, options.hold.into());
        } else {
            self.silent.clear();
        }
        self.look_for_captures(sample, captures, options.rules);
        let (now, every) = (sample.elapsed, f64::from(options.every));
        let since = *self.since.get_or_insert(now);
        if now - since >= every {
            // After a sleep, many lines would be due.
            let next = since + every;
            self.since = Some(if now - next < every { next } else { now });
            let averages = self.states.each_mut().map(|state| {
                let (sum, count) = (std::mem::take(&mut state.sum), state.count);
                state.count = 0;
                (count > 0).then(|| sum / f64::from(count))
            });
            self.add(sample.elapsed, sample.time, Kind::Status(averages));
        }
    }

    fn look_at(
        &mut self,
        place: usize,
        resource: Resource,
        sample: &SystemSample,
        devices: &Devices,
        options: &LogOptions,
    ) {
        let hold = f64::from(options.hold);
        let (now, name) = (sample.elapsed, devices.name(resource));
        let state = &mut self.states[place];
        if state.name != name {
            *state = State {
                name: name.clone(),
                ..Default::default()
            };
        }
        let value = devices.value(resource, sample);
        state.known |= value.is_some();
        if !state.known {
            return;
        }
        let missing = if options.missing {
            state.missing.see(now, value.is_none(), hold)
        } else {
            state.missing = Turn::default();
            None
        };
        let limit = options.limit(resource);
        if limit.is_none() {
            state.high = Turn::default();
        }
        let mut high = None;
        if let Some(value) = value {
            state.sum += value;
            state.count += 1;
            if let Some(limit) = limit {
                let is_high = value >= if state.high.on { limit - BELOW } else { limit };
                if is_high {
                    state.highest = state.highest.max(value);
                } else if !state.high.on {
                    state.highest = 0.0;
                }
                high = state.high.see(now, is_high, hold);
            }
        }
        let highest = state.highest;
        let tone = Tone::Of(resource);
        match missing {
            Some(Change::Began) => {
                let text = tf!("{name} has no reading", name);
                self.tell(sample, Sign::Cancel, Tone::Warning, text);
            }
            Some(Change::Ended(seconds)) => {
                let time = format::length(seconds);
                let text = tf!("{name} has readings again after {time}", name, time);
                self.tell(sample, Sign::Down, tone, text);
            }
            None => {}
        }
        match high {
            Some(Change::Began) => {
                let limit = limit.unwrap_or_default();
                let mut text = tf!("{name} above {limit}%", name, limit);
                if let Some(programs) = busiest(resource, sample) {
                    text = format!("{text}: {programs}");
                }
                self.tell(sample, Sign::Up, tone, text);
            }
            Some(Change::Ended(seconds)) => {
                let text = tf!(
                    "{name} normal again after {time}, highest {value}",
                    name,
                    time = format::length(seconds),
                    value = format::short(Unit::Percent.text(highest)),
                );
                self.tell(sample, Sign::Down, tone, text);
            }
            None => {}
        }
    }

    fn hear(
        &mut self,
        sample: &SystemSample,
        answers: &[(String, ProbeOutcome)],
        settings: &Monitoring,
        hold: f64,
    ) {
        self.silent
            .retain(|(address, _)| settings.probe_targets.contains(address));
        for (address, outcome) in answers {
            let known = self.silent.iter().position(|(other, _)| other == address);
            let place = known.unwrap_or_else(|| {
                self.silent.push((address.clone(), Turn::default()));
                self.silent.len() - 1
            });
            let silent = !matches!(outcome, ProbeOutcome::Reply(_));
            let (sign, text) = match self.silent[place].1.see(sample.elapsed, silent, hold) {
                Some(Change::Began) => (Sign::Cancel, tf!("{address} does not answer", address)),
                Some(Change::Ended(seconds)) => {
                    let time = format::length(seconds);
                    let text = tf!("{address} answers again after {time}", address, time);
                    (Sign::Down, text)
                }
                None => continue,
            };
            let tone = if silent {
                Tone::Warning
            } else {
                Tone::Of(Resource::Network)
            };
            self.tell(sample, sign, tone, text);
        }
    }

    fn look_for_captures(&mut self, sample: &SystemSample, captures: &Captures, tell: bool) {
        let new = captures.count().saturating_sub(self.captured);
        self.captured = captures.count();
        if !tell {
            self.waiting.clear();
            return;
        }
        let new = usize::try_from(new).unwrap_or(usize::MAX);
        // The newest is the first.
        let new: Vec<_> = captures.notes.iter().take(new).collect();
        for note in new.into_iter().rev() {
            let incident = match &note.outcome {
                Outcome::Waiting(path) | Outcome::Saved(path) => Some(path.clone()),
                Outcome::Alert | Outcome::Failed(_) => None,
            };
            let kind = Kind::Event {
                sign: Sign::Capture,
                tone: Tone::Warning,
                text: note.text.clone(),
                incident,
            };
            self.add(note.elapsed, note.time, kind);
            if !matches!(note.outcome, Outcome::Alert) {
                self.waiting.push(note.number);
            }
        }
        for number in std::mem::take(&mut self.waiting) {
            let note = captures.notes.iter().find(|note| note.number == number);
            match note.map(|note| &note.outcome) {
                Some(Outcome::Waiting(_)) => self.waiting.push(number),
                // Its line leads to it from now on.
                Some(Outcome::Saved(path)) => {
                    self.files.insert(path.clone());
                }
                Some(Outcome::Failed(error)) => {
                    let text = tf!("Capture not saved: {error}", error);
                    self.tell(sample, Sign::Cancel, Tone::Warning, text);
                }
                Some(Outcome::Alert) | None => {}
            }
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        devices: &Devices,
        options: &LogOptions,
        place: &Place,
    ) -> Option<Asked> {
        let palette = theme::palette(ui);
        let mut asked = None;
        self.pointed = None;
        // Beside the gauges there is hardly any height, so the buttons are above each other at the right.
        let slim = place.height == LogHeight::Gauges;
        if slim {
            let side = ((ui.available_height() - 6.0) / 5.0).floor().min(24.0);
            Panel::right("log-buttons")
                .frame(
                    Frame::new()
                        .fill(palette.header)
                        .inner_margin(Margin::symmetric(3, 1)),
                )
                .resizable(false)
                .exact_size(side + 6.0)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    asked = self.buttons(ui, place, Some(side));
                });
        } else {
            let frame = Frame::new().fill(palette.header).inner_margin(8);
            Panel::top("log-head").frame(frame).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("Log")).font(theme::semibold(15.0)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        asked = self.buttons(ui, place, None);
                    });
                });
            });
        }
        CentralPanel::default()
            .frame(Frame::new().fill(palette.card).inner_margin(if slim {
                Margin::symmetric(2, 1)
            } else {
                Margin::same(6)
            }))
            .show(ui, |ui| {
                let columns = Columns::new(ui, devices, options);
                if !self.events_only {
                    columns.headings(ui);
                }
                if let Some(chosen) = self.show_lines(ui, &columns, options) {
                    asked = Some(chosen);
                }
            });
        asked
    }

    /// Closes the log, sets its height and leaves out the averages. The buttons are small if they have to be: then
    /// `side` is their width and height, and all are only drawings.
    fn buttons(&mut self, ui: &mut Ui, place: &Place, side: Option<f32>) -> Option<Asked> {
        let press = |ui: &mut Ui, name: &str, draw: Draw, on: bool| match side {
            Some(side) => small_button(ui, name, draw, on, side),
            None => picture_button(ui, name, draw, [true, false, on]),
        };
        let mut asked = None;
        let close = press(ui, tr("Close"), pictures::cancel, false);
        // The window has buttons with the same name.
        let name = format!("{}: {}", tr("Log"), tr("Close"));
        ui.ctx()
            .accesskit_node_builder(close.id, |node| node.set_label(name));
        if close.clicked() {
            asked = Some(Asked::Close);
        }
        let mut heights = [0, 1, 2];
        if side.is_none() {
            // From right to left.
            heights.reverse();
        }
        for at in heights {
            let (height, name) = LogHeight::ALL[at];
            let now = height == place.height;
            let button = |ui: &mut Ui| press(ui, tr(name), HEIGHTS[at], now);
            let button = ui.add_enabled_ui(place.fits[at], button).inner;
            toggled(ui, &button, now);
            let none = tr("There is no room for this here.");
            if button.on_disabled_hover_text(none).clicked() {
                asked = Some(Asked::Height(height));
            }
        }
        let name = tr("Events only");
        if side.is_some() || ui.available_width() < button_width(ui, name) {
            let button = press(ui, name, pictures::events, self.events_only);
            toggled(ui, &button, self.events_only);
            if button.clicked() {
                self.events_only ^= true;
                self.follow = true;
            }
        } else {
            let check = Check::new(&mut self.events_only, name);
            self.follow |= ui.add(check).changed();
        }
        asked
    }

    fn show_lines(
        &mut self,
        ui: &mut Ui,
        columns: &Columns,
        options: &LogOptions,
    ) -> Option<Asked> {
        let palette = theme::palette(ui);
        let first = self.added[0] - self.lines.len() as u64;
        let mut lines = Vec::with_capacity(self.lines.len() + 1);
        // A day stands above its lines, except above those of today if there is nothing older.
        let mut day = Some(dates::today());
        for (number, line) in (first + 1..).zip(&self.lines) {
            if self.events_only && !line.is_event() {
                continue;
            }
            if let Some(time) = line.time.filter(|_| line.day.is_some() && line.day != day) {
                day = line.day;
                lines.push(Row::Day(time));
            }
            lines.push(Row::Line(number, line));
        }
        if lines.is_empty() {
            let text = if self.events_only {
                tr("Nothing has happened yet.").into()
            } else {
                let time = format::length(options.every.into());
                tf!("The first line comes after {time}.", time)
            };
            ui.label(RichText::new(text).color(palette.weak));
            return None;
        }
        let now = ui.input(|input| input.time);
        let last = self.added[0];
        let is_wanted = |row: &Row<'_>| match (row, &self.reveal) {
            (Row::Line(_, line), Some(path)) => line.incident() == Some(path),
            _ => false,
        };
        let wanted = lines.iter().position(is_wanted);
        self.reveal = None;
        if self.follow || wanted.is_some() {
            // What is there when the log opens is not new.
            self.typed = last;
            self.fresh.clear();
        }
        self.typed = self.typed.max(last.saturating_sub(BEHIND));
        if options.entry == Entry::AtOnce {
            self.fresh
                .extend((self.typed + 1..=last).map(|number| (number, now)));
            self.typed = last;
        }
        self.fresh.retain(|(_, since)| now - since < AFTERGLOW);
        let typed = self.typed;
        let is_new = |row: &Row<'_>| matches!(row, Row::Line(number, _) if *number > typed);
        let typing = lines.iter().position(is_new);
        let letters = if let Some(place) = typing {
            lines.truncate(place + 1);
            ((now - *self.began.get_or_insert(now)) * options.pace.speed()) as usize
        } else {
            (self.typed, self.began) = (self.added[0], None);
            0
        };
        let mut typed = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut area = ScrollArea::vertical()
            .id_salt("log")
            .auto_shrink(false)
            // It would go back to the end in the same frame.
            .stick_to_bottom(wanted.is_none());
        let hidden = (lines.len() as f32 * ROW - ui.available_height()).max(0.0);
        let follow = std::mem::take(&mut self.follow);
        if let Some(at) = wanted {
            let middle = (at as f32 + 0.5) * ROW - ui.available_height() / 2.0;
            area = area.vertical_scroll_offset(middle.clamp(0.0, hidden));
        } else if follow {
            area = area.vertical_scroll_offset(hidden);
        }
        let (mut chosen, mut pointed) = (None, None);
        let shown = area.show_rows(ui, ROW, lines.len(), |ui, rows| {
            for (at, row) in rows.clone().zip(&lines[rows]) {
                let (number, line) = match row {
                    Row::Line(number, line) => (number, line),
                    Row::Day(time) => {
                        columns.day(ui, *time);
                        continue;
                    }
                };
                let new = *number > self.typed;
                let fresh = self.fresh.iter().find(|(other, _)| other == number);
                // How much is left of what fades. It begins once the line is complete.
                let left = |seconds: f64| match fresh {
                    _ if new => 1.0,
                    Some((_, since)) => (1.0 - (now - since) / seconds).max(0.0) as f32,
                    None => 0.0,
                };
                let mut ink = Ink {
                    letters: if new { letters } else { usize::MAX },
                    changes: (options.entry == Entry::Decoded).then_some((now * CHANGES) as u64),
                    flash: if options.flash { left(FLASH) } else { 0.0 },
                    bright: if options.afterglow {
                        left(AFTERGLOW)
                    } else {
                        0.0
                    },
                };
                let file = line.incident().filter(|path| self.files.contains(*path));
                let response = columns.line(ui, line, file.is_some(), &mut ink);
                if wanted == Some(at) {
                    response.request_focus();
                }
                if new && ink.letters > 0 {
                    typed = Some(*number);
                }
                if response.hovered() || response.has_focus() {
                    pointed = Some(line.elapsed);
                }
                if response.clicked() {
                    chosen = Some(match file {
                        Some(path) => Asked::Incident(path.into()),
                        None => Asked::Moment(line.elapsed, line.time),
                    });
                }
            }
        });
        self.pointed = pointed;
        if let Some(number) = typed {
            (self.typed, self.began) = (number, None);
            self.fresh.push((number, now));
        }
        if typing.is_some() {
            ui.ctx().request_repaint_after(FRAME);
        } else if !self.fresh.is_empty() && (options.flash || options.afterglow) {
            ui.ctx().request_repaint_after(FADE);
        }
        let view = shown.inner_rect;
        let hidden = shown.content_size.y - view.height();
        if shown.state.clamped_offset().y >= hidden - 1.0 {
            self.seen = self.added;
        } else {
            // Nobody sees them being typed.
            (self.typed, self.began) = (self.added[0], None);
            self.fresh.clear();
        }
        let which = usize::from(self.events_only);
        let new = self.added[which] - self.seen[which];
        if new > 0 {
            let name = tf!("{count} new", count = new);
            let size = vec2(button_width(ui, &name), 28.0);
            let place = Rect::from_center_size(view.center_bottom() - vec2(0.0, 22.0), size);
            let button = ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
                picture_button(ui, &name, pictures::down, [false, false, true])
            });
            if button.inner.clicked() {
                self.follow = true;
                ui.ctx().request_repaint();
            }
        }
        chosen
    }
}

/// The drawings of [`LogHeight::ALL`].
const HEIGHTS: [Draw; 3] = [
    pictures::log_beside_gauges,
    pictures::log_beside_chart,
    pictures::log_beside_all,
];

/// Tells screen readers whether a button is on.
fn toggled(ui: &Ui, button: &egui::Response, on: bool) {
    let set = |node: &mut egui::accesskit::Node| node.set_toggled(on.into());
    ui.ctx().accesskit_node_builder(button.id, set);
}

/// The two programs that use most of it. What programs read and write is not known for each disk.
fn busiest(resource: Resource, sample: &SystemSample) -> Option<String> {
    if matches!(resource, Resource::Disk(_) | Resource::Network) {
        return None;
    }
    let key = resource.sort_key();
    let apps = sample.apps.top.iter();
    let mut apps: Vec<_> = apps
        .filter_map(|app| Some((app.value(key).filter(|value| *value > 0.0)?, &app.name)))
        .collect();
    apps.sort_by(|a, b| b.0.total_cmp(&a.0));
    let named = apps
        .iter()
        .take(2)
        .map(|(value, name)| format!("{name} {}", format::usage_text(key, Some(*value))));
    let named: Vec<_> = named.collect();
    (!named.is_empty()).then(|| named.join(", "))
}

/// How much of a line is written, and how.
struct Ink {
    /// Characters that are left to write.
    letters: usize,
    /// How often the signs changed that stand for the other characters, if there are any.
    changes: Option<u64>,
    /// From 0 to 1, how much the row of an event lights up, and how bright the text is.
    flash: f32,
    bright: f32,
}

impl Ink {
    /// What there is of a text now, and whether the block that types is behind it.
    fn take(&mut self, text: &str, place: f32) -> (String, bool) {
        let count = text.chars().count();
        let known = self.letters.min(count);
        self.letters -= known;
        if known == count {
            return (text.into(), false);
        }
        let Some(changes) = self.changes else {
            return (text.chars().take(known).collect(), known > 0);
        };
        // Other columns have other signs.
        let seed = (changes << 32) + (u64::from(place as u16) << 16);
        let sign = |(at, letter): (usize, char)| {
            if at < known || !letter.is_alphanumeric() {
                return letter;
            }
            let mixed = (seed + at as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40;
            char::from(SIGNS[mixed as usize % SIGNS.len()])
        };
        (text.chars().enumerate().map(sign).collect(), false)
    }
}

const SIGNS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ0123456789";

/// The resources that have room beside each other, and where their columns end.
struct Columns {
    font: FontId,
    /// The color of the block that types.
    block: Color32,
    options: LogOptions,
    time: f32,
    resources: Vec<(usize, Resource, String, Unit, f32)>,
}

impl Columns {
    fn new(ui: &Ui, devices: &Devices, options: &LogOptions) -> Self {
        let font = FontId::proportional(12.0);
        let width = |text: &str| {
            let text = ui
                .painter()
                .layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE);
            text.size().x
        };
        let time = width("00:00:00") + 10.0;
        let volumes = devices.volumes();
        let mut end = time;
        let mut resources = Vec::new();
        for (place, resource) in Resource::ALL.into_iter().enumerate() {
            if !devices.shown().any(|shown| shown == resource) {
                continue;
            }
            // Only the letter of a disk, because the whole name needs the room of two columns.
            let volume = match resource {
                Resource::Disk(at) => volumes[at].trim_end_matches('\\'),
                _ => "",
            };
            let name = if volume.is_empty() {
                devices.name(resource)
            } else {
                volume.to_owned()
            };
            let unit = devices.unit(resource);
            let widest = if unit == Unit::Percent {
                "100%"
            } else {
                "888.8 MB/s"
            };
            // A mounted folder can have a long name.
            let next = end + width(&name).min(70.0).max(width(widest)).max(34.0) + 6.0;
            if next > ui.available_width() - 6.0 {
                // A narrower one after it can still fit.
                continue;
            }
            end = next;
            resources.push((place, resource, name, unit, end));
        }
        // They share what is left, up to where the scroll bar can be.
        let left = (ui.available_width() - 12.0 - end).max(0.0) / resources.len().max(1) as f32;
        for (at, (.., end)) in resources.iter_mut().enumerate() {
            *end += left * (at + 1) as f32;
        }
        Self {
            font,
            block: theme::palette(ui).accent,
            options: *options,
            time,
            resources,
        }
    }

    fn headings(&self, ui: &mut Ui) {
        let palette = theme::palette(ui);
        let size = vec2(ui.available_width(), ROW);
        let (row, _) = ui.allocate_exact_size(size, Sense::hover());
        let painter = ui.painter().with_clip_rect(row);
        let middle = row.center().y;
        let at = pos2(row.left() + 5.0, middle);
        painter.text(
            at,
            Align2::LEFT_CENTER,
            tr("Time"),
            self.font.clone(),
            palette.weak,
        );
        let mut start = row.left() + self.time;
        for (_, resource, name, _, end) in &self.resources {
            let end = row.left() + end;
            let cell = Rect::from_x_y_ranges(start..=end, row.y_range());
            painter.with_clip_rect(cell).text(
                pos2(end, middle),
                Align2::RIGHT_CENTER,
                name,
                self.font.clone(),
                palette.readout.of(*resource),
            );
            start = end;
        }
        let line = Stroke::new(1.0, palette.border);
        painter.hline(row.x_range(), row.bottom() - 1.0, line);
    }

    /// Writes as much of a text as there are letters left.
    fn write(
        &self,
        painter: &Painter,
        at: Pos2,
        align: Align2,
        text: &str,
        color: Color32,
        ink: &mut Ink,
    ) {
        let lay = |text: String| painter.layout_no_wrap(text, self.font.clone(), color);
        // It begins where the whole text does, and other signs can be wider.
        let place = align.anchor_size(at, lay(text.into()).size());
        let (part, typing) = ink.take(text, at.x);
        let part = lay(part);
        let end = place.min.x + part.size().x;
        painter
            .with_clip_rect(place.expand(1.0).intersect(painter.clip_rect()))
            .galley(place.min, part, color);
        if typing {
            self.draw_block(painter, pos2(end, at.y));
        }
    }

    fn draw_block(&self, painter: &Painter, end: Pos2) {
        let block = Rect::from_center_size(end + vec2(4.0, 0.0), vec2(6.0, 12.0));
        painter.rect_filled(block, 0, self.block);
    }

    fn day(&self, ui: &mut Ui, time: SystemTime) {
        let palette = theme::palette(ui);
        let size = vec2(ui.available_width(), ROW);
        let layout = Layout::left_to_right(Align::Center);
        ui.allocate_ui_with_layout(size, layout, |ui| {
            ui.set_min_size(size);
            ui.add_space(5.0);
            let text = RichText::new(format::day(time)).font(self.font.clone());
            ui.label(text.color(palette.accent_text));
        });
    }

    /// Draws a line, which may open an incident. Some letters are left if that is all of it.
    fn line(&self, ui: &mut Ui, line: &Line, opens: bool, ink: &mut Ink) -> egui::Response {
        let palette = theme::palette(ui);
        // Tab would stop at every line of averages, which the arrow keys of the chart reach too.
        let sense = if line.is_event() {
            Sense::click()
        } else {
            Sense::CLICK
        };
        let size = vec2(ui.available_width(), ROW);
        let (row, mut response) = ui.allocate_exact_size(size, sense);
        response = response.on_hover_cursor(CursorIcon::PointingHand);
        let painter = ui.painter().with_clip_rect(row.intersect(ui.clip_rect()));
        if response.hovered() || response.has_focus() {
            painter.rect_filled(row, 0, palette.control);
        }
        if response.has_focus() {
            let line = Stroke::new(1.0, palette.accent);
            painter.rect_stroke(row, 0, line, egui::StrokeKind::Inside);
        }
        let middle = row.center().y;
        let bright = ink.bright;
        let lit = |color: Color32| color.lerp_to_gamma(palette.accent_text, bright);
        let tone = match &line.kind {
            Kind::Status(_) => None,
            Kind::Event { tone, .. } => Some(match tone {
                Tone::Of(resource) => palette.readout.of(*resource),
                Tone::Warning => palette.warning,
                Tone::Accent => palette.accent_text,
            }),
        };
        if let Some(color) = tone {
            painter.rect_filled(row, 0, color.gamma_multiply(0.35 * ink.flash));
        }
        let mut write = |x: f32, align: Align2, text: &str, color: Color32| {
            self.write(&painter, pos2(x, middle), align, text, lit(color), ink);
        };
        let time = line.time.map_or(format::MISSING.into(), format::time);
        write(row.left() + 5.0, Align2::LEFT_CENTER, &time, palette.weak);
        match &line.kind {
            Kind::Status(values) => {
                let mut said = time;
                for (place, resource, name, unit, end) in &self.resources {
                    let value = values[*place];
                    let text = value.map_or(format::MISSING.into(), |value| match unit {
                        Unit::Percent => format!("{value:.0}%"),
                        unit => format::short(unit.text(value)),
                    });
                    let limit = self.options.limit(*resource);
                    let high = limit.is_some_and(|limit| value.is_some_and(|value| value >= limit));
                    let color = if high {
                        palette.readout.of(*resource)
                    } else {
                        palette.weak
                    };
                    write(row.left() + end, Align2::RIGHT_CENTER, &text, color);
                    said += &format!(", {name} {text}");
                }
                response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &said));
            }
            Kind::Event { sign, text, .. } => {
                let color = tone.unwrap_or(palette.text);
                let edge = Rect::from_min_size(row.min, vec2(2.0, ROW));
                painter.rect_filled(edge, 0, color);
                let left = row.left() + self.time + 2.0;
                if ink.letters > 0 || ink.changes.is_some() {
                    let sign = if opens { &Sign::Save } else { sign };
                    let picture = Sign::ALL.iter().find(|(one, ..)| one == sign);
                    if let Some((.., draw)) = picture {
                        draw(&painter, pos2(left + 6.0, middle), color);
                    }
                }
                let left = left + 18.0;
                let room = row.right() - left - 4.0;
                let (part, typing) = ink.take(text, left);
                let written = egui::WidgetText::from(RichText::new(part).font(self.font.clone()));
                let truncate = Some(egui::TextWrapMode::Truncate);
                let written = written.into_galley(ui, truncate, room, self.font.clone());
                let at = pos2(left, middle - written.size().y / 2.0);
                let elided = written.elided;
                let end = at.x + written.size().x;
                painter.galley(at, written, lit(palette.text));
                if typing {
                    self.draw_block(&painter, pos2(end, middle));
                }
                let mut said = format!("{time} {text}");
                if opens {
                    said += &format!(", {}", tr("Open incident"));
                }
                response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &said));
                let hints = [(elided, &**text), (opens, tr("Open incident"))];
                let hints = hints.into_iter().filter(|(on, _)| *on);
                let hints: Vec<_> = hints.map(|(_, hint)| hint).collect();
                if !hints.is_empty() {
                    response = response.on_hover_text(hints.join("\n"));
                }
            }
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use resourcemon_core::{App, Apps, Metric, ProcessSample, Rule, SystemInfo};

    use super::*;

    struct Test {
        log: Log,
        captures: Captures,
        settings: Monitoring,
        options: LogOptions,
        second: u32,
    }

    impl Test {
        fn new() -> Self {
            Self {
                log: Log::default(),
                captures: Captures::default(),
                settings: Monitoring::default(),
                options: LogOptions::default(),
                second: 0,
            }
        }

        /// One sample for each second.
        fn see(&mut self, seconds: u32, cpu: Option<f32>, answer: Option<ProbeOutcome>) {
            for _ in 0..seconds {
                let mut sample = SystemSample {
                    elapsed: self.second.into(),
                    time: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(self.second.into())),
                    ..Default::default()
                };
                sample.cpu.total = cpu;
                sample.apps = Apps::new(&[process("cl.exe", 21.0), process("rustc.exe", 60.0)]);
                self.second += 1;
                let devices = Devices::new(&self.settings, &sample);
                let answers: Vec<_> = answer
                    .map(|one| ("a.example".into(), one))
                    .into_iter()
                    .collect();
                self.captures.observe(
                    &sample,
                    None,
                    &SystemInfo::default(),
                    &devices,
                    &self.settings,
                );
                self.log.observe(
                    &sample,
                    &devices,
                    &answers,
                    &self.captures,
                    &self.settings,
                    &self.options,
                );
            }
        }

        fn events(&self) -> Vec<&str> {
            let lines = self.log.lines.iter();
            lines
                .filter_map(|line| match &line.kind {
                    Kind::Event { text, .. } => Some(&**text),
                    Kind::Status(_) => None,
                })
                .collect()
        }

        /// The averages of the processor.
        fn averages(&self) -> Vec<Option<f64>> {
            let lines = self.log.lines.iter();
            lines
                .filter_map(|line| match &line.kind {
                    Kind::Status(values) => Some(values[0]),
                    Kind::Event { .. } => None,
                })
                .collect()
        }
    }

    fn process(name: &str, cpu: f32) -> ProcessSample {
        let mut process = ProcessSample {
            name: name.into(),
            ..Default::default()
        };
        process.usage.cpu = Some(cpu);
        process
    }

    #[test]
    fn averages_come_every_ten_seconds_and_a_missing_one_is_not_zero() {
        let mut test = Test::new();
        test.see(11, Some(20.0), None);
        test.see(5, Some(10.0), None);
        test.see(5, Some(30.0), None);
        test.see(10, None, None);
        assert_eq!(test.averages(), [Some(20.0), Some(20.0), None]);
    }

    #[test]
    fn only_what_lasts_is_told_once() {
        let mut test = Test::new();
        test.see(20, Some(10.0), None);
        test.see(3, Some(99.0), None);
        test.see(20, Some(10.0), None);
        assert_eq!(test.events(), [""; 0], "a short peak");
        test.see(10, Some(97.0), None);
        // Around the limit.
        for cpu in [89.0, 91.0, 88.0, 92.0, 87.0, 90.0] {
            test.see(6, Some(cpu), None);
        }
        test.see(20, Some(10.0), None);
        let told = [
            "CPU above 90%: rustc.exe 60.0%, cl.exe 21.0%",
            "CPU normal again after 46 s, highest 97%",
        ];
        assert_eq!(test.events(), told);
    }

    #[test]
    fn a_lost_reading_and_a_silent_address_are_told() {
        let mut test = Test::new();
        test.settings.probe_targets = vec!["a.example".into()];
        test.see(20, None, None);
        assert_eq!(test.events(), [""; 0], "it never had a reading");
        test.see(10, Some(10.0), Some(ProbeOutcome::Reply(9.0)));
        test.see(8, None, Some(ProbeOutcome::Timeout));
        test.see(8, Some(10.0), Some(ProbeOutcome::Reply(9.0)));
        let told = [
            "CPU has no reading",
            "a.example does not answer",
            "CPU has readings again after 8 s",
            "a.example answers again after 8 s",
        ];
        assert_eq!(test.events(), told);
    }

    #[test]
    fn a_capture_is_told_and_then_where_it_is() {
        let mut test = Test::new();
        test.settings.capture = true;
        let mut rule = Rule::new(Metric::Cpu, 50.0, 2);
        rule.on = true;
        test.settings.rules = vec![rule];
        let folder = std::path::Path::new("none");
        test.captures = Captures::new(Some(folder), &test.settings);
        test.see(8, Some(60.0), None);
        assert_eq!(test.events().len(), 1, "{:?}", test.events());
        assert!(test.log.files.is_empty(), "it is not saved yet");
        let path = test.log.lines[0].incident().unwrap().to_owned();
        assert!(path.starts_with(folder));
        test.captures.notes[0].outcome = Outcome::Saved(path.clone());
        test.see(1, Some(60.0), None);
        assert_eq!(test.events().len(), 1, "its line has become a link");
        assert!(test.log.files.contains(&path) && test.log.waiting.is_empty());
        // The folder has it too, but there is a line already.
        let latest = sample(8);
        let again = incident(path.to_str().unwrap(), 5);
        test.log.add_incidents(vec![again], &latest);
        assert_eq!(test.events().len(), 1);
        test.captures.notes[0].outcome = Outcome::Failed("no room".into());
        test.log.waiting.push(test.captures.notes[0].number);
        test.see(1, Some(60.0), None);
        assert_eq!(test.events()[1..], ["Capture not saved: no room"]);
    }

    fn sample(second: u64) -> SystemSample {
        SystemSample {
            elapsed: second as f64,
            time: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(second)),
            ..Default::default()
        }
    }

    fn incident(path: &str, second: u64) -> Incident {
        Incident {
            path: path.into(),
            time: SystemTime::UNIX_EPOCH + Duration::from_secs(second),
            reason: path.into(),
        }
    }

    #[test]
    fn incidents_stand_where_they_happened() {
        let mut test = Test::new();
        test.see(41, Some(10.0), None);
        test.log.seen = test.log.added;
        test.log.typed = test.log.added[0];
        test.log.fresh = vec![(4, 0.0)];
        // Half a minute before the start.
        let mut latest = sample(40);
        latest.elapsed = 10.0;
        let new = vec![incident("b", 25), incident("a", 0)];
        test.log.add_incidents(new, &latest);
        let kinds = test.log.lines.iter().map(|line| line.is_event());
        let kinds: Vec<_> = kinds.collect();
        assert_eq!(kinds, [true, false, false, true, false, false]);
        assert_eq!(test.events(), ["a", "b"]);
        assert_eq!(test.log.lines[3].elapsed, -5.0);
        assert_eq!((test.log.added, test.log.seen), ([6, 2], [6, 2]));
        assert_eq!((test.log.typed, test.log.fresh[0].0), (6, 6));
        // One that was saved just now is new.
        test.log.add_incidents(vec![incident("c", 40)], &latest);
        assert_eq!(test.log.added[1] - test.log.seen[1], 1);
        // A full log loses its oldest event.
        for _ in 0..MAX_LOGGED {
            test.log.tell(&latest, Sign::Up, Tone::Accent, "new".into());
        }
        test.log.add_incidents(vec![incident("d", 41)], &latest);
        assert_eq!(test.events().len(), MAX_LOGGED);
        assert_eq!(test.log.events, MAX_LOGGED);
    }

    #[test]
    fn an_incident_is_shown_in_the_middle_of_older_lines() {
        use egui_kittest::kittest::Queryable;
        let mut test = Test::new();
        test.see(2_000, Some(10.0), None);
        test.log.follow = true;
        let mut harness = drawn(test);
        harness.step();
        assert!(harness.query_by_label_contains("a.rmincident").is_none());
        let log = &mut harness.state_mut().log;
        log.reveal(incident("a.rmincident", 900), &sample(2_000));
        // Opening the log goes to its end, unless there is something to show.
        log.follow = true;
        harness.run_steps(3);
        let line = harness.get_by_label_contains("a.rmincident, Open incident");
        assert!(line.is_focused());
        // Its file is gone.
        harness.state_mut().log.files.clear();
        harness.run_steps(2);
        assert!(harness.query_by_label_contains("Open incident").is_none());
        harness.get_by_label_contains("a.rmincident");
    }

    #[test]
    fn what_is_not_decoded_yet_keeps_its_shape() {
        let ink = |letters, changes| Ink {
            letters,
            changes: Some(changes),
            flash: 0.0,
            bright: 0.0,
        };
        let mut some = ink(4, 7);
        let (text, typing) = some.take("10:29:16", 5.0);
        assert!(text.starts_with("10:2") && text != "10:29:16" && !typing);
        assert_eq!((text.len(), &text[5..6]), (8, ":"));
        assert_eq!(some.letters, 0);
        assert_ne!(ink(4, 8).take("10:29:16", 5.0).0, text, "it changes");
        assert_eq!(ink(8, 7).take("10:29:16", 5.0).0, "10:29:16");
        // A block stands behind what is typed, but not before it begins or once it is complete.
        let typed = |letters| {
            let mut ink = ink(letters, 0);
            ink.changes = None;
            ink.take("43%", 5.0)
        };
        assert_eq!(typed(0), (String::new(), false));
        assert_eq!(typed(2), ("43".into(), true));
        assert_eq!(typed(3), ("43%".into(), false));
    }

    #[test]
    fn new_lines_fade_and_then_rest() {
        for entry in [Entry::AtOnce, Entry::Typed, Entry::Decoded] {
            let mut test = Test::new();
            test.options.entry = entry;
            test.options.pace = crate::settings::Pace::Normal;
            test.see(21, Some(95.0), None);
            test.log.follow = true;
            let mut harness = drawn(test);
            harness.step();
            assert!(harness.state().log.fresh.is_empty(), "nothing is new");
            harness.state_mut().see(10, Some(95.0), None);
            harness.run_steps(15);
            assert_eq!(harness.state().log.fresh.len(), 1, "{entry:?}");
            harness.run_steps(20);
            assert!(harness.state().log.fresh.is_empty(), "{entry:?}");
        }
    }

    #[test]
    fn it_tells_what_was_chosen() {
        let mut test = Test::new();
        test.options.every = 30;
        test.options.hold = 2;
        test.options.cpu.percent = 50;
        test.see(31, Some(49.0), None);
        assert_eq!(test.log.lines.len(), 1, "one line of averages");
        test.see(3, Some(50.0), None);
        test.see(9, Some(46.0), None);
        assert_eq!(
            test.events(),
            ["CPU above 50%: rustc.exe 60.0%, cl.exe 21.0%"]
        );
        // What is turned off is not said to be normal again.
        test.options.cpu.on = false;
        test.see(5, Some(99.0), None);
        test.options.missing = false;
        test.see(5, None, None);
        test.options.addresses = false;
        test.settings.probe_targets = vec!["a.example".into()];
        test.see(5, None, Some(ProbeOutcome::Timeout));
        assert_eq!(test.events().len(), 1);
        // What still holds is told once it is on again.
        test.options.missing = true;
        test.see(4, None, None);
        assert_eq!(test.events()[1..], ["CPU has no reading"]);
        // A shorter time does not wait for the end of a longer one.
        test.options.every = 300;
        test.see(60, Some(10.0), None);
        test.options.every = 5;
        let before = test.log.added;
        test.see(1, Some(10.0), None);
        assert_eq!(test.log.added[0], before[0] + 1);
    }

    #[test]
    fn rules_can_be_left_out() {
        let mut test = Test::new();
        test.options.rules = false;
        test.settings.capture = true;
        test.settings.rules = vec![Rule {
            on: true,
            ..Rule::new(Metric::Cpu, 50.0, 2)
        }];
        let folder = std::path::Path::new("none");
        test.captures = Captures::new(Some(folder), &test.settings);
        test.see(20, Some(60.0), None);
        assert!(test.captures.count() > 0);
        assert!(test.events().is_empty() && test.log.waiting.is_empty());
    }

    #[test]
    fn events_outlast_the_averages() {
        let mut test = Test::new();
        test.see(10, Some(99.0), None);
        test.see(10 * (MOST as u32 + 50), Some(10.0), None);
        assert_eq!(test.events().len(), 2);
        assert_eq!(test.log.lines.len(), MOST + 2);
        assert!(test.log.lines[0].is_event() && test.log.lines[1].is_event());
        let sample = SystemSample::default();
        for _ in 0..MAX_LOGGED {
            test.log.tell(&sample, Sign::Up, Tone::Accent, "new".into());
        }
        assert_eq!(test.events().len(), MAX_LOGGED);
        assert!(test.events().iter().all(|text| *text == "new"));
        assert_eq!(test.log.events, MAX_LOGGED);
        assert_eq!(test.log.lines.len(), MOST + MAX_LOGGED);
    }

    #[test]
    fn events_come_back_before_the_new_ones() {
        let mut test = Test::new();
        test.see(10, Some(99.0), None);
        assert!(test.log.unsaved().is_empty(), "it is off at first");
        test.settings.keep_events = true;
        test.see(10, Some(10.0), None);
        let mut saved = test.log.unsaved();
        assert_eq!(saved.len(), 1);
        assert_eq!((&*saved[0].sign, &*saved[0].tone), ("down", "cpu"));
        assert!(test.log.unsaved().is_empty());
        saved.push(Logged {
            sign: "save".into(),
            tone: "accent".into(),
            // Only its name counts.
            file: Some("../b/a.rmincident".into()),
            ..saved[0].clone()
        });
        let started = measures::time(saved[0].time + 60_000);
        let mut next = Test::new();
        next.log.typed = 0;
        next.see(10, Some(99.0), None);
        let new = next.log.added[0] - next.log.seen[0];
        next.log
            .restore(saved, started, Some(Path::new("captures")));
        assert_eq!(
            next.log.added[0] - next.log.seen[0],
            new,
            "they are not new"
        );
        assert_eq!(next.events().len(), 3);
        assert_eq!(next.log.events, 3);
        assert_eq!(next.log.lines[0].elapsed, -60.0);
        let Kind::Event { incident, tone, .. } = &next.log.lines[1].kind else {
            panic!("an event");
        };
        assert_eq!(
            incident.as_deref(),
            Some(&*Path::new("captures").join("a.rmincident"))
        );
        assert_eq!(*tone, Tone::Accent);
        // They are from another day, which has its name above them.
        next.log.follow = true;
        let mut harness = drawn(next);
        harness.step();
        use egui_kittest::kittest::Queryable;
        harness.get_by_label(&format::day(SystemTime::UNIX_EPOCH));
        harness.state_mut().log.forget_events();
        harness.step();
        assert!(harness.state().events().is_empty());
        assert_eq!(harness.state().log.typed, harness.state().log.added[0]);
    }

    #[test]
    fn old_lines_make_room() {
        let mut test = Test::new();
        test.see(10 * (MOST as u32 + 5), Some(10.0), None);
        assert_eq!(test.log.lines.len(), MOST);
    }

    /// The log in a window. Each step takes a tenth of a second.
    fn drawn(test: Test) -> egui_kittest::Harness<'static, Test> {
        let devices = Devices::default();
        let place = Place {
            height: LogHeight::Window,
            width: 0.0,
            widest: 0.0,
            of_strip: 0.0,
            fits: [true; 3],
        };
        let mut themed = false;
        egui_kittest::Harness::builder()
            .with_size(vec2(400.0, 300.0))
            .with_step_dt(0.1)
            .build_ui_state(
                move |ui, test: &mut Test| {
                    if !std::mem::replace(&mut themed, true) {
                        theme::install_fonts(ui.ctx());
                        return;
                    }
                    test.log.show(ui, &devices, &test.options, &place);
                },
                test,
            )
    }

    #[test]
    fn the_columns_fill_the_width_of_the_log() {
        let mut test = Test::new();
        test.see(1, Some(10.0), None);
        let mut sample = SystemSample::default();
        sample.cpu.total = Some(10.0);
        let devices = Devices::new(&test.settings, &sample);
        for width in [300.0, 400.0, 800.0] {
            let options = test.options;
            let devices = devices.clone();
            let seen = std::rc::Rc::new(std::cell::Cell::new(None));
            let told = seen.clone();
            let _harness = egui_kittest::Harness::builder()
                .with_size(vec2(1_000.0, 100.0))
                .build_ui(move |ui| {
                    ui.set_max_width(width);
                    let ends = Columns::new(ui, &devices, &options).resources;
                    let ends: Vec<f32> = ends.into_iter().map(|(.., end)| end).collect();
                    assert!(ends.is_sorted(), "{ends:?}");
                    told.set(ends.last().copied());
                });
            let end = seen.get().expect("a column");
            // They can fill it to the last 6 points by themselves.
            assert!((6.0..=12.1).contains(&(width - end)), "{end} of {width}");
        }
    }

    #[test]
    fn a_new_line_is_typed_and_old_ones_are_there_at_once() {
        for moving in [true, false] {
            let mut test = Test::new();
            test.options.pace = crate::settings::Pace::Normal;
            if !moving {
                test.options.entry = Entry::AtOnce;
            }
            test.see(31, Some(20.0), None);
            test.log.follow = true;
            let mut harness = drawn(test);
            harness.step();
            assert_eq!(harness.state().log.typed, 3);
            harness.state_mut().see(10, Some(20.0), None);
            harness.step();
            harness.step();
            let typed = |harness: &egui_kittest::Harness<'_, Test>| harness.state().log.typed;
            assert_eq!(typed(&harness), if moving { 3 } else { 4 });
            // Screen readers have all of it.
            use egui_kittest::kittest::Queryable;
            harness.get_by_label_contains("00:40, CPU 20%");
            harness.run_steps(15);
            assert_eq!(typed(&harness), 4);
            // Many at once do not keep it busy for long.
            harness.state_mut().see(200, Some(20.0), None);
            harness.step();
            assert!(typed(&harness) >= 21);
            harness.run_steps(50);
            assert_eq!(typed(&harness), 24);
            // The list is longer than its room by now, and goes on following its end.
            harness.state_mut().see(10, Some(20.0), None);
            harness.run_steps(3);
            assert_eq!(typed(&harness), if moving { 24 } else { 25 });
            harness.run_steps(15);
            assert_eq!(typed(&harness), 25);
            assert_eq!(harness.state().log.seen, harness.state().log.added);
        }
    }

    #[test]
    fn an_unavailable_program_is_not_named() {
        let sample = SystemSample {
            apps: Apps {
                top: [App::default()].into(),
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(busiest(Resource::Cpu, &sample), None);
    }
}
