//! WinMon's gauge styles: the current value of one resource and its recent peak, from `MetricGauge.cs` and
//! `MetricReadout.cs`. Those of the themes with a design of their own are at the end of the list.

use std::f32::consts::{PI, TAU};

use eframe::egui::{
    Align, Align2, Color32, FontId, Label, Layout, Mesh, Painter, Pos2, Rect, RichText, Sense,
    Shape, Stroke, TextFormat, TextStyle, TextWrapMode, Ui, UiBuilder, Vec2, WidgetText,
    ecolor::Hsva,
    emath::{Rot2, TSTransform},
    epaint::RectShape,
    lerp, pos2,
    text::LayoutJob,
    vec2,
};
use resourcemon_core::{History, SystemSample};
use resourcemon_monitor::{measures::Part, reading::Reading};

use crate::{
    chart,
    finishes::{Alert, Design, Reflection},
    format,
    lang::tr,
    pictures::{diamond, hexagon},
    resources::{Devices, Resource},
    settings::Gauges,
    theme::{self, Palette},
    widgets::Unit,
};

/// Every style but rings and the stacked instruments has this height, so that a change of style does not move the charts below.
const HEIGHT: f32 = 98.0;
/// Height of rings and stacked instruments.
pub const RINGS: f32 = 116.0;
/// The blocks in a column.
const BLOCKS: u8 = 14;
const SEGMENTS: u16 = 10;
const BRASS: Color32 = Color32::from_rgb(234, 200, 143);
/// How strong the color of a zone is that the value has not reached.
const QUIET: f32 = 0.45;
/// Room above full scale for the peak mark of a history.
const HISTORY_TOP: f32 = 3.0;
/// The cells of a honeycomb, in rows of four.
const CELLS: u8 = 16;
const BLADES: u8 = 9;
/// The radius of a turbine with its peak mark.
const TURBINE: f32 = 35.0;
/// The most cells of a core map. With more processors, each cell has the average of a few.
const CORES: usize = 256;
/// From this height on, a turbine is as large as its tile, with the value below it.
const LARGE: f32 = 172.0;
/// The narrow Quantum instruments put the reading above the beam when they have a tall panel.
const TALL_COLUMN: f32 = 300.0;
/// Narrower tiles have no room beside a drawing.
pub const NARROW: f32 = 130.0;
/// From this width on, a drawing that does not stretch has its history beside it, and a light trail is a straight line.
const WIDE: f32 = 305.0;
/// The part of a wide tile that such a drawing and its texts keep, and the space after it.
const DIAL: f32 = 215.0;
const DIAL_GAP: f32 = 12.0;
/// The least height of a history below a drawing, with the space between them.
const BELOW: f32 = 48.0;
/// The least width of a VU meter with numbers on its scale.
const VU_LABELS: f32 = 110.0;
/// Behind a number that is a warning, in light themes. There, a warning that can be read is as dark as any other text.
const AMBER: Color32 = Color32::from_rgb(255, 184, 28);

struct Gauge<'a> {
    name: String,
    color: Color32,
    unit: Unit,
    metric: &'a dyn Fn(&SystemSample) -> Option<f64>,
    /// The current value.
    text: String,
    detail: String,
    /// What to write beside the peak mark, for the sample with the peak.
    peak_text: &'a dyn Fn(&SystemSample) -> String,
    /// How close it is to too much, in percent, if there is a too much.
    strain: Option<f64>,
    /// How busy each processor is, for a gauge of all of them.
    cores: &'a [f32],
}

impl Gauge<'_> {
    fn value(&self, sample: &SystemSample) -> Option<f64> {
        (self.metric)(sample).filter(|value| value.is_finite())
    }
}

/// Whether a style has its text beside or in a drawing, so that it becomes a bowl in a tile narrower than [`NARROW`].
pub fn needs_room(style: Gauges) -> bool {
    matches!(
        style,
        Gauges::Orbit
            | Gauges::Geiger
            | Gauges::Cockpit
            | Gauges::Turbine
            | Gauges::Honeycomb
            | Gauges::CoreMap
            | Gauges::BlackHole
            | Gauges::Corona
            | Gauges::Ribbon
            | Gauges::Prism
    )
}

/// Whether a style uses the whole width of a wide tile by itself. The others get their history beside them.
fn stretches(style: Gauges) -> bool {
    matches!(
        style,
        Gauges::BottomBar
            | Gauges::DoubleBar
            | Gauges::SegmentedBar
            | Gauges::HistoryLine
            | Gauges::HistoryBars
            | Gauges::HistoryBackdrop
            | Gauges::Range
            | Gauges::Trail
            | Gauges::Mirror
            | Gauges::Reactor
            | Gauges::VectorCells
            | Gauges::PulseRibbon
            | Gauges::None
    )
}

pub fn height(style: Gauges) -> f32 {
    if matches!(
        style,
        Gauges::Rings
            | Gauges::Range
            | Gauges::Vector
            | Gauges::Vu
            | Gauges::Reactor
            | Gauges::QuantumColumn
            | Gauges::PulseRibbon
            | Gauges::Prism
    ) {
        RINGS
    } else {
        HEIGHT
    }
}

/// Whether a style uses more height than it needs.
pub fn grows(style: Gauges) -> bool {
    style == Gauges::Turbine
}

/// Whether the history of a style takes all the height of its tile.
fn plots(style: Gauges) -> bool {
    matches!(
        style,
        Gauges::HistoryLine
            | Gauges::HistoryBars
            | Gauges::HistoryBackdrop
            | Gauges::Trail
            | Gauges::Mirror
    )
}

/// The height of a style in a tile that has `room`. It takes all where a history fits: its own, or one below it.
pub fn height_in(style: Gauges, room: f32) -> f32 {
    let alone = height_alone(style, room);
    if style != Gauges::None && room + 1.0 >= alone + BELOW {
        room
    } else {
        alone
    }
}

/// The height of a style in a tile that has `room`, without a history below it.
fn height_alone(style: Gauges, room: f32) -> f32 {
    if style == Gauges::PulseRibbon {
        room.max(RINGS)
    } else if (grows(style) && room >= LARGE)
        || (style == Gauges::QuantumColumn && room >= TALL_COLUMN)
    {
        room
    } else {
        height(style)
    }
}

/// Draws the gauge of one reading in the width that is available, as high as [`height_in`] says for `room`. Its peak
/// and history cover the last `seconds`, with a sample every `interval` seconds. Rates have no natural maximum, so their peak decides the scale.
pub fn show(
    ui: &mut Ui,
    history: &History,
    (reading, style): (Reading, Gauges),
    (seconds, interval): (f64, f64),
    devices: &Devices,
    sample: &SystemSample,
    room: f32,
) {
    let palette = theme::palette(ui);
    let sample = history.latest().unwrap_or(sample);
    let (text, detail) = reading.gauge_text(devices, sample);
    let gauge = Gauge {
        name: reading.name(devices),
        color: palette.readout.of(reading.resource()),
        unit: reading.unit(devices),
        metric: &|sample| reading.value(devices, sample),
        text,
        detail,
        peak_text: &|sample| reading.peak_text(devices, sample),
        strain: reading.strain(devices, sample),
        cores: match reading {
            Reading::Whole(Resource::Cpu) => &sample.cpu.logical,
            _ => &[],
        },
    };
    let value = gauge.value(sample);
    let now = history.latest().map_or(0.0, |sample| sample.elapsed);
    let highest = history
        .between(now - seconds, now)
        .filter_map(|sample| Some((gauge.value(sample)?, sample)))
        // The latest of equal ones.
        .max_by(|(a, _), (b, _)| a.total_cmp(b));
    let peak = highest.map(|(value, _)| value);
    let top = gauge
        .unit
        .axis_top(peak.into_iter().chain(value).fold(0.0, f64::max));
    let level = |value: f64| (value / top).clamp(0.0, 1.0) as f32;
    let alert = palette.alert(gauge.strain);
    let color = alert.unwrap_or(gauge.color);
    // Of a number beside a drawing that already has the color.
    let ink = alert.unwrap_or(palette.text);
    let limits = limits(&palette.design, value.zip(gauge.strain), top);
    let marks = Marks {
        painter: ui.painter().clone(),
        fill: color,
        seconds,
        track: palette.track,
        mark: palette.text,
        behind: palette.card,
        accent: palette.accent,
        warning: palette.warning,
        critical: palette.critical,
        aurora: aurora(&palette, alert),
        reflection: palette.layers.reflection,
        metal: (palette.design.gauges == Gauges::Chronos).then_some(BRASS),
        value: value.map(level),
        peak: peak.map(level),
        limits,
    };

    let mut style = style.or(palette.design.gauges);
    let size = vec2(ui.available_width(), height_in(style, room));
    let (place, _) = ui.allocate_exact_size(size, Sense::hover());
    style = match style.for_reading(reading) {
        Gauges::CoreMap if gauge.cores.is_empty() => Gauges::Honeycomb,
        other => other,
    };
    // In a higher tile, a style that has no history of its own to grow keeps its height and has one below it.
    let height = if plots(style) {
        size.y
    } else {
        height_alone(style, room)
    };
    let (whole, below) = place.split_top_bottom_at_y(place.top() + height);
    let full = if style == Gauges::Trail {
        whole.shrink2(vec2(10.0, 8.0))
    } else {
        whole
    };
    if needs_room(style) && full.width() < NARROW {
        style = Gauges::Bowl;
    }
    let has_below = below.height() >= 1.0;
    let has_history = full.width() >= WIDE && !stretches(style) && !has_below;
    let tile = if has_history {
        full.with_max_x(full.left() + DIAL)
    } else {
        full
    };
    let tells = match style {
        Gauges::None | Gauges::Thermometer => true,
        Gauges::Vu => tile.width() >= VU_LABELS,
        _ => matches!(gauge.unit, Unit::Percent | Unit::Celsius),
    };
    let face = Face {
        scale: (!tells).then(|| gauge.unit.scale(top)),
        gauge,
        marks,
        palette: &palette,
        history,
        reading,
        devices,
        sample,
        highest,
        top,
        color,
        ink,
        full,
        tile,
        height,
        seconds,
        interval,
    };

    if has_history {
        let mut area = full.with_min_x(tile.right() + DIAL_GAP);
        area.min.y += 24.0;
        face.history_line(area, 1.0);
    }
    if has_below {
        face.history_line(below.with_min_y(below.top() + DIAL_GAP), 1.0);
    }

    // A disk can tell what it reads and writes without how busy it is.
    let directions = style == Gauges::Mirror
        || (style == Gauges::DoubleBar && face.rates(sample).iter().any(Option::is_some));
    if value.is_none() && !directions {
        face.header_with_peak(ui);
        let text = RichText::new(tr("Unavailable")).size(12.0).weak();
        put(ui, face.row(23.0, 48.0), left(), text);
        if peak.is_some() && !has_history && !has_below {
            face.history_line(face.row(55.0, height - 4.0), 0.5);
        }
        return;
    }
    if style == Gauges::Trail {
        face.marks.trail(whole.shrink(1.5));
    }
    face.draw(ui, style);
}

fn left() -> Layout {
    Layout::left_to_right(Align::Center)
}

fn centered() -> Layout {
    Layout::centered_and_justified(eframe::egui::Direction::LeftToRight)
}

/// One of the two of a double bar.
struct Bar {
    name: &'static str,
    reading: Reading,
    value: Option<f64>,
    peak: Option<f64>,
}

/// One gauge in its tile, with what every style draws from.
struct Face<'a> {
    gauge: Gauge<'a>,
    marks: Marks,
    palette: &'a Palette,
    history: &'a History,
    reading: Reading,
    devices: &'a Devices,
    sample: &'a SystemSample,
    /// The peak, and the sample with it.
    highest: Option<(f64, &'a SystemSample)>,
    /// Full scale.
    top: f64,
    /// The scale as text, where it follows the readings and the drawing does not tell it.
    scale: Option<String>,
    color: Color32,
    /// Of a number beside a drawing that already has the color.
    ink: Color32,
    /// The tile with the history beside it.
    full: Rect,
    tile: Rect,
    height: f32,
    seconds: f64,
    interval: f64,
}

