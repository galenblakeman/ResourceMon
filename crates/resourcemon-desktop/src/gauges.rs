//! WinMon's gauge styles: the current value of one resource and its recent peak, from `MetricGauge.cs` and
//! `MetricReadout.cs`. Those of the themes with a design of their own are at the end of the list.

use std::f32::consts::{PI, TAU};

use eframe::egui::{
    Align, Align2, Color32, FontId, Label, Layout, Painter, Pos2, Rect, RichText, Sense, Shape,
    Stroke, TextFormat, TextStyle, Ui, UiBuilder, Vec2, emath::TSTransform, pos2, text::LayoutJob,
    vec2,
};
use resourcemon_core::{History, SystemSample};

use crate::{
    chart,
    finishes::Design,
    settings::Gauges,
    theme::{self, Palette},
    widgets::Unit,
};

/// Every style but the rings has this height, so that a change of style does not move the charts below.
const HEIGHT: f32 = 98.0;
const RINGS: f32 = 116.0;
/// The blocks in a column.
const BLOCKS: u8 = 14;
const SEGMENTS: u8 = 10;
/// Room above full scale for the peak mark of a history.
const HISTORY_TOP: f32 = 3.0;

pub struct Gauge<'a> {
    pub name: String,
    pub color: Color32,
    pub unit: Unit,
    pub metric: &'a dyn Fn(&SystemSample) -> Option<f64>,
    /// The current value.
    pub text: String,
    pub detail: String,
    /// What to write beside the peak mark, for the sample with the peak.
    pub peak_text: &'a dyn Fn(&SystemSample) -> String,
}

