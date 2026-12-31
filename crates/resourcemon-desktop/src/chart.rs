//! The chart, drawn as WinMon's `CpuGraph.cs` draws it.

use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, SystemTime},
};

use eframe::egui::{
    self, Align2, Color32, EventFilter, FontId, Key, Mesh, Painter, Pos2, Rect, Response, RichText,
    Role, Sense, Shape, Stroke, Ui, Vec2, WidgetInfo, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};
use resourcemon_core::{
    App, History, Moment, Protocol, SortKey, SystemSample, Traffic, by_program,
};
use resourcemon_monitor::reading::Reading;
use serde::{Deserialize, Serialize};

use crate::{
    finishes::{Ends, Form, Guides, Lines},
    format, gauges, pictures,
    processes::recorded_text,
    resources::{Devices, Resource},
    theme::{self, Palette},
    widgets::{QUARTERS, Unit, drawn_button, labels_width, pointed, round_up},
};
use crate::{
    lang::{mark, tr},
    tf,
};

mod flow;

const LABEL: f32 = 12.0;
/// The width of the lines.
const LINE: f32 = 1.5;
/// How strongly the share of the kernel is filled.
const KERNEL_BAND: f32 = 0.3;
/// The least height between two temperatures beside a chart.
const DEGREES_APART: f64 = 18.0;
/// Programs that the Top processes chart shows on their own.
const TOP: usize = 5;
/// The width of one column of the heatmap and of the Top processes chart.
const COLUMN: f32 = 2.0;

/// Between the labels on the left and the chart.
const GAP: f32 = 8.0;

/// The least distance between two names beside the ends of lines, and how far they are from the chart.
const NAME_APART: f32 = 16.0;
const LEADER: f32 = 26.0;

/// The lowest row with room for its scale below its name.
const WITH_SCALE: f32 = 28.0;
/// The room for the name above the strip of a rate.
const STRIP_NAME: f32 = 20.0;

fn percent(part: f32) -> String {
    format!("{:.0}%", 100.0 * part)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChartKind {
    Overlay,
    SmallMultiples,
    Heatmap,
    Focus,
    LogicalProcessors,
    TopProcesses,
    Flow,
    Temperature,
    LoadDial,
    SystemMap,
}

impl ChartKind {
    /// Each with its name and what it is for.
    pub const ALL: [(Self, &str, &str); 10] = [
        (
            Self::Overlay,
            mark("Overlay"),
            mark("Compare resource activity on one graph."),
        ),
        (
            Self::SmallMultiples,
            mark("Small multiples"),
            mark("Give each visible resource its own aligned graph."),
        ),
        (
            Self::Heatmap,
            mark("Heatmap"),
            mark("Spot busy periods by color intensity; stronger color means more activity."),
        ),
        (
            Self::Focus,
            mark("Focus"),
            mark(
                "Enlarge one resource. Use the chart options to show others in smaller graphs below.",
            ),
        ),
        (
            Self::LogicalProcessors,
            mark("Logical processors"),
            mark("See a separate CPU graph for each logical processor."),
        ),
        (
            Self::TopProcesses,
            mark("Top processes"),
            mark("See the five busiest programs stacked over time, ranked by the Processes sort."),
        ),
        (
            Self::Flow,
            mark("Program usage"),
            mark(
                "See which programs use the processor, memory, disks and GPU. A wider band means more use.",
            ),
        ),
        (
            Self::Temperature,
            mark("Temperature"),
            mark("Compare the temperatures that this computer reports."),
        ),
        (
            Self::LoadDial,
            mark("Load dial"),
            mark("See processor and GPU load around a dial, with temperature and power beside it."),
        ),
        (
            Self::SystemMap,
            mark("System map"),
            mark("See the machine as a network. Stronger connections mean more activity."),
        ),
    ];

    pub fn name(self) -> &'static str {
        let named = Self::ALL.iter().find(|(kind, ..)| *kind == self);
        named.map_or("", |(_, name, _)| name)
    }
}

/// The moment that the chart shows, if it is not the present.
#[derive(Default)]
pub struct Review {
    /// The right edge while paused, in elapsed seconds.
    until: Option<f64>,
    selected: Option<f64>,
    /// The program that each color of the Top processes chart stands for. It keeps it while it stays among them.
    slots: [Option<Arc<str>>; TOP],
    /// The same for each place in Program usage.
    places: [Option<Arc<str>>; flow::MOST],
    /// Whether the chart should take the keyboard focus.
    focus: bool,
    /// A moment that is pointed at beside the chart.
    pub pointed: Option<f64>,
}

impl Review {
    pub fn paused(&self) -> bool {
        self.until.is_some()
    }

    pub fn until(&self) -> Option<f64> {
        self.until
    }

    pub fn selected(&self) -> Option<f64> {
        self.selected
    }

    /// Gives the chart the keyboard focus, so that the arrow keys work at once.
    pub fn focus(&mut self) {
        self.focus = true;
    }

    pub fn take_focus(&mut self) -> bool {
        std::mem::take(&mut self.focus)
    }

    pub fn select(&mut self, elapsed: f64) {
        self.selected = Some(elapsed);
    }

    /// Stops the chart where it is now, and keeps its readings.
    pub fn pause(&mut self, history: &mut History, seconds: f64) {
        self.until = history.latest().map(|sample| sample.elapsed);
        self.hold(history, seconds);
    }

    /// Keeps the readings of the time shown.
    pub fn hold(&self, history: &mut History, seconds: f64) {
        history.hold(self.until.map(|until| until - seconds));
    }

    pub fn toggle(&mut self, history: &mut History, seconds: f64) {
        if self.paused() {
            self.resume(history);
        } else {
            self.pause(history, seconds);
        }
    }

    /// Whether Program usage can show the network now. Only the background service tells what programs receive and send.
    pub fn has_traffic(&self, history: &History, seconds: f64) -> bool {
        let knows = |sample: &SystemSample| sample.apps.knows(SortKey::Network);
        if let Some(sample) = self.selected.and_then(|at| history.nearest(at)) {
            return knows(sample);
        }
        let to = self.right_edge(history);
        history.between(to - seconds, to).any(knows)
    }

    /// The moment at the right edge of the chart.
    fn right_edge(&self, history: &History) -> f64 {
        let latest = || history.latest().map(|sample| sample.elapsed);
        self.until.or_else(latest).unwrap_or(0.0)
    }

    pub fn resume(&mut self, history: &mut History) {
        self.until = None;
        self.selected = None;
        history.hold(None);
    }
}

/// What a chart shows and in which colors.
pub struct Chart<'a> {
    pub history: &'a History,
    pub devices: &'a Devices,
    pub palette: &'a Palette,
    pub kind: ChartKind,
    pub shown: &'a [Resource],
    pub focus: Resource,
    /// What the Top processes chart ranks by.
    pub sort: SortKey,
    pub seconds: f64,
    /// Moments to point out, with what happened then.
    pub marks: &'a [(f64, String)],
    pub titles: &'a Titles,
}

/// The names that people know, by the file names of programs.
pub type Titles = HashMap<Arc<str>, Arc<str>>;

type Metric<'a> = Box<dyn Fn(&SystemSample) -> Option<f64> + 'a>;

/// How a series is drawn.
#[derive(Clone, Copy, PartialEq)]
enum Look {
    Solid,
    Dashed,
    Dotted,
    LongDashed,
    DashDotted,
    DashDotDotted,
    TwoDotted,
    /// Only the area below it is filled.
    Band,
}

/// One series and where it is drawn.
struct Trace<'a> {
    area: Rect,
    /// The value at the upper edge.
    top: f64,
    color: Color32,
    look: Look,
    width: f32,
    /// Whether this is the live trace that receives emphasis in a precision telemetry theme.
    glow: bool,
    /// How strongly to fill the area below the line.
    wash: f32,
    /// Whether a line with more readings than it can show follows the highest ones, with a band down to the lowest.
    banded: bool,
    metric: Metric<'a>,
}

/// A graph of a disk below the one of its use.
struct Detail<'a> {
    name: &'static str,
    scale: String,
    top: f64,
    metrics: Vec<Metric<'a>>,
}

/// A row of the chart with its name on the left.
struct Lane {
    area: Rect,
    name: String,
    scale: Option<String>,
    color: Color32,
}

struct Plot<'a> {
    painter: Painter,
    area: Rect,
    from: f64,
    to: f64,
    palette: &'a Palette,
    /// Whether the background picture shows through. It would mix with the shades of a heatmap.
    picture: bool,
}

/// Everything that a pointer or a selected moment has to know about a drawn chart.
#[derive(Default)]
struct Drawn<'a> {
    /// The areas with a time axis of their own.
    graphs: Vec<Rect>,
    traces: Vec<Trace<'a>>,
}

impl<'a> Chart<'a> {
    /// Draws the chart and lets the user choose a moment on it. Returns that moment.
    pub fn show(&self, ui: &mut Ui, size: Vec2, review: &mut Review) -> Option<f64> {
        let chart = Self {
            palette: self.palette.chart_surface(),
            ..*self
        };
        chart.draw_chart(ui, size, review)
    }