impl Face<'_> {
    fn tight(&self) -> bool {
        self.tile.width() < NARROW
    }

    fn level(&self, value: f64) -> f32 {
        (value / self.top).clamp(0.0, 1.0) as f32
    }

    fn row(&self, top: f32, bottom: f32) -> Rect {
        Rect::from_min_max(
            self.tile.left_top() + vec2(0.0, top),
            self.tile.right_top() + vec2(0.0, bottom),
        )
    }

    /// The name and the peak have the whole width, also above a history.
    fn top_row(&self) -> Rect {
        self.row(0.0, 18.0).with_max_x(self.full.right())
    }

    fn detail(&self, size: f32) -> RichText {
        RichText::new(&self.gauge.detail).size(size)
    }

    fn detail_width(&self, ui: &Ui, size: f32) -> f32 {
        let (text, font) = (self.gauge.detail.clone(), FontId::proportional(size));
        let galley = ui
            .painter()
            .layout_no_wrap(text, font, Color32::PLACEHOLDER);
        galley.size().x
    }

    fn detail_lines(&self, ui: &mut Ui, area: Rect, layout: Layout) {
        let detail = &self.gauge.detail;
        let pair = detail
            .split_once(" · ")
            .map(|(one, two)| (one.to_owned(), two))
            .or_else(|| {
                detail
                    .split_once(" / ")
                    .map(|(one, two)| (format!("{one} /"), two))
            });
        if let Some((one, two)) = pair {
            let (above, below) = area.split_top_bottom_at_y(area.center().y);
            put(ui, above, layout, RichText::new(one).size(11.0));
            put(ui, below, layout, RichText::new(two).size(11.0));
        } else {
            put(ui, area, layout, self.detail(11.0));
        }
    }

    fn number(&self, ui: &Ui, width: f32, size: [f32; 2], color: Color32) -> LayoutJob {
        fitted(ui, &self.gauge.text, self.gauge.unit, width, size, color)
    }

    /// Places the current value, as [`put`] does.
    fn put_number(&self, ui: &mut Ui, place: Rect, layout: Layout, number: LayoutJob) -> Rect {
        let behind = ui.painter().add(Shape::Noop);
        let badge = self
            .is_badge()
            .then(|| ui.painter().layout_job(number.clone()));
        let text = put(ui, place, layout, number);
        if let Some(galley) = badge {
            // Around the digits. Lines are higher, and centered ones as wide as their place.
            let corner = text.center() - galley.size() / 2.0;
            let digits = galley.mesh_bounds.translate(corner.to_vec2());
            let badge = RectShape::filled(digits.expand2(vec2(5.0, 3.0)), 4, AMBER);
            ui.painter().set(behind, badge);
        }
        text
    }

    /// Whether this is a warning in a light theme, where amber is behind it instead of being its color.
    fn is_badge(&self) -> bool {
        let warns = self.palette.alert(self.gauge.strain) == Some(self.palette.warning);
        warns && Alert::critical(self.gauge.strain) == Some(false) && self.marks.light()
    }

    /// The name, value and detail in rows, as the styles without an arc or a history have them.
    fn labels(&self, ui: &mut Ui, indent: f32, color: Color32) {
        let row = |top, bottom| self.row(top, bottom).with_min_x(self.tile.left() + indent);
        let text = self.number(ui, self.tile.width() - indent, [27.0, 16.0], color);
        self.put_number(ui, row(21.0, 55.0), left(), text);
        if self.tight() {
            self.detail_lines(ui, row(56.0, 84.0), left());
        } else {
            put(ui, row(56.0, 74.0), left(), self.detail(13.0));
        }
    }

    fn header(&self, ui: &mut Ui, indent: f32) -> Rect {
        let row = self.top_row().with_min_x(self.tile.left() + indent);
        let name = RichText::new(&self.gauge.name).color(self.gauge.color);
        let mut title = put(ui, row, left(), name);
        // A shape says what the color says, for those who cannot tell the colors apart and for high contrast.
        if let Some(critical) = Alert::critical(self.gauge.strain) {
            let x = (title.right() + 10.0).min(self.full.right() - 6.0);
            let mark = alert_mark(
                pos2(x, title.center().y),
                critical,
                self.ink,
                self.is_badge(),
            );
            ui.painter().add(mark);
            // The peak keeps away from it.
            title.max.x = x + 6.0;
        }
        title
    }

    /// The scale of a rate and the peak. Without room for both, the peak only has its mark in the drawing.
    fn peak_beside(&self, ui: &mut Ui, title: Rect, mut space: Rect) {
        if let Some(scale) = &self.scale {
            let width = text_width(ui, scale, 10.0);
            if title.right() + width + 6.0 <= space.right() {
                let right = Layout::right_to_left(Align::Center);
                let text = RichText::new(scale).size(10.0).weak();
                space.max.x = put(ui, space, right, text).left() - 10.0;
            }
        }
        let wide_enough = self.full.width() >= NARROW;
        if let Some((_, sample)) = self.highest.filter(|_| wide_enough) {
            let text = (self.gauge.peak_text)(sample);
            let font = TextStyle::Small.resolve(ui.style());
            let wide = ui
                .painter()
                .layout_no_wrap(text.clone(), font, self.palette.weak);
            // Names are longer in some languages.
            if title.right() + wide.size().x + 20.0 > space.right() {
                return;
            }
            let text = RichText::new(text).small().weak();
            let right = Layout::right_to_left(Align::Center);
            let place = put(ui, space, right, text);
            self.peak_icon(ui, place);
        }
    }

    /// The mark in front of the text of a peak.
    fn peak_icon(&self, ui: &Ui, text: Rect) {
        let center = text.left_center() - vec2(9.0, 0.0);
        peak_icon(ui.painter(), center, self.palette.weak);
    }

    fn header_with_peak(&self, ui: &mut Ui) {
        let title = self.header(ui, 0.0);
        self.peak_beside(ui, title, self.top_row());
    }

    /// The value and what is below it, beside a drawing that is `indent` wide.
    fn texts_beside(&self, ui: &mut Ui, indent: f32) {
        let row = |top, bottom| self.row(top, bottom).with_min_x(self.tile.left() + indent);
        let text = self.number(ui, self.tile.width() - indent, [25.0, 14.0], self.ink);
        self.put_number(ui, row(32.0, 66.0), left(), text);
        if self.detail_width(ui, 11.0) <= self.tile.width() - indent {
            put(ui, row(66.0, 82.0), left(), self.detail(11.0));
        } else {
            self.detail_lines(ui, row(62.0, 86.0), left());
        }
    }

    fn history_line(&self, area: Rect, opacity: f32) {
        let metric = |sample: &SystemSample| self.gauge.value(sample);
        self.marks.scale(area);
        self.marks
            .history_line(area, self.history, &metric, self.top, opacity);
    }

    fn draw(&self, ui: &mut Ui, style: Gauges) {
        match style {
            Gauges::QuantumColumn => self.quantum_column(ui),
            Gauges::VectorCells => self.vector_cells(ui),
            Gauges::PulseRibbon => self.pulse_ribbon(ui),
            Gauges::Chronos => self.precision_meter(ui),
            Gauges::Prism => self.prism_lens(ui),
            Gauges::Vu | Gauges::Reactor => {
                self.header_with_peak(ui);
                self.marks
                    .instrument(style, self.row(20.0, 73.0), self.gauge.unit, self.top);
                let text = self.number(ui, self.tile.width(), [23.0, 14.0], self.ink);
                self.put_number(ui, self.row(71.0, 98.0), centered(), text);
                put(ui, self.row(102.0, 116.0), centered(), self.detail(12.0));
            }
            Gauges::None => {
                self.header_with_peak(ui);
                self.labels(ui, 0.0, self.color);
            }
            Gauges::Theme | Gauges::Bowl | Gauges::SegmentedArc => {
                self.header_with_peak(ui);
                let arc = Arc::new(self.row(24.0, 82.0), 8.0, 1.2);
                self.marks.arc(&arc, style == Gauges::SegmentedArc);
                let width = 2.0 * arc.radius.x - 2.0 * arc.thickness;
                let place = Rect::from_center_size(arc.center - vec2(0.0, 14.0), vec2(width, 28.0));
                let text = self.number(ui, width, [22.0, 13.0], self.color);
                self.put_number(ui, place, centered(), text);
                put(ui, self.row(82.0, 98.0), centered(), self.detail(12.0));
            }
            Gauges::Needle => self.needle(ui),
            Gauges::LeftBar | Gauges::Blocks => self.column(ui, style),
            Gauges::BottomBar | Gauges::SegmentedBar => {
                self.header_with_peak(ui);
                self.labels(ui, 0.0, self.color);
                self.marks
                    .bar(self.row(85.0, 93.0), style == Gauges::SegmentedBar);
            }
            Gauges::HistoryLine | Gauges::HistoryBars => self.plot(ui, style),
            Gauges::Range => self.range(ui),
            Gauges::HistoryBackdrop => {
                let metric = |sample: &SystemSample| self.gauge.value(sample);
                // Up to the dividers beside the tile. The text is drawn over it.
                let area = self.tile.expand2(vec2(11.0, 0.0)).intersect(ui.clip_rect());
                self.marks
                    .history_line(area, self.history, &metric, self.top, 0.5);
                self.header_with_peak(ui);
                self.labels(ui, 0.0, self.palette.text);
            }
            Gauges::Orbit | Gauges::BlackHole | Gauges::Corona | Gauges::Ribbon => {
                self.round_beside_text(ui, style);
            }
            Gauges::Geiger => {
                self.header_with_peak(ui);
                self.marks.geiger(self.tile.min + vec2(31.0, 64.0));
                let beside = self.row(34.0, 72.0).with_min_x(self.tile.left() + 66.0);
                let text = self.number(ui, beside.width(), [28.0, 15.0], self.palette.text);
                self.put_number(ui, beside, Layout::right_to_left(Align::Center), text);
                put(ui, self.row(80.0, 98.0), left(), self.detail(12.0));
            }
            Gauges::Rings | Gauges::Vector => self.round_with_text(ui, style),
            Gauges::Trail => {
                self.header_with_peak(ui);
                self.labels(ui, 0.0, self.palette.text);
            }
            Gauges::Cockpit => {
                self.header_with_peak(ui);
                let center = pos2(self.tile.center().x, self.tile.top() + 52.0);
                self.marks.cockpit(center);
                let place = Rect::from_center_size(center, vec2(78.0, 30.0));
                let text = self.number(ui, place.width(), [22.0, 13.0], self.ink);
                self.put_number(ui, place, centered(), text);
                put(ui, self.row(82.0, 98.0), centered(), self.detail(12.0));
            }
            Gauges::Thermometer => {
                self.header_with_peak(ui);
                self.marks.thermometer(self.tile.min + vec2(12.0, 26.0));
                self.texts_beside(ui, 38.0);
                let scale = RichText::new(self.gauge.unit.scale(self.top))
                    .size(10.0)
                    .weak();
                put(
                    ui,
                    self.row(83.0, 98.0).with_min_x(self.tile.left() + 38.0),
                    left(),
                    scale,
                );
            }
            Gauges::Turbine => self.turbine(ui),
            Gauges::Honeycomb => {
                self.header_with_peak(ui);
                self.marks.honeycomb(self.tile.min + vec2(0.0, 24.0));
                self.texts_beside(ui, 82.0);
            }
            Gauges::CoreMap => {
                self.header_with_peak(ui);
                self.marks
                    .cores(self.tile.min + vec2(0.0, 25.0), self.gauge.cores);
                self.texts_beside(ui, 80.0);
            }
            Gauges::Tape => self.tape(ui),
            Gauges::Mirror => self.mirror(ui),
            Gauges::DoubleBar => self.double_bar(ui),
        }
    }

    fn quantum_column(&self, ui: &mut Ui) {
        if self.height >= TALL_COLUMN {
            self.header(ui, 0.0);
            let text = self.number(ui, self.tile.width(), [25.0, 14.0], self.ink);
            self.put_number(ui, self.row(20.0, 50.0), centered(), text);
            if let Some((_, sample)) = self.highest {
                let peak = RichText::new((self.gauge.peak_text)(sample))
                    .size(10.0)
                    .weak();
                let place = put(ui, self.row(51.0, 67.0), centered(), peak);
                if place.left() - self.tile.left() >= 17.0 {
                    self.peak_icon(ui, place);
                }
            }
            let ends = [74.0, self.height - 65.0];
            let scale = |value| {
                RichText::new(format::short(self.gauge.unit.text(value)))
                    .size(10.0)
                    .weak()
            };
            put(
                ui,
                self.row(ends[0], ends[0] + 12.0),
                centered(),
                scale(self.top),
            );
            let marker = self
                .gauge
                .value(self.sample)
                .map(|value| format::short(self.gauge.unit.text(value)));
            self.marks
                .quantum_column(self.row(ends[0] + 14.0, ends[1] - 4.0), marker.as_deref());
            put(
                ui,
                self.row(ends[1], ends[1] + 14.0),
                centered(),
                scale(0.0),
            );
            self.detail_lines(
                ui,
                self.row(self.height - 43.0, self.height - 5.0),
                centered(),
            );
        } else if self.tight() {
            self.header(ui, 0.0);
            let text = self.number(ui, self.tile.width(), [24.0, 14.0], self.ink);
            self.put_number(ui, self.row(18.0, 46.0), centered(), text);
            let area = self.row(46.0, 88.0);
            let size = vec2(area.width().min(51.0), area.height());
            self.marks
                .quantum_column(Rect::from_center_size(area.center(), size), None);
            self.detail_lines(ui, self.row(88.0, 116.0), centered());
        } else {
            self.header_with_peak(ui);
            let instrument = self.row(22.0, 94.0).with_max_x(self.tile.left() + 56.0);
            self.marks.quantum_column(instrument, None);
            let beside = self.row(28.0, 68.0).with_min_x(self.tile.left() + 66.0);
            let text = self.number(ui, beside.width(), [27.0, 15.0], self.ink);
            self.put_number(ui, beside, left(), text);
            put(ui, self.row(98.0, 116.0), left(), self.detail(12.0));
        }
    }

    fn vector_cells(&self, ui: &mut Ui) {
        if self.tile.width() >= 425.0 {
            let divider = self.tile.left() + 168.0;
            let text_box = |top, bottom| self.row(top, bottom).with_max_x(divider - 12.0);
            let title = self.header(ui, 0.0);
            self.peak_beside(ui, title, text_box(0.0, 18.0));
            let value_box = text_box(20.0, 62.0);
            let text = self.number(ui, value_box.width(), [34.0, 18.0], self.ink);
            self.put_number(ui, value_box, left(), text);
            put(ui, text_box(64.0, 84.0), left(), self.detail(12.0));
            self.marks.painter.vline(
                divider,
                self.row(10.0, 88.0).y_range(),
                Stroke::new(1.0, self.palette.border),
            );
            self.marks
                .vector_cells(self.row(14.0, 84.0).with_min_x(divider + 14.0), true);
        } else {
            self.header_with_peak(ui);
            let text = self.number(ui, self.tile.width(), [24.0, 14.0], self.ink);
            self.put_number(ui, self.row(20.0, 50.0), left(), text);
            put(ui, self.row(50.0, 67.0), left(), self.detail(12.0));
            self.marks.vector_cells(self.row(70.0, 98.0), false);
        }
    }

    fn pulse_ribbon(&self, ui: &mut Ui) {
        self.header_with_peak(ui);
        let text = self.number(ui, self.tile.width(), [27.0, 14.0], self.ink);
        let ribbon_top = if self.tile.width() < 105.0 {
            self.put_number(ui, self.row(18.0, 44.0), left(), text);
            self.detail_lines(ui, self.row(44.0, 70.0), left());
            71.0
        } else {
            self.put_number(ui, self.row(20.0, 49.0), left(), text);
            put(ui, self.row(49.0, 66.0), left(), self.detail(12.0));
            67.0
        };
        let axis = self.height - 17.0;
        let metric = |sample: &SystemSample| self.gauge.value(sample);
        let (recent, _) = bars(self.history, self.seconds, &metric, 24);
        let mut recent: Vec<_> = recent
            .into_iter()
            .map(|value| value.map(|value| self.level(value)))
            .collect();
        // The ribbon ends at the current reading, and not at the highest of the last few seconds.
        if let Some(last) = recent.last_mut() {
            *last = self.marks.value;
        }
        self.marks
            .pulse_ribbon(self.row(ribbon_top, axis - 1.0), &recent);
        self.marks.calibration(self.row(axis, axis + 5.0));
        let ends = self.row(axis + 5.0, self.height);
        let label = |text: &str| RichText::new(text).size(10.0).weak();
        let minutes = (self.seconds / 60.0).round().max(1.0);
        let begin = put(
            ui,
            ends,
            left(),
            label(&crate::tf!("{minutes} min ago", minutes)),
        );
        if begin.right() + text_width(ui, tr("Now"), 10.0) + 6.0 <= ends.right() {
            put(
                ui,
                ends,
                Layout::right_to_left(Align::Center),
                label(tr("Now")),
            );
        }
    }

    fn needle(&self, ui: &mut Ui) {
        self.header_with_peak(ui);
        // The hub hangs below the center.
        let arc = Arc::new(self.row(20.0, 57.0), 6.0, 1.0);
        self.marks.arc(&arc, false);
        if let Some(value) = self.marks.value {
            let ends = [arc.center, arc.at(value, -arc.thickness / 2.0 - 1.0)];
            self.marks
                .painter
                .line_segment(ends, Stroke::new(3.0, self.color));
            self.marks
                .painter
                .circle_filled(arc.center, 4.0, self.color);
        }
        let text = self.number(ui, self.tile.width(), [22.0, 13.0], self.color);
        self.put_number(ui, self.row(55.0, 75.0), centered(), text);
        if self.detail_width(ui, 12.0) <= self.tile.width() {
            put(ui, self.row(82.0, 98.0), centered(), self.detail(12.0));
        } else {
            self.detail_lines(ui, self.row(76.0, 98.0), centered());
        }
    }

    /// The value as a part of a glass ring, with all texts in it.
    fn prism_lens(&self, ui: &mut Ui) {
        let radius = RINGS / 2.0;
        let center = pos2(self.tile.center().x, self.tile.top() + radius);
        self.marks
            .prism_lens(center, radius, theme::high_contrast(ui.ctx()));
        let place = |down: f32, size: Vec2| Rect::from_center_size(center + vec2(0.0, down), size);
        // As wide as the ring is open at the height of each text.
        let name = shrunk(ui, &self.gauge.name, 76.0, [13.0, 10.0]).color(self.gauge.color);
        put(ui, place(-24.0, vec2(76.0, 16.0)), centered(), name);
        let mut number = self.number(ui, 84.0, [26.0, 15.0], self.ink);
        for section in &mut number.sections {
            section.format.font_id.family = theme::semibold(1.0).family;
        }
        self.put_number(ui, place(-4.0, vec2(94.0, 30.0)), centered(), number);
        let detail = shrunk(ui, &self.gauge.detail, 82.0, [11.0, 9.0]);
        put(ui, place(19.0, vec2(88.0, 14.0)), centered(), detail);
        // A shape says what the color says, as in the header of the others.
        if let Some(critical) = Alert::critical(self.gauge.strain) {
            let mark = alert_mark(
                center - vec2(0.0, 39.0),
                critical,
                self.ink,
                self.is_badge(),
            );
            ui.painter().add(mark);
        }
        let space = place(34.0, vec2(50.0, 13.0));
        if let Some(scale) = &self.scale {
            let scale = shrunk(ui, scale, 50.0, [10.0, 8.0]).weak();
            put(ui, space.expand2(vec2(4.0, 0.0)), centered(), scale);
        } else if let Some((_, sample)) = self.highest {
            let peak = shrunk(ui, &(self.gauge.peak_text)(sample), 48.0, [10.0, 9.0]);
            // The mark in front of it moves the text to the right by half of its width.
            let space = space.translate(vec2(6.0, 0.0));
            let galley = WidgetText::from(peak.weak()).into_galley(
                ui,
                Some(TextWrapMode::Truncate),
                space.width(),
                TextStyle::Small,
            );
            let at = Align2::CENTER_CENTER.align_size_within_rect(galley.size(), space);
            put(ui, at.expand2(vec2(1.0, 0.0)), centered(), galley);
            self.peak_icon(ui, at);
        }
    }

    fn precision_meter(&self, ui: &mut Ui) {
        if self.reading == Reading::Whole(Resource::Network) {
            return self.double_bar(ui);
        }
        self.header_with_peak(ui);
        let plain = theme::high_contrast(ui.ctx());
        match self.reading {
            Reading::Whole(Resource::Memory) => {
                let number = self.number(ui, self.tile.width(), [25.0, 14.0], self.ink);
                self.put_number(ui, self.row(20.0, 50.0), centered(), number);
                let bar = self.row(57.0, 70.0).shrink2(vec2(4.0, 0.0));
                self.marks.capacity_meter(bar, plain);
                self.precision_detail(ui, self.row(72.0, 98.0));
            }
            _ => {
                let tight = self.tight();
                let radius = (self.tile.width() * 0.22).min(if tight { 16.0 } else { 32.0 });
                let center = if tight {
                    pos2(self.tile.center().x, self.tile.top() + 37.0)
                } else {
                    self.tile.min + vec2(radius + 4.0, 57.0)
                };
                let recent = matches!(self.reading, Reading::Whole(Resource::Cpu)).then(|| {
                    let metric = |sample: &SystemSample| self.gauge.value(sample);
                    bars(self.history, self.seconds, &metric, 20).0
                });
                let recent = recent
                    .iter()
                    .flatten()
                    .map(|part| part.map(|v| self.level(v)));
                self.marks.chronos_dial(center, radius, plain, recent);
                if tight {
                    let number = self.number(ui, self.tile.width(), [20.0, 12.0], self.ink);
                    self.put_number(ui, self.row(53.0, 76.0), centered(), number);
                    self.precision_detail(ui, self.row(76.0, 98.0));
                } else {
                    self.texts_beside(ui, 2.0 * radius + 10.0);
                }
            }
        }
    }

    fn precision_detail(&self, ui: &mut Ui, area: Rect) {
        if self.detail_width(ui, 11.0) <= area.width() {
            put(ui, area, centered(), self.detail(11.0));
        } else {
            self.detail_lines(ui, area, centered());
        }
    }

    /// What a disk or the network does in each direction.
    fn rates(&self, sample: &SystemSample) -> [Option<f64>; 2] {
        let rates = self.reading.directions(self.devices, sample);
        rates
            .unwrap_or_default()
            .map(|rate| rate.filter(|rate| rate.is_finite() && *rate >= 0.0))
    }

    fn directions(&self) -> [&'static str; 2] {
        if self.reading.resource() == Resource::Network {
            [tr("Receive"), tr("Send")]
        } else {
            [tr("Read"), tr("Write")]
        }
    }

    /// A small text at the right of the name, where there is room.
    fn beside_name(&self, ui: &mut Ui, title: Rect, text: &str) {
        if title.right() + text_width(ui, text, 10.0) + 6.0 <= self.top_row().right() {
            put(
                ui,
                self.top_row().with_min_x(title.right() + 6.0),
                Layout::right_to_left(Align::Center),
                RichText::new(text).size(10.0).weak(),
            );
        }
    }

    /// The readings that a double bar compares, with their names.
    fn pair(&self) -> Option<[(&'static str, Reading); 2]> {
        let Reading::Whole(resource) = self.reading else {
            return None;
        };
        let of = |part| {
            Reading::all().find(|reading| reading.resource() == resource && reading.part() == part)
        };
        let whole = Some(self.reading);
        let [(one, first), (two, second)] = match resource {
            Resource::Cpu => [
                (tr("Usage"), whole),
                (tr("Temperature"), of(Part::Temperature)),
            ],
            Resource::Memory => [(tr("Used"), whole), (tr("Committed"), of(Part::Committed))],
            Resource::Gpu => [(tr("Usage"), whole), (tr("Memory"), of(Part::Memory))],
            Resource::Network => [
                (tr("Receive"), of(Part::Receive)),
                (tr("Send"), of(Part::Send)),
            ],
            Resource::Disk(_) => [(tr("Read"), of(Part::Read)), (tr("Write"), of(Part::Write))],
        };
        Some([(one, first?), (two, second?)])
    }

    /// Two bars that belong together: both directions of a disk or the network, two readings of another device, or a
    /// reading and its average. Those with the same unit have the same scale.
    fn double_bar(&self, ui: &mut Ui) {
        let now = self.history.latest().map_or(0.0, |sample| sample.elapsed);
        let read = |reading: Reading, sample| {
            let value = reading.value(self.devices, sample);
            value.filter(|value| value.is_finite())
        };
        let recent = |reading| {
            let samples = self.history.between(now - self.seconds, now);
            spread(samples.filter_map(|sample| read(reading, sample)))
        };
        let bar = |(name, reading)| Bar {
            name,
            reading,
            value: read(reading, self.sample),
            peak: recent(reading).map(|[_, _, high]| high),
        };
        let pair = self.pair().map(|pair| pair.map(bar));
        // Not every computer tells a second reading. A direction that is missing is worth telling.
        let known = |[_, second]: &[Bar; 2]| {
            second.value.or(second.peak).is_some()
                || self.reading.directions(self.devices, self.sample).is_some()
        };
        let pair = pair.filter(known).unwrap_or_else(|| {
            let average = Bar {
                name: tr("Average"),
                reading: self.reading,
                value: recent(self.reading).map(|[_, average, _]| average),
                peak: None,
            };
            [bar((tr("Now"), self.reading)), average]
        });

        let units = pair.each_ref().map(|bar| bar.reading.unit(self.devices));
        let highest = |unit| {
            let same = pair.iter().zip(units).filter(|(_, other)| *other == unit);
            let values = same.flat_map(|(bar, _)| [bar.value, bar.peak]);
            values.flatten().fold(0.0, f64::max)
        };
        let tops = units.map(|unit| unit.axis_top(highest(unit)));
        let title = self.header(ui, 0.0);
        // The scale of a share is clear.
        if matches!(units[0], Unit::Percent | Unit::Share) {
            self.beside_name(ui, title, &self.gauge.detail);
        } else {
            self.beside_name(ui, title, &units[0].scale(tops[0]));
        }

        // By the widest value, so that the rows do not change from one reading to the next.
        let row = |(bar, unit): (&Bar, Unit)| {
            text_width(ui, bar.name, 11.0) + text_width(ui, widest(unit), 12.0) + 6.0
        };
        let two_rows = pair
            .iter()
            .zip(units)
            .any(|bar| row(bar) > self.tile.width());
        for (side, bar) in pair.into_iter().enumerate() {
            let (unit, top) = (units[side], tops[side]);
            let y = 18.0 + side as f32 * 38.0;
            let text = bar
                .value
                .map_or(format::MISSING.into(), |value| unit.text(value));
            let text = RichText::new(text).size(12.0);
            let place = if two_rows {
                let name = RichText::new(bar.name).size(10.0);
                put(ui, self.row(y, y + 12.0), left(), name);
                put(ui, self.row(y + 11.0, y + 25.0), left(), text);
                self.row(y + 26.0, y + 31.0)
            } else {
                let line = self.row(y, y + 16.0);
                put(ui, line, left(), RichText::new(bar.name).size(11.0));
                put(ui, line, Layout::right_to_left(Align::Center), text);
                self.row(y + 18.0, y + 26.0)
            };
            let strain = bar.reading.strain(self.devices, self.sample);
            let current = read(bar.reading, self.sample);
            let level = |value: f64| (value / top).clamp(0.0, 1.0) as f32;
            let marks = Marks {
                fill: self.palette.alert(strain).unwrap_or(self.gauge.color),
                value: bar.value.map(level),
                peak: bar.peak.map(level),
                limits: limits(&self.palette.design, current.zip(strain), top),
                ..self.marks.clone()
            };
            marks.thin_bar(place);
        }
    }

    /// A column at the left edge, with the texts beside it.
    fn column(&self, ui: &mut Ui, style: Gauges) {
        if self.tight() {
            self.header(ui, 0.0);
            let instrument = self.row(23.0, 62.0).with_max_x(self.tile.left() + 14.0);
            if style == Gauges::LeftBar {
                self.marks.rail(instrument, self.palette.header);
            } else {
                self.marks.blocks(instrument);
            }
            let place = self.row(24.0, 61.0).with_min_x(self.tile.left() + 18.0);
            let text = self.number(ui, place.width(), [25.0, 14.0], self.ink);
            self.put_number(ui, place, left(), text);
            self.detail_lines(ui, self.row(64.0, 96.0), left());
        } else if style == Gauges::LeftBar {
            let title = self.header(ui, 28.0);
            self.peak_beside(ui, title, self.top_row());
            self.labels(ui, 28.0, self.color);
            let rail = Rect::from_min_size(self.tile.min + vec2(0.0, 6.0), vec2(22.0, 76.0));
            self.marks.rail(rail, self.palette.header);
        } else {
            let title = self.header(ui, 30.0);
            self.peak_beside(ui, title, self.top_row());
            self.labels(ui, 30.0, self.color);
            self.marks
                .blocks(Rect::from_min_size(self.tile.min, vec2(22.0, HEIGHT)));
        }
    }

    /// The history as the drawing itself.
    fn plot(&self, ui: &mut Ui, style: Gauges) {
        let metric = |sample: &SystemSample| self.gauge.value(sample);
        self.header_with_peak(ui);
        let text = self.number(ui, self.tile.width(), [22.0, 13.0], self.color);
        let place = self.put_number(ui, self.row(19.0, 44.0), left(), text);
        // The value and its detail share a row where both fit.
        let chart_top = if place.right() + 8.0 + self.detail_width(ui, 11.0) <= self.tile.right() {
            let right = Layout::right_to_left(Align::Center);
            put(ui, self.row(22.0, 44.0), right, self.detail(11.0));
            48.0
        } else {
            self.detail_lines(ui, self.row(43.0, 68.0), left());
            71.0
        };
        let area = self.row(chart_top, self.height);
        self.marks.scale(area);
        if style == Gauges::HistoryBars {
            let count = intervals(area.width(), self.seconds, self.interval);
            self.marks
                .history_bars(area, self.history, &metric, self.top, count);
        } else {
            let middle = area.center().y + HISTORY_TOP / 2.0;
            self.marks
                .dashes([pos2(area.left(), middle), pos2(area.right(), middle)]);
            self.marks
                .history_line(area, self.history, &metric, self.top, 1.0);
        }
    }

    /// How far the reading went in the time of the peak, and where it usually was.
    fn range(&self, ui: &mut Ui) {
        self.header_with_peak(ui);
        self.labels(ui, 0.0, self.color);
        let now = self.history.latest().map_or(0.0, |sample| sample.elapsed);
        let samples = self.history.between(now - self.seconds, now);
        let values = samples.filter_map(|sample| self.gauge.value(sample));
        let Some([low, average, high]) = spread(values) else {
            return;
        };
        let levels = [low, average].map(|value| self.level(value));
        self.marks.range(self.row(93.0, 101.0), levels);

        let small = |text: String| RichText::new(text).size(10.0).weak();
        let line = self.row(106.0, 116.0);
        let text = |value| self.gauge.unit.text(value);
        let usual = format!("{} {}", tr("Average"), text(average));
        let place = put(ui, line, left(), small(usual));
        let ends = format!("{}–{}", format::short(text(low)), format::short(text(high)));
        let font = FontId::proportional(10.0);
        let galley = ui
            .painter()
            .layout_no_wrap(ends.clone(), font, Color32::PLACEHOLDER);
        if place.right() + galley.size().x + 8.0 <= line.right() {
            put(ui, line, Layout::right_to_left(Align::Center), small(ends));
        }
    }

    fn round_beside_text(&self, ui: &mut Ui, style: Gauges) {
        let metric = |sample: &SystemSample| self.gauge.value(sample);
        self.header_with_peak(ui);
        // Half of the tile up to 80 points, which leaves room for a rate.
        let scale = (self.tile.width() / 160.0).clamp(0.8, 1.0);
        let center = self.tile.min + vec2(40.0 * scale, 60.0);
        match style {
            Gauges::Orbit => {
                let (recent, _) = bars(self.history, self.seconds.min(30.0), &metric, 10);
                let recent = recent
                    .into_iter()
                    .map(|value| value.map(|value| self.level(value)));
                self.marks.orbit(center, scale, recent);
            }
            Gauges::BlackHole => self.marks.black_hole(center, scale),
            Gauges::Corona => self.marks.corona(center, scale),
            _ => self.marks.ribbon(center, scale),
        }
        let beside = |top, bottom| {
            self.row(top, bottom)
                .with_min_x(center.x + 40.0 * scale + 6.0)
        };
        let place = beside(28.0, 64.0);
        let text = self.number(ui, place.width(), [27.0, 15.0], self.palette.text);
        self.put_number(ui, place, left(), text);
        self.detail_lines(ui, beside(64.0, 94.0), left());
    }

    fn round_with_text(&self, ui: &mut Ui, style: Gauges) {
        let metric = |sample: &SystemSample| self.gauge.value(sample);
        self.header_with_peak(ui);
        let radius = (self.tile.width() / 2.0).min(42.0);
        let center = pos2(self.tile.center().x, self.tile.top() + 64.0);
        if style == Gauges::Vector {
            self.marks.vector(center, radius);
        } else {
            let (recent, _) = bars(self.history, self.seconds, &metric, 44);
            let recent = recent
                .into_iter()
                .map(|value| value.map(|value| self.level(value)));
            self.marks.rings(center, radius, recent);
        }
        // A rate has its unit below it, as both do not fit beside each other.
        let (text, below) = match self.gauge.unit {
            Unit::Percent | Unit::Share => (self.gauge.text.as_str(), ""),
            _ => self
                .gauge
                .text
                .split_once(' ')
                .unwrap_or((&self.gauge.text, "")),
        };
        let width = 2.0 * (radius - 15.0);
        let text = fitted(
            ui,
            text,
            Unit::Percent,
            width,
            [20.0, 12.0],
            self.palette.text,
        );
        let up = if below.is_empty() { 0.0 } else { 5.0 };
        let place = |down: f32, height: f32| {
            Rect::from_center_size(center + vec2(0.0, down), vec2(width, height))
        };
        self.put_number(ui, place(-up, 26.0), centered(), text);
        put(
            ui,
            place(13.0, 14.0),
            centered(),
            RichText::new(below).size(10.0).weak(),
        );
        put(ui, self.row(102.0, 116.0), centered(), self.detail(12.0));
    }

    fn turbine(&self, ui: &mut Ui) {
        if self.height >= LARGE {
            self.header_with_peak(ui);
            let area = self.row(24.0, self.height - 58.0);
            self.marks
                .turbine(area.center(), area.size().min_elem() / 2.0 / TURBINE);
            let text = self.number(ui, self.tile.width(), [32.0, 16.0], self.ink);
            self.put_number(
                ui,
                self.row(self.height - 54.0, self.height - 18.0),
                centered(),
                text,
            );
            put(
                ui,
                self.row(self.height - 18.0, self.height),
                centered(),
                self.detail(12.0),
            );
        } else {
            self.header_with_peak(ui);
            self.marks.turbine(self.tile.min + vec2(36.0, 59.0), 1.0);
            self.texts_beside(ui, 80.0);
        }
    }

    fn tape(&self, ui: &mut Ui) {
        self.header_with_peak(ui);
        let size = if self.tight() {
            [22.0, 13.0]
        } else {
            [25.0, 14.0]
        };
        let text = self.number(ui, self.tile.width(), size, self.ink);
        self.put_number(ui, self.row(18.0, 41.0), centered(), text);
        if self.detail_width(ui, 12.0) <= self.tile.width() {
            put(ui, self.row(47.0, 63.0), centered(), self.detail(12.0));
        } else {
            self.detail_lines(ui, self.row(43.0, 65.0), centered());
        }
        // A rate counts in the unit of its full scale, as its text would change the unit on the way.
        let scale = self.gauge.unit.text(self.top);
        let whole = leading(&scale);
        let suffix = scale
            .trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-')
            .trim();
        let label = |part: f64| match self.gauge.unit {
            Unit::Rate => whole * part,
            unit => leading(&unit.text(self.top * part)),
        };
        self.marks
            .tape(self.row(66.0, 98.0), self.palette.weak, suffix, &label);
    }

    /// Both directions of a disk or the network, one above and one below the middle.
    fn mirror(&self, ui: &mut Ui) {
        let title = self.header(ui, 0.0);
        let rates = self.rates(self.sample);
        let directions = self.directions();
        let sides = [0, 1].map(|side| {
            let metric = move |sample: &SystemSample| self.rates(sample)[side];
            let count = intervals(self.tile.width(), self.seconds, self.interval);
            bars(self.history, self.seconds, &metric, count)
        });
        let scale = self
            .marks
            .mirror(self.row(38.0, self.height - 18.0), &sides, rates);
        if rates.iter().any(Option::is_some) || sides.iter().any(|(_, peak)| peak.is_some()) {
            self.beside_name(ui, title, &Unit::Rate.scale(scale));
        }
        for (side, line) in [
            self.row(19.0, 37.0),
            self.row(self.height - 17.0, self.height),
        ]
        .into_iter()
        .enumerate()
        {
            let rate = rates[side]
                .map_or_else(|| tr("Unavailable").into(), |rate| format::rate(Some(rate)));
            let text = RichText::new(format!("{} {rate}", directions[side])).size(12.0);
            let place = put(ui, line, left(), text);
            let (bars, peak) = &sides[side];
            let peak = peak.and_then(|at| bars[at]);
            if let Some(peak) = peak {
                let value = format::rate(Some(peak));
                let text = crate::tf!("Peak: {value}", value);
                let width = ui
                    .painter()
                    .layout_no_wrap(text.clone(), FontId::proportional(10.0), self.palette.weak)
                    .size()
                    .x;
                if place.right() + width + 5.0 <= line.right() {
                    put(
                        ui,
                        line,
                        Layout::right_to_left(Align::Center),
                        RichText::new(text).size(10.0).weak(),
                    );
                }
            }
        }
    }
}