/// Draws one gauge in the width that is available. Its peak and history cover the last `seconds`.
/// Rates have no natural maximum, so their peak decides the scale.
pub fn show(ui: &mut Ui, history: &History, style: Gauges, seconds: f64, gauge: &Gauge<'_>) {
    let palette = theme::palette(ui);
    let metric = |sample: &SystemSample| (gauge.metric)(sample).filter(|value| value.is_finite());
    let value = history.latest().and_then(metric);
    let now = history.latest().map_or(0.0, |sample| sample.elapsed);
    let highest = history
        .between(now - seconds, now)
        .filter_map(|sample| Some((metric(sample)?, sample)))
        // The latest of equal ones.
        .max_by(|(a, _), (b, _)| a.total_cmp(b));
    let peak = highest.map(|(value, _)| value);
    let top = gauge.unit.axis_top(peak.unwrap_or(0.0));
    let level = |value: f64| (value / top).clamp(0.0, 1.0) as f32;
    // A rate has no level at which it is too much.
    let percent = value.filter(|_| gauge.unit != Unit::Rate);
    let color = palette.alert(percent).unwrap_or(gauge.color);
    let marks = Marks {
        painter: ui.painter().clone(),
        fill: color,
        seconds,
        track: palette.track,
        mark: palette.text,
        behind: palette.card,
        value: value.map(level),
        peak: peak.map(level),
    };

    let mut style = style.or(palette.design.gauges);
    let height = if style == Gauges::Rings {
        RINGS
    } else {
        HEIGHT
    };
    let (whole, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let tile = if style == Gauges::Trail {
        whole.shrink2(vec2(10.0, 8.0))
    } else {
        whole
    };
    let row = |top: f32, bottom: f32| {
        Rect::from_min_max(
            tile.left_top() + vec2(0.0, top),
            tile.right_top() + vec2(0.0, bottom),
        )
    };
    if matches!(style, Gauges::Orbit | Gauges::Geiger) && tile.width() < 130.0 {
        // There is no room beside the ring or the dial.
        style = Gauges::Bowl;
    }
    let left = Layout::left_to_right(Align::Center);
    let centered = Layout::centered_and_justified(eframe::egui::Direction::LeftToRight);
    let name = RichText::new(&gauge.name).color(gauge.color);
    let detail = |size: f32| RichText::new(&gauge.detail).size(size);
    let number = |ui: &Ui, width: f32, size: [f32; 2], color: Color32| {
        fitted(ui, &gauge.text, gauge.unit, width, size, color)
    };
    // The name, value and detail in rows, as the styles without an arc or a history have them.
    let labels = |ui: &mut Ui, indent: f32, color: Color32| {
        let row = |top, bottom| row(top, bottom).with_min_x(tile.left() + indent);
        let text = number(ui, tile.width() - indent, [27.0, 16.0], color);
        put(ui, row(21.0, 55.0), left, text);
        put(ui, row(56.0, 74.0), left, detail(13.0));
    };
    let header = |ui: &mut Ui, indent: f32| {
        let row = row(0.0, 18.0).with_min_x(tile.left() + indent);
        put(ui, row, left, name.clone())
    };
    let peak_beside = |ui: &mut Ui, title: Rect| {
        if let Some((_, sample)) = highest.filter(|_| tile.width() >= 130.0) {
            let text = (gauge.peak_text)(sample);
            let font = TextStyle::Small.resolve(ui.style());
            let wide = ui
                .painter()
                .layout_no_wrap(text.clone(), font, palette.weak);
            // Names are longer in some languages.
            if title.right() + wide.size().x + 20.0 > tile.right() {
                return;
            }
            let text = RichText::new(text).small().weak();
            let right = Layout::right_to_left(Align::Center);
            let place = put(ui, row(0.0, 18.0), right, text);
            peak_icon(
                ui.painter(),
                place.left_center() - vec2(9.0, 0.0),
                palette.weak,
            );
        }
    };

    let header_with_peak = |ui: &mut Ui| {
        let title = header(ui, 0.0);
        peak_beside(ui, title);
    };

    match style {
        Gauges::None => {
            header(ui, 0.0);
            labels(ui, 0.0, color);
        }
        Gauges::Theme | Gauges::Bowl | Gauges::SegmentedArc => {
            header_with_peak(ui);
            let arc = Arc::new(row(24.0, 82.0), 8.0, 1.2);
            marks.arc(&arc, style == Gauges::SegmentedArc);
            let width = 2.0 * arc.radius.x - 2.0 * arc.thickness;
            let place = Rect::from_center_size(arc.center - vec2(0.0, 14.0), vec2(width, 28.0));
            let text = number(ui, width, [22.0, 13.0], color);
            put(ui, place, centered, text);
            put(ui, row(82.0, 98.0), centered, detail(12.0));
        }
        Gauges::Needle => {
            header_with_peak(ui);
            // The hub hangs below the center.
            let arc = Arc::new(row(24.0, 68.0), 6.0, 1.0);
            marks.arc(&arc, false);
            if let Some(value) = marks.value {
                let ends = [arc.center, arc.at(value, -arc.thickness / 2.0 - 1.0)];
                marks.painter.line_segment(ends, Stroke::new(3.0, color));
                marks.painter.circle_filled(arc.center, 4.0, color);
            }
            let text = number(ui, tile.width(), [22.0, 13.0], color);
            put(ui, row(72.0, 98.0), centered, text);
            // There is no room for the detail.
            response.on_hover_text(&gauge.detail);
        }
        Gauges::LeftBar => {
            header(ui, 28.0);
            labels(ui, 28.0, color);
            let rail = Rect::from_min_size(tile.min + vec2(0.0, 6.0), vec2(22.0, 76.0));
            marks.rail(rail, palette.header);
        }
        Gauges::BottomBar | Gauges::SegmentedBar => {
            header(ui, 0.0);
            labels(ui, 0.0, color);
            marks.bar(row(85.0, 93.0), style == Gauges::SegmentedBar);
        }
        Gauges::HistoryLine | Gauges::HistoryBars => {
            header_with_peak(ui);
            let text = number(ui, tile.width(), [22.0, 13.0], color);
            let place = put(ui, row(19.0, 44.0), left, text);
            let font = FontId::proportional(11.0);
            let short = ui.painter().layout_no_wrap(
                gauge.detail.clone(),
                font.clone(),
                Color32::PLACEHOLDER,
            );
            // The value and its detail share a row where both fit.
            if place.right() + 8.0 + short.size().x <= tile.right() {
                let right = Layout::right_to_left(Align::Center);
                put(ui, row(22.0, 44.0), right, detail(11.0));
            }
            let area = row(48.0, 98.0);
            marks.scale(area);
            if style == Gauges::HistoryBars {
                marks.history_bars(area, history, &metric, top);
            } else {
                let middle = area.center().y + HISTORY_TOP / 2.0;
                marks.dashes([pos2(area.left(), middle), pos2(area.right(), middle)]);
                marks.history_line(area, history, &metric, top, 1.0);
            }
        }
        Gauges::HistoryBackdrop => {
            // Up to the dividers beside the tile. The text is drawn over it.
            let area = tile.expand2(vec2(11.0, 0.0)).intersect(ui.clip_rect());
            marks.history_line(area, history, &metric, top, 0.5);
            header_with_peak(ui);
            labels(ui, 0.0, palette.text);
        }
        Gauges::Orbit => {
            header_with_peak(ui);
            marks.orbit(tile.min + vec2(32.0, 52.0));
            let beside = row(30.0, 70.0).with_min_x(tile.left() + 74.0);
            let text = number(ui, beside.width(), [28.0, 15.0], palette.text);
            put(ui, beside, left, text);
            put(ui, row(82.0, 98.0), left, detail(12.0));
        }
        Gauges::Geiger => {
            header_with_peak(ui);
            marks.geiger(tile.min + vec2(31.0, 64.0));
            let beside = row(34.0, 72.0).with_min_x(tile.left() + 66.0);
            let text = number(ui, beside.width(), [28.0, 15.0], palette.text);
            put(ui, beside, Layout::right_to_left(Align::Center), text);
            put(ui, row(80.0, 98.0), left, detail(12.0));
        }
        Gauges::Rings => {
            header_with_peak(ui);
            let radius = (tile.width() / 2.0).min(42.0);
            let center = pos2(tile.center().x, tile.top() + 64.0);
            let (recent, _) = bars(history, seconds, &metric, 44);
            let recent = recent.into_iter().map(|value| value.map(level));
            marks.rings(center, radius, recent);
            // A rate has its unit below it, as both do not fit beside each other.
            let (text, below) = match gauge.unit {
                Unit::Rate => gauge.text.split_once(' ').unwrap_or((&gauge.text, "")),
                _ => (gauge.text.as_str(), ""),
            };
            let width = 2.0 * (radius - 15.0);
            let text = fitted(ui, text, Unit::Percent, width, [20.0, 12.0], palette.text);
            let up = if below.is_empty() { 0.0 } else { 5.0 };
            let place = |down: f32, height: f32| {
                Rect::from_center_size(center + vec2(0.0, down), vec2(width, height))
            };
            put(ui, place(-up, 26.0), centered, text);
            put(
                ui,
                place(13.0, 14.0),
                centered,
                RichText::new(below).size(10.0).weak(),
            );
            put(ui, row(100.0, 116.0), centered, detail(12.0));
        }
        Gauges::Trail => {
            marks.trail(whole.shrink(1.5));
            header_with_peak(ui);
            labels(ui, 0.0, palette.text);
        }
        Gauges::Blocks => {
            let title = header(ui, 30.0);
            peak_beside(ui, title);
            labels(ui, 30.0, color);
            marks.blocks(Rect::from_min_size(tile.min, vec2(22.0, HEIGHT)));
        }
    }
}

/// A small gauge with a mark across its arc, as in WinMon.
fn peak_icon(painter: &Painter, center: Pos2, color: Color32) {
    let arc = Arc {
        center: center + vec2(0.0, 3.0),
        radius: Vec2::splat(5.0),
        thickness: 1.3,
    };
    painter.add(arc.line(0.0, 1.0, color));
    let ends = [arc.at(2.0 / 3.0, -3.0), arc.at(2.0 / 3.0, 1.3)];
    painter.line_segment(ends, Stroke::new(arc.thickness, color));
}

/// Places text without changing the layout around it. Returns where it is.
fn put(
    ui: &mut Ui,
    place: Rect,
    layout: Layout,
    text: impl Into<eframe::egui::WidgetText>,
) -> Rect {
    let builder = UiBuilder::new().max_rect(place).layout(layout);
    let label = Label::new(text).truncate();
    ui.scope_builder(builder, |ui| ui.add(label).rect).inner
}

/// A value with a smaller unit. Both shrink where the widest value would not fit, so that the size does not change
/// from one reading to the next.
fn fitted(
    ui: &Ui,
    text: &str,
    unit: Unit,
    width: f32,
    size: [f32; 2],
    color: Color32,
) -> LayoutJob {
    let job = |text: &str, size: [f32; 2]| {
        let mut job = LayoutJob::default();
        let fonts = size.map(theme::numbers);
        let [large, small] = ui.fonts_mut(|all| [0, 1].map(|index| all.row_height(&fonts[index])));
        // Text is aligned by its lower edge, so the unit is raised by as much as the number reaches lower.
        let heights = [large, small + (large - small) * 0.17];
        let (number, unit) = text.split_at(text.find(' ').unwrap_or(text.len()));
        for ((text, font), height) in [number, unit].into_iter().zip(fonts).zip(heights) {
            let format = TextFormat {
                valign: Align::BOTTOM,
                line_height: Some(height),
                ..TextFormat::simple(font, color)
            };
            job.append(text, 0.0, format);
        }
        job
    };
    let widest = ui.painter().layout_job(job(widest(unit), size)).size().x;
    let scale = (width / widest).min(1.0);
    // Smaller than this is hard to read; the end is cut instead.
    job(
        text,
        [(size[0] * scale).max(15.0), (size[1] * scale).max(9.0)],
    )
}

/// The text of a value with the most room that one can need.
pub fn widest(unit: Unit) -> &'static str {
    match unit {
        Unit::Percent | Unit::Share => "100.0%",
        Unit::Rate => "↓888.8 MB/s",
    }
}