    fn draw_chart(&self, ui: &mut Ui, size: Vec2, review: &mut Review) -> Option<f64> {
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        if self.palette.instrument_grid {
            ui.painter().rect_filled(rect, 6, self.palette.card);
            ui.painter().rect_stroke(
                rect,
                6,
                Stroke::new(1.5, self.palette.border),
                egui::StrokeKind::Inside,
            );
        }
        let to = review.right_edge(self.history);
        let above = if self.kind == ChartKind::TopProcesses {
            28.0
        } else {
            14.0
        };
        let mut plot = Plot {
            painter: ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())),
            area: Rect::from_min_max(rect.min + vec2(GAP, above), rect.max - vec2(10.0, 26.0)),
            from: to - self.seconds,
            to,
            palette: self.palette,
            picture: self.palette.has_picture() && self.kind != ChartKind::Heatmap,
        };
        let warmth = self.focused().filter(|_| self.kind == ChartKind::Focus);
        let warmth = warmth.and_then(|resource| self.warmth(resource, &plot));
        if let Some([_, most]) = warmth {
            // Room for the scale. The highest temperature has the most digits.
            let text = plot.layout(format::temperature(Some(most as f32)), self.palette.weak);
            plot.area.max.x -= text.size().x + 4.0;
        }
        if response.has_focus() {
            let line = Stroke::new(1.0, self.palette.accent);
            let inside = egui::StrokeKind::Inside;
            plot.painter.rect_stroke(rect.shrink(1.0), 2, line, inside);
        }
        self.describe(&response, review);
        if !plot.area.is_positive() {
            return None;
        }
        let drawn = if self.kind == ChartKind::TopProcesses {
            self.top_processes(&mut plot, rect, &mut review.slots)
        } else if self.kind == ChartKind::LogicalProcessors {
            self.logical_processors(&plot)
        } else if self.kind == ChartKind::Flow {
            self.flow(&mut plot, rect, &response, review);
            Drawn::default()
        } else if self.shown.is_empty() {
            plot.message(tr("No resource is chosen in the chart options."));
            Drawn::default()
        } else if self.kind == ChartKind::Temperature {
            self.temperature(&mut plot)
        } else if self.kind == ChartKind::Overlay {
            self.overlay(&mut plot)
        } else if self.kind == ChartKind::Focus {
            self.focus(&mut plot, warmth)
        } else {
            self.lanes(&mut plot)
        };
        if self.kind != ChartKind::Flow {
            self.time_axis(&plot, review.paused());
        }
        plot.live_edge(&drawn, !review.paused());
        plot.flags(&drawn, self.marks);
        if let Some(sample) = review.selected.and_then(|at| self.history.nearest(at)) {
            plot.mark(&drawn, sample, true);
        }
        let pointed = review
            .pointed
            .filter(|at| (plot.from..=plot.to).contains(at));
        if let Some(sample) = pointed.and_then(|at| self.history.nearest(at)) {
            plot.mark(&drawn, sample, false);
        }
        let slots = review.slots.clone();
        if review.take_focus() {
            response.request_focus();
        }
        self.choose(ui, &plot, &drawn, response, review, &slots)
    }

    fn time_axis(&self, plot: &Plot<'_>, clock: bool) {
        for quarter in 0..=4_u8 {
            let part = f32::from(quarter) / 4.0;
            let at = pos2(
                plot.area.left() + plot.area.width() * part,
                plot.area.bottom() + 6.0,
            );
            // Labels at every quarter would touch in a narrow window.
            let narrow = plot.area.width() < 320.0 && quarter % 2 == 1;
            let align = match quarter {
                0 => Align2::LEFT_TOP,
                4 => Align2::RIGHT_TOP,
                _ => Align2::CENTER_TOP,
            };
            if narrow || (quarter == 4 && !clock) {
                continue;
            }
            let text = if clock {
                let moment = plot.from + f64::from(part) * self.seconds;
                self.clock(moment).unwrap_or_default()
            } else {
                let time = format::length(self.seconds * f64::from(1.0 - part));
                if quarter == 0 {
                    tf!("{time} ago", time)
                } else {
                    time
                }
            };
            plot.text(at, align, text, self.palette.weak);
        }
    }

    /// The time of day at a moment on the chart.
    pub fn clock(&self, elapsed: f64) -> Option<String> {
        let sample = self.history.nearest(elapsed)?;
        let away = Duration::try_from_secs_f64((elapsed - sample.elapsed).abs()).ok()?;
        let time: SystemTime = if elapsed < sample.elapsed {
            sample.time?.checked_sub(away)?
        } else {
            sample.time?.checked_add(away)?
        };
        Some(format::time(time))
    }

    /// The highest value on the axis of `metric`.
    fn top(&self, plot: &Plot<'_>, unit: Unit, metric: &Metric<'_>) -> f64 {
        let samples = self.history.between(plot.from, plot.to);
        unit.axis_top(samples.filter_map(metric).fold(0.0, f64::max))
    }

    fn trace(&self, plot: &Plot<'_>, area: Rect, resource: Resource, wash: f32) -> Trace<'a> {
        let devices = self.devices;
        let metric: Metric<'a> = Box::new(move |sample| devices.value(resource, sample));
        Trace {
            area,
            top: self.top(plot, devices.unit(resource), &metric),
            color: self.palette.chart.of(resource),
            look: look_of(resource, self.palette.design.lines),
            width: width_of(resource, self.palette.design.lines),
            glow: false,
            wash,
            banded: true,
            metric,
        }
    }

    /// Every resource over the same time. Percentages share one plot. A rate has no place on their scale, where a little
    /// traffic would look like a high load, so each has a strip of its own below them.
    fn overlay(&self, plot: &mut Plot<'_>) -> Drawn<'a> {
        plot.make_room([percent(1.0)]);
        let named = self.room_for_names(plot);
        let is_rate = |resource: &Resource| self.devices.unit(*resource) == Unit::Rate;
        let rates = self.shown.iter().filter(|one| is_rate(one)).count();
        let (percents, mut strips) = strips(plot.area, rates, rates < self.shown.len());
        if let Some(area) = percents {
            plot.guides(area, percent);
        }
        // More than two of them stack into a gray film.
        let wash = if self.shown.len() <= 2 { 0.10 } else { 0.0 };
        let mut traces = Vec::new();
        if let Some(area) = percents {
            self.palette.paint_thresholds(&plot.painter, area);
        }
        for (index, resource) in self.shown.iter().enumerate() {
            let lines = self.palette.design.lines;
            let wash = if index == 0 && lines.fade { 0.3 } else { wash };
            let strip = is_rate(resource).then(|| strips.next()).flatten();
            let area = strip.or(percents).unwrap_or(plot.area);
            let mut trace = self.trace(plot, area, *resource, wash);
            trace.glow = index == 0;
            if strip.is_some() {
                plot.surface(area);
                let name = self.devices.name(*resource);
                let text = tf!(
                    "{name} scale {scale}",
                    name,
                    scale = Unit::Rate.scale(trace.top)
                );
                let color = self.palette.readout.of(*resource);
                plot.text(area.left_top(), Align2::LEFT_BOTTOM, text, color);
            }
            plot.line(self.history, &trace);
            traces.push(trace);
        }
        if named {
            self.name_lines(plot, &traces);
        } else {
            self.end_lines(plot, &traces);
        }
        Drawn {
            graphs: vec![plot.area],
            traces,
        }
    }

    /// Moves the right edge for names beside the ends of the lines, if the theme has them and they fit.
    fn room_for_names(&self, plot: &mut Plot<'_>) -> bool {
        let high = plot.area.height() >= NAME_APART * self.shown.len() as f32;
        if self.palette.design.lines.ends != Ends::Names || plot.area.width() < 560.0 || !high {
            return false;
        }
        // As much as the longest value needs, so that the edge does not move with each reading.
        let width = |resource: &Resource| {
            let value = gauges::widest(self.devices.unit(*resource));
            let text = format!("{} {value}", self.devices.name(*resource));
            plot.layout(text, self.palette.weak).size().x
        };
        let widest = self.shown.iter().map(width).fold(0.0, f32::max);
        plot.area.max.x -= widest + self.leader();
        true
    }

    /// The room between the end of a line and its name. A pattern needs more to be recognized.
    fn leader(&self) -> f32 {
        if self.palette.design.lines.patterns {
            2.0 * LEADER
        } else {
            LEADER
        }
    }

    /// Marks where the lines are now, in the themes that do.
    fn end_lines(&self, plot: &Plot<'_>, traces: &[Trace<'_>]) {
        let last = self.history.between(plot.from, plot.to).next_back();
        for (index, trace) in traces.iter().enumerate() {
            let Some(value) = last.and_then(&trace.metric) else {
                continue;
            };
            let at = pos2(plot.area.right(), trace.y(value));
            let line = Stroke::new(1.5, trace.color);
            match self.palette.design.lines.ends {
                Ends::Ring if index == 0 => {
                    plot.painter.circle_filled(at, 3.0, self.palette.text);
                    plot.painter.circle_stroke(at, 7.0, line);
                }
                Ends::Squares => {
                    let end = Rect::from_center_size(at, Vec2::splat(6.0));
                    let middle = egui::StrokeKind::Middle;
                    plot.painter.rect(end, 0, self.palette.text, line, middle);
                }
                _ => {}
            }
        }
    }

    /// Writes the name and the last value of each line beside its end.
    fn name_lines(&self, plot: &Plot<'_>, traces: &[Trace<'_>]) {
        let Some(last) = self.history.between(plot.from, plot.to).next_back() else {
            return;
        };
        let ends = self
            .shown
            .iter()
            .zip(traces)
            .filter_map(|(resource, trace)| {
                Some((*resource, trace, trace.y((trace.metric)(last)?)))
            });
        let mut ends: Vec<_> = ends.collect();
        ends.sort_by(|(.., a), (.., b)| a.total_cmp(b));
        let mut places: Vec<f32> = ends.iter().map(|(.., y)| *y).collect();
        let half = NAME_APART / 2.0;
        apart(
            &mut places,
            NAME_APART,
            [plot.area.top() + half, plot.area.bottom() - half],
        );
        let (x, leader) = (plot.area.right(), self.leader());
        for ((resource, trace, y), place) in ends.into_iter().zip(places) {
            let color = trace.color;
            let line = vec![
                pos2(x + 4.0, y),
                pos2(x + 14.0, place),
                pos2(x + leader - 6.0, place),
            ];
            if self.palette.design.lines.patterns {
                let stroke = Stroke::new(trace.width, color);
                plot.painter.extend(trace.look.shapes(line, stroke));
            } else {
                let stroke = Stroke::new(1.0, color.gamma_multiply(0.7));
                plot.painter.add(Shape::line(line, stroke));
            }
            plot.painter.circle_filled(pos2(x, y), 3.0, color);
            let name = self.devices.name(resource);
            // The line of the network is at the larger of its two rates.
            let (value, _) = Reading::Whole(resource).gauge_text(self.devices, last);
            let text = format!("{name} {value}");
            let color = self.palette.readout.of(resource);
            plot.text(pos2(x + leader, place), Align2::LEFT_CENTER, text, color);
        }
    }

    /// Every temperature on one scale, which reaches from below the lowest to above the highest.
    fn temperature(&self, plot: &mut Plot<'_>) -> Drawn<'a> {
        let devices = self.devices;
        let known = |resource: Resource| {
            let samples = self.history.between(plot.from, plot.to);
            samples.filter_map(move |sample| devices.temperature(resource, sample))
        };
        let warm = self.shown.iter().copied();
        let warm: Vec<Resource> = warm.filter(|one| known(*one).next().is_some()).collect();
        let all = || warm.iter().flat_map(|one| known(*one)).map(f64::from);
        let least = (all().fold(f64::INFINITY, f64::min) / 10.0).floor() * 10.0;
        let most = (all().fold(0.0, f64::max) / 10.0).ceil() * 10.0;
        if warm.is_empty() {
            plot.message(tr("No temperature is known for this time."));
            return Drawn::default();
        }
        // A quarter of the scale is at least ten degrees, so that small changes stay small.
        let span = (most - least).max(40.0);
        let degrees = |part| format::temperature(Some((least + span * f64::from(part)) as f32));
        plot.make_room(QUARTERS.map(degrees));
        plot.guides(plot.area, degrees);
        let traces: Vec<Trace<'a>> = warm
            .iter()
            .map(|resource| {
                let resource = *resource;
                Trace {
                    area: plot.area,
                    top: span,
                    color: self.palette.chart.of(resource),
                    look: look_of(resource, self.palette.design.lines),
                    width: LINE,
                    glow: false,
                    wash: 0.0,
                    banded: false,
                    metric: Box::new(move |sample| {
                        let celsius = devices.temperature(resource, sample)?;
                        Some(f64::from(celsius) - least)
                    }),
                }
            })
            .collect();
        for trace in &traces {
            plot.line(self.history, trace);
        }
        let names: Vec<String> = warm.iter().map(|one| devices.name(*one)).collect();
        let legend = names.iter().zip(&traces);
        let legend: Vec<(&str, Color32, Look)> = legend
            .map(|(name, trace)| (name.as_str(), trace.color, trace.look))
            .collect();
        let at = plot.area.left_top() + vec2(8.0, 4.0);
        plot.legend(at, plot.area.right(), None, &legend);
        Drawn {
            graphs: vec![plot.area],
            traces,
        }
    }

    /// One row for each resource, as lines or as shades.
    fn lanes(&self, plot: &mut Plot<'_>) -> Drawn<'a> {
        let height = plot.area.height() / self.shown.len() as f32;
        let names = self.shown.iter().map(|one| self.devices.name(*one));
        let scales = self.shown.iter().filter(|_| height >= WITH_SCALE);
        let scales = scales.map(|one| {
            let top = self.trace(plot, plot.area, *one, 0.0).top;
            self.devices.unit(*one).scale(top)
        });
        let labels: Vec<String> = names.chain(scales).collect();
        plot.make_room(labels);
        plot.surface(plot.area);
        let mut traces = Vec::new();
        for (row, resource) in self.shown.iter().enumerate() {
            let top = plot.area.top() + height * row as f32;
            let area = Rect::from_x_y_ranges(plot.area.x_range(), top..=top + height);
            let trace = self.trace(plot, area.shrink2(vec2(0.0, 3.0)), *resource, 0.10);
            if matches!(self.devices.unit(*resource), Unit::Percent | Unit::Share) {
                self.palette.paint_thresholds(&plot.painter, trace.area);
            }
            self.lane(plot, area, *resource, trace.top);
            if self.kind == ChartKind::Heatmap {
                plot.heat(self.history, &trace);
            } else if self.palette.design.lines.form == Form::Columns {
                plot.columns(self.history, &trace);
            } else {
                plot.line(self.history, &trace);
            }
            traces.push(trace);
        }
        Drawn {
            graphs: vec![plot.area],
            traces: if self.kind == ChartKind::Heatmap {
                Vec::new()
            } else {
                traces
            },
        }
    }

    fn lane(&self, plot: &Plot<'_>, area: Rect, resource: Resource, top: f64) {
        plot.lane(&Lane {
            area,
            name: self.devices.name(resource),
            scale: Some(self.devices.unit(resource).scale(top)),
            color: self.palette.readout.of(resource),
        });
    }

    /// The resource that the Focus chart is about.
    fn focused(&self) -> Option<Resource> {
        let chosen = self.shown.iter().find(|one| **one == self.focus);
        chosen.or(self.shown.first()).copied()
    }

    /// From where to where the scale for the temperature of a resource reaches, if any is known.
    fn warmth(&self, resource: Resource, plot: &Plot<'_>) -> Option<[f64; 2]> {
        let samples = self.history.between(plot.from, plot.to);
        let known = samples.filter_map(|sample| self.devices.temperature(resource, sample));
        degrees(known.map(f64::from))
    }

    /// One large resource with what else is known about it, and the others in small rows below.
    /// The temperature has a scale of its own on the right, from the first to the second value of `warmth`.
    fn focus(&self, plot: &mut Plot<'_>, warmth: Option<[f64; 2]>) -> Drawn<'a> {
        let Some(resource) = self.focused() else {
            return Drawn::default();
        };
        let others: Vec<Resource> = self
            .shown
            .iter()
            .copied()
            .filter(|other| *other != resource)
            .collect();
        let disk = matches!(resource, Resource::Disk(_));
        let devices = self.devices;
        let details = if disk {
            self.disk_details(plot, resource)
        } else {
            Vec::new()
        };
        let unit = devices.unit(resource);
        let top = self.trace(plot, plot.area, resource, 0.0).top;
        let value = |part: f32| match unit {
            Unit::Percent | Unit::Share => percent(part),
            _ => format::short(unit.text(top * f64::from(part))),
        };
        let names = others.iter().map(|other| devices.name(*other));
        // The rows below the large graph. Those with details are twice as high.
        let height = plot.area.height() * 0.41 / (details.len() * 2 + others.len()).max(1) as f32;
        let scales = details.iter().filter(|_| height * 2.0 >= WITH_SCALE);
        let scales = scales.map(|detail| detail.scale.clone());
        let titles = details.iter().map(|detail| detail.name.to_owned());
        let labels = names.chain(scales).chain(titles);
        let labels: Vec<String> = labels.chain(QUARTERS.map(value)).collect();
        plot.make_room(labels);
        let mut main = plot.area;
        if disk || !others.is_empty() {
            main.set_height(main.height() * 0.55);
        }

        let color = self.palette.chart.of(resource);
        let mut first = self.trace(plot, main, resource, 0.10);
        first.look = Look::Solid;
        first.glow = true;
        let mut traces = Vec::new();
        let mut legend: Vec<(&str, Color32, Look)> = Vec::new();
        let named = self.palette.readout.of(resource);
        let mut legend_text = named;
        let second = |metric: Metric<'a>, top: f64, look: Look, color: Color32, wash: f32| Trace {
            area: main,
            top,
            color,
            look,
            width: LINE,
            glow: look == Look::Solid && wash > 0.0,
            wash,
            banded: true,
            metric,
        };
        match resource {
            Resource::Cpu => {
                let kernel: Metric = Box::new(|sample| sample.cpu.kernel.map(f64::from));
                traces.push(first);
                traces.push(second(kernel, 100.0, Look::Band, color, KERNEL_BAND));
                legend = vec![(tr("Kernel"), color, Look::Band)];
            }
            Resource::Memory => {
                let committed: Metric =
                    Box::new(|sample| sample.memory.committed_percent().map(f64::from));
                let weak = self.palette.weak;
                first.wash = 0.2;
                traces.push(first);
                traces.push(second(committed, 100.0, Look::Dashed, weak, 0.0));
                legend = vec![
                    (tr("In use"), color, Look::Solid),
                    (tr("Committed"), weak, Look::Dashed),
                ];
                legend_text = self.palette.text;
            }
            Resource::Network => {
                let receive: Metric = Box::new(|sample| devices.network(sample)?.receive);
                let transmit: Metric = Box::new(|sample| devices.network(sample)?.transmit);
                traces.push(second(receive, first.top, Look::Solid, color, 0.10));
                traces.push(second(transmit, first.top, Look::Dashed, color, 0.0));
                legend = vec![("↓", color, Look::Solid), ("↑", color, Look::Dashed)];
            }
            Resource::Gpu => {
                let memory: Metric =
                    Box::new(|sample| devices.gpu(sample)?.memory_percent().map(f64::from));
                traces.push(first);
                traces.push(second(memory, 100.0, Look::Dotted, color, 0.0));
                legend = vec![(tr("Dedicated memory"), color, Look::Dotted)];
            }
            Resource::Disk(_) => traces.push(first),
        }
        // A second line that this system has no readings for is left out of the legend too.
        let has_readings = |trace: &Trace<'_>| {
            let mut samples = self.history.between(plot.from, plot.to);
            samples.any(|sample| (trace.metric)(sample).is_some())
        };
        if traces.len() == 2 && !has_readings(&traces[1]) {
            traces.pop();
            legend.clear();
        }
        plot.guides(main, value);
        if matches!(unit, Unit::Percent | Unit::Share) {
            self.palette.paint_thresholds(&plot.painter, main);
        }

        let mut end = main.right();
        if let Some([least, most]) = warmth {
            let step = if disk { 5.0 } else { 10.0 };
            for celsius in ticks([least, most], step, main.height().into()) {
                let part = (celsius - least) / (most - least);
                let y = main.bottom() - main.height() * part as f32;
                let line = Stroke::new(1.0, self.palette.border);
                let right = main.right();
                plot.painter.hline(right..=right + 4.0, y, line);
                let text = format::temperature(Some(celsius as f32));
                let at = pos2(right + 7.0, y);
                plot.text(at, Align2::LEFT_CENTER, text, self.palette.weak);
            }
            let color = self.palette.temperature;
            traces.push(Trace {
                area: main,
                top: most - least,
                color,
                look: Look::Solid,
                width: 1.0,
                glow: false,
                wash: 0.0,
                banded: false,
                metric: Box::new(move |sample| {
                    Some(f64::from(devices.temperature(resource, sample)?) - least)
                }),
            });
            let name = tr("Temperature");
            let start = end - 26.0 - plot.layout(name.into(), color).size().x;
            if start > main.center().x {
                let at = pos2(start, main.top() + 4.0);
                plot.legend(at, end + 5.0, None, &[(name, color, Look::Solid)]);
                end = start;
            }
        }

        // The rows below: details of a disk, then the other resources.
        let mut y = plot.area.top() + plot.area.height() * 0.59;
        let mut row = |height: f32| {
            let area = Rect::from_x_y_ranges(plot.area.x_range(), y..=y + height);
            plot.surface(area);
            y += height;
            area
        };
        if disk {
            for detail in details {
                let area = row(height * 2.0);
                plot.lane(&Lane {
                    area,
                    name: detail.name.into(),
                    scale: Some(detail.scale),
                    color: named,
                });
                for (index, metric) in detail.metrics.into_iter().enumerate() {
                    traces.push(Trace {
                        area: area.shrink2(vec2(0.0, 3.0)),
                        top: detail.top,
                        color,
                        look: [Look::Solid, Look::Dashed][index],
                        width: LINE,
                        glow: false,
                        wash: 0.0,
                        banded: true,
                        metric,
                    });
                }
            }
            legend = vec![
                (tr("Read"), color, Look::Solid),
                (tr("Write"), color, Look::Dashed),
            ];
        }
        for other in others {
            let area = row(height);
            plot.lane(&Lane {
                area,
                name: devices.name(other),
                scale: None,
                color: self.palette.readout.of(other),
            });
            traces.push(self.trace(plot, area.shrink2(vec2(0.0, 3.0)), other, 0.0));
        }
        for trace in &traces {
            plot.line(self.history, trace);
        }
        let name = devices.name(resource);
        let name = plot.text(
            main.left_top() + vec2(6.0, 4.0),
            Align2::LEFT_TOP,
            name,
            named,
        );
        let at = name.right_top() + vec2(14.0, 0.0);
        plot.legend(at, end, Some(legend_text), &legend);
        Drawn {
            graphs: vec![plot.area],
            traces,
        }
    }

    /// What the Focus chart shows of a disk below its use.
    fn disk_details(&self, plot: &Plot<'_>, disk: Resource) -> Vec<Detail<'a>> {
        let devices = self.devices;
        let both: Metric<'_> = Box::new(move |sample| devices.disk(disk, sample)?.throughput());
        let top = self.top(plot, Unit::Rate, &both);
        let mut details = vec![Detail {
            name: "I/O",
            scale: Unit::Rate.scale(top),
            top,
            metrics: vec![
                Box::new(move |sample| devices.disk(disk, sample)?.read),
                Box::new(move |sample| devices.disk(disk, sample)?.write),
            ],
        }];
        let response: Metric<'a> = Box::new(move |sample| devices.disk(disk, sample)?.response_ms);
        let samples = self.history.between(plot.from, plot.to);
        // Only Windows tells it.
        if let Some(slowest) = samples.filter_map(&response).reduce(f64::max) {
            let top = round_up(slowest.max(1.0));
            details.push(Detail {
                name: tr("Response"),
                scale: format!("0–{top} ms"),
                top,
                metrics: vec![response],
            });
        }
        details
    }

    /// A grid with a small graph for each logical processor.
    fn logical_processors(&self, plot: &Plot<'_>) -> Drawn<'a> {
        let samples = self.history.between(plot.from, plot.to);
        let count = samples.map(|sample| sample.cpu.logical.len()).max();
        let count = count.unwrap_or(0);
        if count == 0 {
            plot.message(tr(
                "This system does not report logical processors separately.",
            ));
            return Drawn::default();
        }
        let color = self.palette.chart.of(Resource::Cpu);
        let mut drawn = Drawn::default();
        for (index, cell) in cells(plot.area, count).into_iter().enumerate() {
            let border = Stroke::new(1.0, self.palette.border);
            let inside = egui::StrokeKind::Middle;
            plot.painter
                .rect(cell, 0, self.palette.card, border, inside);
            let name = format!("CPU {index}");
            let dense = cell.height() < 36.0;
            let graph = if dense {
                let align = Align2::LEFT_CENTER;
                let at = cell.left_center() + vec2(4.0, 0.0);
                plot.text(at, align, name, self.palette.text);
                Rect::from_min_max(cell.min + vec2(52.0, 2.0), cell.max - vec2(2.0, 2.0))
            } else {
                let latest = self.history.between(plot.from, plot.to).next_back();
                let value = latest.and_then(|sample| sample.cpu.logical.get(index).copied());
                let (left, right) = (cell.left_top(), cell.right_top());
                let text = self.palette.text;
                plot.text(left + vec2(4.0, 2.0), Align2::LEFT_TOP, name, text);
                let value = value.map_or(format::MISSING.into(), |value| format!("{value:.0}%"));
                plot.text(right + vec2(-4.0, 2.0), Align2::RIGHT_TOP, value, text);
                Rect::from_min_max(cell.min + vec2(3.0, 18.0), cell.max - vec2(3.0, 3.0))
            };
            // Keeps its place in the list, so that a graph's index is that of its processor.
            drawn.graphs.push(graph);
            if !graph.is_positive() {
                continue;
            }
            if !dense {
                plot.grid(graph, 0.4);
            }
            self.palette.paint_thresholds(&plot.painter, graph);
            let trace = Trace {
                area: graph,
                top: 100.0,
                color,
                look: Look::Solid,
                width: LINE,
                glow: false,
                wash: 0.10,
                banded: true,
                metric: Box::new(move |sample| {
                    sample.cpu.logical.get(index).copied().map(Into::into)
                }),
            };
            plot.line(self.history, &trace);
        }
        drawn
    }

    /// What the Top processes chart can rank by: thread and handle counts, names and IDs fall back to CPU.
    fn ranked(&self) -> (SortKey, &'static str) {
        match self.sort {
            SortKey::Memory => (SortKey::Memory, tr("Memory")),
            SortKey::GpuMemory => (SortKey::GpuMemory, tr("GPU memory")),
            SortKey::Io => (SortKey::Io, "I/O"),
            SortKey::Gpu => (SortKey::Gpu, "GPU"),
            SortKey::Network => (SortKey::Network, tr("Network")),
            _ => (SortKey::Cpu, "CPU"),
        }
    }

    /// The five programs that used most over the time shown, stacked, with all others above them.
    fn top_processes(
        &self,
        plot: &mut Plot<'_>,
        rect: Rect,
        slots: &mut [Option<Arc<str>>; TOP],
    ) -> Drawn<'a> {
        let (key, title) = self.ranked();
        let mut totals: HashMap<&Arc<str>, f64> = HashMap::new();
        for sample in self.history.between(plot.from, plot.to) {
            for app in &sample.apps.top {
                if let Some(value) = app.value(key).filter(|value| *value > 0.0) {
                    *totals.entry(&app.name).or_default() += value;
                }
            }
        }
        let mut ranking: Vec<(&Arc<str>, f64)> = totals.into_iter().collect();
        ranking.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        ranking.truncate(TOP);
        let names: Vec<&Arc<str>> = ranking.iter().map(|(name, _)| *name).collect();
        keep(slots, &names);

        // The legend can take two rows.
        let weak = self.palette.weak;
        let mut at = rect.min + vec2(8.0, 6.0);
        let title = plot.text(at, Align2::LEFT_TOP, title.into(), self.palette.text);
        at.x = title.right() + 14.0;
        let names = slots.iter().enumerate();
        let names = names.filter_map(|(slot, name)| {
            let title = shortened(self.title(name.as_ref()?));
            Some((title, self.slot_color(slot)))
        });
        let last = self.history.between(plot.from, plot.to).next_back();
        let others = others(last, slots);
        let names = names.map(|(title, color)| (title, color, 0.75));
        for (name, color, opacity) in names.chain([(others, weak, 0.4)]) {
            let galley = plot.layout(name, self.palette.text);
            if at.x + 22.0 + galley.size().x > rect.right() - 4.0 && at.y < rect.top() + 10.0 {
                at = rect.min + vec2(8.0, 24.0);
                plot.area.min.y += 18.0;
            }
            let swatch = Rect::from_min_size(at + vec2(0.0, 3.0), vec2(14.0, 10.0));
            plot.painter
                .rect_filled(swatch, 1, color.gamma_multiply(opacity));
            let width = galley.size().x;
            let place = at + vec2(18.0, 0.0);
            plot.painter.galley(place, galley, self.palette.text);
            at.x += width + 32.0;
        }
        if !plot.area.is_positive() {
            return Drawn::default();
        }

        let mut parts = self.stacks(plot, key, slots);
        let peak = parts.iter().flatten().map(|(_, stack)| stack[TOP + 1]);
        let peak = peak.fold(0.0, f64::max);
        let top = match key {
            SortKey::Cpu => scale(peak).min(100.0),
            SortKey::Gpu => scale(peak),
            _ if peak <= 0.0 => 1e6,
            _ => scale(peak),
        };
        let value = |part| format::short(format::usage_text(key, Some(top * f64::from(part))));
        let before = plot.area;
        plot.make_room(QUARTERS.map(value));
        // The parts were made for the whole width.
        for (x, _) in parts.iter_mut().flatten() {
            *x = egui::remap(*x, before.x_range(), plot.area.x_range());
        }
        plot.guides(plot.area, value);
        if ranking.is_empty() {
            plot.message(tr("No process activity in this range."));
        }
        let painter = plot.painter.with_clip_rect(plot.area);
        let bottom = plot.area.bottom();
        let y = |value: f64| bottom - plot.area.height() * (value / top) as f32;
        for part in &parts {
            for layer in 0..=TOP {
                let color = if layer < TOP {
                    self.slot_color(layer).gamma_multiply(0.75)
                } else {
                    weak.gamma_multiply(0.4)
                };
                let mut mesh = Mesh::default();
                for (index, (x, stack)) in (0_u32..).zip(part) {
                    mesh.colored_vertex(pos2(*x, y(stack[layer + 1])), color);
                    mesh.colored_vertex(pos2(*x, y(stack[layer])), color);
                    if index > 0 {
                        let corner = index * 2;
                        mesh.add_triangle(corner - 2, corner - 1, corner);
                        mesh.add_triangle(corner - 1, corner, corner + 1);
                    }
                }
                painter.add(mesh);
                if layer < TOP {
                    let edge = part.iter().map(|(x, stack)| pos2(*x, y(stack[layer + 1])));
                    let stroke = Stroke::new(1.0, self.slot_color(layer));
                    painter.add(Shape::line(edge.collect(), stroke));
                }
            }
        }
        Drawn {
            graphs: vec![plot.area],
            traces: Vec::new(),
        }
    }

    fn title(&self, name: &'a Arc<str>) -> &'a str {
        self.titles.get(name).unwrap_or(name)
    }

    /// The colors of the resources, in their order.
    fn slot_color(&self, slot: usize) -> Color32 {
        let colors = &self.palette.chart;
        [
            colors.cpu,
            colors.memory,
            colors.disks[0],
            colors.network,
            colors.gpu,
        ][slot]
    }

    /// For each unbroken part, columns with the mean of their samples: where each layer begins and ends.
    fn stacks(
        &self,
        plot: &Plot<'_>,
        key: SortKey,
        slots: &[Option<Arc<str>>; TOP],
    ) -> Vec<Vec<(f32, [f64; TOP + 2])>> {
        let layer = |app: &App| {
            let slot = slots
                .iter()
                .position(|slot| slot.as_ref() == Some(&app.name));
            slot.unwrap_or(TOP)
        };
        let parts = self.history.unbroken(plot.from, plot.to);
        parts
            .iter()
            .flat_map(|part| part.split(|sample| !sample.apps.knows(key)))
            .filter(|part| !part.is_empty())
            .map(|part| {
                let column = |sample: &&SystemSample| (plot.x(sample.elapsed) / COLUMN).floor();
                let columns = part.chunk_by(|a, b| column(a) == column(b));
                columns
                    .map(|samples| {
                        let count = samples.len();
                        let x = samples.iter().map(|sample| plot.x(sample.elapsed));
                        let x = x.sum::<f32>() / count as f32;
                        let mut stack = [0.0; TOP + 2];
                        for sample in samples {
                            for app in sample.apps.top.iter().chain(&sample.apps.rest) {
                                stack[layer(app) + 1] +=
                                    app.value(key).unwrap_or(0.0) / count as f64;
                            }
                        }
                        for layer in 1..stack.len() {
                            stack[layer] += stack[layer - 1];
                        }
                        (x, stack)
                    })
                    .collect()
            })
            .collect()
    }

    pub fn describe(&self, response: &Response, review: &Review) {
        response.widget_info(|| {
            let sample = match review.selected {
                Some(at) => self.history.nearest(at),
                None => self.history.latest(),
            };
            let values = sample.map(|sample| {
                let value = |resource: &Resource| {
                    let name = self.devices.name(*resource);
                    if self.kind == ChartKind::Temperature {
                        let celsius = self.devices.temperature(*resource, sample);
                        return format!("{name} {}", format::temperature(celsius));
                    }
                    let mut text = format!("{name} {}", self.devices.text(*resource, sample));
                    if *resource == Resource::Network {
                        text += &format!(" {}", self.devices.detail(*resource, sample));
                    }
                    if let Some(celsius) = self.focus_temperature(*resource, sample) {
                        text += &format!(", {} {celsius}", tr("Temperature"));
                    }
                    text
                };
                self.shown.iter().map(value).collect::<Vec<_>>().join(", ")
            });
            let when = match review.selected {
                Some(at) => self
                    .clock(at)
                    .unwrap_or_else(|| tr("The chosen moment").into()),
                None => tr("Now").into(),
            };
            let label = tf!(
                "Chart of the last {time}: {name}. {when}: {values}",
                time = format::length(self.seconds),
                name = tr(self.kind.name()),
                when,
                values = values.unwrap_or_else(|| tr("no readings").into())
            );
            WidgetInfo::labeled(Role::Image, true, label)
        });
    }

    /// The nearest mark after a moment, or before it. Without a moment, the search begins at the right edge.
    fn next_mark(&self, plot: &Plot<'_>, from: Option<f64>, after: bool) -> Option<f64> {
        let marks = self.marks.iter().map(|(at, _)| *at);
        // Choosing a mark chooses the sample next to it, which must not be found again.
        let marks = marks.filter(|at| (plot.from..=plot.to).contains(at));
        let marks = marks.filter_map(|at| Some(self.history.nearest(at)?.elapsed));
        let from = from.unwrap_or(f64::INFINITY);
        if after {
            marks.filter(|at| *at > from).min_by(f64::total_cmp)
        } else {
            marks.filter(|at| *at < from).max_by(f64::total_cmp)
        }
    }

    /// Marks the moment under the pointer, lists its readings, and returns a moment chosen by a click or a key.
    fn choose(
        &self,
        ui: &Ui,
        plot: &Plot<'_>,
        drawn: &Drawn<'_>,
        response: Response,
        review: &Review,
        slots: &[Option<Arc<str>>; TOP],
    ) -> Option<f64> {
        if response.has_focus() {
            let filter = EventFilter {
                horizontal_arrows: true,
                ..Default::default()
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
            let (steps, marks, first) = ui.input(|input| {
                let steps = input.num_presses(Key::ArrowRight) as isize
                    - input.num_presses(Key::ArrowLeft) as isize;
                (steps, input.modifiers.command, input.key_pressed(Key::Home))
            });
            if first {
                let mut shown = self.history.between(plot.from, plot.to);
                return shown.next().map(|sample| sample.elapsed);
            }
            if steps != 0 && marks {
                return self.next_mark(plot, review.selected, steps > 0);
            }
            if steps != 0 {
                let current = review.selected.unwrap_or(plot.to);
                let next = self.history.step(current, steps)?.elapsed;
                return Some(next.clamp(plot.from, plot.to));
            }
        }
        let pointer = pointed(&response)?;
        let (index, graph) = drawn
            .graphs
            .iter()
            .enumerate()
            .find(|(_, graph)| graph.contains(pointer))?;
        let part = f64::from((pointer.x - graph.left()) / graph.width());
        let at = plot.from + part * (plot.to - plot.from);
        // Beyond this there are no readings, such as before the application started.
        let near = (self.seconds / 40.0).max(3.0);
        let sample = self
            .history
            .nearest(at)
            .filter(|sample| (sample.elapsed - at).abs() <= near)?;
        plot.mark(drawn, sample, false);
        let near = 6.0 * (plot.to - plot.from) / f64::from(graph.width());
        let away = |mark: f64| (mark - at).abs();
        let marks = self.marks.iter().filter(|(mark, _)| away(*mark) <= near);
        let marks: Vec<_> = marks.collect();
        let clicked = response.clicked();
        if clicked {
            response.request_focus();
        }
        response.on_hover_ui_at_pointer(|ui| {
            let ago = format::ago(sample.elapsed - plot.to);
            let clock = self.clock(sample.elapsed);
            let when = match clock {
                Some(clock) if review.paused() => clock,
                Some(clock) => format!("{ago} · {clock}"),
                None => ago,
            };
            ui.label(RichText::new(when).strong());
            for (_, text) in &marks {
                ui.label(RichText::new(text).color(self.palette.critical));
            }
            for (color, name, value) in self.values(sample, index, slots) {
                reading(ui, color, &name, &value);
            }
        });
        // A click on a mark means its moment, not the reading that happens to be nearer.
        let mark = marks.iter().map(|(mark, _)| *mark);
        let mark = mark.min_by(|a, b| away(*a).total_cmp(&away(*b)));
        let mark = mark.and_then(|mark| Some(self.history.nearest(mark)?.elapsed));
        clicked.then_some(mark.unwrap_or(sample.elapsed))
    }

    /// The temperature that the Focus chart shows for its resource.
    fn focus_temperature(&self, resource: Resource, sample: &SystemSample) -> Option<String> {
        let shown = self.kind == ChartKind::Focus && self.focused() == Some(resource);
        let celsius = self
            .devices
            .temperature(resource, sample)
            .filter(|_| shown)?;
        Some(format::temperature(Some(celsius)))
    }

    /// What the hint lists for a moment. `graph` is the one under the pointer.
    fn values(
        &self,
        sample: &SystemSample,
        graph: usize,
        slots: &[Option<Arc<str>>; TOP],
    ) -> Vec<(Color32, String, String)> {
        match self.kind {
            ChartKind::LogicalProcessors => {
                let value = format::percent(sample.cpu.logical.get(graph).copied());
                let color = self.palette.chart.of(Resource::Cpu);
                vec![(color, format!("CPU {graph}"), value)]
            }
            ChartKind::TopProcesses => {
                let (key, _) = self.ranked();
                let mut rest = 0.0;
                let mut values = [0.0; TOP];
                for app in sample.apps.top.iter().chain(&sample.apps.rest) {
                    let slot = slots
                        .iter()
                        .position(|slot| slot.as_ref() == Some(&app.name));
                    let value = app.value(key).unwrap_or(0.0);
                    *slot.map_or(&mut rest, |slot| &mut values[slot]) += value;
                }
                let named = slots.iter().zip(values).enumerate();
                let named = named.filter_map(|(slot, (name, value))| {
                    let title = shortened(self.title(name.as_ref()?));
                    Some((self.slot_color(slot), title, value))
                });
                let rest = (self.palette.weak, others(Some(sample), slots), rest);
                let known = sample.apps.knows(key);
                named
                    .chain([rest])
                    .map(|(color, name, value)| {
                        (color, name, format::usage_text(key, known.then_some(value)))
                    })
                    .collect()
            }
            ChartKind::Temperature => {
                let known = self.shown.iter().filter_map(|resource| {
                    let celsius = self.devices.temperature(*resource, sample)?;
                    let color = self.palette.chart.of(*resource);
                    let name = self.devices.name(*resource);
                    Some((color, name, format::temperature(Some(celsius))))
                });
                known.collect()
            }
            _ => self
                .shown
                .iter()
                .flat_map(|resource| {
                    let color = self.palette.chart.of(*resource);
                    let mut value = self.devices.text(*resource, sample);
                    if *resource == Resource::Network {
                        value = format!("{value}  {}", self.devices.detail(*resource, sample));
                    }
                    let warm = self.focus_temperature(*resource, sample);
                    let name = tr("Temperature").into();
                    let warm = warm.map(|text| (self.palette.temperature, name, text));
                    [(color, self.devices.name(*resource), value)]
                        .into_iter()
                        .chain(warm)
                })
                .collect(),
        }
    }
}

impl Plot<'_> {
    fn x(&self, elapsed: f64) -> f32 {
        self.x_in(self.area, elapsed)
    }

    fn x_in(&self, area: Rect, elapsed: f64) -> f32 {
        let part = (elapsed - self.from) / (self.to - self.from);
        area.left() + area.width() * part as f32
    }

    fn layout(&self, text: String, color: Color32) -> Arc<egui::Galley> {
        self.painter
            .layout_no_wrap(text, FontId::proportional(LABEL), color)
    }

    fn text(&self, at: Pos2, align: Align2, text: String, color: Color32) -> Rect {
        self.painter
            .text(at, align, text, FontId::proportional(LABEL), color)
    }

    fn message(&self, text: &str) {
        let at = self.area.center();
        self.text(at, Align2::CENTER_CENTER, text.into(), self.palette.weak);
    }

    /// Marks the moving right edge without animation. The newest data is bright; historical data and paused charts
    /// stay quiet, so glow communicates state instead of decorating every surface.
    fn live_edge(&self, drawn: &Drawn<'_>, live: bool) {
        if !live || !self.palette.precision_telemetry {
            return;
        }
        for area in &drawn.graphs {
            live_edge(&self.painter, *area, self.palette.accent);
        }
    }

    /// Moves the left edge as far as the widest of these labels needs. A longer name is cut.
    fn make_room(&mut self, labels: impl IntoIterator<Item = String>) {
        self.area.min.x += labels_width(&self.painter, labels).min(88.0) - GAP;
    }

    fn background(&self, area: Rect) {
        self.painter.rect_filled(area, 0, self.palette.card);
        if self.palette.instrument_grid {
            let grid = Stroke::new(0.7, self.palette.border.gamma_multiply(0.42));
            for i in 1..40_u8 {
                self.painter.vline(
                    area.left() + area.width() * f32::from(i) / 40.0,
                    area.y_range(),
                    grid,
                );
            }
            for i in 1..12_u8 {
                self.painter.hline(
                    area.x_range(),
                    area.top() + area.height() * f32::from(i) / 12.0,
                    grid,
                );
            }
        }
        self.palette.paint_screen(&self.painter, area);
        if self.picture {
            self.palette.paint_picture(&self.painter, area, true);
        }
    }

    /// The background with a small cross at every eighth of the time and quarter of the height.
    fn crosses(&self, area: Rect) {
        self.background(area);
        let line = Stroke::new(1.0, self.palette.track);
        self.painter.hline(area.x_range(), area.bottom(), line);
        for across in 0..=8_u8 {
            for up in 0..=4_u8 {
                let part = vec2(f32::from(across) / 8.0, f32::from(up) / 4.0);
                let at = area.min + part * area.size();
                self.painter.hline(at.x - 3.5..=at.x + 3.5, at.y, line);
                self.painter.vline(at.x, at.y - 3.5..=at.y + 3.5, line);
            }
        }
    }

    /// The background with dots at every quarter of the height.
    fn dots(&self, area: Rect) {
        self.background(area);
        let line = Stroke::new(1.0, self.palette.track);
        self.painter.hline(area.x_range(), area.bottom(), line);
        for quarter in 0..4_u8 {
            let y = area.top() + area.height() * f32::from(quarter) / 4.0;
            let ends = [pos2(area.left(), y), pos2(area.right(), y)];
            self.painter
                .extend(Shape::dashed_line(&ends, line, 1.5, 8.5));
        }
    }

    /// The background with lines at every quarter of the time.
    fn surface(&self, area: Rect) {
        self.background(area);
        let line = Stroke::new(1.0, self.palette.border);
        self.painter.hline(area.x_range(), area.bottom(), line);
        if self.palette.design.lines.guides == Guides::None {
            return;
        }
        for quarter in 0..=4_u8 {
            let x = area.left() + area.width() * f32::from(quarter) / 4.0;
            self.painter.vline(x, area.y_range(), line);
        }
        self.painter.hline(area.x_range(), area.top(), line);
    }

    /// Fine lines inside a small graph.
    fn grid(&self, area: Rect, width: f32) {
        let line = Stroke::new(width, self.palette.border);
        for quarter in 1..4_u8 {
            let part = f32::from(quarter) / 4.0;
            let y = area.top() + area.height() * part;
            self.painter.hline(area.x_range(), y, line);
        }
    }

    /// A surface with lines at every quarter of its height, and what `text` says for that part of the scale.
    fn guides(&self, area: Rect, text: impl Fn(f32) -> String) {
        match self.palette.design.lines.guides {
            Guides::None => self.surface(area),
            Guides::Grid => {
                self.surface(area);
                self.grid(area, 1.0);
            }
            Guides::Crosses => self.crosses(area),
            Guides::Dots => self.dots(area),
        }
        // A low chart has room for fewer labels.
        let every = match area.height() {
            ..32.0 => 4,
            32.0..64.0 => 2,
            _ => 1,
        };
        for quarter in (0..=4_u8).step_by(every) {
            let part = f32::from(quarter) / 4.0;
            let at = pos2(area.left() - GAP, area.bottom() - area.height() * part);
            self.text(at, Align2::RIGHT_CENTER, text(part), self.palette.weak);
        }
    }

    fn lane(&self, lane: &Lane) {
        let line = Stroke::new(1.0, self.palette.border);
        self.painter
            .hline(lane.area.x_range(), lane.area.top(), line);
        let at = lane.area.left_center() - vec2(GAP, 0.0);
        let scale = lane.scale.as_ref();
        let scale = scale.filter(|_| lane.area.height() >= WITH_SCALE);
        let Some(scale) = scale else {
            // Low rows get smaller names, so that these do not touch.
            let font = FontId::proportional((lane.area.height() - 1.0).clamp(8.0, LABEL));
            self.lane_name(at, Align2::RIGHT_CENTER, lane, font);
            return;
        };
        self.lane_name(at, Align2::RIGHT_BOTTOM, lane, FontId::proportional(LABEL));
        self.text(at, Align2::RIGHT_TOP, scale.clone(), self.palette.weak);
    }

    /// The name on the left, cut where the chart ends. Disks can have long ones.
    fn lane_name(&self, at: Pos2, align: Align2, lane: &Lane, font: FontId) {
        let mut job = LayoutJob::simple_singleline(lane.name.clone(), font, lane.color);
        job.wrap = TextWrapping::truncate_at_width(at.x - self.painter.clip_rect().left());
        let name = self.painter.layout_job(job);
        let place = align.anchor_size(at, name.size());
        self.painter.galley(place.min, name, lane.color);
    }

    /// Short samples of lines with their names, which have the color of the line if `text` is none.
    /// Leaves out those that do not fit.
    fn legend(
        &self,
        mut at: Pos2,
        right: f32,
        text: Option<Color32>,
        items: &[(&str, Color32, Look)],
    ) {
        for (name, color, look) in items {
            let text = text.unwrap_or(*color);
            let galley = self.layout((*name).into(), text);
            let width = galley.size().x;
            if at.x + 20.0 + width > right - 5.0 {
                return;
            }
            let line = [at + vec2(0.0, 8.0), at + vec2(16.0, 8.0)];
            if *look == Look::Band {
                let swatch = Rect::from_min_size(at + vec2(0.0, 3.0), vec2(16.0, 10.0));
                let fill = color.gamma_multiply(KERNEL_BAND);
                let edge = Stroke::new(0.6, *color);
                self.painter
                    .rect(swatch, 0, fill, edge, egui::StrokeKind::Inside);
            } else {
                self.painter
                    .extend(look.shapes(line.to_vec(), Stroke::new(LINE, *color)));
            }
            self.painter.galley(at + vec2(20.0, 0.0), galley, text);
            at.x += width + 34.0;
        }
    }

    fn line(&self, history: &History, trace: &Trace<'_>) {
        let area = trace.area;
        let clip = area.expand2(vec2(0.0, 1.0));
        let painter = self
            .painter
            .with_clip_rect(clip.intersect(self.painter.clip_rect()));
        // Two points for every two pixels is as much as a line can show.
        let mut resolution = (self.to - self.from) / f64::from(area.width()) * 2.0;
        let lines = self.palette.design.lines;
        if lines.form == Form::Steps {
            // Shorter steps would not look like steps.
            resolution *= 4.0;
        }
        let glows = lines.glow
            && trace.look == Look::Solid
            && (!self.palette.precision_telemetry || trace.glow);
        let place = |[at, value]: [f64; 2]| pos2(self.x_in(area, at), trace.y(value));
        let thinned = if trace.banded { 0.0 } else { resolution };
        for run in history.runs(self.from, self.to, thinned, &trace.metric) {
            let (run, lows) = match trace.banded.then(|| bins(&run, resolution)).flatten() {
                Some((highs, lows)) => (highs, lows),
                None => (run, Vec::new()),
            };
            let mut line: Vec<Pos2> = run.into_iter().map(place).collect();
            let mut lows: Vec<Pos2> = lows.into_iter().map(place).collect();
            if lines.form == Form::Steps {
                (line, lows) = (steps(&line), steps(&lows));
            }
            if trace.look != Look::Band && !lows.is_empty() {
                let lows = lows.into_iter().map(|low| low.y);
                painter.add(between(&line, lows, trace.color.gamma_multiply(0.3)));
            }
            if trace.wash > 0.0 {
                let color = trace.color.gamma_multiply(trace.wash);
                let bottom = std::iter::repeat(area.bottom());
                let end = if lines.fade {
                    Color32::TRANSPARENT
                } else {
                    color
                };
                painter.add(self.palette.in_strips(shaded(&line, bottom, [color, end])));
            }
            if trace.look == Look::Band {
                continue;
            }
            if self.picture {
                let outline = Stroke::new(4.0, self.palette.card.gamma_multiply(0.7));
                painter.add(Shape::line(line.clone(), outline));
            }
            for (width, color) in glow(trace.width, trace.color).into_iter().filter(|_| glows) {
                painter.add(Shape::line(line.clone(), Stroke::new(width, color)));
            }
            // Sample only within this continuous run. Keep markers apart at long time scales.
            if lines.form == Form::Pulse && trace.look == Look::Solid {
                let mut next = f32::INFINITY;
                for &pt in line.iter().rev() {
                    if pt.x > next {
                        continue;
                    }
                    next = pt.x - 24.0;
                    let dx = vec2(3.0, 0.0);
                    let dy = vec2(0.0, 3.0);
                    painter.line_segment(
                        [pt, pos2(pt.x, area.bottom())],
                        Stroke::new(1.0, trace.color.gamma_multiply(0.24)),
                    );
                    painter.add(Shape::convex_polygon(
                        vec![pt - dx, pt - dy, pt + dx, pt + dy],
                        trace.color,
                        Stroke::NONE,
                    ));
                }
            }
            let stroke = Stroke::new(trace.width, trace.color);
            painter.extend(trace.look.shapes(line, stroke));
        }
    }

    /// A column for every few readings, as high as the highest of them.
    fn columns(&self, history: &History, trace: &Trace<'_>) {
        const PITCH: f32 = 10.0;
        let area = trace.area;
        let painter = self
            .painter
            .with_clip_rect(area.intersect(self.painter.clip_rect()));
        let pitch = (self.to - self.from) / f64::from(area.width() / PITCH);
        for run in history.runs(self.from, self.to, 0.0, &trace.metric) {
            // Readings can be further apart than the columns would be.
            let apart = (run[run.len() - 1][0] - run[0][0]) / (run.len() - 1).max(1) as f64;
            let width = pitch * (1.05 * apart / pitch).ceil().max(1.0);
            let column = |point: &[f64; 2]| (point[0] / width).floor();
            for readings in run.chunk_by(|a, b| column(a) == column(b)) {
                let from = column(&readings[0]) * width;
                let high = readings.iter().map(|point| point[1]).fold(0.0, f64::max);
                let [left, right] = [from, from + width].map(|at| self.x_in(area, at));
                let top = trace.y(high).min(area.bottom() - 1.0);
                let bar = Rect::from_x_y_ranges(left..=right - 2.0, top..=area.bottom());
                painter.rect_filled(bar, 0, trace.color);
            }
        }
    }

    /// Shades each column by its highest reading, in twelve steps.
    fn heat(&self, history: &History, trace: &Trace<'_>) {
        let area = trace.area;
        let count = (area.width() / COLUMN).ceil().max(0.0) as usize;
        let mut levels: Vec<Option<u8>> = vec![None; count];
        let column = |at: f64| ((self.x_in(area, at) - area.left()) / COLUMN).max(0.0) as usize;
        for run in history.runs(self.from, self.to, 0.0, &trace.metric) {
            let mut before = run[0][0];
            for [at, value] in run {
                let level = (value / trace.top * 12.0).ceil().clamp(0.0, 12.0) as u8;
                // A reading stands for the time since the one before it.
                let first = column(before).min(count.saturating_sub(1));
                let last = column(at).min(count.saturating_sub(1));
                for cell in levels.get_mut(first..=last).into_iter().flatten() {
                    *cell = (*cell).max(Some(level));
                }
                before = at;
            }
        }
        let mut start = 0;
        for cells in levels.chunk_by(|a, b| a == b) {
            let end = start + cells.len();
            if let Some(level) = cells[0] {
                let x = |column: usize| area.left() + column as f32 * COLUMN;
                let right = x(end).min(area.right());
                let cell = Rect::from_x_y_ranges(x(start)..=right, area.y_range());
                let color = trace.color.gamma_multiply(0.08 + f32::from(level) * 0.075);
                self.painter.rect_filled(cell, 0, color);
            }
            start = end;
        }
    }

    /// A triangle below each moment to point out.
    fn flags(&self, drawn: &Drawn<'_>, marks: &[(f64, String)]) {
        let shown = |at: f64| at >= self.from && at <= self.to;
        for graph in &drawn.graphs {
            for (at, _) in marks.iter().filter(|(at, _)| shown(*at)) {
                let tip = pos2(self.x_in(*graph, *at), graph.bottom() - 9.0);
                let corners = vec![tip, tip + vec2(5.0, 9.0), tip + vec2(-5.0, 9.0)];
                let line = Stroke::new(1.0, self.palette.card);
                self.painter
                    .add(Shape::convex_polygon(corners, self.palette.critical, line));
            }
        }
    }

    /// A line at the time of a sample, and dots on the lines of a chosen one.
    fn mark(&self, drawn: &Drawn<'_>, sample: &SystemSample, chosen: bool) {
        for graph in &drawn.graphs {
            let x = self.x_in(*graph, sample.elapsed);
            if !graph.x_range().contains(x) {
                continue;
            }
            let line = Stroke::new(1.0, self.palette.weak);
            if chosen {
                let ends = [pos2(x, graph.top()), pos2(x, graph.bottom())];
                self.painter
                    .extend(Shape::dashed_line(&ends, line, 4.0, 3.0));
            } else {
                self.painter.vline(x, graph.y_range(), line);
            }
        }
        let lines = drawn.traces.iter().filter(|trace| trace.look != Look::Band);
        for trace in lines.filter(|_| chosen) {
            let x = self.x_in(trace.area, sample.elapsed);
            if let Some(value) = (trace.metric)(sample)
                && trace.area.x_range().contains(x)
            {
                let at = pos2(x, trace.y(value));
                let line = Stroke::new(2.0, trace.color);
                self.painter.circle(at, 3.5, self.palette.card, line);
            }
        }
    }
}

impl Look {
    fn shapes(self, line: Vec<Pos2>, stroke: Stroke) -> Vec<Shape> {
        match self {
            Self::Solid => vec![Shape::line(line, stroke)],
            Self::Dashed => Shape::dashed_line(&line, stroke, 5.0, 3.0),
            Self::Dotted => Shape::dashed_line(&line, stroke, 1.5, 4.5),
            Self::LongDashed => Shape::dashed_line(&line, stroke, 9.0, 4.0),
            Self::DashDotted => {
                Shape::dashed_line_with_offset(&line, stroke, &[10.0, 2.0], &[4.0, 4.0], 0.0)
            }
            Self::DashDotDotted => {
                let (dashes, gaps) = ([10.0, 2.0, 2.0], [4.0; 3]);
                Shape::dashed_line_with_offset(&line, stroke, &dashes, &gaps, 0.0)
            }
            Self::TwoDotted => {
                Shape::dashed_line_with_offset(&line, stroke, &[2.5; 2], &[2.5, 6.5], 0.0)
            }
            Self::Band => Vec::new(),
        }
    }
}

/// Disks can have the same color, and with patterns all resources do.
fn look_of(resource: Resource, lines: Lines) -> Look {
    match (resource, lines.patterns) {
        (Resource::Disk(0), true) => Look::LongDashed,
        (Resource::Disk(1), true) => Look::Dotted,
        (Resource::Disk(2), true) => Look::Dashed,
        (Resource::Disk(3), _) => Look::DashDotDotted,
        (Resource::Network, true) => Look::DashDotted,
        (Resource::Gpu, true) => Look::TwoDotted,
        (Resource::Disk(1), _) => Look::Dashed,
        (Resource::Disk(2), _) => Look::Dotted,
        _ => Look::Solid,
    }
}

fn width_of(resource: Resource, lines: Lines) -> f32 {
    match resource {
        _ if lines.form == Form::Columns => 2.5,
        Resource::Cpu if lines.patterns => 2.5,
        Resource::Gpu | Resource::Disk(1..) if lines.patterns => 2.0,
        _ => LINE,
    }
}

impl Trace<'_> {
    fn y(&self, value: f64) -> f32 {
        let level = (value / self.top).clamp(0.0, 1.0) as f32;
        self.area.bottom() - self.area.height() * level
    }
}

/// Gives the best programs a place each. Those that had one before keep it.
fn keep(slots: &mut [Option<Arc<str>>], best: &[&Arc<str>]) {
    for slot in slots.iter_mut() {
        if !slot.as_ref().is_some_and(|name| best.contains(&name)) {
            *slot = None;
        }
    }
    for name in best {
        if !slots.iter().flatten().any(|slot| slot == *name)
            && let Some(free) = slots.iter_mut().find(|slot| slot.is_none())
        {
            *free = Some((*name).clone());
        }
    }
}

/// One line of a hint, with the color of what it is about.
fn reading(ui: &mut Ui, color: Color32, name: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().interact_size.y = 14.0;
        let (key, _) = ui.allocate_exact_size(vec2(10.0, 3.0), Sense::hover());
        ui.painter().rect_filled(key, 1, color);
        ui.label(format!("{name}  {value}"));
    });
}

