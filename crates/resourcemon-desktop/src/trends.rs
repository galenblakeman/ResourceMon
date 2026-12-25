//! Longer trends: one-minute averages of a day or a week, with their peaks.

use std::{
    ops::Range,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{Receiver, TryRecvError},
    },
    time::{Duration, SystemTime},
};

use eframe::egui::{
    Align2, Button, EventFilter, FontId, Key, Pos2, Rect, RichText, Role, Sense, Shape, Stroke, Ui,
    WidgetInfo, pos2, vec2,
};
use resourcemon_core::{DiskSample, SystemSample, Trend, milliseconds};
use resourcemon_storage::Storage;

use crate::{
    background::Task,
    export, format,
    resources::{Devices, Resource},
    theme,
    widgets::{Unit, round_up, select},
};

/// The width of one column of the graph.
const COLUMN: f32 = 2.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Level,
    Committed,
    Read,
    Write,
    Response,
    Receive,
    Send,
}

/// What is kept as one-minute averages, with the names that files use.
const MEASURES: [(&str, Resource, Part); 14] = [
    ("cpu_percent", Resource::Cpu, Part::Level),
    ("memory_used_percent", Resource::Memory, Part::Level),
    (
        "memory_committed_percent",
        Resource::Memory,
        Part::Committed,
    ),
    ("disk_active_percent", Resource::Disk, Part::Level),
    ("disk_read_bytes_per_second", Resource::Disk, Part::Read),
    ("disk_write_bytes_per_second", Resource::Disk, Part::Write),
    ("disk_response_milliseconds", Resource::Disk, Part::Response),
    (
        "secondary_disk_active_percent",
        Resource::SecondDisk,
        Part::Level,
    ),
    (
        "secondary_disk_read_bytes_per_second",
        Resource::SecondDisk,
        Part::Read,
    ),
    (
        "secondary_disk_write_bytes_per_second",
        Resource::SecondDisk,
        Part::Write,
    ),
    (
        "secondary_disk_response_milliseconds",
        Resource::SecondDisk,
        Part::Response,
    ),
    (
        "network_receive_bytes_per_second",
        Resource::Network,
        Part::Receive,
    ),
    (
        "network_send_bytes_per_second",
        Resource::Network,
        Part::Send,
    ),
    ("gpu_percent", Resource::Gpu, Part::Level),
];

/// The readings of one sample to average, with their devices.
pub fn readings<'a>(
    devices: &'a Devices,
    sample: &'a SystemSample,
) -> impl Iterator<Item = (&'static str, Arc<str>, Option<f64>)> + 'a {
    MEASURES.into_iter().map(|(key, resource, part)| {
        let (device, value) = read(devices, sample, resource, part);
        (key, device.unwrap_or_default(), value)
    })
}

fn read(
    devices: &Devices,
    sample: &SystemSample,
    resource: Resource,
    part: Part,
) -> (Option<Arc<str>>, Option<f64>) {
    match resource {
        Resource::Cpu => (None, sample.cpu.total.map(f64::from)),
        Resource::Memory => {
            let memory = &sample.memory;
            let value = if part == Part::Committed {
                memory.committed_percent()
            } else {
                memory.used_percent()
            };
            (None, value.map(f64::from))
        }
        Resource::Disk | Resource::SecondDisk => {
            let disk = devices.disk(resource, sample);
            let value = disk.and_then(|disk: &DiskSample| match part {
                Part::Read => disk.read,
                Part::Write => disk.write,
                Part::Response => disk.response_ms,
                _ => disk.active.map(f64::from),
            });
            (disk.map(|disk| disk.id.clone()), value)
        }
        Resource::Network => {
            let network = devices.network(sample);
            let value = network.and_then(|network| match part {
                Part::Send => network.transmit,
                _ => network.receive,
            });
            (network.map(|network| network.id.clone()), value)
        }
        Resource::Gpu => {
            let gpu = devices.gpu(sample);
            let value = gpu.and_then(|gpu| gpu.usage).map(f64::from);
            (gpu.map(|gpu| gpu.name.clone()), value)
        }
    }
}

fn name(devices: &Devices, resource: Resource, part: Part) -> String {
    let device = devices.name(resource);
    match part {
        Part::Level if matches!(resource, Resource::Disk | Resource::SecondDisk) => {
            format!("{device} activity")
        }
        Part::Level => device,
        Part::Committed => "Committed memory".into(),
        Part::Read => format!("{device} read"),
        Part::Write => format!("{device} write"),
        Part::Response => format!("{device} response time"),
        Part::Receive => "Network receive".into(),
        Part::Send => "Network send".into(),
    }
}

fn text(part: Part, value: f64) -> String {
    match part {
        Part::Level | Part::Committed => Unit::Percent.text(value),
        Part::Response => format!("{value:.1} ms"),
        _ => Unit::Rate.text(value),
    }
}

fn top(part: Part, peak: f64) -> f64 {
    match part {
        Part::Level | Part::Committed => 100.0,
        Part::Response => round_up(peak.max(1.0)),
        _ => Unit::Rate.axis_top(peak),
    }
}

pub fn time(milliseconds: i64) -> SystemTime {
    let away = Duration::from_millis(milliseconds.unsigned_abs());
    let time = if milliseconds < 0 {
        SystemTime::UNIX_EPOCH.checked_sub(away)
    } else {
        SystemTime::UNIX_EPOCH.checked_add(away)
    };
    time.unwrap_or(SystemTime::UNIX_EPOCH)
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
    selected: Option<usize>,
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
            selected: None,
            export: Task::default(),
            message: None,
        }
    }
}