/// A point on a circle, `turn` of the way around from the top, clockwise.
fn around(center: Pos2, radius: f32, turn: f32) -> Pos2 {
    center + radius * Vec2::angled(TAU * turn - PI / 2.0)
}

/// A part of a circle.
fn round(center: Pos2, radius: f32, [from, to]: [f32; 2], stroke: Stroke) -> Shape {
    let steps = (72.0 * (to - from)).ceil().clamp(2.0, 72.0) as u8;
    let points = (0..=steps).map(|step| {
        let part = f32::from(step) / f32::from(steps);
        around(center, radius, from + (to - from) * part)
    });
    Shape::line(points.collect(), stroke)
}

/// The way around a rectangle from its lower left corner, along the bottom first, up to a part of its length.
fn along(area: Rect, part: f32) -> Vec<Pos2> {
    let corners = [
        area.left_bottom(),
        area.right_bottom(),
        area.right_top(),
        area.left_top(),
        area.left_bottom(),
    ];
    let mut left = 2.0 * (area.width() + area.height()) * part;
    let mut path = vec![corners[0]];
    for side in corners.windows(2) {
        let length = (side[1] - side[0]).length().max(1.0);
        path.push(side[0].lerp(side[1], (left / length).min(1.0)));
        left -= length;
        if left <= 0.0 {
            break;
        }
    }
    path
}