/// Moves sorted places apart until each has `gap` to the next one, and all of them into a range that is large enough.
fn apart(places: &mut [f32], gap: f32, [first, last]: [f32; 2]) {
    let mut least = first;
    for place in places.iter_mut() {
        *place = place.max(least);
        least = *place + gap;
    }
    let mut most = last;
    for place in places.iter_mut().rev() {
        *place = place.min(most);
        most = *place - gap;
    }
}

/// One cell for each logical processor, in rows.
fn cells(area: Rect, count: usize) -> Vec<Rect> {
    let columns = match count {
        0..=1 => 1,
        2..=4 => 2,
        5..=16 => 4,
        17..=36 => 6,
        _ => 8,
    };
    let rows = count.div_ceil(columns).max(1) as f32;
    let height = (area.height() - 3.0 * (rows - 1.0)) / rows;
    let gap = if height < 36.0 { 0.0 } else { 3.0 };
    let size = vec2(
        (area.width() - gap * (columns as f32 - 1.0)) / columns as f32,
        (area.height() - gap * (rows - 1.0)) / rows,
    );
    (0..count)
        .map(|index| {
            let place = vec2((index % columns) as f32, (index / columns) as f32);
            Rect::from_min_size(area.min + place * (size + Vec2::splat(gap)), size)
        })
        .collect()
}

