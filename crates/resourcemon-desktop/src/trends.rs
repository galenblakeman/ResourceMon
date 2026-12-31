//! Longer trends: one-minute averages of a day or a week, with their peaks.

use std::{
    ops::Range,
    path::PathBuf,
    sync::mpsc::{Receiver, TryRecvError},
    time::{Duration, SystemTime},
};

use eframe::egui::{
    Align2, EventFilter, FontId, Key, Label, Pos2, Rect, RichText, Role, Sense, Shape, Stroke, Ui,
    WidgetInfo, pos2, vec2,
};
use resourcemon_core::{Minute, Probes, SortKey, Trend, milliseconds};
use resourcemon_monitor::{
    csv,
    measures::{MEASURES, Part, name, text, time},
    spikes::{freezes_first, is_freeze},
};
use resourcemon_storage::{Peak, Storage};

use crate::{
    background::Task,
    export,
    fields::by_device,
    format, pictures,
    resources::{Devices, Resource},
    theme, tour,
    widgets::{QUARTERS, Unit, announced, drawn_button, labels_width, pointed, round_up, select},
};
use crate::{
    lang::{self, tr},
    tf,
};

/// Addresses listed below the graph. There are more only after someone changed them.
const ADDRESSES: usize = 4;
/// How many kept moments are listed.
const PEAKS: usize = 200;
/// The longest range.
pub const TREND_DAYS: i64 = 7;
/// The width of one column of the graph.
const COLUMN: f32 = 2.0;

pub fn top(part: Part, peak: f64) -> f64 {
    match part {
        Part::Level | Part::Committed | Part::Limited | Part::Memory => 100.0,
        // Both can go over it for a moment.
        Part::PowerShare | Part::Temperature => peak.max(100.0),
        Part::Response | Part::Paging | Part::Fan | Part::Power => round_up(peak.max(1.0)),
        Part::Read | Part::Write | Part::Receive | Part::Send => Unit::Rate.axis_top(peak),
    }
}

/// A moment to look up, in milliseconds since 1970.
pub enum Opened {
    /// In the detailed history, or else in what was kept.
    Minute(i64),
    /// One whose seconds were kept.
    Peak(i64),
}

/// The Longer trends tab. What it shows stays until the user refreshes it.
pub struct TrendView {
    days: i64,
    measure: usize,
    /// The minutes shown, and what they are of.
    trends: Vec<Trend>,
    shown: Option<(i64, usize)>,
    /// The right edge, in minutes since 1970.
    until: i64,
    waiting: Option<Receiver<Vec<Trend>>>,
    /// What chosen addresses answered in the same time, if the measure is about the network.
    probes: Vec<Probes>,
    /// How many addresses these are of.
    addresses: usize,
    waiting_probes: Option<Receiver<Vec<Probes>>>,
    /// The moments whose seconds were kept, which the averages do not show if the computer stood still.
    peaks: Vec<Peak>,
    waiting_peaks: Option<Receiver<Vec<Peak>>>,
    selected: Option<usize>,
    /// The minute whose programs were asked for, and what was kept of them.
    asked: Option<i64>,
    programs: Option<Minute>,
    waiting_programs: Option<Receiver<Option<Minute>>>,
    /// The minute to select again when the trends are there. Without one, the newest is.
    keep: Option<i64>,
    export: Task<Option<PathBuf>>,
    message: Option<String>,
}

impl Default for TrendView {
    fn default() -> Self {
        Self {
            days: 1,
            measure: 0,
            trends: Vec::new(),
            shown: None,
            until: 0,
            waiting: None,
            probes: Vec::new(),
            addresses: 0,
            waiting_probes: None,
            peaks: Vec::new(),
            waiting_peaks: None,
            selected: None,
            asked: None,
            programs: None,
            waiting_programs: None,
            keep: None,
            export: Task::default(),
            message: None,
        }
    }
}