/// The number at the start of a text.
fn leading(text: &str) -> f64 {
    let end = text.find(|c: char| !c.is_ascii_digit() && c != '.' && c != '-');
    text[..end.unwrap_or(text.len())].parse().unwrap_or(0.0)
}

/// A triangle after the name of a gauge that is almost full: an outline for a warning, filled for a critical one.
fn alert_mark(center: Pos2, critical: bool, color: Color32, badge: bool) -> Shape {
    let corners = [vec2(0.0, -5.0), vec2(5.5, 4.5), vec2(-5.5, 4.5)];
    let fill = if critical {
        color
    } else if badge {
        AMBER
    } else {
        Color32::TRANSPARENT
    };
    let corners = corners.map(|corner| center + corner).to_vec();
    Shape::convex_polygon(corners, fill, Stroke::new(1.3, color))
}

/// The same outline as the peak mark in an instrument.
fn peak_icon(painter: &Painter, center: Pos2, color: Color32) {
    painter.add(diamond(
        center,
        3.2,
        Color32::TRANSPARENT,
        Stroke::new(1.35, color),
    ));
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

fn text_width(ui: &Ui, text: &str, size: f32) -> f32 {
    let font = FontId::proportional(size);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER);
    galley.size().x
}

/// Text in the first size, or smaller down to the second where it would be wider than `width`.
fn shrunk(ui: &Ui, text: &str, width: f32, [most, least]: [f32; 2]) -> RichText {
    let font = FontId::proportional(most);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER);
    let size = most * width / galley.size().x.max(1.0);
    RichText::new(text).size(size.clamp(least, most))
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
        Unit::Celsius => "888 °C",
        Unit::Turns => "8888 RPM",
        Unit::Watts => "888 W",
        Unit::Milliseconds => "888.8 ms",
        Unit::PerSecond => "88888/s",
    }
}

/// A point on a circle, `turn` of the way around from the top, clockwise.
fn around(center: Pos2, radius: f32, turn: f32) -> Pos2 {
    center + radius * Vec2::angled(TAU * turn - PI / 2.0)
}

/// The turn of a level on a circle that is open at the bottom, so that empty and full are not at the same place.
fn turn(level: f32) -> f32 {
    -0.375 + 0.75 * level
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
    first_part(&corners, part)
}

/// The beginning of a path, up to a part of its length.
fn first_part(whole: &[Pos2], part: f32) -> Vec<Pos2> {
    let lengths = whole.windows(2).map(|side| side[0].distance(side[1]));
    let mut left = lengths.sum::<f32>() * part;
    let mut path = vec![whole[0]];
    for side in whole.windows(2) {
        let length = side[0].distance(side[1]).max(f32::EPSILON);
        path.push(side[0].lerp(side[1], (left / length).min(1.0)));
        left -= length;
        if left <= 0.0 {
            break;
        }
    }
    path
}

/// A color that is lighter by a part of the way to white, or darker by one to black below zero.
fn shade(color: Color32, by: f32) -> Color32 {
    let end = if by < 0.0 {
        Color32::BLACK
    } else {
        Color32::WHITE
    };
    color.lerp_to_gamma(end, by.abs().min(1.0))
}

/// A color nearer to cyan or yellow, whichever is closer, as light at the end of a prism.
fn bright(color: Color32) -> Color32 {
    let mut color = Hsva::from(color);
    let (from, toward) = match color.h {
        hue if hue > 0.83 => (hue - 1.0, 1.0 / 6.0),
        hue if hue > 0.33 => (hue, 0.5),
        hue => (hue, 1.0 / 6.0),
    };
    color.h = (from + 0.5 * (toward - from)).rem_euclid(1.0);
    color.v += 0.7 * (1.0 - color.v);
    color.into()
}

/// A surface whose color changes from point to point. `vertex` gets the parts of the way across both sides.
fn sheet(columns: u16, rows: u16, vertex: impl Fn(f32, f32) -> (Pos2, Color32)) -> Mesh {
    let mut mesh = Mesh::default();
    for column in 0..=columns {
        for row in 0..=rows {
            let (at, color) = vertex(
                f32::from(column) / f32::from(columns),
                f32::from(row) / f32::from(rows),
            );
            mesh.colored_vertex(at, color);
        }
    }
    let high = u32::from(rows) + 1;
    for column in 0..u32::from(columns) {
        for row in 0..u32::from(rows) {
            let at = column * high + row;
            mesh.add_triangle(at, at + 1, at + high);
            mesh.add_triangle(at + 1, at + high, at + high + 1);
        }
    }
    mesh
}

/// A part of a circle whose width and color change along it. A mesh has hard edges, so its last point fades out.
fn band(
    center: Pos2,
    radius: f32,
    [from, to]: [f32; 2],
    width: impl Fn(f32) -> f32,
    color: impl Fn(f32) -> Color32,
) -> Mesh {
    let steps = (72.0 * (to - from)).ceil().clamp(1.0, 72.0) as u16;
    sheet(steps, 3, |along, across| {
        let half = width(along).max(1.0) / 2.0;
        let row = (across * 3.0).round();
        let out = match row as u8 {
            0 => -half - 0.5,
            1 => 0.5 - half,
            2 => half - 0.5,
            _ => half + 0.5,
        };
        let color = if row == 0.0 || row == 3.0 {
            Color32::TRANSPARENT
        } else {
            color(along)
        };
        (
            around(center, radius + out, from + (to - from) * along),
            color,
        )
    })
}

/// Light around a body, which fades between two radii.
fn halo(center: Pos2, [from, to]: [f32; 2], color: Color32) -> Mesh {
    sheet(36, 1, |turn, out| {
        let color = if out > 0.0 {
            Color32::TRANSPARENT
        } else {
            color
        };
        (around(center, from + (to - from) * out, turn), color)
    })
}

/// How much light from the upper left a round surface gets, where it leans by these parts to the right and down.
fn lit([right, down]: [f32; 2]) -> f32 {
    const LIGHT: [f32; 3] = [-0.45, -0.55, 0.70];
    let toward = (1.0 - right * right - down * down).max(0.0).sqrt();
    (right * LIGHT[0] + down * LIGHT[1] + toward * LIGHT[2]).max(0.0)
}

/// A ball in light from the upper left. `stripes` is how strong the bands of a planet are.
fn ball(center: Pos2, radius: f32, color: Color32, stripes: f32) -> Mesh {
    const ROWS: u16 = 8;
    sheet(32, ROWS, |turn, out| {
        // The last row is the soft edge.
        let part = (out * f32::from(ROWS) / f32::from(ROWS - 1)).min(1.0);
        let side = part * Vec2::angled(TAU * turn);
        let lit = lit([side.x, side.y]);
        let stripe = stripes * (9.0 * (side.y + 0.3 * side.x)).sin();
        if out == 1.0 {
            (center + side * (radius + 0.5), Color32::TRANSPARENT)
        } else {
            let color = shade(color, 1.2 * lit - 0.75 + stripe);
            (center + side * (radius - 0.5), color)
        }
    })
}

/// Light from white to black over a color that is already there, from one to minus one.
fn relief(light: f32) -> Color32 {
    let alpha = (255.0 * light.abs().min(1.0)) as u8;
    if light < 0.0 {
        Color32::from_black_alpha(alpha)
    } else {
        Color32::from_white_alpha(alpha)
    }
}