/// A scale in tens of degrees that leaves a little room around the temperatures, as in WinMon.
fn degrees(celsius: impl Iterator<Item = f64>) -> Option<[f64; 2]> {
    let range = celsius.fold(None, |range: Option<[f64; 2]>, value| {
        let [least, most] = range.unwrap_or([value; 2]);
        Some([least.min(value), most.max(value)])
    });
    range.map(|[least, most]| {
        let least = ((least - 3.0) / 10.0).floor() * 10.0;
        [least.max(0.0), ((most + 3.0) / 10.0).ceil() * 10.0]
    })
}

/// The temperatures to write beside a scale, so that they do not touch.
fn ticks([least, most]: [f64; 2], step: f64, height: f64) -> Vec<f64> {
    let span = most - least;
    if height < DEGREES_APART {
        return vec![most];
    }
    let apart = DEGREES_APART * span / height;
    let usual = match span {
        ..=60.0 => step,
        ..=120.0 => 20.0,
        _ => 50.0,
    };
    let step = usual.max((apart / step).ceil() * step);
    let between = (1..).map(|index| least + step * f64::from(index));
    let between = between.take_while(|celsius| *celsius <= most - apart);
    [least, most].into_iter().chain(between).collect()
}

/// Divides the overlay: the plot of the percentages, if there are any, and below it a strip for each rate, with room for its
/// name above it.
fn strips(area: Rect, rates: usize, percents: bool) -> (Option<Rect>, impl Iterator<Item = Rect>) {
    let count = rates as f32;
    let step = if percents {
        // The percentages keep at least 40% of the height.
        let most = area.height() * 0.6 / count.max(1.0);
        (area.height() * 0.2 + STRIP_NAME).min(80.0).min(most)
    } else {
        area.height() / count.max(1.0)
    };
    let top = area.bottom() - step * count;
    let upper = Rect::from_x_y_ranges(area.x_range(), area.top()..=top);
    let strips = (0..rates).map(move |at| {
        let top = top + step * at as f32;
        // With very little room, the name is over the line instead of the line having none.
        let name = STRIP_NAME.min(step / 2.0);
        Rect::from_x_y_ranges(area.x_range(), top + name..=top + step)
    });
    (percents.then_some(upper), strips)
}