/// The upper half of an ellipse, from left to right.
struct Arc {
    center: Pos2,
    radius: Vec2,
    thickness: f32,
}

impl Arc {
    /// The largest that fits, at most `widening` times as wide as it is high.
    fn new(area: Rect, thickness: f32, widening: f32) -> Self {
        let across = (area.width() / 2.0 - thickness / 2.0 - 1.0).max(1.0);
        let height = (area.height() - thickness / 2.0 - 1.0).min(across);
        Self {
            center: area.center_bottom(),
            radius: vec2((height * widening).min(across), height),
            thickness,
        }
    }

    fn at(&self, fraction: f32, outward: f32) -> Pos2 {
        let angle = PI * (1.0 - fraction);
        self.center + vec2(angle.cos(), -angle.sin()) * (self.radius + Vec2::splat(outward))
    }

    fn line(&self, from: f32, to: f32, color: Color32) -> Shape {
        const STEPS: u8 = 48;
        let steps = (f32::from(STEPS) * (to - from)).ceil().max(2.0) as u8;
        let points = (0..=steps)
            .map(|step| from + (to - from) * f32::from(step) / f32::from(steps))
            .map(|fraction| self.at(fraction, 0.0));
        Shape::line(points.collect(), Stroke::new(self.thickness, color))
    }
}

type Metric<'a> = &'a dyn Fn(&SystemSample) -> Option<f64>;