/// The two colors of an aurora in any theme, which are far apart in those that have one: that of the accent and that of
/// the GPU. An alert takes the place of both.
fn aurora(palette: &Palette, alert: Option<Color32>) -> [Color32; 2] {
    match alert {
        Some(color) => [color, color.lerp_to_gamma(palette.card, 0.35)],
        None => [palette.accent, palette.readout.gpu],
    }
}

/// A ribbon that goes from side to side three times on its way up and away, in a square of 80 points.
fn folds(center: Pos2, scale: f32) -> Vec<Pos2> {
    const STEPS: u8 = 144;
    let points = (0..=STEPS).map(|step| {
        let part = f32::from(step) / f32::from(STEPS);
        // Level on the way across and steep where it turns.
        let up = part + 0.8 * (3.0 * TAU * part).sin() / (3.0 * TAU);
        let wide = 34.0 * (1.0 - 0.3 * up);
        center + scale * vec2(-wide * (3.0 * PI * part).cos(), 30.0 - 50.0 * up)
    });
    points.collect()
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

    /// The light on a part of it that is round like a tube, to be drawn over its color. Metal reflects softly, and glass
    /// has a narrow reflection.
    fn surface(&self, from: f32, to: f32, reflection: Reflection) -> Mesh {
        let half = self.thickness / 2.0;
        let steps = (48.0 * (to - from)).ceil().clamp(1.0, 48.0) as u16;
        sheet(steps, 8, |along, across| {
            let fraction = from + (to - from) * along;
            let side = 2.0 * across - 1.0;
            let way = self.at(fraction, 1.0) - self.at(fraction, 0.0);
            let lit = lit([side * way.x, side * way.y]);
            let light = if reflection == Reflection::Glass {
                0.75 * lit.powi(8) - 0.4 * (1.0 - lit).powi(2)
            } else {
                0.8 * lit - 0.45
            };
            // A mesh has hard edges, so it fades out there.
            let edge = side.abs() == 1.0;
            let color = relief(if edge { 0.0 } else { light });
            (self.at(fraction, side * half), color)
        })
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
        accent: palette.accent,
        warning: palette.warning,
        critical: palette.critical,
        aurora: aurora(palette, None),
        reflection: palette.layers.reflection,
        metal: (design.gauges == Gauges::Chronos).then_some(BRASS),
        value: Some(value),
        peak: Some(peak),
        limits: Some([0.85, 0.95]),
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
    let dial = tile.left_center() + vec2(32.0, 0.0);
    let (at, align, color) = match design.gauges {
        Gauges::QuantumColumn => {
            marks.quantum_column(tile.with_max_x(tile.left() + 42.0), None);
            (tile.right_center(), Align2::RIGHT_CENTER, palette.text)
        }
        Gauges::VectorCells => {
            marks.vector_cells(tile.with_max_y(tile.center().y + 10.0), false);
            (tile.center_bottom(), Align2::CENTER_BOTTOM, palette.text)
        }
        Gauges::PulseRibbon => {
            let recent = [0.25, 0.3, 0.55, 0.4, peak, 0.45, value].map(Some);
            marks.pulse_ribbon(tile.with_max_y(tile.center().y + 12.0), &recent);
            (tile.center_bottom(), Align2::CENTER_BOTTOM, palette.text)
        }
        Gauges::Vu | Gauges::Reactor => {
            marks.instrument(
                design.gauges,
                tile.with_max_y(tile.top() + 46.0),
                Unit::Percent,
                100.0,
            );
            (tile.center_bottom(), Align2::CENTER_BOTTOM, palette.text)
        }
        Gauges::Orbit => {
            marks.orbit(dial, 0.8, std::iter::empty());
            beside
        }
        Gauges::BlackHole => {
            marks.black_hole(dial, 0.8);
            beside
        }
        Gauges::Corona => {
            marks.corona(dial, 0.8);
            beside
        }
        Gauges::Ribbon => {
            marks.ribbon(dial, 0.8);
            beside
        }
        Gauges::Turbine => {
            marks.turbine(tile.left_center() + vec2(31.0, 0.0), 0.85);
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
        Gauges::Vector => {
            marks.vector(tile.center(), 32.0);
            (tile.center(), Align2::CENTER_CENTER, palette.text)
        }
        Gauges::Cockpit => {
            marks.cockpit(tile.center());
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
        Gauges::BottomBar | Gauges::SegmentedBar => {
            let bar = tile.with_min_y(tile.bottom() - 16.0);
            let segmented = design.gauges == Gauges::SegmentedBar;
            marks.bar(bar.with_max_y(bar.top() + 8.0), segmented);
            let at = tile.left_center() - vec2(0.0, 8.0);
            (at, Align2::LEFT_CENTER, color)
        }
        _ => {
            let arc = Arc::new(tile.shrink2(vec2(0.0, 6.0)), 8.0, 1.2);
            marks.arc(&arc, design.gauges == Gauges::SegmentedArc);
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
#[derive(Clone)]
struct Marks {
    painter: Painter,
    fill: Color32,
    track: Color32,
    mark: Color32,
    /// The background of a gauge in a panel.
    behind: Color32,
    accent: Color32,
    warning: Color32,
    critical: Color32,
    aurora: [Color32; 2],
    /// What the drawings that several themes share are made of. Without a reflection, they are flat.
    reflection: Reflection,
    /// What the needle and the cells of Chronos are made of, in the theme that has them.
    metal: Option<Color32>,
    value: Option<f32>,
    peak: Option<f32>,
    /// Warning and critical points on this drawing's scale, where they apply.
    limits: Option<[f32; 2]>,
    /// The time a history covers.
    seconds: f64,
}

impl Marks {
    fn chronos_dial(
        &self,
        center: Pos2,
        radius: f32,
        plain: bool,
        recent: impl Iterator<Item = Option<f32>>,
    ) {
        let painter = &self.painter;
        let rim = self.mark.lerp_to_gamma(self.track, 0.48);
        let metal = self.metal.filter(|_| !plain);
        let scale = metal.unwrap_or(self.mark);
        if !plain {
            painter.circle_filled(center, radius, self.behind.lerp_to_gamma(self.track, 0.26));
            painter.add(round(center, radius, [-0.50, 0.50], Stroke::new(2.0, rim)));
            painter.add(round(
                center,
                radius - 1.0,
                [-0.27, 0.05],
                Stroke::new(0.8, self.mark),
            ));
        }
        let edge = radius - 5.0;
        for index in 0..=20 {
            let level = index as f32 / 20.0;
            let length = if index % 5 == 0 { 4.0 } else { 2.0 };
            let points = [
                around(center, edge - length, turn(level)),
                around(center, edge, turn(level)),
            ];
            painter.line_segment(points, Stroke::new(0.85, self.zone(level).unwrap_or(scale)));
        }
        for (index, level) in recent.enumerate() {
            if let Some(level) = level.filter(|level| *level > 0.0) {
                let at = turn(index as f32 / 20.0);
                let points = [
                    around(center, edge + 1.0, at),
                    around(center, edge + 1.0 + 2.0 * level, at),
                ];
                painter.line_segment(points, Stroke::new(0.8, self.fill));
            }
        }
        if let Some(peak) = self.peak {
            self.peak_at(around(center, radius + 0.5, turn(peak)));
        }
        if let Some(value) = self.value {
            let ink = self.zone(value).or(metal).unwrap_or(self.fill);
            let tip = around(center, edge - 1.0, turn(value));
            let tail = center - (tip - center).normalized() * 3.0;
            painter.line_segment([tail, tip], Stroke::new(1.8, ink));
            painter.circle_filled(center, 2.5, ink);
        }
    }

    /// The value as a gradient in a ring of glass, which bends the light into pale colors.
    fn prism_lens(&self, center: Pos2, radius: f32, plain: bool) {
        // Clockwise from the top: lavender, cyan, white, blue and blue again.
        const SPECTRUM: [Color32; 6] = [
            Color32::from_rgb(204, 226, 250),
            Color32::from_rgb(214, 212, 250),
            Color32::from_rgb(208, 242, 252),
            Color32::from_rgb(253, 246, 254),
            Color32::from_rgb(190, 220, 253),
            Color32::from_rgb(204, 226, 250),
        ];
        let painter = &self.painter;
        let wide = 0.15 * radius;
        let middle = radius - 1.0 - wide / 2.0;
        let all = [0.0, 1.0];
        if plain {
            let scale = [turn(0.0), turn(1.0)];
            painter.add(round(center, middle, scale, Stroke::new(3.0, self.track)));
        } else {
            let light = self.light();
            let glass = shade(self.behind, if light { 0.6 } else { 0.04 });
            // The arc shines into the lens from the left.
            painter.add(sheet(48, 8, |turn, out| {
                let side = out * Vec2::angled(TAU * turn);
                let tint = 0.28 * out.powi(3) * (0.6 - 0.4 * side.x);
                let color = glass.lerp_to_gamma(self.fill, tint);
                (center + side * (middle - wide / 4.0), color)
            }));
            let strength = if light { 0.85 } else { 0.16 };
            painter.add(band(
                center,
                middle,
                all,
                |_| wide,
                |along| {
                    let at = along * (SPECTRUM.len() - 1) as f32;
                    let from = (at as usize).min(SPECTRUM.len() - 2);
                    let color = SPECTRUM[from].lerp_to_gamma(SPECTRUM[from + 1], at - from as f32);
                    self.behind.lerp_to_gamma(color, strength)
                },
            ));
            let edge = Color32::from_white_alpha(if light { 200 } else { 60 });
            for radius in [middle - wide / 2.0, middle + wide / 2.0] {
                painter.circle_stroke(center, radius, Stroke::new(1.0, edge));
            }
            let rim = Stroke::new(0.8, self.track.gamma_multiply(0.7));
            painter.circle_stroke(center, radius - 0.4, rim);
        }
        self.zone_ring(center, radius - 1.0, turn);
        if let Some(value) = self.value.filter(|value| *value > 0.0) {
            let ends = [turn(0.0), turn(value)];
            let bright = match self.zone(value) {
                _ if plain => self.fill,
                // Critical must not look like a warning.
                Some(_) => shade(self.fill, 0.35),
                None => bright(self.fill),
            };
            // A short arc has no room for a middle.
            let deep = (value / 0.1).min(1.0);
            for end in ends {
                let cap = Rect::from_center_size(around(center, middle, end), vec2(4.0, wide));
                painter.add(RectShape::filled(cap, 1.5, bright).with_angle(TAU * end));
            }
            painter.add(band(
                center,
                middle,
                ends,
                |_| wide,
                |along| bright.lerp_to_gamma(self.fill, deep * (PI * along).sin().max(0.0).sqrt()),
            ));
            if !plain {
                painter.add(band(
                    center,
                    radius - 1.5,
                    ends,
                    |_| 1.0,
                    |_| shade(bright, 0.4).gamma_multiply(0.7),
                ));
            }
        }
        if let Some(peak) = self.peak {
            self.peak_at(around(center, middle, turn(peak)));
        }
    }

    fn capacity_meter(&self, area: Rect, plain: bool) {
        const CELLS: u16 = 16;
        let width = area.width() / f32::from(CELLS);
        for (index, color) in self.segments(CELLS) {
            let x = area.left() + f32::from(index) * width;
            let segment =
                Rect::from_min_size(pos2(x, area.top()), vec2((width - 1.0).max(0.0), 8.0));
            let alert = self.value.and_then(|level| self.zone(level));
            let color = match self.metal {
                Some(metal) if !plain && color == self.fill && alert.is_none() => {
                    self.fill.lerp_to_gamma(metal, 0.7)
                }
                _ => color,
            };
            self.painter.rect_filled(segment, 0, color);
        }
        if let Some(peak) = self.peak {
            let x = area.left() + area.width() * peak;
            self.peak_at(pos2(
                x.clamp(area.left() + 2.0, area.right() - 2.0),
                area.bottom(),
            ));
        }
    }

    /// The level, with the peak below. An outline alone means that nothing is known.
    fn thin_bar(&self, bar: Rect) {
        if let Some(level) = self.value {
            self.painter.rect_filled(bar, 2.5, self.track);
            self.bar_zones(bar);
            if level > 0.0 {
                // The other bar can have so much more that nothing would be left to see.
                let width = (bar.width() * level).max(2.0);
                self.painter
                    .rect_filled(bar.with_max_x(bar.left() + width), 2.5, self.fill);
            }
        } else {
            let line = Stroke::new(1.0, self.track);
            self.painter
                .rect_stroke(bar, 2.5, line, eframe::egui::StrokeKind::Inside);
        }
        if let Some(peak) = self.peak {
            let x = bar.left() + bar.width() * peak;
            let x = x.clamp(bar.left() + 4.0, bar.right() - 4.0);
            self.peak_at(pos2(x, bar.bottom() + 4.5));
        }
    }

    /// The parts of the scale where warning and critical load are, with their colors.
    fn zones(&self) -> impl Iterator<Item = ([f32; 2], Color32)> {
        let colors = [self.warning, self.critical];
        let parts = self
            .limits
            .map(|[warning, critical]| [[warning, critical], [critical, 1.0]]);
        let parts = parts.into_iter().flatten().zip(colors);
        parts
            .filter(|([from, to], _)| *from < 1.0 && *to > 0.0)
            .map(|([from, to], color)| ([from.max(0.0), to.min(1.0)], color))
    }

    /// The color of the zone that a level is in.
    fn zone(&self, level: f32) -> Option<Color32> {
        let zones = self.zones().filter(|([from, _], _)| level >= *from);
        zones.last().map(|(_, color)| color)
    }

    /// The color of a part of the scale that the value has not reached.
    fn unlit(&self, level: f32) -> Color32 {
        let quiet = |zone| self.track.lerp_to_gamma(zone, QUIET);
        self.zone(level).map_or(self.track, quiet)
    }

    /// The zones as a thin line around a round drawing. `turn` is where a level is.
    fn zone_ring(&self, center: Pos2, radius: f32, turn: impl Fn(f32) -> f32) {
        for (part, color) in self.zones() {
            let line = Stroke::new(2.0, color.gamma_multiply(0.75));
            self.painter
                .add(round(center, radius, part.map(&turn), line));
        }
    }

    /// The zones in a level bar, below what the value fills.
    fn bar_zones(&self, bar: Rect) {
        for ([from, to], color) in self.zones() {
            let at = |level: f32| bar.left() + bar.width() * level;
            let part = Rect::from_x_y_ranges(at(from)..=at(to), bar.y_range());
            // Cut out of the whole bar, so that its end stays round.
            self.painter
                .with_clip_rect(part.intersect(self.painter.clip_rect()))
                .rect_filled(bar, 2.5, color.gamma_multiply(QUIET));
        }
    }

    /// A containment column with a glowing beam, a solid locator and a hollow peak marker beside it.
    fn quantum_column(&self, area: Rect, label: Option<&str>) {
        let area = area.shrink2(vec2(4.0, 2.0));
        let painter = &self.painter;
        let cut = 5.0;
        let outline = vec![
            area.left_top() + vec2(cut, 0.0),
            area.right_top() - vec2(cut, 0.0),
            area.right_top() + vec2(0.0, cut),
            area.right_bottom() - vec2(0.0, cut),
            area.right_bottom() - vec2(cut, 0.0),
            area.left_bottom() + vec2(cut, 0.0),
            area.left_bottom() - vec2(0.0, cut),
            area.left_top() + vec2(0.0, cut),
        ];
        painter.add(Shape::convex_polygon(
            outline,
            self.behind.lerp_to_gamma(self.track, 0.12),
            Stroke::new(1.0, self.track),
        ));
        let center = if label.is_some() {
            area.left() + 14.0
        } else {
            area.center().x - 4.0
        };
        let track = area.shrink2(vec2(0.0, 6.0));
        let at = |level: f32| track.bottom() - track.height() * level;
        for ([from, to], color) in self.zones() {
            let band =
                Rect::from_x_y_ranges(area.shrink2(vec2(3.0, 0.0)).x_range(), at(to)..=at(from));
            let painter = painter.with_clip_rect(band);
            painter.rect_filled(band, 0.0, color.gamma_multiply(0.11));
            for i in 0..12 {
                let x = band.left() - 7.0 + i as f32 * (band.width() + 7.0) / 11.0;
                let line = [pos2(x, band.bottom()), pos2(x + 7.0, band.top())];
                painter.line_segment(line, Stroke::new(0.8, color.gamma_multiply(0.35)));
            }
        }
        for tick in 0..=10_u8 {
            let level = f32::from(tick) / 10.0;
            let y = at(level);
            let major = tick % 5 == 0;
            let long = if major { 8.0 } else { 4.0 };
            let right = tick % 2 == 0;
            let ends = if right {
                [pos2(area.right() - long, y), pos2(area.right(), y)]
            } else {
                [pos2(area.left(), y), pos2(area.left() + long, y)]
            };
            let color = if major {
                self.track.lerp_to_gamma(self.mark, 0.42)
            } else {
                self.track
            };
            painter.line_segment(ends, Stroke::new(1.0, color));
        }
        painter.vline(center, track.y_range(), Stroke::new(1.0, self.track));
        if let Some(value) = self.value {
            let y = at(value);
            for (width, color) in chart::glow(2.2, self.fill) {
                painter.vline(center, y..=track.bottom(), Stroke::new(width, color));
            }
            painter.vline(center, y..=track.bottom(), Stroke::new(2.2, self.fill));
            painter.hline(
                center - 10.0..=center + 10.0,
                area.bottom() - 1.0,
                Stroke::new(1.8, self.fill),
            );
            painter.add(diamond(
                pos2(center, y),
                4.5,
                self.fill,
                Stroke::new(1.0, self.mark),
            ));
            if let Some(label) = label {
                let galley =
                    painter.layout_no_wrap(label.to_owned(), FontId::proportional(9.0), self.mark);
                let size = galley.size();
                if area.width() - (center - area.left()) >= size.x + 11.0 {
                    let left = center + 7.0;
                    let at = pos2(left, y - size.y * 0.5);
                    let tag = Rect::from_min_size(at, size).expand2(vec2(2.0, 1.0));
                    painter.rect(
                        tag,
                        2.0,
                        self.behind,
                        Stroke::new(0.8, self.fill),
                        eframe::egui::StrokeKind::Inside,
                    );
                    painter.galley(at, galley, self.mark);
                }
            }
        }
        if let Some(peak) = self.peak {
            let y = at(peak);
            let marker = if label.is_some() {
                center - 8.0
            } else {
                (center + 13.0).min(area.right() - 6.0)
            };
            let near = center + 5.0 * (marker - center).signum();
            painter.line_segment(
                [pos2(near, y), pos2(marker, y)],
                Stroke::new(0.9, self.mark),
            );
            painter.add(diamond(
                pos2(marker, y),
                3.1,
                self.behind,
                Stroke::new(1.0, self.mark),
            ));
        }
    }

    /// A shallow computation lattice whose discrete cells light in reading order.
    fn vector_cells(&self, area: Rect, branched: bool) {
        let pitch = if branched { 25.0 } else { 13.0 };
        let count = (area.width() / pitch).round().clamp(7.0, 48.0) as usize;
        let pitch = area.width() / count as f32;
        let half = vec2(pitch * 0.43, (pitch * 0.32).min(area.height() / 6.0));
        let slot = |level: f32| ((level * count as f32) as usize).min(count - 1);
        let current = self.value.map(slot);
        let peak = self.peak.map(slot);
        let centers = (0..count)
            .map(|index| {
                let x = area.left() + (index as f32 + 0.5) * pitch;
                let turn = match index % 6 {
                    1 | 2 => -1.0,
                    4 | 5 => 1.0,
                    _ => 0.0,
                };
                pos2(x, area.center().y + turn * half.y * 0.72)
            })
            .collect::<Vec<_>>();
        for pair in centers.windows(2) {
            self.painter
                .line_segment([pair[0], pair[1]], Stroke::new(1.0, self.track));
        }
        if branched {
            for (offset, direction) in [(count / 6, 1.0), (count / 2, -1.0), (count - 4, 1.0)] {
                let start = centers[offset];
                let end = centers[(offset + 3).min(count - 1)];
                let one = pos2(start.x + pitch, area.center().y + direction * half.y * 2.5);
                let two = one + vec2(pitch, 0.0);
                self.painter.add(Shape::line(
                    vec![start, one, two, end],
                    Stroke::new(1.0, self.track),
                ));
                for center in [one, two] {
                    self.painter.add(Shape::convex_polygon(
                        hexagon(center, half * 0.78),
                        self.behind,
                        Stroke::new(1.0, self.track),
                    ));
                }
            }
        }
        for (index, center) in centers.into_iter().enumerate() {
            let level = (index as f32 + 0.5) / count as f32;
            let track = self.unlit(level);
            let locator = Some(index) == current;
            let active = current.is_some_and(|current| index < current)
                || locator && self.value.is_some_and(|value| value > 0.0);
            let size = if locator { half * 1.18 } else { half };
            let fill = if active {
                self.fill.gamma_multiply(if locator { 0.48 } else { 0.76 })
            } else {
                self.behind.lerp_to_gamma(track, 0.13)
            };
            let edge = if active || locator { self.fill } else { track };
            let stroke = Stroke::new(if locator { 2.0 } else { 1.0 }, edge);
            self.painter
                .add(Shape::convex_polygon(hexagon(center, size), fill, stroke));
            if Some(index) == peak && !locator {
                let corners = hexagon(center, size);
                for (one, two) in corners.iter().zip(corners.iter().cycle().skip(1)) {
                    let points = [one.lerp(*two, 0.12), one.lerp(*two, 0.74)];
                    self.painter
                        .line_segment(points, Stroke::new(1.3, self.mark));
                }
            } else if Some(index) == peak {
                let center = center - vec2(0.0, size.y + 3.0);
                self.painter.add(diamond(
                    center,
                    2.5,
                    self.behind,
                    Stroke::new(1.1, self.mark),
                ));
            }
        }
    }

    /// The recent levels as a ribbon, which is wider where they are higher. It ends at the current one.
    fn pulse_ribbon(&self, area: Rect, recent: &[Option<f32>]) {
        const FOLDS: usize = 6;
        const HALF: f32 = 0.08;
        // Its upper edge and the mark of the peak stay inside, also at full scale.
        let mut area = area.shrink2(vec2(5.0, 3.0));
        area.min.y += 4.0 + HALF * area.height();
        let half = |level: f32| 1.0 + HALF * area.height() * level;
        let painter = &self.painter;
        let y = |level: f32| area.bottom() - area.height() * level;
        let last = recent.len().saturating_sub(1).max(1) as f32;
        let x = |at: f32| area.left() + area.width() * at / last;
        painter.hline(area.x_range(), y(0.0), Stroke::new(1.0, self.track));
        for ([from, _], color) in self.zones() {
            let ends = [pos2(area.left(), y(from)), pos2(area.right(), y(from))];
            let line = Stroke::new(1.0, color.gamma_multiply(0.6));
            painter.extend(Shape::dashed_line(&ends, line, 2.0, 4.0));
        }
        let known: Vec<(usize, f32)> = recent
            .iter()
            .enumerate()
            .filter_map(|(at, level)| Some((at, (*level)?)))
            .collect();
        for run in known.chunk_by(|one, next| one.0 + 1 == next.0) {
            let mut line = Vec::with_capacity(run.len() * FOLDS);
            for pair in run.windows(2) {
                for step in 0..FOLDS {
                    let t = step as f32 / FOLDS as f32;
                    let eased = t * t * (3.0 - 2.0 * t);
                    line.push((x(pair[0].0 as f32 + t), lerp(pair[0].1..=pair[1].1, eased)));
                }
            }
            line.extend(run.last().map(|(at, level)| (x(*at as f32), *level)));
            let mut band = Mesh::default();
            let mut edges = [Vec::new(), Vec::new()];
            for (at, (x, level)) in line.into_iter().enumerate() {
                let half = half(level);
                for (side, strength) in [(-1.0, 0.45), (1.0, 0.11)] {
                    let point = pos2(x, y(level) + side * half);
                    edges[usize::from(side > 0.0)].push(point);
                    band.colored_vertex(point, self.fill.gamma_multiply(strength));
                }
                if at > 0 {
                    let at = 2 * at as u32;
                    band.add_triangle(at - 2, at - 1, at);
                    band.add_triangle(at - 1, at + 1, at);
                }
            }
            painter.add(band);
            let [above, below] = edges;
            painter.add(Shape::line(above, Stroke::new(1.2, self.fill)));
            let quiet = self.fill.gamma_multiply(0.75);
            painter.add(Shape::line(below, Stroke::new(1.0, quiet)));
        }
        // The latest of equal peaks.
        let highest = known.iter().max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((at, level)) = highest.filter(|_| self.peak.is_some()) {
            let above = y(*level) - half(*level) - 3.0;
            painter.circle(
                pos2(x(*at as f32), above),
                2.5,
                self.behind,
                Stroke::new(1.1, self.mark),
            );
        }
        if let Some(value) = self.value {
            let point = pos2(area.right(), y(value));
            painter.circle_filled(point, 6.0, self.fill.gamma_multiply(0.22));
            painter.circle(point, 3.5, self.mark, Stroke::new(1.6, self.fill));
        }
    }

    fn calibration(&self, area: Rect) {
        let area = area.shrink2(vec2(5.0, 0.0));
        let painter = &self.painter;
        painter.hline(
            area.x_range(),
            area.center().y,
            Stroke::new(1.0, self.track),
        );
        for i in 0..=10 {
            let x = area.left() + area.width() * i as f32 / 10.0;
            let mark = if i % 5 == 0 { self.mark } else { self.track };
            painter.vline(x, area.y_range(), Stroke::new(1.0, mark));
        }
    }

    fn instrument(&self, style: Gauges, area: Rect, unit: Unit, ceiling: f64) {
        if style == Gauges::Reactor {
            self.reactor(area);
        } else {
            self.vu(area, unit, ceiling);
        }
    }

    /// Both wings have the scale, from the hub outward. The core grows with the value.
    fn reactor(&self, area: Rect) {
        let p = &self.painter;
        let c = area.center();
        let r = (area.height() * 0.45).min(area.width() * 0.38);
        let span = area.width() * 0.5 - r - 7.0;
        let count = (span / 5.0).floor().max(1.0);
        for sign in [-1.0, 1.0] {
            let at = |t: f32| c + vec2(sign * (r + 4.0 + t * span), 0.0);
            if span >= 5.0 {
                for i in 0..count as usize {
                    let t = (i as f32 + 0.5) / count;
                    let d = vec2(sign * 2.0, 4.0 + 10.0 * (1.0 - t));
                    let color = if self.value.is_some_and(|v| v >= t) {
                        self.fill
                    } else {
                        self.unlit(t)
                    };
                    p.line_segment([at(t) - d, at(t) + d], Stroke::new(2.6, color));
                }
                if let Some(peak) = self.peak.filter(|_| sign > 0.0) {
                    self.peak_at(at(peak) - vec2(0.0, 17.0));
                }
            }
        }
        p.circle_stroke(c, r * 0.69, Stroke::new(1.0, self.track));
        for i in 0..12 {
            let start = i as f32 / 12.0 - 0.25;
            let end = start + 0.068;
            p.add(round(c, r, [start, end], Stroke::new(3.0, self.track)));
        }
        if let Some(v) = self.value {
            let size = r * (0.12 + 0.4 * v);
            // From inside the ball, whose edge is soft.
            p.add(halo(
                c,
                [size - 1.0, size + 7.0],
                self.fill.gamma_multiply(0.45),
            ));
            p.add(ball(c, size, self.fill, 0.0));
            // It shines by itself too.
            p.add(halo(c, [0.0, size * 0.8], relief(0.35)));
        }
    }

    fn vu(&self, area: Rect, unit: Unit, ceiling: f64) {
        let w = area.width().min(134.0);
        let face = Rect::from_center_size(area.center(), vec2(w, area.height()));
        let ink = Color32::from_rgb(54, 34, 14);
        let red = Color32::from_rgb(194, 44, 12);
        let painter = &self.painter;
        painter.rect_filled(face, 5, ink);
        painter.rect_filled(face.shrink(1.5), 4, Color32::from_rgb(205, 167, 113));
        // The bevel, lit from above.
        for (y, light) in [(face.top() + 2.0, 0.6), (face.bottom() - 2.0, -0.35)] {
            let line = Stroke::new(1.0, relief(light));
            painter.hline(face.x_range().shrink(5.0), y, line);
        }
        painter.rect_filled(face.shrink(3.0), 3, Color32::from_rgb(255, 237, 190));
        // The face lies deeper than its frame, which casts a shadow on it.
        let deep = face.shrink(3.5);
        painter.add(sheet(1, 4, |across, down| {
            let shadow = -0.32 * (1.0 - down).powi(2);
            (
                deep.min + vec2(deep.width() * across, 9.0 * down),
                relief(shadow),
            )
        }));
        // The reflection in the glass, which gets weaker on its way down. Below the scale, which stays readable.
        painter.add(sheet(1, 1, |across, down| {
            let x = deep.width() * (0.12 + 0.2 * across - 0.1 * down);
            let at = deep.min + vec2(x, deep.height() * down);
            (at, relief(0.4 * (1.0 - down)))
        }));
        let pivot = face.center_bottom() - vec2(0.0, 6.0);
        let at = |level: f32, r: f32| {
            let a = (level - 0.5) * 2.1;
            pivot + vec2(a.sin() * w * 0.44, -a.cos() * area.height() * 0.59) * r
        };
        let scale = format::short(unit.text(ceiling));
        let full = leading(&scale);
        // The unit has a corner of the face, as it does not fit beside the last number.
        let digits = scale.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
        painter.text(
            face.right_bottom() - vec2(8.0, 6.0),
            Align2::RIGHT_BOTTOM,
            digits.trim(),
            FontId::proportional(8.0),
            ink,
        );
        for i in 0..=20_u8 {
            let t = f32::from(i) / 20.0;
            let color = if self.limits.is_some_and(|[warning, _]| t >= warning) {
                red
            } else {
                ink
            };
            let major = i % 4 == 0;
            let stroke = Stroke::new(1.0, color);
            painter.line_segment([at(t, 1.0), at(t, if major { 1.15 } else { 1.08 })], stroke);
            if i > 0 {
                painter.line_segment([at(t - 0.05, 1.0), at(t, 1.0)], stroke);
            }
            if major && w >= VU_LABELS {
                painter.text(
                    at(t, 1.0) - vec2(0.0, 10.5),
                    Align2::CENTER_CENTER,
                    format!("{:.1}", full * f64::from(i) / 20.0).trim_end_matches(".0"),
                    FontId::proportional(8.0),
                    color,
                );
            }
        }
        if let Some(p) = self.peak {
            painter.add(diamond(
                at(p, 0.8),
                3.0,
                Color32::TRANSPARENT,
                Stroke::new(1.3, ink),
            ));
        }
        if let Some(v) = self.value {
            let ends = [pivot, at(v, 1.04)];
            self.needle_shadow(ends);
            painter.line_segment(ends, Stroke::new(2.0, red));
        }
        painter.add(ball(pivot, 4.0, ink, 0.0));
    }

    fn arc(&self, arc: &Arc, segmented: bool) {
        let raised = self.reflection != Reflection::None;
        if raised {
            // The shadow of the upper edge of the groove that the scale lies in.
            let groove = Arc {
                center: arc.center - vec2(0.0, 0.8),
                thickness: arc.thickness + 1.5,
                ..*arc
            };
            let shadow = shade(self.track, -0.5);
            self.painter.add(groove.line(0.0, 1.0, shadow));
        }
        if segmented {
            // Gaps of about two points between the smoothed ends.
            let gap = 1.4 / (PI * arc.radius.x);
            for (index, color) in self.segments(SEGMENTS) {
                let from = f32::from(index) / f32::from(SEGMENTS);
                let to = f32::from(index + 1) / f32::from(SEGMENTS);
                self.painter.add(arc.line(from + gap, to - gap, color));
                if raised && index < lit_segments(self.value, SEGMENTS) {
                    self.painter
                        .add(arc.surface(from + gap, to - gap, self.reflection));
                }
            }
        } else {
            self.painter.add(arc.line(0.0, 1.0, self.track));
            // Outside, so that a zone does not look like a part of the value.
            let edge = Arc {
                radius: arc.radius + Vec2::splat(arc.thickness / 2.0 + 1.5),
                thickness: 1.5,
                ..*arc
            };
            for ([from, to], color) in self.zones() {
                self.painter.add(edge.line(from, to, color));
            }
            if let Some(value) = self.value.filter(|value| *value > 0.0) {
                self.painter.add(arc.line(0.0, value, self.fill));
                if raised {
                    self.painter.add(arc.surface(0.0, value, self.reflection));
                }
            }
        }
        if let Some(peak) = self.peak {
            self.peak_at(arc.at(peak, 5.0 + arc.thickness / 2.0));
        }
        // It would be a flat spot on a raised scale, which only needs it where nothing is lit.
        if let Some(value) = self.value.filter(|value| !raised || *value == 0.0) {
            self.painter
                .circle_filled(arc.at(value, 0.0), 2.4, self.fill);
        }
    }

    /// The value as a moon on its way around a planet, with a tail that gets wider toward it, the peak as an empty
    /// mark, and the last thirty seconds as a fading inner trail. The outer colored sectors explain where warning and
    /// critical load begin.
    fn orbit(&self, center: Pos2, scale: f32, recent: impl ExactSizeIterator<Item = Option<f32>>) {
        let radius = 30.0 * scale;
        let painter = &self.painter;
        let arc = |radius, from, to, width, color| {
            round(
                center,
                radius,
                [turn(from), turn(to)],
                Stroke::new(width, color),
            )
        };
        let planet = self.fill.lerp_to_gamma(self.track, 0.35);
        let light = self.fill.gamma_multiply(0.22);
        painter.add(halo(center, [13.0 * scale, 25.0 * scale], light));
        painter.add(ball(center, 13.0 * scale, planet, 0.1));
        painter.add(arc(radius, 0.0, 1.0, 1.2, self.track));
        for tick in 0..=20_u8 {
            let at = turn(f32::from(tick) / 20.0);
            let end = if tick % 5 == 0 { 4.0 } else { 2.0 };
            let ends = [0.0, end].map(|out| around(center, 34.5 * scale + out, at));
            painter.line_segment(ends, Stroke::new(1.0, self.track));
        }
        self.zone_ring(center, 33.5 * scale, turn);
        for (point, strength, size) in orbit_trail(center, 23.0 * scale, recent) {
            painter.circle_filled(point, size, self.fill.gamma_multiply(strength));
        }
        if let Some(value) = self.value {
            let fill = self.fill;
            painter.add(band(
                center,
                radius,
                [turn(0.0), turn(value)],
                |along| 1.5 + 3.5 * along * along,
                |along| fill.gamma_multiply(0.3 + 0.7 * along),
            ));
            let moon = around(center, radius, turn(value));
            painter.add(halo(moon, [4.0, 10.0], fill.gamma_multiply(0.4)));
            painter.add(ball(moon, 5.5, fill, 0.0));
        }
        if let Some(peak) = self.peak {
            self.peak_at(around(center, 38.0 * scale, turn(peak)));
        }
    }

    /// The value as a ring of light around a black hole, and as the brightness of the disc that circles it. Gravity
    /// bends the light of the far half of the disc over the hole. The side that comes closer is brighter.
    fn black_hole(&self, center: Pos2, scale: f32) {
        let hole = 17.0 * scale;
        let painter = &self.painter;
        let light = 0.7 + 0.3 * self.value.unwrap_or(0.0);
        let glow = self.accent;
        let hot = shade(glow, if self.light() { 0.4 } else { 0.8 });
        let color = |across: f32, out: f32, strength: f32| {
            let side = 0.7 - 0.3 * across;
            let color = hot.lerp_to_gamma(glow, (1.4 * out).min(1.0));
            color.gamma_multiply(strength * light * side * (1.0 - out * out))
        };
        let lean = |offset: Vec2| center + Rot2::from_angle(-0.2) * offset;
        painter.add(halo(
            center,
            [hole, 40.0 * scale],
            glow.gamma_multiply(0.22 * light),
        ));
        painter.add(sheet(36, 5, |along, out| {
            let way = Vec2::angled(PI * (1.0 + along));
            (
                lean(way * (hole + 10.0 * scale * out)),
                color(way.x, out, 0.95),
            )
        }));
        painter.circle_filled(center, hole, Color32::BLACK);
        painter.circle_stroke(center, hole, Stroke::new(1.0, hot.gamma_multiply(light)));

        let radius = 32.5 * scale;
        let full = [turn(0.0), turn(1.0)];
        painter.add(round(center, radius, full, Stroke::new(1.5, self.track)));
        self.zone_ring(center, radius + 3.0 * scale, turn);
        if let Some(value) = self.value.filter(|value| *value > 0.0) {
            self.lit(center, radius, value, 4.0);
        }
        // The near half, which hides a part of the hole. Its first row is the soft edge.
        painter.add(sheet(36, 8, |along, out| {
            let way = Vec2::angled(PI * along);
            let part = out * 13.0 * scale;
            let at = vec2(way.x * (hole + part), way.y * (3.0 * scale + 0.65 * part));
            let lane = 0.88 + 0.12 * (19.0 * out).sin();
            let strength = if out == 0.0 { 0.0 } else { lane };
            (lean(at), color(way.x, out, strength))
        }));
        if let Some(peak) = self.peak {
            self.peak_at(around(center, 38.0 * scale, turn(peak)));
        }
    }

    /// The value as the lit rays around a dark moon in front of the sun, whose edge has the color of the resource.
    fn corona(&self, center: Pos2, scale: f32) {
        const RAYS: u8 = 54;
        let edge = 15.0 * scale;
        let [near, far] = self.aurora;
        let painter = &self.painter;
        for tick in 0..=40_u8 {
            let long = if tick % 10 == 0 { 3.5 } else { 1.8 };
            let at = turn(f32::from(tick) / 40.0);
            let ends = [0.0, long].map(|out| around(center, 36.0 * scale + out, at));
            painter.line_segment(ends, Stroke::new(1.0, self.track));
        }
        self.zone_ring(center, 35.0 * scale, turn);
        if let Some(value) = self.value.filter(|value| *value > 0.0) {
            let steps = (48.0 * value).ceil() as u16;
            painter.add(sheet(steps, 1, |along, out| {
                let color = if out > 0.0 {
                    Color32::TRANSPARENT
                } else {
                    near.gamma_multiply(0.5)
                };
                let at = around(center, edge + 15.0 * scale * out, turn(value * along));
                (at, color)
            }));
            for ray in 0..RAYS {
                let index = f32::from(ray);
                // The last one grows until the next one begins.
                let lit = (value * f32::from(RAYS) - index).clamp(0.0, 1.0);
                // A few long streamers among the short rays.
                let (length, wide) = if ray % 7 == 3 {
                    (20.0, 2.8)
                } else {
                    (12.5 + 3.5 * (index * 1.3).sin(), 1.7)
                };
                let length = length * lit * scale;
                if length < 1.0 {
                    continue;
                }
                let at = turn((index + 0.5) / f32::from(RAYS));
                for (step, narrow) in (0_u8..).zip([1.0, 0.75, 0.45]) {
                    let ends = [step, step + 1]
                        .map(|step| around(center, edge + length * f32::from(step) / 3.0, at));
                    let color = near.lerp_to_gamma(far, f32::from(step) / 2.0);
                    painter.line_segment(ends, Stroke::new(wide * narrow, color));
                }
            }
        }
        let moon = shade(
            self.behind.to_opaque(),
            if self.light() { -0.2 } else { -0.3 },
        );
        painter.add(ball(center, edge, moon, 0.0));
        painter.circle_stroke(center, edge, Stroke::new(2.0, self.fill));
        if let Some(peak) = self.peak {
            self.peak_at(around(center, 37.0 * scale, turn(peak)));
        }
    }

    /// The value as the length of a folded ribbon of light from below, with a curtain of rays above it.
    fn ribbon(&self, center: Pos2, scale: f32) {
        // How high the light reaches, its color and how strong it is there.
        let [far, near] = self.aurora;
        let rows = [(0.0, near, 0.75), (0.2, near, 0.5), (0.55, far, 0.4)];
        let path = folds(center, scale);
        let painter = &self.painter;
        painter.add(Shape::line(path.clone(), Stroke::new(1.5, self.track)));
        for ([from, to], color) in self.zones() {
            let line = Stroke::new(1.5, color.gamma_multiply(0.75));
            painter.add(Shape::line(part_of(&path, from, to), line));
        }
        if let Some(value) = self.value.filter(|value| *value > 0.0) {
            let lit = first_part(&path, value);
            let last = lit.len() - 1;
            // From the end, which is farthest away, so that near folds cover far ones.
            painter.add(sheet(last as u16, 3, |back, up| {
                let index = ((1.0 - back) * last as f32).round() as usize;
                let side = lit[(index + 1).min(last)] - lit[index.saturating_sub(1)];
                // A fold that is seen from its edge is darker.
                let facing = side.x.abs() / (side.x.abs() + side.y.abs()).max(f32::EPSILON);
                let ray = index as f32;
                let strength = (0.4 + 0.6 * facing) * (0.8 + 0.2 * (1.9 * ray).sin());
                let away = index as f32 / path.len() as f32;
                let high = (20.0 - 7.0 * away) * (0.85 + 0.15 * (0.9 * ray).sin());
                let (part, color) = match rows.get((up * 3.0).round() as usize) {
                    Some((part, color, light)) => (*part, color.gamma_multiply(light * strength)),
                    None => (1.0, Color32::TRANSPARENT),
                };
                (lit[index] - vec2(0.0, high * scale * part), color)
            }));
            let below = lit.iter().map(|point| *point + vec2(0.0, 1.5)).collect();
            painter.add(Shape::line(
                below,
                Stroke::new(3.0, Color32::from_black_alpha(70)),
            ));
            let now = lit[last];
            painter.add(Shape::line(lit, Stroke::new(3.0, near)));
            painter.add(halo(now, [3.0, 8.0], self.fill.gamma_multiply(0.5)));
            painter.add(ball(now, 4.0, self.fill, 0.0));
        } else if self.value.is_some() {
            painter.add(ball(path[0], 4.0, self.fill, 0.0));
        }
        if let Some(&[.., before, end]) = self.peak.map(|peak| first_part(&path, peak)).as_deref() {
            let across = 5.5 * (end - before).normalized().rot90();
            self.peak_at(end + across);
        }
    }

    /// The value as a needle over a half circle of ticks, which are lit up to it.
    fn geiger(&self, center: Pos2) {
        let arc = Arc {
            center,
            radius: Vec2::splat(31.0),
            thickness: 2.0,
        };
        let metal = self.reflection == Reflection::Metal;
        if metal {
            // A sunken dial: the shadow of its upper edge, and light on the lower one.
            self.painter.add(sheet(36, 6, |along, out| {
                let shadow = 0.12 + 0.4 * out.powi(4);
                (arc.at(along, 34.0 * out - 31.0), relief(-shadow))
            }));
            let rim = Arc {
                radius: Vec2::splat(34.0),
                thickness: 1.2,
                ..arc
            };
            self.painter.add(rim.line(0.0, 1.0, relief(-0.5)));
            let floor = [arc.at(0.0, 3.0), arc.at(1.0, 3.0)];
            self.painter
                .line_segment(floor, Stroke::new(1.0, relief(0.25)));
        }
        for tick in 0..=20_u8 {
            let level = f32::from(tick) / 20.0;
            let long = if tick % 5 == 0 { 9.0 } else { 5.0 };
            let lit = self.value.is_some_and(|value| level <= value);
            let color = if lit { self.fill } else { self.unlit(level) };
            let ends = [arc.at(level, 0.0), arc.at(level, -long)];
            self.painter
                .line_segment(ends, Stroke::new(arc.thickness, color));
        }
        if let Some(peak) = self.peak {
            self.peak_at(arc.at(peak, 5.0));
        }
        if let Some(value) = self.value {
            let ends = [center, arc.at(value, -8.0)];
            if metal {
                self.needle_shadow(ends);
            }
            self.painter.line_segment(ends, Stroke::new(2.0, self.mark));
            if metal {
                self.painter.add(ball(center, 5.0, self.accent, 0.0));
            } else {
                self.painter.circle_filled(center, 3.5, self.mark);
            }
        }
    }

    /// The shadow of a needle on the dial behind it.
    fn needle_shadow(&self, ends: [Pos2; 2]) {
        let ends = ends.map(|end| end + vec2(1.4, 1.8));
        self.painter
            .line_segment(ends, Stroke::new(2.2, relief(-0.35)));
    }

    /// The value as a raised band in a groove, and the recent levels as rays around it.
    fn rings(&self, center: Pos2, radius: f32, recent: impl ExactSizeIterator<Item = Option<f32>>) {
        // Thinner in the small picture of a theme, where the number needs the room.
        let wide = 0.19 * radius;
        let middle = 0.75 * radius;
        let last = (recent.len() - 1) as f32;
        for (index, level) in recent.enumerate() {
            let Some(level) = level else { continue };
            let at = turn(index as f32 / last);
            let ends = [5.5, 4.5 - 4.5 * level].map(|by| around(center, radius - by, at));
            let line = Stroke::new(1.5, self.fill.gamma_multiply(0.6));
            self.painter.line_segment(ends, line);
        }
        // The shadow of the upper edge falls into the groove.
        for (down, width, color) in [
            (0.0, wide + 1.5, shade(self.track, -0.4)),
            (0.8, wide, self.track),
        ] {
            let center = center + vec2(0.0, down);
            for end in [0.0, 1.0] {
                let end = around(center, middle, turn(end));
                self.painter.circle_filled(end, width / 2.0, color);
            }
            let full = [turn(0.0), turn(1.0)];
            let line = Stroke::new(width, color);
            self.painter.add(round(center, middle, full, line));
        }
        self.zone_ring(center, middle + 0.5 * wide + 1.5, turn);
        if let Some(value) = self.value.filter(|value| *value > 0.0) {
            self.lit(center, middle, value, wide);
            let shine = [turn(0.0), turn(value)];
            self.painter.add(band(
                center,
                middle + 0.22 * wide,
                shine,
                |_| 1.5,
                |along| Color32::from_white_alpha((20.0 + 90.0 * along) as u8),
            ));
        }
        if let Some(peak) = self.peak {
            self.peak_at(around(center, radius + 1.0, turn(peak)));
        }
    }

    /// The value as raised keys in a groove, the current one longer than the others.
    fn vector(&self, center: Pos2, radius: f32) {
        const KEYS: u8 = 40;
        // Shorter keys in the small picture of a theme, where the number needs the room.
        let long = radius / 42.0;
        let painter = &self.painter;
        let groove = |inwards, width, color| {
            let part = [turn(-0.02), turn(1.02)];
            let line = Stroke::new(width, color);
            painter.add(round(center, radius - inwards, part, line));
        };
        let track = self.track;
        groove(7.5 * long, 13.0 * long, track.gamma_multiply(0.4));
        groove(
            1.0,
            1.2,
            shade(track, if self.light() { -0.2 } else { 0.2 }),
        );
        let lit = self
            .value
            .map_or(0, |value| (value * f32::from(KEYS)).round() as u8);
        for key in 0..KEYS {
            let at = turn((f32::from(key) + 0.5) / f32::from(KEYS));
            let inner = if key + 1 == lit { 14.5 } else { 11.5 } * long;
            // Narrower toward the center, as the space between two is.
            let corners = [
                (inner, -0.0044),
                (2.5, -0.0062),
                (2.5, 0.0062),
                (inner, 0.0044),
            ];
            let corners = corners.map(|(by, side)| around(center, radius - by, at + side));
            if key >= lit {
                let empty = self.unlit((f32::from(key) + 0.5) / f32::from(KEYS));
                self.solid(corners.to_vec(), empty);
                continue;
            }
            let shadow = corners.map(|corner| corner + vec2(0.9, 1.4));
            self.solid(shadow.to_vec(), Color32::from_black_alpha(70));
            self.solid(corners.to_vec(), self.fill);
            let edge = Stroke::new(0.8, Color32::from_white_alpha(120));
            painter.line_segment([corners[0], corners[1]], edge);
        }
        if let Some(peak) = self.peak {
            self.peak_at(around(center, radius + 2.0, turn(peak)));
        }
    }

    /// The lit part of a scale around a circle, brighter toward its rounded end, which casts a shadow on what is left.
    fn lit(&self, center: Pos2, radius: f32, value: f32, width: f32) {
        let painter = &self.painter;
        let part = [turn(0.0), turn(value)];
        // On a light background, a glow looks like a blurred edge. A short one would only show its square ends.
        if !self.light() {
            let strength = (value / 0.2).min(1.0);
            for (width, color) in chart::glow(0.6 * width, self.fill.gamma_multiply(strength)) {
                painter.add(round(center, radius, part, Stroke::new(width, color)));
            }
        }
        let [from, to] = [self.fill.lerp_to_gamma(self.track, 0.4), self.fill];
        let [start, end] = part.map(|turn| around(center, radius, turn));
        painter.circle_filled(start, width / 2.0, from);
        painter.add(band(
            center,
            radius,
            part,
            |_| width,
            |along| from.lerp_to_gamma(to, along),
        ));
        let ahead = around(center, radius, turn(value) + 0.008);
        painter.circle_filled(ahead, width / 2.0 + 1.0, Color32::from_black_alpha(80));
        painter.circle_filled(end, width / 2.0, to);
        painter.circle_filled(end, width / 5.0, Color32::WHITE);
    }

    /// Whether the background is light.
    fn light(&self) -> bool {
        self.mark.intensity() < 0.5
    }

    /// The value as light that runs around the gauge from the lower left, along the bottom first. Around a wide one,
    /// half of the scale would look like all of it, so there it only runs along the bottom.
    fn trail(&self, area: Rect) {
        let line = Stroke::new(1.0, self.track);
        let inside = eframe::egui::StrokeKind::Middle;
        self.painter.rect(area, 0, self.behind, line, inside);
        let along = |level: f32| {
            if area.width() < WIDE {
                along(area, level)
            } else {
                first_part(&[area.left_bottom(), area.right_bottom()], level)
            }
        };
        let whole = along(1.0);
        for ([from, to], color) in self.zones() {
            let line = Stroke::new(1.5, color.gamma_multiply(0.75));
            self.painter
                .add(Shape::line(part_of(&whole, from, to), line));
        }
        if let Some(value) = self.value.filter(|value| *value > 0.0) {
            let path = along(value);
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
            let path = along(peak);
            let [.., before, at] = path[..] else { return };
            let across = 4.0 * (at - before).normalized().rot90();
            self.peak_at(at + across);
        }
    }

    /// A column of blocks, of which the value lights some.
    fn blocks(&self, area: Rect) {
        let count = f32::from(BLOCKS);
        let pitch = (area.height() + 2.0) / count;
        let at = |level: f32| (level * count).ceil().clamp(0.0, count) as u8;
        let peak = self.peak.map(|peak| at(peak).max(1) - 1);
        for index in 0..BLOCKS {
            let bottom = area.bottom() - f32::from(index) * pitch;
            let block = Rect::from_x_y_ranges(area.x_range(), bottom - pitch + 2.0..=bottom);
            let empty = self.unlit((f32::from(index) + 0.5) / count);
            self.painter.rect_filled(block, 0, empty);
            let lit = lit_part(self.value, index, BLOCKS);
            if lit > 0.0 {
                let part = block.with_min_y(block.bottom() - block.height() * lit);
                self.painter.rect_filled(part, 0, self.fill);
            }
            if Some(index) == peak {
                self.peak_at(block.right_center() - vec2(3.0, 0.0));
            }
        }
    }

    /// The value on a curved scale in a frame on the left, and the peak on a thinner one on the right, around the number.
    fn cockpit(&self, center: Pos2) {
        const PARTS: u8 = 14;
        // How far each scale reaches above and below the middle, as a part of a turn.
        const REACH: f32 = 0.08;
        let well = if self.light() {
            self.track.lerp_to_gamma(Color32::WHITE, 0.5)
        } else {
            shade(self.behind.to_opaque(), -0.5)
        };
        let metal = shade(self.track, if self.light() { -0.2 } else { 0.35 });
        for (side, radius, wide, level) in
            [(-1.0, 50.0, 11.0, self.value), (1.0, 52.0, 5.0, self.peak)]
        {
            let turn = |level: f32| side * (0.25 + REACH - 2.0 * REACH * level);
            let between = |from: f32, to: f32| {
                let [from, to] = [turn(from), turn(to)];
                [from.min(to), from.max(to)]
            };
            let scale = |out: f32, part, width: f32, color| {
                let line = Stroke::new(width, color);
                self.painter.add(round(center, radius + out, part, line));
            };
            scale(0.0, between(-0.03, 1.03), wide + 3.0, well);
            let frame = |down: f32| {
                let half = wide / 2.0 + 2.0;
                let edge = |out: f32, back: bool| {
                    (0..=12_u8).map(move |step| {
                        let step = f32::from(if back { 12 - step } else { step });
                        let at = turn(-0.04 + 1.08 * step / 12.0);
                        around(center, radius + out, at) + vec2(0.0, down)
                    })
                };
                edge(half, false)
                    .chain(edge(-half, true))
                    .collect::<Vec<_>>()
            };
            let shadow = Stroke::new(1.6, Color32::from_black_alpha(90));
            self.painter.add(Shape::closed_line(frame(1.2), shadow));
            self.painter
                .add(Shape::closed_line(frame(0.0), Stroke::new(1.2, metal)));

            let count = f32::from(PARTS);
            for part in 0..PARTS {
                let index = f32::from(part);
                let ends = between((index + 0.16) / count, (index + 0.84) / count);
                let middle = (index + 0.5) / count;
                let zone = self.zone(middle);
                let empty = zone.map(|zone| zone.gamma_multiply(QUIET));
                let empty = empty.filter(|_| side < 0.0).unwrap_or(self.track);
                scale(0.0, ends, wide, empty);
                let lit = lit_part(level, part, PARTS);
                if lit <= 0.0 {
                    continue;
                }
                let ends = between((index + 0.16) / count, (index + 0.16 + 0.68 * lit) / count);
                let color = if side < 0.0 {
                    zone.unwrap_or(self.fill)
                } else {
                    self.fill.gamma_multiply(0.6)
                };
                scale(0.0, ends, wide, color);
                if side < 0.0 {
                    scale(0.32 * wide, ends, 1.8, Color32::from_white_alpha(100));
                    scale(-0.38 * wide, ends, 2.2, Color32::from_black_alpha(60));
                }
            }
            let Some(level) = level else { continue };
            let at = turn(level);
            let outside = radius + wide / 2.0 + 3.0;
            if side < 0.0 {
                let arrow = [(0.0, 0.0), (5.5, 0.009), (5.5, -0.009)];
                let arrow = arrow.map(|(out, by)| around(center, outside + out, at + by));
                self.solid(arrow.to_vec(), self.mark);
            } else {
                self.peak_at(around(center, outside + 2.5, at));
            }
        }
    }

    /// The value as the liquid in a tube. `top` is the middle of its upper end.
    fn thermometer(&self, top: Pos2) {
        const HIGH: f32 = 50.0;
        let bulb = top + vec2(0.0, HIGH + 9.0);
        let at = |level: f32| top.y + HIGH * (1.0 - level);
        let column = |from: f32, to: f32, wide: f32| {
            let corners = [pos2(top.x - wide / 2.0, from), pos2(top.x + wide / 2.0, to)];
            Rect::from_two_pos(corners[0], corners[1])
        };
        let painter = &self.painter;
        painter.rect_filled(column(top.y - 4.0, bulb.y, 10.0), 5, self.track);
        painter.circle_filled(bulb, 11.0, self.track);
        for tick in 0..=4_u8 {
            let long = if tick % 2 == 0 { 6.0 } else { 3.0 };
            let y = at(f32::from(tick) / 4.0);
            let line = Stroke::new(1.0, self.track);
            painter.hline(top.x + 9.0..=top.x + 9.0 + long, y, line);
        }
        for ([from, to], color) in self.zones() {
            painter.vline(top.x + 7.0, at(to)..=at(from), Stroke::new(1.5, color));
        }
        if let Some(value) = self.value {
            painter.rect_filled(column(at(value), bulb.y, 6.0), 3, self.fill);
            painter.add(ball(bulb, 9.0, self.fill, 0.0));
        }
        // The tube is round, and its glass has a reflection.
        painter.add(sheet(8, 8, |across, down| {
            let side = 2.0 * across - 1.0;
            // More rows near the upper end, which is a half circle.
            let below = (bulb.y - 4.0 - top.y) * down * down;
            let cap = (1.0 - below / 5.0).max(0.0);
            let half = 4.7 * (1.0 - cap * cap).sqrt();
            let light = 0.8 * lit([side, 0.0]) - 0.45;
            let at = pos2(top.x + half * side, top.y - 4.0 + below);
            (at, relief(light))
        }));
        let shine = [top + vec2(-2.4, -1.0), pos2(top.x - 2.4, bulb.y - 11.0)];
        painter.line_segment(shine, Stroke::new(1.0, relief(0.4)));
        if let Some(peak) = self.peak {
            self.peak_at(pos2(top.x - 8.0, at(peak)));
        }
    }

    /// The blades of a fan, which the value lights one after the other, clockwise from the top.
    fn turbine(&self, center: Pos2, scale: f32) {
        let radius = (TURBINE - 4.0) * scale;
        let count = f32::from(BLADES);
        // The duct: a ring that is darker where it turns away from the light.
        self.painter.add(band(
            center,
            radius + 1.2 * scale,
            [0.0, 1.0],
            |_| 1.8 * scale,
            |turn| {
                // It faces inward, so that its lower right side is the bright one.
                let way = around(Pos2::ZERO, 1.0, turn);
                shade(self.track, 0.16 * way.x + 0.19 * way.y - 0.2)
            },
        ));
        self.zone_ring(center, radius + 1.2 * scale, |level| level);
        for blade in 0..BLADES {
            let at = |radius, by: f32| around(center, radius, (f32::from(blade) + by) / count);
            // Swept back, and convex, as the painter needs it.
            let edge = [0.2, 0.42, 0.64, 0.86].map(|by| at(radius, by));
            let mut shape = vec![at(9.0 * scale, 0.0)];
            shape.extend(edge);
            shape.push(at(9.0 * scale, 0.6));
            let lit = lit_part(self.value, blade, BLADES);
            self.solid(shape, self.track.lerp_to_gamma(self.fill, lit));
            // Each is twisted: its front edge catches the light, and the back one goes down below the next.
            self.painter.add(sheet(6, 4, |along, out| {
                // Straight from the hub to the rim, as the edges of the blade are.
                let ends = [
                    at(9.0 * scale + 0.5, 0.04 + 0.52 * along),
                    at(radius - 0.7, 0.23 + 0.6 * along),
                ];
                (ends[0].lerp(ends[1], out), relief(0.38 - 0.8 * along))
            }));
        }
        let hub = if self.value.is_some() {
            self.mark
        } else {
            self.track
        };
        let shadow = relief(-0.4);
        self.painter.add(halo(
            center + vec2(0.8, 1.2) * scale,
            [6.0 * scale, 10.0 * scale],
            shadow,
        ));
        self.painter.add(ball(center, 7.0 * scale, hub, 0.0));
        if let Some(peak) = self.peak {
            // At the blade that the peak lit last, as a whole turn would end where it began.
            let at = ((peak * count).ceil().max(1.0) - 0.5) / count;
            self.peak_at(around(center, TURBINE * scale, at));
        }
    }

    /// Cells that the value fills from the bottom.
    fn honeycomb(&self, corner: Pos2) {
        const WIDE: f32 = 16.0;
        const RADIUS: f32 = 8.2;
        let count = f32::from(CELLS);
        let at = |level: f32| (level * count).ceil().clamp(0.0, count) as u8;
        let peak = self.peak.map(|peak| at(peak).max(1) - 1);
        for cell in 0..CELLS {
            let (row, column) = (f32::from(cell / 4), f32::from(cell % 4));
            let shift = if cell / 4 % 2 == 0 { 0.0 } else { WIDE / 2.0 };
            let center = corner + vec2(9.0 + column * WIDE + shift, 57.0 - row * 14.0);
            let shape = [0, 1, 2, 3, 4, 5_u8].map(|k| around(center, RADIUS, f32::from(k) / 6.0));
            let empty = self.unlit((f32::from(cell) + 0.5) / count);
            let color = empty.lerp_to_gamma(self.fill, lit_part(self.value, cell, CELLS));
            self.solid(shape.to_vec(), color);
            if Some(cell) == peak {
                let line = Stroke::new(1.5, self.mark);
                self.painter.add(Shape::closed_line(shape.to_vec(), line));
            }
        }
    }

    /// A square for each processor, filled as far as it is busy.
    fn cores(&self, corner: Pos2, cores: &[f32]) {
        const SIZE: f32 = 68.0;
        let group = cores.len().div_ceil(CORES).max(1);
        let cells = cores.chunks(group);
        let columns = (cells.len() as f32).sqrt().ceil().max(1.0);
        let pitch = SIZE / columns;
        let gap = if pitch < 10.0 { 1.0 } else { 2.0 };
        for (index, cell) in cells.enumerate() {
            let busy = cell.iter().sum::<f32>() / cell.len() as f32 / 100.0;
            let index = index as f32;
            let place = vec2(index % columns, (index / columns).floor()) * pitch;
            let square = Rect::from_min_size(corner + place, Vec2::splat(pitch - gap));
            self.painter.rect_filled(square, 0, self.track);
            if busy.is_finite() {
                let top = square.bottom() - square.height() * busy.clamp(0.0, 1.0);
                self.painter
                    .rect_filled(square.with_min_y(top), 0, self.fill);
            }
        }
    }

    /// A scale that moves below a pointer in the middle. `label` is the number at a part of the full scale.
    fn tape(&self, area: Rect, text: Color32, unit: &str, label: &dyn Fn(f64) -> f64) {
        /// The length of a tenth of the scale, which has five ticks.
        const TENTH: f32 = 36.0;
        let y = area.top() + 10.0;
        let line = |width, color| Stroke::new(width, color);
        let Some(value) = self.value else {
            self.painter.hline(area.x_range(), y, line(4.0, self.track));
            return;
        };
        let middle = area.center().x;
        self.painter.text(
            area.right_top(),
            Align2::RIGHT_TOP,
            unit,
            FontId::proportional(9.0),
            text,
        );
        let at = |level: f32| middle + (level - value) * TENTH * 10.0;
        let inside = area.x_range();
        let start = at(0.0).max(inside.min);
        let end = at(1.0).min(inside.max);
        self.painter.hline(middle..=end, y, line(4.0, self.track));
        for ([from, to], color) in self.zones() {
            let [from, to] = [at(from).max(middle), at(to).min(inside.max)];
            if from < to {
                let color = color.gamma_multiply(QUIET);
                self.painter.hline(from..=to, y, line(4.0, color));
            }
        }
        self.painter.hline(start..=middle, y, line(4.0, self.fill));
        for tick in 0..=50_u8 {
            let x = at(f32::from(tick) / 50.0);
            if !inside.contains(x) {
                continue;
            }
            let named = tick % 5 == 0;
            let long = if named { 13.0 } else { 8.0 };
            self.painter
                .vline(x, y + 4.0..=y + long, line(1.0, self.track));
            if named {
                let number = label(f64::from(tick) / 50.0);
                let number = format!("{number:.1}").trim_end_matches(".0").to_owned();
                let font = FontId::proportional(11.0);
                let number = self.painter.layout_no_wrap(number, font, text);
                let place = pos2(x - number.size().x / 2.0, y + 10.0);
                // A number that would be cut is left out.
                if inside.contains(place.x) && inside.contains(place.x + number.size().x) {
                    self.painter.galley(place, number, text);
                }
            }
        }
        if let Some(peak) = self.peak.map(at).filter(|x| inside.contains(*x)) {
            self.peak_at(pos2(peak, y - 5.0));
        }
        let arrow = [vec2(0.0, -3.0), vec2(-5.0, -11.0), vec2(5.0, -11.0)];
        let arrow = arrow.map(|by| pos2(middle, y) + by);
        self.solid(arrow.to_vec(), self.mark);
    }

    /// The history of two directions, one up and one down from a line in the middle, on one scale.
    fn mirror(
        &self,
        area: Rect,
        sides: &[(Vec<Option<f64>>, Option<usize>); 2],
        rates: [Option<f64>; 2],
    ) -> f64 {
        let highest = sides
            .iter()
            .flat_map(|(bars, _)| bars)
            .flatten()
            .copied()
            .chain(rates.into_iter().flatten());
        let top = Unit::Rate.axis_top(highest.fold(0.0, f64::max));
        let middle = area.center().y;
        let room = area.height() / 2.0 - 1.0;
        for (((side, peak), up), (strength, current)) in sides
            .iter()
            .zip([-1.0, 1.0])
            .zip([1.0, 0.55].into_iter().zip(rates))
        {
            let pitch = area.width() / side.len() as f32;
            for (index, value) in side.iter().enumerate() {
                let Some(value) = *value else {
                    continue;
                };
                let level = (value / top).clamp(0.0, 1.0) as f32;
                let left = area.left() + index as f32 * pitch;
                let near = middle + up;
                let far = near + up * (room * level).max(1.0);
                let bar =
                    Rect::from_two_pos(pos2(left, near), pos2(left + (pitch - 1.5).max(1.0), far));
                self.painter
                    .rect_filled(bar, 0, self.fill.gamma_multiply(strength));
                if *peak == Some(index) {
                    self.peak_at(pos2(bar.center().x, far));
                }
            }
            if let Some(current) = current {
                let y = middle + up * (room * (current / top).clamp(0.0, 1.0) as f32).max(1.0);
                self.painter
                    .circle_filled(pos2(area.right() - 3.0, y), 2.4, self.fill);
            }
        }
        let line = Stroke::new(1.0, self.track);
        self.painter.hline(area.x_range(), middle, line);
        top
    }

    /// A convex shape.
    fn solid(&self, points: Vec<Pos2>, color: Color32) {
        self.painter
            .add(Shape::convex_polygon(points, color, Stroke::NONE));
    }

    fn segments(&self, count: u16) -> impl Iterator<Item = (u16, Color32)> {
        let lit = lit_segments(self.value, count);
        (0..count).map(move |index| {
            let middle = (f32::from(index) + 0.5) / f32::from(count);
            let color = if index < lit {
                self.fill
            } else {
                self.unlit(middle)
            };
            (index, color)
        })
    }

    /// A hollow marker, offset from the current mark when the two share a level.
    fn peak_at(&self, at: Pos2) {
        peak_icon(&self.painter, at, self.mark);
    }

    fn rail(&self, rail: Rect, empty: Color32) {
        let border = Stroke::new(1.0, self.track);
        self.painter
            .rect(rail, 0, empty, border, eframe::egui::StrokeKind::Inside);
        let inner = rail.shrink2(vec2(1.0, 2.0));
        let at = |level: f32| inner.bottom() - inner.height() * level;
        for ([from, to], color) in self.zones() {
            let part = Rect::from_x_y_ranges(inner.x_range(), at(to)..=at(from));
            self.painter
                .rect_filled(part, 0, color.gamma_multiply(QUIET));
        }
        if let Some(value) = self.value {
            self.painter
                .rect_filled(inner.with_min_y(at(value)), 0, self.fill);
        }
        if let Some(peak) = self.peak {
            self.peak_at(pos2(rail.right() - 3.0, at(peak)));
        }
    }

    fn bar(&self, area: Rect, segmented: bool) {
        if segmented {
            const GAP: f32 = 2.0;
            // Every tenth keeps an edge when there are more.
            let tenths = (area.width() / 315.0).round().max(1.0) as u16;
            let count = SEGMENTS * tenths;
            let width = (area.width() + GAP) / f32::from(count) - GAP;
            for (index, color) in self.segments(count) {
                let x = area.left() + f32::from(index) * (width + GAP);
                let segment = Rect::from_min_size(pos2(x, area.top() + 1.0), vec2(width, 6.0));
                self.painter.rect_filled(segment, 0, color);
            }
        } else {
            let bar = area.shrink2(vec2(0.0, 1.5));
            self.painter.rect_filled(bar, 2.5, self.track);
            self.bar_zones(bar);
            if let Some(value) = self.value.filter(|value| *value > 0.0) {
                let width = (bar.width() * value).max(bar.height());
                self.painter
                    .rect_filled(bar.with_max_x(bar.left() + width), 2.5, self.fill);
            }
        }
        if let Some(peak) = self.peak {
            let x =
                (area.left() + area.width() * peak).clamp(area.left() + 1.0, area.right() - 1.0);
            self.peak_at(pos2(x, area.top() - 2.0));
        }
    }

    /// A band from the lowest level to the peak, a tick below it at the average, and the current level across it.
    fn range(&self, area: Rect, [low, average]: [f32; 2]) {
        let bar = area.shrink2(vec2(0.0, 1.5));
        // The marks at both ends stay inside.
        let at = |level: f32| bar.left() + 2.5 + (bar.width() - 5.0) * level;
        let painter = &self.painter;
        painter.rect_filled(bar, 2.5, self.track);
        self.bar_zones(bar);
        let high = self.peak.unwrap_or(low);
        let band = Rect::from_x_y_ranges(at(low) - 2.5..=at(high) + 2.5, bar.y_range());
        painter.rect_filled(band, 2.5, self.track.lerp_to_gamma(self.fill, 0.55));
        // Longer than the current level, which often covers the rest.
        let tick = bar.center().y..=area.bottom() + 4.5;
        painter.vline(at(average), tick, Stroke::new(1.5, self.mark));
        if let Some(value) = self.value {
            let now = Rect::from_center_size(pos2(at(value), bar.center().y), vec2(5.0, 11.0));
            let edge = Stroke::new(1.0, self.behind);
            painter.rect(now, 2.5, self.fill, edge, eframe::egui::StrokeKind::Outside);
        }
        self.peak_at(pos2(at(high), area.top() - 5.0));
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
            self.peak_at(pos2(peak.x, (peak.y - 5.0).max(area.top() + 3.0)));
        }
        if let Some(value) = history.latest().and_then(metric) {
            self.painter
                .circle_filled(place([now, value]), 2.5, self.fill);
        }
    }

    fn history_bars(
        &self,
        area: Rect,
        history: &History,
        metric: Metric<'_>,
        top: f64,
        intervals: usize,
    ) {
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
                self.peak_at(corner + vec2(width / 2.0, -3.0));
            }
        }
        if let Some(current) = history.latest().and_then(metric) {
            let y = bottom
                - (bottom - area.top() - HISTORY_TOP) * (current / top).clamp(0.0, 1.0) as f32;
            self.painter
                .circle_filled(pos2(area.right() - 2.5, y - 1.0), 2.3, self.fill);
        }
    }
}

/// Where warning and critical load begin on a scale up to `top`. High contrast has no colors for them.
fn limits(design: &Design, reading: Option<(f64, f64)>, top: f64) -> Option<[f32; 2]> {
    design.alert?;
    let (value, strain) = reading?;
    Some([Alert::WARNING, Alert::CRITICAL].map(|limit| ((value - strain + limit) / top) as f32))
}

/// The lowest, the average and the highest of some values.
fn spread(values: impl Iterator<Item = f64>) -> Option<[f64; 3]> {
    let (mut low, mut high, mut sum, mut count) = (f64::MAX, f64::MIN, 0.0, 0_u32);
    for value in values {
        (low, high) = (low.min(value), high.max(value));
        sum += value;
        count += 1;
    }
    (count > 0).then(|| [low, sum / f64::from(count), high])
}

/// How many of `count` segments are lit. A low value lights one, so that only nothing looks like nothing, and less than
/// 0.05% is written as nothing too.
fn lit_segments(value: Option<f32>, count: u16) -> u16 {
    let value = value.unwrap_or(0.0);
    ((value * f32::from(count)).round() as u16).max(u16::from(value >= 0.0005))
}

/// How much of one of `count` parts is lit. The last one grows until the next one begins.
fn lit_part(value: Option<f32>, index: u8, count: u8) -> f32 {
    (value.unwrap_or(0.0) * f32::from(count) - f32::from(index)).clamp(0.0, 1.0)
}

/// Points of the short history inside an orbital gauge, oldest and faintest first.
fn orbit_trail(
    center: Pos2,
    radius: f32,
    recent: impl ExactSizeIterator<Item = Option<f32>>,
) -> impl Iterator<Item = (Pos2, f32, f32)> {
    let count = recent.len();
    recent.enumerate().filter_map(move |(index, level)| {
        let level = level?;
        let age = (index + 1) as f32 / count.max(1) as f32;
        let point = around(center, radius, turn(level));
        Some((point, 0.10 + 0.38 * age, 0.8 + 0.7 * age))
    })
}

/// How many bars a history has: more in a wide gauge, but each covers two samples or more, so that none stays empty.
fn intervals(width: f32, seconds: f64, interval: f64) -> usize {
    if width < 92.0 {
        return 12;
    }
    let known = seconds / (2.0 * interval);
    f64::from(width / 13.0).min(known).max(24.0) as usize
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
    for sample in history.between(now - seconds, now) {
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

/// What is between two parts of the length of a path.
fn part_of(whole: &[Pos2], from: f32, to: f32) -> Vec<Pos2> {
    let begin = first_part(whole, from);
    let end = first_part(whole, to);
    let passed = begin.len() - 1;
    let mut path = vec![begin[passed]];
    path.extend(&end[passed..]);
    path
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use eframe::egui::LayerId;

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
    fn a_partial_bar_cannot_keep_a_peak_outside_the_selected_span() {
        let mut history = History::new(Duration::from_secs(120));
        for (elapsed, value) in [(12.0, 95.0), (18.0, 37.0), (75.0, 20.0)] {
            let mut sample = SystemSample {
                elapsed,
                ..Default::default()
            };
            sample.cpu.total = Some(value);
            history.push(sample, Duration::from_secs(120));
        }
        let metric = |sample: &SystemSample| sample.cpu.total.map(f64::from);
        let (bins, peak) = bars(&history, 60.0, &metric, 6);
        assert_eq!(peak.and_then(|index| bins[index]), Some(37.0));
    }

    #[test]
    fn an_orbital_history_trail_keeps_gaps_and_brightens_toward_now() {
        let recent = [Some(0.0), None, Some(0.5), Some(1.0)];
        let trail: Vec<_> = orbit_trail(Pos2::ZERO, 19.0, recent.into_iter()).collect();
        assert_eq!(trail.len(), 3);
        assert!(trail.windows(2).all(|pair| pair[0].1 < pair[1].1));
        assert!(trail.windows(2).all(|pair| pair[0].2 < pair[1].2));
        for (point, _, _) in trail {
            assert!((point.distance(Pos2::ZERO) - 19.0).abs() < 0.001);
        }
    }

    #[test]
    fn a_style_takes_the_height_of_a_tile_only_with_room_for_a_history() {
        for (style, _) in Gauges::ALL {
            let fixed = style == Gauges::None;
            let room = height(style) + BELOW;
            assert_eq!(height_in(style, room) == room, !fixed, "{style:?}");
            // Pulse ribbons get higher by themselves.
            let less = room - 2.0;
            let own = style == Gauges::PulseRibbon;
            assert!(own || height_in(style, less) == height(style), "{style:?}");
        }
    }

    #[test]
    fn wide_histories_have_more_bars_but_none_shorter_than_two_samples() {
        for (width, seconds, interval, count) in [
            (80.0, 120.0, 1.0, 12),
            (182.0, 120.0, 1.0, 24),
            (315.0, 120.0, 1.0, 24),
            (982.0, 120.0, 1.0, 60),
            (982.0, 600.0, 1.0, 75),
            (982.0, 60.0, 5.0, 24),
        ] {
            assert_eq!(intervals(width, seconds, interval), count, "{width}");
        }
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
    fn a_ribbon_is_as_long_as_its_level_and_stays_in_its_square() {
        let path = folds(Pos2::ZERO, 1.0);
        let length = |path: &[Pos2]| -> f32 {
            let sides = path.windows(2);
            sides.map(|side| side[0].distance(side[1])).sum()
        };
        for level in [0.0, 0.03, 0.5, 0.98, 1.0] {
            let part = length(&first_part(&path, level)) / length(&path);
            assert!((part - level).abs() < 0.001, "{part} for {level}");
        }
        let square = Rect::from_center_size(Pos2::ZERO, Vec2::splat(80.0));
        assert!(path.iter().all(|point| square.contains(*point)));
    }

    #[test]
    fn light_at_the_end_of_a_prism_is_nearer_to_cyan_or_yellow() {
        let hue = |red, green, blue| Hsva::from(bright(Color32::from_rgb(red, green, blue))).h;
        assert!((0.5..0.66).contains(&hue(0, 0, 200)));
        assert!((0.01..0.16).contains(&hue(200, 0, 0)));
        // From magenta through red, and not through blue.
        let magenta = hue(200, 0, 90);
        assert!(!(0.17..0.95).contains(&magenta), "{magenta}");
    }

    #[test]
    fn shaded_surfaces_are_whole_and_fade_at_their_edges() {
        let center = pos2(50.0, 50.0);
        let fill = Color32::from_rgb(90, 160, 220);
        let mut meshes = vec![
            ball(center, 13.0, fill, 0.1),
            halo(center, [4.0, 10.0], fill),
        ];
        for value in [0.0, 0.001, 0.5, 1.0] {
            let part = [turn(0.0), turn(value)];
            meshes.push(band(center, 30.0, part, |along| 5.0 * along, |_| fill));
        }
        for mesh in meshes {
            assert!(mesh.is_valid() && !mesh.is_empty());
            assert!(mesh.vertices.iter().all(|vertex| vertex.pos.is_finite()));
            let far = |vertex: &&eframe::egui::epaint::Vertex| vertex.pos.distance(center);
            let edge = mesh
                .vertices
                .iter()
                .max_by(|a, b| far(a).total_cmp(&far(b)));
            assert_eq!(edge.map(|vertex| vertex.color), Some(Color32::TRANSPARENT));
        }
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

    #[test]
    fn a_range_has_the_lowest_the_average_and_the_highest() {
        assert_eq!(spread([4.0, 1.0, 7.0].into_iter()), Some([1.0, 4.0, 7.0]));
        assert_eq!(spread([3.0].into_iter()), Some([3.0; 3]));
        assert_eq!(spread(std::iter::empty()), None);
    }

    #[test]
    fn zones_stay_on_the_scale() {
        let [warning, critical] = [Color32::YELLOW, Color32::RED];
        let marks = |limits| Marks {
            painter: Painter::new(Default::default(), LayerId::background(), Rect::ZERO),
            fill: Color32::BLUE,
            track: Color32::GRAY,
            mark: Color32::WHITE,
            behind: Color32::BLACK,
            accent: Color32::BLUE,
            warning,
            critical,
            aurora: [Color32::BLUE; 2],
            reflection: Reflection::None,
            metal: None,
            value: Some(0.5),
            peak: None,
            limits,
            seconds: 0.0,
        };
        let usual = marks(Some([0.85, 0.95]));
        let zones: Vec<_> = usual.zones().collect();
        assert_eq!(zones, [([0.85, 0.95], warning), ([0.95, 1.0], critical)]);
        let colors = [0.84, 0.85, 0.95, 1.0].map(|level| usual.zone(level));
        assert_eq!(
            colors,
            [None, Some(warning), Some(critical), Some(critical)]
        );
        // What is not reached differs from the rest of the scale and from what is lit.
        assert_eq!(usual.unlit(0.5), usual.track);
        for (level, zone) in [(0.9, warning), (1.0, critical)] {
            assert!(![usual.track, zone].contains(&usual.unlit(level)));
        }
        // A scale that ends within the first zone, one that ends before it, and a reading without limits.
        let ends = marks(Some([0.9, 1.1]));
        assert_eq!(ends.zones().collect::<Vec<_>>(), [([0.9, 1.0], warning)]);
        assert_eq!(marks(Some([17.0, 19.0])).zones().count(), 0);
        assert_eq!(marks(None).zones().count(), 0);
    }

    #[test]
    fn gauges_that_themes_share_are_only_raised_where_the_theme_reflects() {
        let meshes = |reflection, draw: &dyn Fn(&Marks)| {
            let ctx = eframe::egui::Context::default();
            let layer = LayerId::background();
            draw(&Marks {
                painter: Painter::new(ctx.clone(), layer, Rect::EVERYTHING),
                fill: Color32::BLUE,
                track: Color32::GRAY,
                mark: Color32::WHITE,
                behind: Color32::BLACK,
                accent: Color32::BLUE,
                warning: Color32::YELLOW,
                critical: Color32::RED,
                aurora: [Color32::BLUE; 2],
                reflection,
                metal: None,
                value: Some(0.5),
                peak: Some(0.7),
                limits: None,
                seconds: 0.0,
            });
            ctx.graphics(|all| {
                let shapes = all.get(layer).unwrap().all_entries();
                let meshes = shapes.filter_map(|shape| match &shape.shape {
                    Shape::Mesh(mesh) => Some(mesh),
                    _ => None,
                });
                meshes.inspect(|mesh| assert!(mesh.is_valid())).count()
            })
        };
        let arc = Arc::new(Rect::from_min_size(Pos2::ZERO, vec2(100.0, 58.0)), 8.0, 1.2);
        let bowl = |marks: &Marks| marks.arc(&arc, false);
        let segments = |marks: &Marks| marks.arc(&arc, true);
        let geiger = |marks: &Marks| marks.geiger(pos2(50.0, 50.0));
        let [flat, metal, glass] = [Reflection::None, Reflection::Metal, Reflection::Glass];
        // Only the lit half of the ten segments is raised, or it would be hard to tell where it ends.
        for (reflection, expected) in [(flat, [0, 0, 0]), (metal, [1, 5, 2]), (glass, [1, 5, 0])] {
            let drawn = [
                meshes(reflection, &bowl),
                meshes(reflection, &segments),
                meshes(reflection, &geiger),
            ];
            assert_eq!(drawn, expected, "{reflection:?}");
        }
    }

    #[test]
    fn high_contrast_has_no_zones() {
        let reading = Some((40.0, 40.0));
        assert_eq!(
            limits(&crate::finishes::DARK.design, reading, 100.0),
            Some([0.85, 0.95])
        );
        assert_eq!(limits(&Design::PLAIN, reading, 100.0), None);
    }

    #[test]
    fn only_nothing_lights_no_segment() {
        for (value, lit) in [
            (None, 0),
            (Some(0.0), 0),
            (Some(0.0004), 0),
            (Some(0.004), 1),
            (Some(0.039), 1),
            (Some(0.79), 8),
            (Some(1.0), 10),
        ] {
            assert_eq!(lit_segments(value, SEGMENTS), lit, "{value:?}");
        }
    }

    #[test]
    fn the_last_part_grows_with_the_value() {
        let lit = |value| [0, 1, 2, 3].map(|index| lit_part(value, index, 4));
        assert_eq!(lit(None), [0.0; 4]);
        assert_eq!(lit(Some(0.0)), [0.0; 4]);
        assert_eq!(lit(Some(0.375)), [1.0, 0.5, 0.0, 0.0]);
        assert_eq!(lit(Some(1.0)), [1.0; 4]);
    }

    #[test]
    fn a_part_of_a_path_keeps_its_corners() {
        let path = [pos2(0.0, 0.0), pos2(10.0, 0.0), pos2(10.0, 10.0)];
        let part = part_of(&path, 0.25, 0.75);
        assert_eq!(part, [pos2(5.0, 0.0), pos2(10.0, 0.0), pos2(10.0, 5.0)]);
        assert_eq!(part_of(&path, 0.75, 1.0), [pos2(10.0, 5.0), path[2]]);
    }

    #[test]
    fn numbers_are_readable_on_the_amber_of_a_warning() {
        for finish in crate::finishes::FINISHES.iter().filter(|one| one.light) {
            let colors = theme::chart_colors(finish, &Default::default());
            let palette = Palette::new(finish, colors, false);
            for color in [palette.warning, palette.text] {
                let contrast = theme::contrast(color, AMBER);
                assert!(contrast >= 4.5, "{:?}: {contrast}", finish.theme);
            }
        }
    }

    #[test]
    fn a_scale_that_follows_the_readings_is_told() {
        let mut harness = drawing(Shown {
            history: half_a_minute(Some(42.0)),
            gauge: (Reading::Whole(Resource::Network), Gauges::Bowl),
            width: 155.0,
            room: 0.0,
        });
        for (style, name) in Gauges::ALL {
            if style == Gauges::None {
                continue;
            }
            harness.state_mut().gauge.1 = style;
            harness.run_steps(1);
            let mut found = String::new();
            for shape in &harness.output().shapes {
                texts(&shape.shape, &mut found);
            }
            // The face of a VU meter has the number and the unit apart.
            let expected = if style == Gauges::Vu {
                "\n50\n"
            } else {
                "0–50 MB/s"
            };
            assert!(found.contains(expected), "{name}: {found}");
        }
    }

    /// What a gauge is drawn from.
    struct Shown {
        history: History,
        gauge: (Reading, Gauges),
        width: f32,
        room: f32,
    }

    /// Half a minute of readings, with what the processor does at last.
    fn half_a_minute(last: Option<f32>) -> History {
        let mut history = History::new(Duration::from_secs(60));
        for second in 0..30_u8 {
            let mut sample = SystemSample {
                elapsed: second.into(),
                ..Default::default()
            };
            let usual = Some(f32::from(second) * 2.0);
            sample.cpu.total = if second == 29 { last } else { usual };
            sample.cpu.logical = vec![40.0, 44.0];
            (sample.memory.total, sample.memory.used) = (128 << 30, 96 << 30);
            sample.networks = vec![resourcemon_core::NetworkSample {
                id: "Ethernet".into(),
                receive: last.map(|last| f64::from(last) * 1e6),
                transmit: last.map(|_| f64::from(second) * 1e4),
                ..Default::default()
            }];
            history.push(sample, Duration::from_secs(1));
        }
        history
    }

    fn drawing(shown: Shown) -> egui_kittest::Harness<'static, Shown> {
        let mut themed = false;
        egui_kittest::Harness::builder()
            .with_size(vec2(900.0, 500.0))
            .build_ui_state(
                move |ui, shown: &mut Shown| {
                    if !std::mem::replace(&mut themed, true) {
                        theme::install_fonts(ui.ctx());
                        return;
                    }
                    let sample = shown.history.latest().unwrap().clone();
                    let devices = Devices::new(&Default::default(), &sample);
                    ui.set_max_width(shown.width);
                    let (history, room) = (&shown.history, shown.room);
                    show(
                        ui,
                        history,
                        shown.gauge,
                        (30.0, 1.0),
                        &devices,
                        &sample,
                        room,
                    );
                },
                shown,
            )
    }

    fn texts(shape: &Shape, found: &mut String) {
        match shape {
            Shape::Vec(shapes) => shapes.iter().for_each(|shape| texts(shape, found)),
            Shape::Text(text) => {
                if text.galley.elided {
                    *found += "cut: ";
                }
                *found += text.galley.text();
                *found += "\n";
            }
            _ => {}
        }
    }

    #[test]
    fn every_gauge_tells_its_reading_in_every_tile() {
        let mut harness = drawing(Shown {
            history: half_a_minute(None),
            gauge: (Reading::Whole(Resource::Cpu), Gauges::Bowl),
            width: 100.0,
            room: 0.0,
        });
        for (last, expected) in [
            (Some(42.0), "42"),
            (Some(99.0), "99"),
            (None, "Unavailable"),
        ] {
            harness.state_mut().history = half_a_minute(last);
            for (style, name) in Gauges::ALL {
                for resource in [Resource::Cpu, Resource::Network] {
                    for (width, room) in [(90.0, 0.0), (160.0, 180.0), (320.0, 0.0), (450.0, 320.0)]
                    {
                        let shown = harness.state_mut();
                        shown.gauge = (Reading::Whole(resource), style);
                        (shown.width, shown.room) = (width, room);
                        harness.run_steps(1);
                        let mut found = String::new();
                        for shape in &harness.output().shapes {
                            texts(&shape.shape, &mut found);
                        }
                        let place = format!("{name}, {resource:?}, {width} by {room}");
                        assert!(found.contains(expected), "{place}: {found}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_double_bar_tells_both_directions_and_what_is_missing_in_every_width() {
        let mut history = half_a_minute(Some(42.0));
        let mut sample = history.latest().unwrap().clone();
        sample.elapsed = 30.0;
        sample.networks[0].receive = Some(1.5e3);
        sample.networks[0].transmit = None;
        // Read and write are known, but not how busy the disk is.
        sample.disks = vec![resourcemon_core::DiskSample {
            id: "C:".into(),
            read: Some(3e6),
            write: Some(0.0),
            ..Default::default()
        }];
        history.push(sample, Duration::from_secs(1));
        let mut harness = drawing(Shown {
            history,
            gauge: (Reading::Whole(Resource::Network), Gauges::DoubleBar),
            width: 160.0,
            room: 0.0,
        });
        let network = ["Receive\n1.5 KB/s\n", "Send\n–\n", "0–50 MB/s"];
        let disk = ["Read\n3.0 MB/s\n", "Write\n0 B/s\n", "0–5 MB/s"];
        for (resource, expected) in [(Resource::Network, network), (Resource::Disk(0), disk)] {
            for width in [90.0, 129.0, 131.0, 160.0, 450.0] {
                let shown = harness.state_mut();
                shown.gauge.0 = Reading::Whole(resource);
                shown.width = width;
                harness.run_steps(1);
                let mut found = String::new();
                for shape in &harness.output().shapes {
                    texts(&shape.shape, &mut found);
                }
                let place = format!("{resource:?}, {width}: {found}");
                assert!(!found.contains("cut: "), "{place}");
                // The scale gives way to the name.
                let expected = &expected[..if width < 160.0 { 2 } else { 3 }];
                for text in expected {
                    assert!(found.contains(text), "{text} in {place}");
                }
            }
        }
    }

    #[test]
    fn a_double_bar_has_a_pair_for_every_reading() {
        let mut harness = drawing(Shown {
            history: half_a_minute(Some(42.0)),
            gauge: (Reading::Whole(Resource::Cpu), Gauges::DoubleBar),
            width: 160.0,
            room: 0.0,
        });
        let found = |harness: &mut egui_kittest::Harness<'_, Shown>, reading, width| {
            let shown = harness.state_mut();
            (shown.gauge.0, shown.width) = (reading, width);
            harness.run_steps(1);
            let mut found = String::new();
            for shape in &harness.output().shapes {
                texts(&shape.shape, &mut found);
            }
            found
        };
        let cpu = Reading::Whole(Resource::Cpu);
        // Nobody tells the temperature. The average is that of 0, 2, 4 and so on to 56, and 42.
        let text = found(&mut harness, cpu, 160.0);
        assert!(text.contains("Now\n42.0%\nAverage\n28.5%\n"), "{text}");

        let mut sample = harness.state().history.latest().unwrap().clone();
        sample.elapsed = 30.0;
        sample.cpu.temperature = Some(81.0);
        sample.cpu.power = Some(65.0);
        sample.memory.committed = Some(90 << 30);
        sample.memory.commit_limit = Some(180 << 30);
        sample.gpus = vec![resourcemon_core::GpuSample {
            usage: Some(9.0),
            memory_used: Some(6 << 30),
            memory_total: Some(24 << 30),
            ..Default::default()
        }];
        let history = &mut harness.state_mut().history;
        history.push(sample, Duration::from_secs(1));
        let find = |key| Reading::find(key).unwrap();
        for (reading, expected) in [
            (cpu, "Usage\n42.0%\nTemperature\n81 °C\n"),
            (find("memory"), "Used\n75.0%\nCommitted\n50.0%\n"),
            (find("gpu"), "Usage\n9.0%\nMemory\n25.0%\n"),
            (find("cpu_power_watts"), "Now\n65 W\nAverage\n65 W\n"),
        ] {
            for width in [90.0, 129.0, 131.0, 160.0, 450.0] {
                let text = found(&mut harness, reading, width);
                assert!(text.contains(expected), "{width}: {text}");
                assert!(!text.contains("cut: "), "{width}: {text}");
            }
        }
        // Also those that no device here tells.
        for reading in Reading::all() {
            assert!(!found(&mut harness, reading, 160.0).is_empty());
        }
    }

    #[test]
    fn a_thin_bar_tells_little_from_nothing_and_from_unknown() {
        let filled = |level| {
            let ctx = eframe::egui::Context::default();
            let layer = LayerId::background();
            let marks = Marks {
                painter: Painter::new(ctx.clone(), layer, Rect::EVERYTHING),
                fill: Color32::BLUE,
                track: Color32::GRAY,
                mark: Color32::WHITE,
                behind: Color32::BLACK,
                accent: Color32::BLUE,
                warning: Color32::YELLOW,
                critical: Color32::RED,
                aurora: [Color32::BLUE; 2],
                reflection: Reflection::None,
                metal: None,
                value: level,
                peak: None,
                limits: None,
                seconds: 0.0,
            };
            marks.thin_bar(Rect::from_min_size(Pos2::ZERO, vec2(100.0, 8.0)));
            ctx.graphics(|all| {
                let shapes = all.get(layer).unwrap().all_entries();
                let widths = shapes.filter_map(|shape| match &shape.shape {
                    Shape::Rect(rect) if rect.fill != Color32::TRANSPARENT => {
                        Some((rect.fill, rect.rect.width()))
                    }
                    _ => None,
                });
                widths.collect::<Vec<_>>()
            })
        };
        let track = (Color32::GRAY, 100.0);
        assert_eq!(filled(Some(0.5)), [track, (Color32::BLUE, 50.0)]);
        assert_eq!(filled(Some(0.001)), [track, (Color32::BLUE, 2.0)]);
        assert_eq!(filled(Some(0.0)), [track]);
        assert_eq!(filled(None), []);
    }

    #[test]
    fn a_gauge_of_the_usual_width_shows_its_whole_detail_and_its_peak() {
        let mut harness = drawing(Shown {
            history: half_a_minute(Some(42.0)),
            gauge: (Reading::Whole(Resource::Memory), Gauges::Bowl),
            width: 155.0,
            room: 0.0,
        });
        for (style, name) in Gauges::ALL {
            let shown = harness.state_mut();
            shown.gauge = (Reading::Whole(Resource::Memory), style);
            harness.run_steps(1);
            let mut found = String::new();
            for shape in &harness.output().shapes {
                texts(&shape.shape, &mut found);
            }
            assert!(found.contains("128.0 GiB"), "{name}: {found}");
            assert!(!found.contains("cut: "), "{name}: {found}");
            // The current value and the peak are the same here. Range also has the average.
            assert!(found.matches("75.0%").count() >= 2, "{name}: {found}");
        }
    }
}