/// The top of an axis for stacked programs. Close steps keep the chart filled, and each has four short labels.
pub fn scale(peak: f64) -> f64 {
    if peak <= 0.0 || !peak.is_finite() {
        return 1.0;
    }
    let magnitude = 10_f64.powf(peak.log10().floor());
    [1.0, 1.2, 1.6, 2.0, 2.4, 3.2, 4.0, 6.0, 8.0, 10.0]
        .into_iter()
        .map(|step| step * magnitude)
        .find(|scale| *scale >= peak)
        .unwrap_or(peak)
}

/// Names the processes of a sample that have no color of their own, with their number.
fn others(sample: Option<&SystemSample>, slots: &[Option<Arc<str>>]) -> String {
    let apps = sample.into_iter().flat_map(|sample| {
        let named = sample.apps.top.iter();
        let named = named.filter(|app| !slots.iter().flatten().any(|slot| *slot == app.name));
        named.chain(&sample.apps.rest)
    });
    match apps.map(|app| app.processes).sum::<u32>() {
        0 => tr("Other processes").into(),
        count => tf!(
            "Other processes ({count})",
            count = format::count(count.into())
        ),
    }
}

/// Long names such as "Microsoft Defender Antimalware Service" would crowd out the others.
fn shortened(name: &str) -> String {
    if name.chars().count() <= 28 {
        return name.into();
    }
    let start: String = name.chars().take(27).collect();
    format!("{}…", start.trim_end())
}