/// Draws the gauge of a theme in a small size, with only its number, for a picture of the theme.
pub fn small(
    painter: &Painter,
    cell: Rect,
    design: &Design,
    palette: &Palette,
    color: Color32,
    [value, peak]: [f32; 2],
) {
    // The drawings have fixed sizes, so they are made in one of theirs and then shrunk.
    const HIGH: f32 = 64.0;
    let scale = cell.height() / HIGH;
    let tile = Rect::from_min_size(cell.min, cell.size() / scale);
    let shrink = TSTransform::new(cell.min.to_vec2() * (1.0 - scale), scale);
    // That of the picture, before it is shrunk with the rest.
    let mut large = painter.clone();
    large.set_clip_rect(shrink.inverse() * painter.clip_rect());
    let marks = Marks {
        painter: large,
        fill: color,
        track: palette.track,
        mark: palette.text,
        behind: palette.card,
        value: Some(value),
        peak: Some(peak),
        seconds: 0.0,
    };
    let count = || {
        let layer = painter.layer_id();
        painter
            .ctx()
            .graphics_mut(|all| all.entry(layer).next_idx())
    };
    let first = count();
    let beside = (tile.right_center(), Align2::RIGHT_CENTER, palette.text);
    let (at, align, color) = match design.gauges {
        Gauges::Orbit => {
            marks.orbit(tile.left_center() + vec2(31.0, 0.0));
            beside
        }
        Gauges::Geiger => {
            marks.geiger(tile.left_center() + vec2(31.0, 14.0));
            beside
        }
        Gauges::Rings => {
            let recent = (0..44_u8).map(|index| Some(0.4 + 0.3 * f32::from(index).sin()));
            marks.rings(tile.center(), 32.0, recent.collect::<Vec<_>>().into_iter());
            (tile.center(), Align2::CENTER_CENTER, palette.text)
        }
        Gauges::Trail => {
            marks.trail(tile.shrink(4.0));
            (tile.center(), Align2::CENTER_CENTER, palette.text)
        }
        Gauges::Blocks => {
            marks.blocks(tile.with_max_x(tile.left() + 22.0));
            (tile.right_center(), Align2::RIGHT_CENTER, color)
        }
        Gauges::SegmentedBar => {
            let bar = tile.with_min_y(tile.bottom() - 16.0);
            marks.bar(bar.with_max_y(bar.top() + 8.0), true);
            let at = tile.left_center() - vec2(0.0, 8.0);
            (at, Align2::LEFT_CENTER, color)
        }
        _ => {
            let arc = Arc::new(tile.shrink2(vec2(0.0, 6.0)), 8.0, 1.2);
            marks.arc(&arc, false);
            (arc.center, Align2::CENTER_BOTTOM, color)
        }
    };
    let last = count();
    painter.ctx().graphics_mut(|all| {
        let list = all.entry(painter.layer_id());
        list.transform_range(first, last, shrink);
    });
    let text = format!("{:.0}%", value * 100.0);
    let font = theme::lettering(design.display, 8.0);
    painter.text(shrink * at, align, text, font, color);
}

/// What is common to the drawings. Levels are parts of the full scale, or `None` without a reading.
struct Marks {
    painter: Painter,
    fill: Color32,
    track: Color32,
    mark: Color32,
    /// The background of a gauge in a panel.
    behind: Color32,
    value: Option<f32>,
    peak: Option<f32>,
    /// The time a history covers.
    seconds: f64,
}

impl Marks {
    fn arc(&self, arc: &Arc, segmented: bool) {
        if segmented {
            // Gaps of about two points between the smoothed ends.
            let gap = 1.4 / (PI * arc.radius.x);
            for (index, color) in self.segments() {
                let from = f32::from(index) / f32::from(SEGMENTS);
                let to = f32::from(index + 1) / f32::from(SEGMENTS);
                self.painter.add(arc.line(from + gap, to - gap, color));
            }
        } else {
            self.painter.add(arc.line(0.0, 1.0, self.track));
            if let Some(value) = self.value.filter(|value| *value > 0.0) {
                self.painter.add(arc.line(0.0, value, self.fill));
            }
        }
        if let Some(peak) = self.peak {
            let half = arc.thickness / 2.0;
            let ends = [arc.at(peak, -half - 2.0), arc.at(peak, half + 1.0)];
            self.painter.line_segment(ends, self.mark_line());
        }
    }

    /// The value as a body on its way around a circle, and the peak as an empty one.
    fn orbit(&self, center: Pos2) {
        const RADIUS: f32 = 24.0;
        let painter = &self.painter;
        painter.circle_stroke(center, RADIUS, Stroke::new(1.0, self.track));
        painter.circle_filled(center, 2.0, self.track);
        for tick in 0..20_u8 {
            let turn = f32::from(tick) / 20.0;
            let end = if tick % 5 == 0 { 31.0 } else { 29.5 };
            let ends = [28.0, end].map(|radius| around(center, radius, turn));
            painter.line_segment(ends, Stroke::new(1.0, self.track));
        }
        if let Some(peak) = self.peak {
            let line = Stroke::new(1.5, self.mark);
            painter.circle(around(center, RADIUS, peak), 3.0, self.behind, line);
        }
        if let Some(value) = self.value {
            painter.add(round(
                center,
                RADIUS,
                [0.0, value],
                Stroke::new(3.0, self.fill),
            ));
            painter.circle_filled(around(center, RADIUS, value), 4.5, self.fill);
        }
    }

