//! The log beside the dashboard, like the end of a file that grows: a line of averages every ten seconds, and what
//! happened between them. It is only in memory, because History keeps the readings.

use std::{
    collections::VecDeque,
    path::PathBuf,
    time::{Duration, SystemTime},
};

use eframe::egui::{
    self, Align, Align2, CentralPanel, Color32, CursorIcon, FontId, Frame, Layout, Painter, Panel,
    Pos2, Rect, RichText, Role, ScrollArea, Sense, Stroke, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use resourcemon_core::{ProbeOutcome, SystemSample};
use resourcemon_monitor::Monitoring;

use crate::{
    captures::{Captures, Outcome},
    format,
    lang::tr,
    pictures,
    resources::{Devices, Resource, Unit},
    tf, theme,
    widgets::{Check, Draw, button_width, icon_button, picture_button},
};

/// More than two hours of averages.
const MOST: usize = 1_000;
/// Seconds between two lines of averages.
const EVERY: f64 = 10.0;
/// Seconds that something must last to be told, so that a short peak or a lost answer is not.
const HOLD: f64 = 5.0;
/// The percentage that is high, and the one below which that is over. Between them nothing changes, so that a reading
/// around one limit does not fill the log.
const HIGH: f64 = 90.0;
const OVER: f64 = 85.0;
const ROW: f32 = 20.0;
/// Characters that a new line gets in a second, and how often it is drawn meanwhile.
const SPEED: f64 = 60.0;
const FRAME: Duration = Duration::from_millis(33);
/// Lines that wait to be typed. Those before them are there at once, so that the log does not fall behind.
const BEHIND: u64 = 3;
const RESOURCES: usize = Resource::ALL.len();

/// Whose color an event has.
#[derive(Clone, Copy)]
enum Tone {
    Of(Resource),
    Warning,
    Accent,
}

enum Kind {
    /// The averages since the last such line, in the order of [`Resource::ALL`].
    Status([Option<f64>; RESOURCES]),
    Event {
        picture: Draw,
        tone: Tone,
        text: String,
        incident: Option<PathBuf>,
    },
}

struct Line {
    elapsed: f64,
    time: Option<SystemTime>,
    kind: Kind,
}

impl Line {
    fn is_event(&self) -> bool {
        matches!(self.kind, Kind::Event { .. })
    }
}

/// Whether something holds. It changes only once the opposite lasted for [`HOLD`].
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
    fn see(&mut self, now: f64, on: bool) -> Option<Change> {
        if on == self.on {
            self.since = None;
            return None;
        }
        let since = *self.since.get_or_insert(now);
        if now - since < HOLD {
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

/// What was asked for in the panel.
pub enum Asked {
    Close,
    /// To show this moment, by its elapsed seconds and its time.
    Moment(f64, Option<SystemTime>),
    Incident(PathBuf),
}

#[derive(Default)]
pub struct Log {
    lines: VecDeque<Line>,
    states: [State; RESOURCES],
    /// Whether each address does not answer.
    silent: Vec<(String, Turn)>,
    /// When the next line of averages is due.
    due: Option<f64>,
    /// How many captures there were.
    captured: u64,
    /// The numbers of captures that are not saved yet.
    waiting: Vec<u64>,
    events_only: bool,
    /// Lines and events since the start, and how many of them were there when the end was last in view.
    added: [u64; 2],
    seen: [u64; 2],
    /// How many lines are typed out, since the start, and when the next one began.
    typed: u64,
    began: Option<f64>,
    /// Whether to go to the end.
    pub follow: bool,
    /// The moment of the line below the pointer.
    pub pointed: Option<f64>,
}

impl Log {
    fn add(&mut self, elapsed: f64, time: Option<SystemTime>, kind: Kind) {
        let line = Line {
            elapsed,
            time,
            kind,
        };
        self.added[0] += 1;
        self.added[1] += u64::from(line.is_event());
        // shortcut: a view that is scrolled up moves by a line once this is full; keep its place if someone reads that long.
        if self.lines.len() == MOST {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }

    fn tell(&mut self, sample: &SystemSample, picture: Draw, tone: Tone, text: String) {
        let kind = Kind::Event {
            picture,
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
    ) {
        let shown: Vec<Resource> = devices.shown().collect();
        for (place, resource) in Resource::ALL.into_iter().enumerate() {
            if shown.contains(&resource) {
                self.look_at(place, resource, sample, devices);
            }
        }
        self.hear(sample, answers, settings);
        self.look_for_captures(sample, captures);
        let due = *self.due.get_or_insert(sample.elapsed + EVERY);
        if sample.elapsed >= due {
            // After a sleep, many lines would be due.
            let next = due + EVERY;
            self.due = Some(if next > sample.elapsed {
                next
            } else {
                sample.elapsed + EVERY
            });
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
    ) {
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
        let missing = state.missing.see(now, value.is_none());
        let mut high = None;
        if let Some(value) = value {
            state.sum += value;
            state.count += 1;
            if devices.unit(resource) == Unit::Percent {
                let is_high = value >= if state.high.on { OVER } else { HIGH };
                if is_high {
                    state.highest = state.highest.max(value);
                } else if !state.high.on {
                    state.highest = 0.0;
                }
                high = state.high.see(now, is_high);
            }
        }
        let highest = state.highest;
        let tone = Tone::Of(resource);
        match missing {
            Some(Change::Began) => {
                let text = tf!("{name} has no reading", name);
                self.tell(sample, pictures::cancel, Tone::Warning, text);
            }
            Some(Change::Ended(seconds)) => {
                let time = format::length(seconds);
                let text = tf!("{name} has readings again after {time}", name, time);
                self.tell(sample, pictures::down, tone, text);
            }
            None => {}
        }
        match high {
            Some(Change::Began) => {
                let limit = HIGH;
                let mut text = tf!("{name} above {limit}%", name, limit);
                if let Some(programs) = busiest(resource, sample) {
                    text = format!("{text}: {programs}");
                }
                self.tell(sample, pictures::up, tone, text);
            }
            Some(Change::Ended(seconds)) => {
                let text = tf!(
                    "{name} normal again after {time}, highest {value}",
                    name,
                    time = format::length(seconds),
                    value = format::short(Unit::Percent.text(highest)),
                );
                self.tell(sample, pictures::down, tone, text);
            }
            None => {}
        }
    }

    fn hear(
        &mut self,
        sample: &SystemSample,
        answers: &[(String, ProbeOutcome)],
        settings: &Monitoring,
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
            let (picture, text): (Draw, _) = match self.silent[place].1.see(sample.elapsed, silent)
            {
                Some(Change::Began) => {
                    (pictures::cancel, tf!("{address} does not answer", address))
                }
                Some(Change::Ended(seconds)) => {
                    let time = format::length(seconds);
                    let text = tf!("{address} answers again after {time}", address, time);
                    (pictures::down, text)
                }
                None => continue,
            };
            let tone = if silent {
                Tone::Warning
            } else {
                Tone::Of(Resource::Network)
            };
            self.tell(sample, picture, tone, text);
        }
    }

    fn look_for_captures(&mut self, sample: &SystemSample, captures: &Captures) {
        let new = captures.count().saturating_sub(self.captured);
        self.captured = captures.count();
        let new = usize::try_from(new).unwrap_or(usize::MAX);
        // The newest is the first.
        let new: Vec<_> = captures.notes.iter().take(new).collect();
        for note in new.into_iter().rev() {
            let kind = Kind::Event {
                picture: pictures::capture,
                tone: Tone::Warning,
                text: note.text.clone(),
                incident: None,
            };
            self.add(note.elapsed, note.time, kind);
            if !matches!(note.outcome, Outcome::Alert) {
                self.waiting.push(note.number);
            }
        }
        for number in std::mem::take(&mut self.waiting) {
            let note = captures.notes.iter().find(|note| note.number == number);
            let (text, incident) = match note.map(|note| &note.outcome) {
                Some(Outcome::Waiting) => {
                    self.waiting.push(number);
                    continue;
                }
                Some(Outcome::Saved(path)) => {
                    (tr("Capture saved. Click to open it.").into(), Some(path))
                }
                Some(Outcome::Failed(error)) => (tf!("Capture not saved: {error}", error), None),
                Some(Outcome::Alert) | None => continue,
            };
            let failed = incident.is_none();
            let kind = Kind::Event {
                picture: if failed {
                    pictures::cancel
                } else {
                    pictures::save
                },
                tone: if failed { Tone::Warning } else { Tone::Accent },
                text,
                incident: incident.cloned(),
            };
            self.add(sample.elapsed, sample.time, kind);
        }
    }

    /// With `moving`, new lines are typed like those of a teletype.
    pub fn show(&mut self, ui: &mut Ui, devices: &Devices, moving: bool) -> Option<Asked> {
        let palette = theme::palette(ui);
        let mut asked = None;
        self.pointed = None;
        Panel::top("log-head")
            .frame(Frame::new().fill(palette.header).inner_margin(8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("Log")).font(theme::semibold(15.0)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let close = icon_button(ui, tr("Close"), pictures::cancel);
                        // The window has buttons with the same name.
                        let name = format!("{}: {}", tr("Log"), tr("Close"));
                        ui.ctx()
                            .accesskit_node_builder(close.id, |node| node.set_label(name));
                        if close.clicked() {
                            asked = Some(Asked::Close);
                        }
                        let check = Check::new(&mut self.events_only, tr("Events only"));
                        self.follow |= ui.add(check).changed();
                    });
                });
            });
        CentralPanel::default()
            .frame(Frame::new().fill(palette.card).inner_margin(6))
            .show(ui, |ui| {
                if let Some(chosen) = self.show_lines(ui, devices, moving) {
                    asked = Some(chosen);
                }
            });
        asked
    }

    fn show_lines(&mut self, ui: &mut Ui, devices: &Devices, moving: bool) -> Option<Asked> {
        let palette = theme::palette(ui);
        let columns = Columns::new(ui, devices);
        if !self.events_only {
            columns.headings(ui);
        }
        let first = self.added[0] - self.lines.len() as u64;
        let mut lines: Vec<(u64, &Line)> = (first + 1..)
            .zip(&self.lines)
            .filter(|(_, line)| !self.events_only || line.is_event())
            .collect();
        if lines.is_empty() {
            let text = if self.events_only {
                tr("Nothing has happened yet.")
            } else {
                tr("The first line comes after ten seconds.")
            };
            ui.label(RichText::new(text).color(palette.weak));
            return None;
        }
        let now = ui.input(|input| input.time);
        // What is there when the log opens is not new.
        self.typed = if moving && !self.follow {
            self.typed.max(self.added[0].saturating_sub(BEHIND))
        } else {
            self.added[0]
        };
        let typing = lines.iter().position(|(number, _)| *number > self.typed);
        let letters = if let Some(place) = typing {
            lines.truncate(place + 1);
            ((now - *self.began.get_or_insert(now)) * SPEED) as usize
        } else {
            (self.typed, self.began) = (self.added[0], None);
            0
        };
        let mut typed = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut area = ScrollArea::vertical()
            .id_salt("log")
            .auto_shrink(false)
            .stick_to_bottom(true);
        if std::mem::take(&mut self.follow) {
            let hidden = lines.len() as f32 * ROW - ui.available_height();
            area = area.vertical_scroll_offset(hidden.max(0.0));
        }
        let (mut chosen, mut pointed) = (None, None);
        let shown = area.show_rows(ui, ROW, lines.len(), |ui, rows| {
            for (number, line) in &lines[rows] {
                let new = *number > self.typed;
                let mut letters = if new { letters } else { usize::MAX };
                let response = columns.line(ui, line, &mut letters);
                if new && letters > 0 {
                    typed = Some(*number);
                }
                if response.hovered() || response.has_focus() {
                    pointed = Some(line.elapsed);
                }
                if response.clicked() {
                    chosen = Some(match &line.kind {
                        Kind::Event {
                            incident: Some(path),
                            ..
                        } => Asked::Incident(path.clone()),
                        _ => Asked::Moment(line.elapsed, line.time),
                    });
                }
            }
        });
        self.pointed = pointed;
        if let Some(number) = typed {
            (self.typed, self.began) = (number, None);
        }
        if typing.is_some() {
            ui.ctx().request_repaint_after(FRAME);
        }
        let view = shown.inner_rect;
        let hidden = shown.content_size.y - view.height();
        if shown.state.clamped_offset().y >= hidden - 1.0 {
            self.seen = self.added;
        } else {
            // Nobody sees them being typed.
            (self.typed, self.began) = (self.added[0], None);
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

/// The resources that have room beside each other, and where their columns end.
struct Columns {
    font: FontId,
    /// The color of the block that types.
    block: Color32,
    time: f32,
    resources: Vec<(usize, Resource, String, Unit, f32)>,
}

impl Columns {
    fn new(ui: &Ui, devices: &Devices) -> Self {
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
        Self {
            font,
            block: theme::palette(ui).accent,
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

    /// Writes as much of a text as there are letters left, and the block that types behind the last one.
    fn write(
        &self,
        painter: &Painter,
        at: Pos2,
        align: Align2,
        text: &str,
        color: Color32,
        letters: &mut usize,
    ) {
        let lay = |text: String| painter.layout_no_wrap(text, self.font.clone(), color);
        // It begins where the whole text does.
        let whole = lay(text.to_owned());
        let place = align.anchor_size(at, whole.size());
        let count = text.chars().count();
        if *letters >= count {
            painter.galley(place.min, whole, color);
        } else if *letters > 0 {
            let part = lay(text.chars().take(*letters).collect());
            let end = place.min.x + part.size().x;
            painter.galley(place.min, part, color);
            self.draw_block(painter, pos2(end, at.y));
        }
        *letters = letters.saturating_sub(count);
    }

    fn draw_block(&self, painter: &Painter, end: Pos2) {
        let block = Rect::from_center_size(end + vec2(4.0, 0.0), vec2(6.0, 12.0));
        painter.rect_filled(block, 0, self.block);
    }

    /// Draws a line with so many of its letters. Some are left if that is all of it.
    fn line(&self, ui: &mut Ui, line: &Line, letters: &mut usize) -> egui::Response {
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
        let mut write = |x: f32, align: Align2, text: &str, color: Color32| {
            self.write(&painter, pos2(x, middle), align, text, color, letters);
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
                    let high = *unit == Unit::Percent && value.is_some_and(|value| value >= HIGH);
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
            Kind::Event {
                picture,
                tone,
                text,
                ..
            } => {
                let color = match tone {
                    Tone::Of(resource) => palette.readout.of(*resource),
                    Tone::Warning => palette.warning,
                    Tone::Accent => palette.accent_text,
                };
                let edge = Rect::from_min_size(row.min, vec2(2.0, ROW));
                painter.rect_filled(edge, 0, color);
                let left = row.left() + self.time + 2.0;
                if *letters > 0 {
                    picture(&painter, pos2(left + 6.0, middle), color);
                }
                let left = left + 18.0;
                let room = row.right() - left - 4.0;
                let count = text.chars().count();
                let part: String = text.chars().take(*letters).collect();
                let written = egui::WidgetText::from(RichText::new(part).font(self.font.clone()));
                let truncate = Some(egui::TextWrapMode::Truncate);
                let written = written.into_galley(ui, truncate, room, self.font.clone());
                let at = pos2(left, middle - written.size().y / 2.0);
                let elided = written.elided;
                let end = at.x + written.size().x;
                painter.galley(at, written, palette.text);
                if (1..count).contains(letters) {
                    self.draw_block(&painter, pos2(end, middle));
                }
                *letters = letters.saturating_sub(count);
                response.widget_info(|| {
                    WidgetInfo::labeled(Role::Button, true, format!("{time} {text}"))
                });
                if elided {
                    response = response.on_hover_text(text);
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
        second: u32,
    }

    impl Test {
        fn new() -> Self {
            Self {
                log: Log::default(),
                captures: Captures::default(),
                settings: Monitoring::default(),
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
                self.log
                    .observe(&sample, &devices, &answers, &self.captures, &self.settings);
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
        test.captures.notes[0].outcome = Outcome::Saved("a.rmincident".into());
        test.see(3, Some(60.0), None);
        assert_eq!(test.events()[1..], ["Capture saved. Click to open it."]);
        assert!(test.log.waiting.is_empty());
    }

    #[test]
    fn old_lines_make_room() {
        let mut test = Test::new();
        test.see(10 * (MOST as u32 + 5), Some(10.0), None);
        assert_eq!(test.log.lines.len(), MOST);
    }

    #[test]
    fn a_new_line_is_typed_and_old_ones_are_there_at_once() {
        for moving in [true, false] {
            let mut test = Test::new();
            test.see(31, Some(20.0), None);
            test.log.follow = true;
            let devices = Devices::default();
            let mut themed = false;
            let mut harness = egui_kittest::Harness::builder()
                .with_size(vec2(400.0, 300.0))
                .with_step_dt(0.1)
                .build_ui_state(
                    move |ui, test: &mut Test| {
                        if !std::mem::replace(&mut themed, true) {
                            theme::install_fonts(ui.ctx());
                            return;
                        }
                        test.log.show(ui, &devices, moving);
                    },
                    test,
                );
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
                rest: None,
            },
            ..Default::default()
        };
        assert_eq!(busiest(Resource::Cpu, &sample), None);
    }
}