/// The highest and the lowest reading of each `width` seconds, both at the middle of their times. `None` if the
/// readings are far enough apart to show each of them. The bins follow absolute time, so that the line does not change
/// as the chart scrolls.
#[allow(clippy::type_complexity)]
fn bins(run: &[[f64; 2]], width: f64) -> Option<(Vec<[f64; 2]>, Vec<[f64; 2]>)> {
    let time = run.last()?[0] - run[0][0];
    // The same limit as in WinMon: five readings for every four pixels, of which a bin has two.
    if time <= width || run.len() as f64 <= 2.5 * time / width {
        return None;
    }
    let bin = |point: &[f64; 2]| (point[0] / width).floor();
    let bins = run.chunk_by(|a, b| bin(a) == bin(b));
    Some(
        bins.map(|bin| {
            let at = bin.iter().map(|point| point[0]).sum::<f64>() / bin.len() as f64;
            let values = bin.iter().map(|point| point[1]);
            let high = values.clone().fold(f64::NEG_INFINITY, f64::max);
            ([at, high], [at, values.fold(f64::INFINITY, f64::min)])
        })
        .unzip(),
    )
}

/// The widths and colors of what to draw below a line so that it glows, the widest first.
pub fn glow(width: f32, color: Color32) -> [(f32, Color32); 2] {
    [(5.0, 0.09), (2.6, 0.2)].map(|(wider, part)| (width * wider, color.gamma_multiply(part)))
}

/// Orbital's live edge, also used as the selection mark on its controls.
pub fn live_edge(painter: &Painter, area: Rect, color: Color32) {
    let x = area.right() - 0.75;
    for (width, color) in glow(1.25, color) {
        painter.vline(x, area.y_range(), Stroke::new(width, color));
    }
    painter.vline(x, area.y_range(), Stroke::new(1.25, color));
    let tip = pos2(x, area.top() + 6.0);
    let marker = vec![tip, tip + vec2(-5.0, -5.0), tip + vec2(0.0, -5.0)];
    painter.add(Shape::convex_polygon(marker, color, Stroke::NONE));
}

/// A line that keeps each value until the next one.
pub fn steps(line: &[Pos2]) -> Vec<Pos2> {
    let first = line.first().copied();
    let rest = line
        .windows(2)
        .flat_map(|pair| [pos2(pair[1].x, pair[0].y), pair[1]]);
    first.into_iter().chain(rest).collect()
}

/// The area between a line and the bottom of its plot.
pub fn below(line: &[Pos2], bottom: f32, color: Color32) -> Mesh {
    between(line, std::iter::repeat(bottom), color)
}

/// The area between a line and what is below each of its points.
fn between(line: &[Pos2], lower: impl IntoIterator<Item = f32>, color: Color32) -> Mesh {
    shaded(line, lower, [color; 2])
}