    /// The value as a needle over a half circle of ticks, which are lit up to it.
    fn geiger(&self, center: Pos2) {
        let arc = Arc {
            center,
            radius: Vec2::splat(31.0),
            thickness: 2.0,
        };
        for tick in 0..=20_u8 {
            let level = f32::from(tick) / 20.0;
            let long = if tick % 5 == 0 { 9.0 } else { 5.0 };
            let lit = self.value.is_some_and(|value| level <= value);
            let color = if lit { self.fill } else { self.track };
            let ends = [arc.at(level, 0.0), arc.at(level, -long)];
            self.painter
                .line_segment(ends, Stroke::new(arc.thickness, color));
        }
        if let Some(peak) = self.peak {
            let ends = [arc.at(peak, -2.0), arc.at(peak, 5.0)];
            let line = Stroke::new(3.0, self.mark);
            self.painter.line_segment(ends, line);
        }
        if let Some(value) = self.value {
            let line = Stroke::new(2.0, self.mark);
            self.painter
                .line_segment([center, arc.at(value, -8.0)], line);
            self.painter.circle_filled(center, 3.5, self.mark);
        }
    }

    /// The value and the peak as arcs in each other, and the recent levels as rays around them.
    fn rings(&self, center: Pos2, radius: f32, recent: impl ExactSizeIterator<Item = Option<f32>>) {
        // Open at the bottom.
        let turn = |level: f32| -0.375 + 0.75 * level;
        let arc = |inwards: f32, to: f32, width: f32, color: Color32| {
            let part = [turn(0.0), turn(to)];
            round(center, radius - inwards, part, Stroke::new(width, color))
        };
        let last = (recent.len() - 1) as f32;
        for (index, level) in recent.enumerate() {
            let Some(level) = level else { continue };
            let at = turn(index as f32 / last);
            let ends = [5.5, 4.5 - 4.5 * level].map(|by| around(center, radius - by, at));
            let line = Stroke::new(1.5, self.fill.gamma_multiply(0.6));
            self.painter.line_segment(ends, line);
        }
        self.painter.add(arc(9.0, 1.0, 4.0, self.track));
        if let Some(value) = self.value.filter(|value| *value > 0.0) {
            for (width, color) in chart::glow(4.0, self.fill) {
                self.painter.add(arc(9.0, value, width, color));
            }
            self.painter.add(arc(9.0, value, 4.0, self.fill));
        }
        if let Some(peak) = self.peak {
            let faint = self.fill.gamma_multiply(0.5);
            self.painter.add(arc(13.0, peak, 1.0, faint));
            let ends = [14.0, 6.0].map(|by| around(center, radius - by, turn(peak)));
            self.painter.line_segment(ends, self.mark_line());
        }
    }

    /// The value as light that runs around the gauge from the lower left, along the bottom first.
    fn trail(&self, area: Rect) {
        let line = Stroke::new(1.0, self.track);
        let inside = eframe::egui::StrokeKind::Middle;
        self.painter.rect(area, 0, self.behind, line, inside);
        if let Some(value) = self.value.filter(|value| *value > 0.0) {
            let path = along(area, value);
            for (width, color) in chart::glow(2.0, self.fill) {
                self.painter
                    .add(Shape::line(path.clone(), Stroke::new(width, color)));
            }
            let head = path[path.len() - 1];
            self.painter
                .add(Shape::line(path, Stroke::new(2.0, self.fill)));
            let head = Rect::from_center_size(head, Vec2::splat(6.0));
            self.painter.rect_filled(head, 0, self.mark);
        }
        if let Some(peak) = self.peak {
            let path = along(area, peak);
            let [.., before, at] = path[..] else { return };
            let across = 4.0 * (at - before).normalized().rot90();
            self.painter
                .line_segment([at - across, at + across], self.mark_line());
        }
    }

    /// A column of blocks, of which the value lights some.
    fn blocks(&self, area: Rect) {
        let count = f32::from(BLOCKS);
        let pitch = (area.height() + 2.0) / count;
        let at = |level: f32| (level * count).ceil().clamp(0.0, count) as u8;
        let lit = self.value.map_or(0, at);
        let peak = self.peak.map(|peak| at(peak).max(1) - 1);
        for index in 0..BLOCKS {
            let bottom = area.bottom() - f32::from(index) * pitch;
            let block = Rect::from_x_y_ranges(area.x_range(), bottom - pitch + 2.0..=bottom);
            let color = if index < lit {
                self.fill
            } else if Some(index) == peak {
                self.mark
            } else {
                self.track
            };
            self.painter.rect_filled(block, 0, color);
        }
    }