impl TrendView {
    pub fn new(days: i64) -> Self {
        Self {
            days,
            ..Self::default()
        }
    }

    pub fn days(&self) -> i64 {
        self.days
    }

    /// The resource of the chosen measure.
    pub fn resource(&self) -> Resource {
        MEASURES[self.measure].1
    }

    /// Selects the minute of a moment, in milliseconds since 1970, once it is loaded.
    pub fn look_at(&mut self, moment: i64, measure: usize) {
        let day = milliseconds(SystemTime::now()) - 86_400_000;
        self.days = if moment > day { 1 } else { TREND_DAYS };
        self.measure = measure;
        self.selected = None;
        self.keep = Some(moment.div_euclid(60_000));
        self.refresh();
    }

    /// Reads the present trends again.
    pub fn refresh(&mut self) {
        self.shown = None;
        self.asked = None;
    }

    /// Returns a moment to show. `kept` tells whether trends are recorded now, and the programs of each minute.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        devices: &Devices,
        storage: Option<&Storage>,
        [kept, programs_kept]: [bool; 2],
    ) -> Option<Opened> {
        let Some(storage) = storage else {
            ui.label(tr("There is no folder to keep trends in."));
            return None;
        };
        self.load(storage);
        let mut open = None;
        let choices = ui.horizontal(|ui| {
            let range = |days: i64| {
                if days == 1 {
                    tr("Last 24 hours")
                } else {
                    tr("Last 7 days")
                }
            };
            select(ui, tr("Range"), range(self.days).into(), |ui| {
                for days in [1, TREND_DAYS] {
                    ui.selectable_value(&mut self.days, days, range(days));
                }
            });
            let (_, resource, part) = MEASURES[self.measure];
            select(ui, tr("Measure"), name(devices, resource, part), |ui| {
                let measures = MEASURES.into_iter().enumerate();
                let there = measures.filter(|(_, (_, resource, _))| devices.offers(*resource));
                let there = there.map(|(index, (_, resource, part))| {
                    (resource, (index, name(devices, resource, part)))
                });
                by_device(ui, devices, there, |ui, (index, name)| {
                    ui.selectable_value(&mut self.measure, index, name);
                });
            });
            if !self.peaks.is_empty() {
                let title = tr("Kept moments");
                select(ui, title, title.into(), |ui| {
                    for (index, peak) in self.peaks.iter().enumerate() {
                        // The times begin again below the freezes.
                        if index > 0 && is_freeze(&self.peaks[index - 1]) && !is_freeze(peak) {
                            ui.separator();
                        }
                        let when = format::date_and_time(peak.time);
                        let text = format!("{when}   {}", peak.reason);
                        if ui.selectable_label(false, text).clicked() {
                            open = Some(Opened::Peak(milliseconds(peak.time)));
                        }
                    }
                });
            }
        });
        tour::place(ui.ctx(), tour::Place::InHistory, choices.response.rect);
        if !kept {
            let off =
                tr("Trends are not recorded now. Turn them on in Preferences, under History.");
            ui.label(RichText::new(off).weak());
        }
        if self.trends.is_empty() {
            let text = if self.waiting.is_some() {
                tr("Reading…")
            } else {
                tr("No minutes are recorded in this range yet.")
            };
            ui.add_space(24.0);
            ui.label(text);
            self.answers(ui);
            return open;
        }
        let (_, _, part) = MEASURES[self.measure];
        let height = (ui.available_height() - 136.0 - self.answers_height()).max(120.0);
        self.graph(ui, height, part);
        ui.horizontal(|ui| {
            let last = self.trends.len() - 1;
            let selected = self.selected;
            let earlier = drawn_button(ui, selected != Some(0), tr("Earlier"), pictures::left);
            if earlier.clicked() {
                self.selected = Some(selected.map_or(last, |index| index.saturating_sub(1)));
            }
            let later = selected.is_some_and(|index| index < last);
            if drawn_button(ui, later, tr("Later"), pictures::right).clicked() {
                self.selected = selected.map(|index| index + 1);
            }
            if drawn_button(ui, true, tr("Find peak"), pictures::peak).clicked() {
                let trends = self.trends.iter().enumerate();
                let peak = trends.max_by(|(_, a), (_, b)| a.most.total_cmp(&b.most));
                self.selected = peak.map(|(index, _)| index);
            }
            let some = self.selected.is_some();
            if drawn_button(ui, some, tr("Open detailed history"), pictures::clock).clicked() {
                let moment = self.selected.map(|index| self.trends[index].peak);
                open = moment.map(Opened::Minute);
            }
            let ready = !self.export.running();
            if drawn_button(ui, ready, tr("Export CSV…"), pictures::update).clicked() {
                self.start_export(ui, storage);
            }
        });
        let line = match self.selected.and_then(|index| self.trends.get(index)) {
            Some(trend) => describe(trend, part),
            None => tr("Select a minute to see its readings.").into(),
        };
        announced(&ui.label(line));
        if let Some(trend) = self.selected.and_then(|index| self.trends.get(index)) {
            let minute = trend.minute;
            self.load_programs(storage, minute);
            let text = self.programs_text(programs_kept);
            announced(&ui.add(Label::new(RichText::new(text).weak()).wrap()));
        }
        self.answers(ui);
        if let Some(message) = &self.message {
            announced(&ui.label(RichText::new(message).weak()));
        }
        open
    }

    fn load(&mut self, storage: &Storage) {
        let wanted = (self.days, self.measure);
        if self.shown != Some(wanted) {
            self.shown = Some(wanted);
            self.until = milliseconds(SystemTime::now()).div_euclid(60_000);
            // Nothing is kept of a load that did not finish, so the minute of the one before it stays.
            let selected = self.selected.take().map(|index| self.trends[index].minute);
            self.keep = selected.or(self.keep);
            self.trends.clear();
            let from = self.until - self.days * 24 * 60;
            self.waiting = Some(storage.trends(MEASURES[self.measure].0, from));
            self.probes.clear();
            self.addresses = 0;
            let network = MEASURES[self.measure].1 == Resource::Network;
            self.waiting_probes = network.then(|| storage.probes(from));
            self.waiting_peaks = Some(storage.peaks());
        }
        if let Some(waiting) = &self.waiting_peaks {
            match waiting.try_recv() {
                Ok(peaks) => {
                    self.peaks = freezes_first(peaks, PEAKS);
                    self.waiting_peaks = None;
                }
                Err(TryRecvError::Disconnected) => self.waiting_peaks = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(waiting) = &self.waiting {
            match waiting.try_recv() {
                Ok(mut trends) => {
                    // A clock that was set back leaves minutes from the future.
                    trends.retain(|trend| trend.minute <= self.until);
                    let kept = self.keep.take();
                    let again = trends.iter().position(|trend| Some(trend.minute) == kept);
                    self.selected = again.or(trends.len().checked_sub(1));
                    self.trends = trends;
                    self.waiting = None;
                }
                Err(TryRecvError::Disconnected) => self.waiting = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(waiting) = &self.waiting_probes {
            match waiting.try_recv() {
                Ok(mut probes) => {
                    probes.retain(|one| one.minute <= self.until);
                    self.addresses = Probes::sum(&probes, &[]).len();
                    self.probes = probes;
                    self.waiting_probes = None;
                }
                Err(TryRecvError::Disconnected) => self.waiting_probes = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        match self.export.take() {
            Some(Ok(Some(path))) => {
                self.message = Some(tf!("Saved {file}.", file = path.display()))
            }
            Some(Err(error)) => self.message = Some(tf!("Not exported: {error}", error)),
            Some(Ok(None)) | None => {}
        }
    }

    fn load_programs(&mut self, storage: &Storage, minute: i64) {
        if self.asked != Some(minute) {
            self.asked = Some(minute);
            self.programs = None;
            self.waiting_programs = Some(storage.minute(minute));
        }
        if let Some(waiting) = &self.waiting_programs {
            match waiting.try_recv() {
                Ok(programs) => (self.programs, self.waiting_programs) = (programs, None),
                Err(TryRecvError::Disconnected) => self.waiting_programs = None,
                Err(TryRecvError::Empty) => {}
            }
        }
    }

    /// The programs that used most of the chosen resource in the selected minute.
    fn programs_text(&self, kept: bool) -> String {
        if self.waiting_programs.is_some() {
            return tr("Reading…").into();
        }
        let Some(minute) = &self.programs else {
            return if kept {
                tr("The programs of this minute were not kept.").into()
            } else {
                tr(
                    "The programs of this minute were not kept. For later ones, turn on “Keep programs by minute” \
                    in Preferences, History.",
                )
                .into()
            };
        };
        let resource = self.resource();
        // Not every computer tells who used the network.
        let network = !minute.busiest(SortKey::Network).is_empty();
        let key = match resource {
            Resource::Network if network => SortKey::Network,
            _ => resource.sort_key(),
        };
        let busiest = minute.busiest(key).into_iter();
        let busiest = busiest.map(|(app, value)| {
            let used = format::usage_text(key, Some(value));
            format!("{} {used}", app.name)
        });
        let programs = busiest.collect::<Vec<_>>().join(" · ");
        if programs.is_empty() {
            return tr("No program is known to have used this in that minute.").into();
        }
        let note = match key {
            SortKey::Io => tr(" Programs show their traffic with files, networks and devices."),
            _ => "",
        };
        tf!(
            "Busiest programs, on average: {programs}.{note}",
            programs,
            note
        )
    }

    fn answers_height(&self) -> f32 {
        if self.addresses == 0 {
            0.0
        } else {
            20.0 * (self.addresses.min(ADDRESSES) + 1) as f32
        }
    }

    /// What each address answered in the selected minute, or in the whole range.
    fn answers(&self, ui: &mut Ui) {
        if self.probes.is_empty() {
            return;
        }
        let minute = self.selected.and_then(|index| self.trends.get(index));
        let minute = minute.map(|trend| trend.minute);
        let probes = self.probes.iter();
        let probes = probes.filter(|one| minute.is_none_or(|minute| one.minute == minute));
        let sums = Probes::sum(probes, &[]);
        let head = match (minute, sums.is_empty()) {
            (Some(_), true) => tr("No address was asked in this minute."),
            (Some(_), false) => tr("Network latency in this minute:"),
            (None, _) => tr(
                "Network latency in the whole range. Marks at the bottom are minutes with a timeout:",
            ),
        };
        ui.label(RichText::new(head).weak());
        for sum in sums.iter().take(ADDRESSES) {
            ui.add(Label::new(answer(sum)).truncate());
        }
    }

    /// Exports every measure of the range.
    fn start_export(&mut self, ui: &Ui, storage: &Storage) {
        let from = milliseconds(SystemTime::now()).div_euclid(60_000) - self.days * 24 * 60;
        let waiting = MEASURES.map(|(key, ..)| (key, storage.trends(key, from)));
        self.message = None;
        self.export.with_dialog(ui.ctx(), move || {
            let Some(path) = export::ask("ResourceMon trends") else {
                return Ok(None);
            };
            let mut all = Vec::new();
            for (key, trends) in waiting {
                let failed = |_| tr("the trends could not be read").to_owned();
                let trends = trends
                    .recv_timeout(Duration::from_secs(30))
                    .map_err(failed)?;
                all.push((key, trends));
            }
            let text = lang::in_english(|| csv::trends(&all));
            export::write(&path, &text)?;
            Ok(Some(path))
        });
    }

    fn graph(&mut self, ui: &mut Ui, height: f32, part: Part) {
        let palette = theme::palette(ui);
        let size = vec2(ui.available_width(), height);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let selected = self.selected.and_then(|index| self.trends.get(index));
        let what = selected.map(|trend| describe(trend, part));
        response.widget_info(|| {
            let what = what
                .clone()
                .unwrap_or_else(|| tr("No minute is selected").into());
            WidgetInfo::labeled(Role::Image, true, tf!("Trend graph. {what}", what))
        });
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let font = FontId::proportional(12.0);
        let from = self.until - self.days * 24 * 60;
        let minutes = (self.until + 1 - from) as f32;
        let peak = self.trends.iter().map(|trend| trend.most);
        let top = top(part, peak.fold(0.0, f64::max));
        let value = |part_of: f32| format::short(text(part, top * f64::from(part_of)));
        let left = labels_width(&painter, QUARTERS.map(value));
        let area = Rect::from_min_max(rect.min + vec2(left, 8.0), rect.max - vec2(8.0, 24.0));
        if !area.is_positive() {
            return;
        }
        painter.rect_filled(area, 0, palette.card);
        let line = Stroke::new(1.0, palette.border);
        for quarter in 0..=4_u8 {
            let part_of = f32::from(quarter) / 4.0;
            let y = area.bottom() - area.height() * part_of;
            painter.hline(area.x_range(), y, line);
            let at = pos2(area.left() - 6.0, y);
            painter.text(
                at,
                Align2::RIGHT_CENTER,
                value(part_of),
                font.clone(),
                palette.weak,
            );
            let x = area.left() + area.width() * part_of;
            painter.vline(x, area.y_range(), line);
            let at = time((from * 60_000) + (f64::from(minutes * part_of) * 6e4) as i64);
            let label = if self.days == 1 {
                format::hour(at)
            } else {
                format::day(at)
            };
            let align = match quarter {
                0 => Align2::LEFT_TOP,
                4 => Align2::RIGHT_TOP,
                _ => Align2::CENTER_TOP,
            };
            let at = pos2(x, area.bottom() + 5.0);
            painter.text(at, align, label, font.clone(), palette.weak);
        }
        let x = |minute: i64| area.left() + area.width() * ((minute - from) as f32 + 0.5) / minutes;
        let y = |value: f64| area.bottom() - area.height() * (value / top).clamp(0.0, 1.0) as f32;
        let color = palette.chart.of(MEASURES[self.measure].1);
        for (range, joined) in columns(&self.trends, |minute| {
            ((x(minute) - area.left()) / COLUMN) as i64
        }) {
            let (now, before) = (&self.trends[range.clone()], joined);
            let at = |trends: &[Trend]| -> Pos2 {
                let seconds: f64 = trends.iter().map(|trend| trend.seconds).sum();
                let sum: f64 = trends.iter().map(|t| t.average * t.seconds).sum();
                let middle = &trends[trends.len() / 2];
                pos2(x(middle.minute), y(sum / seconds))
            };
            let point = at(now);
            let stroke = Stroke::new(1.5, color);
            match before {
                Some(before) => {
                    painter.line_segment([at(&self.trends[before]), point], stroke);
                }
                // One without neighbors would be invisible as a line.
                None => {
                    painter.circle_filled(point, 1.0, color);
                }
            }
            let peak = now.iter().map(|trend| trend.most).fold(0.0, f64::max);
            let mark = Rect::from_center_size(pos2(point.x, y(peak)), vec2(1.5, 2.0));
            painter.rect_filled(mark, 0, color.gamma_multiply(0.6));
        }
        for one in self.probes.iter().filter(|one| one.timeouts > 0) {
            let at = pos2(x(one.minute), area.bottom());
            let mark = Rect::from_min_max(at - vec2(0.75, 7.0), at + vec2(0.75, 0.0));
            painter.rect_filled(mark, 0, palette.critical);
        }
        if let Some(trend) = selected {
            let x = x(trend.minute);
            let ends = [pos2(x, area.top()), pos2(x, area.bottom())];
            let line = Stroke::new(1.0, palette.weak);
            painter.extend(Shape::dashed_line(&ends, line, 4.0, 3.0));
            let ring = Stroke::new(2.0, color);
            painter.circle(pos2(x, y(trend.average)), 3.5, palette.card, ring);
        }
        if response.has_focus() {
            let line = Stroke::new(1.0, palette.accent);
            let inside = eframe::egui::StrokeKind::Inside;
            painter.rect_stroke(rect.shrink(1.0), 2, line, inside);
            let filter = EventFilter {
                horizontal_arrows: true,
                ..Default::default()
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
            let (steps, home, end) = ui.input(|input| {
                let steps = input.num_presses(Key::ArrowRight) as isize
                    - input.num_presses(Key::ArrowLeft) as isize;
                let pressed = |key| input.key_pressed(key);
                (steps, pressed(Key::Home), pressed(Key::End))
            });
            if home || end {
                self.selected = Some(if home { 0 } else { self.trends.len() - 1 });
            }
            if steps != 0 {
                let last = self.trends.len() - 1;
                let current = self.selected.unwrap_or(last);
                self.selected = Some(current.saturating_add_signed(steps).min(last));
            }
        }
        let near = pointed(&response).and_then(|pointer| {
            let trends = self.trends.iter().enumerate();
            let away = |trend: &Trend| (x(trend.minute) - pointer.x).abs();
            let nearest = trends.min_by(|(_, a), (_, b)| away(a).total_cmp(&away(b)));
            nearest.filter(|(_, trend)| away(trend) < 12.0)
        });
        if let Some((index, trend)) = near {
            if response.clicked() {
                self.selected = Some(index);
                response.request_focus();
            }
            response.on_hover_text_at_pointer(describe(trend, part));
        }
    }
}

/// Groups minutes that share a column of the graph. Each comes with the group before it, unless minutes are missing
/// in between or the device changed.
fn columns(
    trends: &[Trend],
    column: impl Fn(i64) -> i64,
) -> Vec<(Range<usize>, Option<Range<usize>>)> {
    let same = |a: &Trend, b: &Trend| column(a.minute) == column(b.minute) && a.device == b.device;
    let mut groups: Vec<(Range<usize>, Option<Range<usize>>)> = Vec::new();
    let mut start = 0;
    for group in trends.chunk_by(same) {
        let range = start..start + group.len();
        let joined = groups.last().map(|(before, _)| before.clone());
        let joined = joined.filter(|before| {
            let last = &trends[before.end - 1];
            group[0].minute - last.minute <= 1 && group[0].device == last.device
        });
        start = range.end;
        groups.push((range, joined));
    }
    groups
}

fn answer(sum: &Probes) -> String {
    let time = |value: Option<f64>| match value {
        Some(value) => format!("{value:.0} ms"),
        None => format::MISSING.into(),
    };
    tf!(
        "{target}: average {time}, slowest {slowest} · {replies} replies, {timeouts} timeouts, {unavailable} unavailable",
        target = sum.target,
        time = time(sum.average()),
        slowest = time(sum.slowest),
        replies = sum.replies,
        timeouts = sum.timeouts,
        unavailable = sum.unavailable
    )
}

fn describe(trend: &Trend, part: Part) -> String {
    let value = |value| text(part, value);
    let device = if trend.device.is_empty() {
        String::new()
    } else {
        format!(" · {}", trend.device)
    };
    tf!(
        "{minute}: average {average}, lowest {least}, highest {most} at {time} · {seconds} s observed{device}",
        minute = format::date_and_time(time(trend.minute * 60_000)),
        average = value(trend.average),
        least = value(trend.least),
        most = value(trend.most),
        time = format::time(time(trend.peak)),
        seconds = format!("{:.0}", trend.seconds),
        device
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buttons_fit_in_the_smallest_window_in_every_language() {
        let ctx = eframe::egui::Context::default();
        let run = |draw: &mut dyn FnMut(&mut Ui)| {
            let mut output = ctx.run_ui(Default::default(), draw);
            output.textures_delta.clear();
        };
        run(&mut |ui| theme::install_fonts(ui.ctx()));
        let buttons = [
            "Earlier",
            "Later",
            "Find peak",
            "Open detailed history",
            "Export CSV…",
        ];
        for (id, _) in lang::LANGUAGES {
            run(&mut |ui| {
                lang::choose(id);
                let row = ui.horizontal(|ui| {
                    for name in buttons {
                        drawn_button(ui, true, tr(name), pictures::left);
                    }
                });
                let room = crate::history::SMALLEST[0] - 28.0;
                let width = row.response.rect.width();
                assert!(width <= room, "{id}: {width} of {room}");
            });
        }
    }

    fn trend(minute: i64, device: &str) -> Trend {
        Trend {
            minute,
            device: device.into(),
            average: 1.0,
            least: 0.0,
            most: 2.0,
            peak: minute * 60_000,
            seconds: 60.0,
        }
    }

    #[test]
    fn keys_and_clicks_choose_a_minute_of_the_graph() {
        use egui_kittest::{
            Harness,
            kittest::{NodeT, Queryable},
        };
        let lost = Probes {
            minute: 995,
            timeouts: 2,
            ..Default::default()
        };
        let view = TrendView {
            trends: [900, 990, 1_000].map(|minute| trend(minute, "")).into(),
            until: 1_000,
            selected: Some(1),
            probes: vec![lost],
            ..TrendView::default()
        };
        let mut harness = Harness::new_ui_state(
            |ui, view: &mut TrendView| view.graph(ui, 200.0, Part::Level),
            view,
        );
        harness.run();
        let graph = harness.get_by_label_contains("Trend graph. ");
        let chosen = describe(&trend(990, ""), Part::Level);
        assert!(graph.accesskit_node().label().unwrap().ends_with(&chosen));
        graph.focus();
        harness.run();
        for (key, selected) in [
            (Key::ArrowRight, 2),
            (Key::ArrowRight, 2),
            (Key::Home, 0),
            (Key::ArrowLeft, 0),
            (Key::End, 2),
            (Key::ArrowLeft, 1),
        ] {
            harness.key_press(key);
            harness.run();
            assert_eq!(harness.state().selected, Some(selected), "{key:?}");
        }
        let state = harness.state_mut();
        (state.days, state.selected) = (7, None);
        harness.run();
        let graph = harness.get_by_label("Trend graph. No minute is selected");
        // The newest minute is at the right edge. The middle is days away from any.
        let right = graph.rect().right_center() - vec2(8.5, 0.0);
        graph.click();
        harness.run();
        assert_eq!(harness.state().selected, None);
        harness.hover_at(right);
        harness.run();
        for pressed in [true, false] {
            harness.event(eframe::egui::Event::PointerButton {
                pos: right,
                button: eframe::egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            });
        }
        harness.run();
        assert!(harness.state().selected.is_some());
    }

    #[test]
    fn lines_break_at_missing_minutes_and_other_devices() {
        let minutes = [(1, "a"), (2, "a"), (3, "a"), (4, "a"), (9, "a"), (10, "b")];
        let trends = minutes.map(|(minute, device)| trend(minute, device));
        let groups = columns(&trends, |minute| minute / 2);
        let expected = [
            (0..1, None),
            (1..3, Some(0..1)),
            (3..4, Some(1..3)),
            (4..5, None),
            (5..6, None),
        ];
        assert_eq!(groups, expected);
        assert!(columns(&[], |minute| minute).is_empty());
    }
}