/// The same with one color at the line and another one below.
fn shaded(line: &[Pos2], lower: impl IntoIterator<Item = f32>, [upper, end]: [Color32; 2]) -> Mesh {
    let mut mesh = Mesh::default();
    for ((index, point), bottom) in (0_u32..).zip(line).zip(lower) {
        mesh.colored_vertex(*point, upper);
        mesh.colored_vertex(pos2(point.x, bottom), end);
        if index > 0 {
            let corner = index * 2;
            mesh.add_triangle(corner - 2, corner - 1, corner);
            mesh.add_triangle(corner - 1, corner, corner + 1);
        }
    }
    mesh
}

/// The readings of a chosen moment as text, with its programs, and with their connections as long as those are kept.
fn as_text(
    chart: &Chart<'_>,
    resources: &[Resource],
    sample: &SystemSample,
    moment: Option<&Moment>,
    traffic: &Traffic,
    when: &str,
) -> String {
    let mut text = format!("ResourceMon, {when}\n");
    for resource in resources {
        let name = chart.devices.name(*resource);
        let value = chart.devices.text(*resource, sample);
        let detail = chart.devices.detail(*resource, sample);
        text += &format!("{name}: {value} ({detail})\n");
    }
    let programs = recorded_text(sample, chart.sort);
    if !programs.is_empty() {
        text += &format!("\n{programs}");
    }
    let found = moment.and_then(|moment| Some((moment, moment.connections.as_ref()?)));
    if let Some((moment, connections)) = found {
        // The lists are kept less often than the readings.
        let time = moment.time.map(format::time).unwrap_or_default();
        let time = tf!("Recorded at {when}", when = time);
        // Only the background service counts it.
        let counted = traffic.known();
        let rates = match counted {
            true => format!("\t{}\t{}", tr("Receive/s"), tr("Send/s")),
            false => String::new(),
        };
        text += &format!(
            "\n{} · {time}\n{}\tTCP\tUDP{rates}\n",
            tr("Connections"),
            tr("Program")
        );
        for program in by_program(&connections.list, &moment.processes()) {
            let known = program.name.as_deref();
            let name = known.unwrap_or(tr("Closed, or owner not known"));
            let [tcp, udp] = [Protocol::Tcp, Protocol::Udp].map(|one| program.count(one));
            text += &format!("{name}\t{tcp}\t{udp}");
            if counted {
                let rates = known.map(|name| traffic.of(name, None, moment.elapsed, None));
                let [received, sent, ..] = rates.unwrap_or_default().map(format::rate);
                text += &format!("\t{received}\t{sent}");
            }
            text.push('\n');
        }
    }
    text
}