    fn segments(&self) -> impl Iterator<Item = (u8, Color32)> {
        let lit = (self.value.unwrap_or(0.0) * f32::from(SEGMENTS)).round() as u8;
        let (fill, track) = (self.fill, self.track);
        (0..SEGMENTS).map(move |index| (index, if index < lit { fill } else { track }))
    }

    fn mark_line(&self) -> Stroke {
        Stroke::new(2.0, self.mark)
    }

    fn rail(&self, rail: Rect, empty: Color32) {
        let border = Stroke::new(1.0, self.track);
        self.painter
            .rect(rail, 0, empty, border, eframe::egui::StrokeKind::Inside);
        let inner = rail.shrink2(vec2(1.0, 2.0));
        let at = |level: f32| inner.bottom() - inner.height() * level;
        if let Some(value) = self.value {
            self.painter
                .rect_filled(inner.with_min_y(at(value)), 0, self.fill);
        }
        if let Some(peak) = self.peak {
            self.painter
                .hline(rail.x_range(), at(peak), self.mark_line());
        }
    }

    fn bar(&self, area: Rect, segmented: bool) {
        if segmented {
            const GAP: f32 = 2.0;
            let count = f32::from(SEGMENTS);
            let width = (area.width() - GAP * (count - 1.0)) / count;
            for (index, color) in self.segments() {
                let x = area.left() + f32::from(index) * (width + GAP);
                let segment = Rect::from_min_size(pos2(x, area.top() + 1.0), vec2(width, 6.0));
                self.painter.rect_filled(segment, 0, color);
            }
        } else {
            let bar = area.shrink2(vec2(0.0, 1.5));
            self.painter.rect_filled(bar, 2.5, self.track);
            if let Some(value) = self.value.filter(|value| *value > 0.0) {
                let width = (bar.width() * value).max(bar.height());
                self.painter
                    .rect_filled(bar.with_max_x(bar.left() + width), 2.5, self.fill);
            }
        }
        if let Some(peak) = self.peak {
            let x =
                (area.left() + area.width() * peak).clamp(area.left() + 1.0, area.right() - 1.0);
            self.painter.vline(x, area.y_range(), self.mark_line());
        }
    }

    fn dashes(&self, ends: [Pos2; 2]) {
        let line = Stroke::new(1.0, self.track);
        self.painter
            .extend(Shape::dashed_line(&ends, line, 2.0, 3.0));
    }

    /// A dashed line at full scale and a solid one at zero.
    fn scale(&self, area: Rect) {
        let top = area.top() + HISTORY_TOP + 0.5;
        self.dashes([pos2(area.left(), top), pos2(area.right(), top)]);
        let line = Stroke::new(1.0, self.track);
        self.painter
            .hline(area.x_range(), area.bottom() - 0.5, line);
    }

    fn history_line(
        &self,
        area: Rect,
        history: &History,
        metric: Metric<'_>,
        top: f64,
        opacity: f32,
    ) {
        let Some(now) = history.latest().map(|sample| sample.elapsed) else {
            return;
        };
        let span = self.seconds;
        let painter = self
            .painter
            .with_clip_rect(area.intersect(self.painter.clip_rect()));
        let bottom = area.bottom() - 1.0;
        // The dot at the end stays inside.
        let width = (area.width() - 3.0).max(1.0);
        let place = |[at, value]: [f64; 2]| {
            let level = (value / top).clamp(0.0, 1.0) as f32;
            pos2(
                area.left() + width * (1.0 - (now - at) / span) as f32,
                bottom - (bottom - area.top() - HISTORY_TOP) * level,
            )
        };
        let mut peak: Option<Pos2> = None;
        // Two points for every two pixels is as much as a line can show.
        for run in history.runs(now - span, now, span / f64::from(width) * 2.0, metric) {
            let line: Vec<Pos2> = run.into_iter().map(place).collect();
            for point in line.iter().filter(|point| point.x >= area.left()) {
                // The latest of equal peaks. A higher level has a smaller y.
                if peak.is_none_or(|peak| point.y <= peak.y) {
                    peak = Some(*point);
                }
            }
            painter.add(chart::below(&line, bottom, self.fill.gamma_multiply(0.24)));
            let color = self.fill.gamma_multiply(opacity);
            painter.add(Shape::line(line, Stroke::new(1.5, color)));
        }
        if let Some(peak) = peak {
            let top = (peak.y - 3.0).max(area.top());
            self.painter
                .vline(peak.x, top..=top + 7.0, self.mark_line());
        }
        if let Some(value) = history.latest().and_then(metric) {
            self.painter
                .circle_filled(place([now, value]), 2.5, self.fill);
        }
    }