impl TrendView {
    /// Reads the present trends again.
    pub fn refresh(&mut self) {
        self.shown = None;
    }

    /// Returns a moment, in milliseconds since 1970, to look up in the detailed history.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        devices: &Devices,
        storage: Option<&Storage>,
        kept: bool,
    ) -> Option<i64> {
        let Some(storage) = storage else {
            ui.label("There is no folder to keep trends in.");
            return None;
        };
        self.load(storage);
        ui.horizontal(|ui| {
            let range = |days: i64| {
                if days == 1 {
                    "Last 24 hours"
                } else {
                    "Last 7 days"
                }
            };
            select(ui, "Range", range(self.days).into(), |ui| {
                for days in [1, 7] {
                    ui.selectable_value(&mut self.days, days, range(days));
                }
            });
            let (_, resource, part) = MEASURES[self.measure];
            select(ui, "Measure", name(devices, resource, part), |ui| {
                for (index, (_, resource, part)) in MEASURES.into_iter().enumerate() {
                    let name = name(devices, resource, part);
                    ui.selectable_value(&mut self.measure, index, name);
                }
            });
        });
        if !kept {
            let off = "Trends are not recorded now. Turn them on in Preferences, under History.";
            ui.label(RichText::new(off).weak());
        }
        if self.trends.is_empty() {
            let text = if self.waiting.is_some() {
                "Reading…"
            } else {
                "No minutes are recorded in this range yet."
            };
            ui.add_space(24.0);
            ui.label(text);
            return None;
        }
        let (_, _, part) = MEASURES[self.measure];
        let height = (ui.available_height() - 96.0).max(120.0);
        self.graph(ui, height, part);
        let mut open = None;
        ui.horizontal(|ui| {
            let last = self.trends.len() - 1;
            let selected = self.selected;
            let earlier = ui.add_enabled(selected != Some(0), Button::new("Earlier"));
            if earlier.clicked() {
                self.selected = Some(selected.map_or(last, |index| index.saturating_sub(1)));
            }
            let later = selected.is_some_and(|index| index < last);
            if ui.add_enabled(later, Button::new("Later")).clicked() {
                self.selected = selected.map(|index| index + 1);
            }
            if ui.button("Find peak").clicked() {
                let trends = self.trends.iter().enumerate();
                let peak = trends.max_by(|(_, a), (_, b)| a.most.total_cmp(&b.most));
                self.selected = peak.map(|(index, _)| index);
            }
            let detail = Button::new("Open detailed history");
            if ui.add_enabled(self.selected.is_some(), detail).clicked() {
                open = self.selected.map(|index| self.trends[index].peak);
            }
            let ready = !self.export.running();
            if ui.add_enabled(ready, Button::new("Export CSV…")).clicked() {
                self.start_export(ui, storage);
            }
        });
        let line = match self.selected.and_then(|index| self.trends.get(index)) {
            Some(trend) => describe(trend, part),
            None => "Select a minute to see its readings.".into(),
        };
        ui.label(line);
        if let Some(message) = &self.message {
            ui.label(RichText::new(message).weak());
        }
        open
    }

    fn load(&mut self, storage: &Storage) {
        let wanted = (self.days, self.measure);
        if self.shown != Some(wanted) {
            self.shown = Some(wanted);
            self.until = milliseconds(SystemTime::now()).div_euclid(60_000);
            self.selected = None;
            self.trends.clear();
            let from = self.until - self.days * 24 * 60;
            self.waiting = Some(storage.trends(MEASURES[self.measure].0, from));
        }
        if let Some(waiting) = &self.waiting {
            match waiting.try_recv() {
                Ok(mut trends) => {
                    // A clock that was set back leaves minutes from the future.
                    trends.retain(|trend| trend.minute <= self.until);
                    self.trends = trends;
                    self.waiting = None;
                }
                Err(TryRecvError::Disconnected) => self.waiting = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        match self.export.take() {
            Some(Ok(Some(path))) => self.message = Some(format!("Saved {}.", path.display())),
            Some(Err(error)) => self.message = Some(format!("Not exported: {error}")),
            Some(Ok(None)) | None => {}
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
                let failed = |_| "the trends could not be read".to_owned();
                let trends = trends
                    .recv_timeout(Duration::from_secs(30))
                    .map_err(failed)?;
                all.push((key, trends));
            }
            let text = export::trends(&all);
            export::write(&path, &text)?;
            Ok(Some(path))
        });
    }

    fn graph(&mut self, ui: &mut Ui, height: f32, part: Part) {
        let palette = theme::palette(ui);
        let size = vec2(ui.available_width(), height);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let area = Rect::from_min_max(rect.min + vec2(64.0, 8.0), rect.max - vec2(8.0, 24.0));
        let selected = self.selected.and_then(|index| self.trends.get(index));
        let what = selected.map(|trend| describe(trend, part));
        response.widget_info(|| {
            let what = what
                .clone()
                .unwrap_or_else(|| "No minute is selected".into());
            WidgetInfo::labeled(Role::Image, true, format!("Trend graph. {what}"))
        });
        if !area.is_positive() {
            return;
        }
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.rect_filled(area, 0, palette.card);
        let line = Stroke::new(1.0, palette.border);
        let font = FontId::proportional(12.0);
        let from = self.until - self.days * 24 * 60;
        let minutes = (self.until + 1 - from) as f32;
        let peak = self.trends.iter().map(|trend| trend.most);
        let top = top(part, peak.fold(0.0, f64::max));
        for quarter in 0..=4_u8 {
            let part_of = f32::from(quarter) / 4.0;
            let y = area.bottom() - area.height() * part_of;
            painter.hline(area.x_range(), y, line);
            let value = format::short(text(part, top * f64::from(part_of)));
            let at = pos2(area.left() - 6.0, y);
            painter.text(at, Align2::RIGHT_CENTER, value, font.clone(), palette.weak);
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
        let color = MEASURES[self.measure].1.color(&palette.chart);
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
            let steps = ui.input(|input| {
                input.num_presses(Key::ArrowRight) as isize
                    - input.num_presses(Key::ArrowLeft) as isize
            });
            if steps != 0 {
                let last = self.trends.len() - 1;
                let current = self.selected.unwrap_or(last);
                self.selected = Some(current.saturating_add_signed(steps).min(last));
            }
        }
        let near = response.hover_pos().and_then(|pointer| {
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

fn describe(trend: &Trend, part: Part) -> String {
    let value = |value| text(part, value);
    let device = if trend.device.is_empty() {
        String::new()
    } else {
        format!(" · {}", trend.device)
    };
    format!(
        "{}: average {}, lowest {}, highest {} at {} · {:.0} s observed{device}",
        format::date_and_time(time(trend.minute * 60_000)),
        value(trend.average),
        value(trend.least),
        value(trend.most),
        format::time(time(trend.peak)),
        trend.seconds,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn names_of_measures_are_different() {
        let devices = Devices::default();
        let sample = SystemSample::default();
        let mut keys: Vec<_> = readings(&devices, &sample).map(|(key, ..)| key).collect();
        assert!(readings(&devices, &sample).all(|(.., value)| value.is_none()));
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), MEASURES.len());
    }

    #[test]
    fn times_before_and_after_1970_are_converted() {
        for at in [-1_500, 0, 1_700_000_000_123] {
            assert_eq!(milliseconds(time(at)), at);
        }
    }
}