/// The readings of a chosen moment, beside its line. Returns whether to go back to the present.
pub fn card(
    ui: &Ui,
    rect: Rect,
    chart: &Chart<'_>,
    sample: &SystemSample,
    moment: Option<&Moment>,
    traffic: &Traffic,
    until: f64,
) -> bool {
    let palette = chart.palette;
    let part = (sample.elapsed - (until - chart.seconds)) / chart.seconds;
    let x = rect.left() + rect.width() * part as f32;
    let (pivot, x) = if part > 0.5 {
        (Align2::RIGHT_TOP, x - 14.0)
    } else {
        (Align2::LEFT_TOP, x + 14.0)
    };
    let when = chart
        .clock(sample.elapsed)
        .unwrap_or_else(|| format::ago(sample.elapsed - until));
    let resources: Vec<Resource> = chart.devices.shown().collect();
    let area = egui::Area::new(egui::Id::unique("review"))
        .pivot(pivot)
        .fixed_pos(pos2(x, rect.top() + 24.0))
        .constrain_to(rect.shrink(4.0));
    area.show(ui.ctx(), |ui| {
        egui::Frame::popup(ui.style())
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                let title = tf!("Reviewing · {when}", when);
                ui.label(RichText::new(title).font(theme::semibold(13.0)));
                egui::Grid::new("review")
                    .spacing([18.0, 4.0])
                    .show(ui, |ui| {
                        for (index, resource) in resources.iter().enumerate() {
                            ui.vertical(|ui| {
                                let name = chart.devices.name(*resource);
                                ui.label(RichText::new(name).size(10.0));
                                let color = palette.readout.of(*resource);
                                let value = chart.devices.text(*resource, sample);
                                let value = RichText::new(value).font(theme::semibold(15.0));
                                ui.label(value.color(color));
                                let detail = chart.devices.detail(*resource, sample);
                                ui.label(RichText::new(detail).size(10.0));
                            });
                            if index % 3 == 2 {
                                ui.end_row();
                            }
                        }
                    });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if drawn_button(ui, true, tr("Copy readings"), pictures::copy).clicked() {
                        let text = as_text(chart, &resources, sample, moment, traffic, &when);
                        ui.ctx().copy_text(text);
                    }
                    drawn_button(ui, true, tr("Resume live"), pictures::play).clicked()
                })
                .inner
            })
            .inner
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resources::DISKS;

    #[test]
    fn a_palette_of_one_hue_has_a_pattern_for_each_resource() {
        let finish = theme::finish(crate::settings::Theme::Phosphor, true);
        let lines = finish.design.lines;
        let colors = theme::chart_colors(finish, &Default::default());
        let palette = Palette::new(finish, colors, false);
        for (index, one) in Resource::ALL.into_iter().enumerate() {
            for other in Resource::ALL.into_iter().skip(index + 1) {
                let color = palette.chart.of(one) == palette.chart.of(other);
                assert!(!color, "{one:?} and {other:?}");
            }
        }
        let disks = (0..DISKS).map(Resource::Disk);
        let mut looks: Vec<Look> = Vec::new();
        for one in disks.chain([Resource::Network, Resource::Gpu]) {
            let look = look_of(one, lines);
            assert!(look != Look::Solid && !looks.contains(&look), "{one:?}");
            looks.push(look);
        }
    }

    #[test]
    fn names_at_the_ends_of_lines_do_not_touch() {
        let mut places = [10.0, 12.0, 60.0, 98.0, 99.0];
        apart(&mut places, 16.0, [8.0, 100.0]);
        assert_eq!(places, [10.0, 26.0, 60.0, 84.0, 100.0]);
    }

    #[test]
    fn steps_are_level_or_upright() {
        let line = [pos2(0.0, 5.0), pos2(8.0, 9.0), pos2(16.0, 2.0)];
        let steps = steps(&line);
        assert_eq!((steps[0], steps[4]), (line[0], line[2]));
        assert!(
            steps
                .windows(2)
                .all(|two| two[0].x == two[1].x || two[0].y == two[1].y)
        );
        assert!(super::steps(&[]).is_empty());
    }

    #[test]
    fn cells_stay_inside_and_apart() {
        for (width, height) in [(900.0, 260.0), (300.0, 60.0)] {
            let area = Rect::from_min_size(pos2(10.0, 20.0), vec2(width, height));
            for count in [1, 2, 8, 12, 32, 64, 128] {
                let cells = cells(area, count);
                assert_eq!(cells.len(), count);
                for (index, cell) in cells.iter().enumerate() {
                    assert!(area.expand(0.1).contains_rect(*cell), "{count}: {cell:?}");
                    let others = &cells[index + 1..];
                    assert!(
                        others
                            .iter()
                            .all(|other| !cell.shrink(0.1).intersects(*other))
                    );
                }
            }
        }
    }

    #[test]
    fn many_readings_become_one_line_along_the_highest() {
        let run: Vec<[f64; 2]> = (0..600)
            .map(|second| [f64::from(second), f64::from(second % 5)])
            .collect();
        let (highs, lows) = bins(&run, 10.0).unwrap();
        assert_eq!((highs.len(), lows.len()), (60, 60));
        assert_eq!((highs[0], lows[0]), ([4.5, 4.0], [4.5, 0.0]));
        assert!(highs.iter().all(|high| high[1] == 4.0), "no zigzag");
        assert_eq!(bins(&run, 2.0), None, "each has its place");
        assert_eq!(bins(&run[..1], 10.0), None);
        assert_eq!(bins(&run[100..], 10.0).unwrap().0, highs[10..]);
    }

    #[test]
    fn stacked_scales_cover_the_peak_closely() {
        assert_eq!(scale(0.0), 1.0);
        assert_eq!(scale(f64::NAN), 1.0);
        for peak in [0.03, 1.0, 1.1, 5.0, 9.9, 73.0, 1.5e9] {
            let scale = scale(peak);
            assert!(scale >= peak && scale <= peak * 1.51, "{peak}: {scale}");
        }
    }

    #[test]
    fn the_scale_of_a_temperature_leaves_room_and_its_numbers_do_not_touch() {
        let scale = |values: &[f64]| degrees(values.iter().copied());
        assert_eq!(scale(&[]), None);
        assert_eq!(scale(&[41.0]), Some([30.0, 50.0]));
        assert_eq!(scale(&[42.0, 68.0]), Some([30.0, 80.0]));
        assert_eq!(scale(&[1.0]), Some([0.0, 10.0]));
        assert_eq!(ticks([30.0, 50.0], 10.0, 200.0), [30.0, 50.0, 40.0]);
        assert_eq!(ticks([30.0, 50.0], 10.0, 10.0), [50.0]);
        for (range, step) in [
            ([30.0, 50.0], 5.0),
            ([0.0, 90.0], 10.0),
            ([0.0, 150.0], 5.0),
        ] {
            for height in 18..400 {
                let mut all = ticks(range, step, height.into());
                all.sort_by(f64::total_cmp);
                let points = f64::from(height) / (range[1] - range[0]);
                let close = all.windows(2).any(|two| (two[1] - two[0]) * points < 17.99);
                assert!(!close, "{range:?} at {height}: {all:?}");
            }
        }
    }

    #[test]
    fn a_focus_chart_tells_the_temperature_only_if_it_is_known() {
        let mut history = History::new(Duration::from_secs(60));
        let mut sample = SystemSample::default();
        sample.cpu.total = Some(5.0);
        history.push(sample.clone(), Duration::from_secs(1));
        let (devices, palette) = (Devices::default(), Palette::default());
        let shown = [Resource::Cpu, Resource::Memory];
        let mut chart = Chart {
            history: &history,
            devices: &devices,
            palette: &palette,
            kind: ChartKind::Focus,
            shown: &shown,
            focus: Resource::Cpu,
            sort: SortKey::Cpu,
            seconds: 60.0,
            marks: &[],
            titles: &Titles::new(),
        };
        let slots = Default::default();
        assert_eq!(chart.values(&sample, 0, &slots).len(), 2);
        sample.cpu.temperature = Some(61.0);
        let told = chart.values(&sample, 0, &slots);
        assert_eq!((&*told[1].1, &*told[1].2), ("Temperature", "61 °C"));
        chart.focus = Resource::Memory;
        assert_eq!(chart.values(&sample, 0, &slots).len(), 2);
    }

    #[test]
    fn the_other_processes_are_counted() {
        let process = |name: &str, cpu| resourcemon_core::ProcessSample {
            name: name.into(),
            usage: resourcemon_core::Usage {
                cpu: Some(cpu),
                ..Default::default()
            },
            ..Default::default()
        };
        let all = [
            ("a", 9.0),
            ("a", 1.0),
            ("b", 2.0),
            ("b", 2.0),
            ("idle", 0.0),
        ];
        let sample = SystemSample {
            apps: resourcemon_core::Apps::new(&all.map(|(name, cpu)| process(name, cpu))),
            ..Default::default()
        };
        let slots = [Some("a".into()), None];
        assert_eq!(others(Some(&sample), &slots), "Other processes (3)");
        assert_eq!(others(None, &slots), "Other processes");
    }

    #[test]
    fn copied_readings_have_the_programs_and_their_connections() {
        let process = |pid: u32, name: &str, cpu: f32| resourcemon_core::ProcessSample {
            key: resourcemon_core::ProcessKey { pid, started: 1 },
            name: name.into(),
            usage: resourcemon_core::Usage {
                cpu: Some(cpu),
                ..Default::default()
            },
            ..Default::default()
        };
        let processes = [process(1, "idle", 1.0), process(2, "busy", 9.0)];
        let sample = SystemSample {
            apps: resourcemon_core::Apps::new(&processes),
            ..Default::default()
        };
        let connection = |pid| resourcemon_core::Connection {
            protocol: Protocol::Tcp,
            local: "192.0.2.1:80".parse().unwrap(),
            remote: None,
            state: None,
            pid,
        };
        let mut moment = Moment::new(0.0, Some(SystemTime::now()), &processes);
        moment.connections = Some(resourcemon_core::Connections {
            list: vec![connection(Some(2)), connection(Some(2)), connection(None)],
            ..Default::default()
        });
        let chart = Chart {
            history: &History::new(Duration::ZERO),
            devices: &Devices::default(),
            palette: &Palette::default(),
            kind: ChartKind::Overlay,
            shown: &[],
            focus: Resource::Cpu,
            sort: SortKey::Cpu,
            seconds: 60.0,
            marks: &[],
            titles: &Titles::new(),
        };
        let mut traffic = Traffic::default();
        let text = |moment, traffic: &Traffic| {
            as_text(
                &chart,
                &[Resource::Cpu],
                &sample,
                moment,
                traffic,
                "12:00:00",
            )
        };
        let alone = text(None, &traffic);
        assert!(alone.starts_with("ResourceMon, 12:00:00\nCPU: "), "{alone}");
        assert!(
            alone.ends_with("\n\nProgram\tCPU\nbusy\t9.0%\nidle\t1.0%\n"),
            "{alone}"
        );
        let whole = text(Some(&moment), &traffic);
        let connections = "\nProgram\tTCP\tUDP\nbusy\t2\t0\nClosed, or owner not known\t1\t0\n";
        assert!(whole.ends_with(connections), "{whole}");

        let mut busy = process(2, "busy", 9.0);
        (busy.usage.received, busy.usage.sent) = (Some(2_000_000.0), Some(1_000.0));
        traffic.observe(0.0, Some(&[busy]), Duration::from_secs(1));
        let whole = text(Some(&moment), &traffic);
        let connections =
            "\nProgram\tTCP\tUDP\tReceive/s\tSend/s\nbusy\t2\t0\t2.0 MB/s\t1.0 KB/s\n";
        assert!(whole.contains(connections), "{whole}");
        assert!(whole.ends_with("not known\t1\t0\t–\t–\n"), "{whole}");
    }

    #[test]
    fn long_names_are_cut_between_characters() {
        assert_eq!(shortened("short"), "short");
        let long = shortened(&"é".repeat(60));
        assert_eq!(long.chars().count(), 28);
    }

    #[test]
    fn a_rate_has_a_strip_below_the_percentages() {
        for height in [40.0, 112.0, 600.0] {
            let area = Rect::from_min_size(pos2(40.0, 14.0), vec2(500.0, height));
            for rates in 0..=5 {
                let (percents, below) = strips(area, rates, true);
                let percents = percents.unwrap();
                assert!(percents.height() >= 0.39 * height, "{height} {rates}");
                let mut end = percents.bottom();
                for strip in below {
                    assert!(strip.is_positive() && strip.top() > end);
                    end = strip.bottom();
                }
                assert!((end - area.bottom()).abs() < 0.01, "{height} {rates}");
            }
            let (percents, mut below) = strips(area, 1, false);
            assert_eq!(percents, None, "no scale without percentages");
            assert!((below.next().unwrap().bottom() - area.bottom()).abs() < 0.01);
        }
    }

    #[test]
    fn a_click_near_a_mark_means_its_moment() {
        let mut history = History::new(Duration::from_secs(600));
        for second in 0..=300 {
            let sample = SystemSample {
                elapsed: second.into(),
                ..Default::default()
            };
            history.push(sample, Duration::from_secs(1));
        }
        let devices = Devices::default();
        let marks = [(150.0, "Something".to_owned())];
        let show = move |ui: &mut Ui, chosen: &mut Option<f64>| {
            let palette = theme::palette(ui);
            let chart = Chart {
                history: &history,
                devices: &devices,
                palette: &palette,
                kind: ChartKind::Overlay,
                shown: &[Resource::Cpu],
                focus: Resource::Cpu,
                sort: SortKey::Cpu,
                seconds: 300.0,
                marks: &marks,
                titles: &Titles::new(),
            };
            let at = chart.show(ui, vec2(656.0, 300.0), &mut Review::default());
            *chosen = at.or(*chosen);
        };
        let mut harness = egui_kittest::Harness::new_ui_state(show, None);
        harness.run();
        let rect = {
            use egui_kittest::kittest::Queryable;
            harness.get_by_label_contains("Chart of the last").rect()
        };
        // The chart begins beside its scale, and 10 points on the right are free.
        let scale = texts(&harness).find(|(text, _)| text == "100%");
        let left = scale.unwrap().1.right() + GAP;
        let width = rect.right() - 10.0 - left;
        let second = |at: f32| pos2(left + width * at / 300.0, rect.center().y);
        for (at, expected) in [(152.0, 150.0), (200.0, 200.0)] {
            harness.drag_at(second(at));
            harness.drop_at(second(at));
            harness.run();
            assert_eq!(*harness.state(), Some(expected));
        }
    }

    /// Every text drawn, and where it is.
    fn texts<T>(harness: &egui_kittest::Harness<'_, T>) -> impl Iterator<Item = (String, Rect)> {
        let shapes = harness.output().shapes.iter();
        shapes.filter_map(|shape| match &shape.shape {
            Shape::Text(text) => {
                let area = text.galley.rect.translate(text.pos.to_vec2());
                Some((text.galley.text().to_owned(), area))
            }
            _ => None,
        })
    }

    #[test]
    fn labels_of_the_focus_chart_have_the_colors_of_their_lines() {
        let mut history = History::new(Duration::from_secs(60));
        for second in 0..30 {
            let mut sample = SystemSample {
                elapsed: f64::from(second),
                ..Default::default()
            };
            sample.cpu.kernel = Some(5.0);
            sample.cpu.temperature = Some(60.0);
            sample.memory.committed = Some(1);
            sample.memory.commit_limit = Some(2);
            history.push(sample, Duration::from_secs(1));
        }
        let colors = |focus: Resource| {
            let mut harness = egui_kittest::Harness::new_ui(|ui: &mut Ui| {
                let chart = Chart {
                    history: &history,
                    devices: &Devices::default(),
                    palette: &theme::palette(ui),
                    kind: ChartKind::Focus,
                    shown: &[focus],
                    focus,
                    sort: SortKey::Cpu,
                    seconds: 30.0,
                    marks: &[],
                    titles: &Titles::new(),
                };
                chart.show(ui, vec2(600.0, 300.0), &mut Review::default());
            });
            harness.run();
            let palette = theme::palette_of(&harness.ctx, true);
            let shapes = harness.output().shapes.iter();
            let texts = shapes.filter_map(|shape| match &shape.shape {
                Shape::Text(text) => {
                    let color = text.galley.job.sections.first()?.format.color;
                    Some((text.galley.text().to_owned(), color))
                }
                _ => None,
            });
            (palette, texts.collect::<HashMap<_, _>>())
        };
        let (palette, cpu) = colors(Resource::Cpu);
        assert_eq!(cpu.get("CPU"), Some(&palette.readout.cpu));
        assert_eq!(cpu.get("Kernel"), Some(&palette.readout.cpu));
        assert_eq!(cpu.get("Temperature"), Some(&palette.temperature));
        let (palette, memory) = colors(Resource::Memory);
        assert_eq!(memory.get("In use"), Some(&palette.text));
    }

    #[test]
    fn labels_begin_at_the_left_edge() {
        let mut history = History::new(Duration::from_secs(60));
        for second in 0..30 {
            let sample = SystemSample {
                elapsed: f64::from(second),
                ..Default::default()
            };
            history.push(sample, Duration::from_secs(1));
        }
        for (kind, name, _) in ChartKind::ALL {
            let show = |ui: &mut Ui| {
                let chart = Chart {
                    history: &history,
                    devices: &Devices::default(),
                    palette: &theme::palette(ui),
                    kind,
                    shown: &[Resource::Cpu, Resource::Network],
                    focus: Resource::Network,
                    sort: SortKey::Io,
                    seconds: 30.0,
                    marks: &[],
                    titles: &Titles::new(),
                };
                ui.put(
                    Rect::from_min_size(Pos2::ZERO, vec2(600.0, 300.0)),
                    |ui: &mut Ui| {
                        chart.show(ui, vec2(600.0, 300.0), &mut Review::default());
                        ui.response()
                    },
                );
            };
            let mut harness = egui_kittest::Harness::new_ui(show);
            harness.run();
            let first = texts(&harness).map(|(_, area)| area.left());
            let first = first.fold(f32::INFINITY, f32::min);
            // Without readings, these two have only a time below them.
            let bare = [ChartKind::LogicalProcessors, ChartKind::Temperature].contains(&kind);
            let most = if bare { GAP } else { 4.0 };
            assert!((0.0..=most).contains(&first), "{name}: {first}");
        }
    }

    #[test]
    fn top_processes_ranks_by_the_network_too() {
        let mut history = History::new(Duration::from_secs(60));
        let process = |name: &str, cpu, received| resourcemon_core::ProcessSample {
            name: name.into(),
            usage: resourcemon_core::Usage {
                cpu: Some(cpu),
                received: Some(received),
                ..Default::default()
            },
            ..Default::default()
        };
        let processes = [process("busy", 50.0, 0.0), process("loader", 1.0, 4e6)];
        for second in 0..30 {
            let sample = SystemSample {
                elapsed: f64::from(second),
                apps: resourcemon_core::Apps::new(&processes),
                ..Default::default()
            };
            history.push(sample, Duration::from_secs(1));
        }
        let mut harness = egui_kittest::Harness::new_ui(|ui| {
            let chart = Chart {
                history: &history,
                devices: &Devices::default(),
                palette: &theme::palette(ui),
                kind: ChartKind::TopProcesses,
                shown: &[Resource::Cpu],
                focus: Resource::Cpu,
                sort: SortKey::Network,
                seconds: 30.0,
                marks: &[],
                titles: &Titles::new(),
            };
            chart.show(ui, vec2(600.0, 300.0), &mut Review::default());
        });
        harness.run();
        let has = |name: &str| texts(&harness).any(|(text, _)| text.contains(name));
        assert!(has("Network") && has("loader") && !has("CPU") && !has("busy"));
    }

    #[test]
    fn flow_leads_to_the_busiest_programs_at_every_height() {
        let process = |index: u16, received| resourcemon_core::ProcessSample {
            name: format!("program {index}").into(),
            usage: resourcemon_core::Usage {
                received,
                cpu: Some(f32::from(index) / 2.0),
                // History keeps the eight busiest for each reading, so these are the others.
                memory: Some(u64::from(13 - index)),
                ..Default::default()
            },
            ..Default::default()
        };
        let history = |received| {
            let processes = (1..=12).map(|index| process(index, received));
            let mut sample = SystemSample {
                apps: resourcemon_core::Apps::new(&processes.collect::<Vec<_>>()),
                ..Default::default()
            };
            sample.cpu.total = Some(40.0);
            let mut history = History::new(Duration::from_secs(60));
            history.push(sample, Duration::from_secs(1));
            history
        };
        let cases = [
            (500.0, 10, None),
            (500.0, 10, Some(1e6)),
            (150.0, 5, None),
            (120.0, 4, None),
            (90.0, 2, None),
            (45.0, 0, None),
            (20.0, 0, None),
        ];
        for (height, programs, received) in cases {
            let history = history(received);
            let show = |ui: &mut Ui| {
                let chart = Chart {
                    history: &history,
                    devices: &Devices::default(),
                    palette: &theme::palette(ui),
                    kind: ChartKind::Flow,
                    shown: &[Resource::Cpu, Resource::Memory, Resource::Network],
                    focus: Resource::Cpu,
                    sort: SortKey::Cpu,
                    seconds: 60.0,
                    marks: &[],
                    titles: &Titles::new(),
                };
                chart.show(ui, vec2(600.0, height), &mut Review::default());
            };
            let mut harness = egui_kittest::Harness::new_ui(show);
            harness.run();
            let all: Vec<_> = texts(&harness).collect();
            let named: Vec<_> = all
                .iter()
                .filter(|(text, _)| text.starts_with("program"))
                .collect();
            assert!(named.len() >= programs, "{height}: {all:?}");
            // Only if it is known what programs received.
            let network = all.iter().any(|(text, _)| text == "Network");
            assert_eq!(network, received.is_some(), "{all:?}");
            let level = all.iter().any(|(text, _)| text == "40.0%");
            assert!(level || height < 120.0, "{height}: {all:?}");
            if height > 300.0 {
                let names: Vec<&str> = named.iter().map(|(text, _)| &**text).collect();
                let best: Vec<_> = (3..=12).rev().map(|one| format!("program {one}")).collect();
                assert_eq!(names, best);
                // Of the 40%, 37.5 are theirs. Memory has no reading.
                for text in ["CPU 6%", "40.0%", format::MISSING] {
                    assert!(all.iter().any(|(one, _)| one == text), "{text}: {all:?}");
                }
            }
            for (index, (text, area)) in all.iter().enumerate() {
                for (other, place) in &all[index + 1..] {
                    let apart = !area.shrink(1.5).intersects(place.shrink(1.5));
                    assert!(apart, "{height}: {text} and {other}");
                }
            }
            if height > 300.0 {
                use egui_kittest::kittest::Queryable;
                harness.hover_at(named[0].1.center());
                harness.run();
                harness.get_by_label("CPU  6.0%");
                let level = all.iter().find(|(text, _)| text == "40.0%").unwrap();
                harness.hover_at(level.1.center());
                harness.run();
                harness.get_by_label("CPU  40.0%");
                harness.get_by_label("Everything else  2.5%");
            }
        }
    }
}