    fn history_bars(&self, area: Rect, history: &History, metric: Metric<'_>, top: f64) {
        let intervals = if area.width() < 92.0 { 12 } else { 24 };
        let (bars, peak) = bars(history, self.seconds, metric, intervals);
        let bottom = area.bottom() - 1.0;
        let pitch = area.width() / bars.len() as f32;
        for (index, value) in bars.iter().enumerate() {
            let Some(value) = value else { continue };
            let left = (index as f32 * pitch).round();
            let width = (((index + 1) as f32 * pitch).round() - left - 2.0).max(1.0);
            let level = (value / top).clamp(0.0, 1.0) as f32;
            let height = ((bottom - area.top() - HISTORY_TOP) * level).max(2.0);
            let color = if index == intervals {
                self.fill
            } else {
                self.fill.gamma_multiply(0.5)
            };
            let corner = pos2(area.left() + left, bottom - height);
            self.painter
                .rect_filled(Rect::from_min_size(corner, vec2(width, height)), 0, color);
            if Some(index) == peak {
                let cap = Align2::LEFT_BOTTOM.anchor_size(corner, vec2(width, 2.0));
                self.painter.rect_filled(cap, 0, self.mark);
            }
        }
    }
}

/// The highest value in each interval, oldest first, and the latest of the highest bars.
///
/// Bars cover fixed intervals of time, so a sample stays in its bar as time passes. One extra bar holds the oldest
/// part of the history while the newest one fills.
fn bars(
    history: &History,
    seconds: f64,
    metric: Metric<'_>,
    intervals: usize,
) -> (Vec<Option<f64>>, Option<usize>) {
    let mut bars = vec![None; intervals + 1];
    let mut peak: Option<(usize, f64)> = None;
    let width = seconds / intervals as f64;
    let now = history.latest().map_or(0.0, |sample| sample.elapsed);
    let newest = (now / width).floor();
    for sample in history.between(now - seconds - width, now) {
        let age = (newest - (sample.elapsed / width).floor()) as usize;
        let (Some(value), Some(bar)) = (metric(sample), intervals.checked_sub(age)) else {
            continue;
        };
        bars[bar] = Some(value.max(bars[bar].unwrap_or(0.0)));
        if peak.is_none_or(|(_, highest)| value >= highest) {
            peak = Some((bar, value));
        }
    }
    (bars, peak.map(|(bar, _)| bar))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn bars_keep_the_highest_value_and_leave_gaps() {
        let mut history = History::new(Duration::from_secs(40));
        for (elapsed, cpu) in [
            (0.0, Some(10.0)),
            (5.0, Some(90.0)),
            (12.0, None),
            (21.0, Some(90.0)),
            (33.0, Some(20.0)),
        ] {
            let mut sample = SystemSample {
                elapsed,
                ..SystemSample::default()
            };
            sample.cpu.total = cpu;
            history.push(sample, Duration::from_secs(20));
        }
        let metric = |sample: &SystemSample| sample.cpu.total.map(f64::from);
        let (values, peak) = bars(&history, 40.0, &metric, 4);
        assert_eq!(values, [None, Some(90.0), None, Some(90.0), Some(20.0)]);
        assert_eq!(peak, Some(3));
        let empty = History::new(Duration::from_secs(40));
        assert_eq!(bars(&empty, 40.0, &metric, 4), (vec![None; 5], None));
    }

    #[test]
    fn light_runs_along_the_bottom_first_and_all_the_way_around() {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(100.0, 50.0));
        assert_eq!(along(area, 0.0), [pos2(0.0, 50.0); 2]);
        assert_eq!(along(area, 0.25), [pos2(0.0, 50.0), pos2(75.0, 50.0)]);
        assert_eq!(along(area, 0.5)[2], pos2(100.0, 0.0));
        assert_eq!(along(area, 1.0)[4], area.left_bottom());
    }

    #[test]
    fn arcs_fit_their_area_at_any_width() {
        for width in [1.0, 40.0, 83.0, 150.0, 900.0] {
            let area = Rect::from_min_size(Pos2::ZERO, vec2(width, 58.0));
            let arc = Arc::new(area, 8.0, 1.2);
            assert!(arc.radius.min_elem() >= 1.0);
            assert!(arc.radius.x <= (width / 2.0 - 5.0).max(1.0));
            assert!(arc.at(0.5, 5.0).y >= 0.0);
        }
    }
}
