//! Pieces shared by the pages: cards, figures, meters and charts.

use std::{f32::consts::PI, ops::RangeInclusive};

use eframe::egui::{
    Align, Color32, CornerRadius, FontId, Frame, Label, Layout, Margin, Pos2, Rangef, Rect,
    RichText, Sense, Shape, Stroke, TextFormat, TextStyle, Ui, Vec2, text::LayoutJob,
};
use egui_plot::{
    AxisHints, GridInput, GridMark, HoverPosition, Line, LineStyle, Plot, PlotBounds, PlotPoints,
};
use resourcemon_core::{History, SystemSample};

use crate::{format, theme};

pub const GAP: f32 = 12.0;

pub fn card<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
    let palette = theme::palette(ui);
    Frame::new()
        .fill(palette.card)
        .stroke(Stroke::new(1.0, palette.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            contents(ui)
        })
        .inner
}

/// Lays cards out in equal columns, as many as fit.
pub fn columns(ui: &mut Ui, least_width: f32, cards: &mut [&mut dyn FnMut(&mut Ui)]) {
    let fit = ((ui.available_width() + GAP) / (least_width + GAP)).floor() as usize;
    let count = fit.clamp(1, cards.len().max(1));
    ui.spacing_mut().item_spacing = Vec2::splat(GAP);
    for row in cards.chunks_mut(count) {
        ui.columns(count, |columns| {
            for (column, card) in columns.iter_mut().zip(row) {
                column.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                card(column);
            }
        });
    }
}

/// A labelled value. Screen readers hear them together.
pub fn figure(ui: &mut Ui, label: &str, value: &str) {
    ui.vertical(|ui| {
        ui.label(RichText::new(label).small().weak());
        ui.label(RichText::new(value).strong());
    });
}

/// Labelled values in a row that wraps on narrow windows.
pub fn figures(ui: &mut Ui, values: &[(&str, String)]) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 28.0;
        for (label, value) in values {
            figure(ui, label, value);
        }
    });
}

/// A bar showing a share of a whole. Text beside it must give the number.
pub fn meter(ui: &mut Ui, percent: Option<f32>, width: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 6.0), Sense::hover());
    let radius = CornerRadius::same(3);
    ui.painter()
        .rect_filled(rect, radius, color.gamma_multiply(0.18));
    if let Some(percent) = percent {
        let filled = rect.width() * percent.clamp(0.0, 100.0) / 100.0;
        let filled = Rect::from_min_size(rect.min, Vec2::new(filled, rect.height()));
        ui.painter().rect_filled(filled, radius, color);
    }
}

pub struct Gauge<'a> {
    pub name: &'a str,
    pub color: Color32,
    pub unit: Unit,
    pub metric: &'a dyn Fn(&SystemSample) -> Option<f64>,
    pub detail: String,
}

/// WinMon's default gauge: a half ring around the current value, with a mark at the recent peak.
/// Rates have no natural maximum, so they use the same scale as their chart.
pub fn bowl(ui: &mut Ui, history: &History, gauge: &Gauge<'_>) {
    const HEIGHT: f32 = 58.0;
    const THICKNESS: f32 = 8.0;
    let palette = theme::palette(ui);
    let value = history.latest().and_then(gauge.metric);
    let peak = history.samples().filter_map(gauge.metric).reduce(f64::max);
    // As in WinMon, a narrow window gets smaller text.
    let narrow = ui.available_width() < 110.0;
    let peak_fits = ui.available_width() >= 130.0;
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.horizontal(|ui| {
        ui.label(RichText::new(gauge.name).color(gauge.color));
        if let Some(peak) = peak.filter(|_| peak_fits) {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let text = RichText::new(gauge.unit.text(peak)).small().weak();
                ui.add(Label::new(text).truncate())
                    .on_hover_text("Highest value in the chart history");
                // The same mark as on the ring.
                let (mark, _) = ui.allocate_exact_size(Vec2::new(2.0, 9.0), Sense::hover());
                ui.painter().rect_filled(mark, 0, palette.text);
            });
        }
    });
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), HEIGHT), Sense::hover());
    let center = Pos2::new(rect.center().x, rect.bottom());
    let height = (HEIGHT - THICKNESS / 2.0 - 1.0).min(rect.width() / 2.0 - THICKNESS);
    let radius = Vec2::new((height * 1.2).min(rect.width() / 2.0 - THICKNESS), height);
    let at = |fraction: f32, outward: f32| {
        let angle = PI * (1.0 - fraction);
        center + Vec2::new(angle.cos(), -angle.sin()) * (radius + Vec2::splat(outward))
    };
    let arc = |to: f32, color| {
        const STEPS: u8 = 48;
        let points = (0..=STEPS).map(|step| at(to * f32::from(step) / f32::from(STEPS), 0.0));
        ui.painter()
            .add(Shape::line(points.collect(), Stroke::new(THICKNESS, color)));
    };
    let top = gauge.unit.axis_top(peak.unwrap_or(0.0));
    let level = |value: f64| (value / top).clamp(0.0, 1.0) as f32;
    arc(1.0, palette.track);
    if let Some(value) = value {
        arc(level(value), gauge.color);
    }
    if let Some(peak) = peak {
        let ends = [-THICKNESS / 2.0 - 2.0, THICKNESS / 2.0 + 1.0];
        let ends = ends.map(|outward| at(level(peak), outward));
        ui.painter()
            .line_segment(ends, Stroke::new(2.0, palette.text));
    }
    let text = value.map_or("—".into(), |value| gauge.unit.text(value));
    // The unit is smaller, so that a rate fits inside the ring.
    let (number, unit) = text.split_at(text.find(' ').unwrap_or(text.len()));
    let mut label = LayoutJob::default();
    let sizes = if narrow { [15.0, 9.0] } else { [22.0, 13.0] };
    for (text, size) in [number, unit].into_iter().zip(sizes) {
        label.append(
            text,
            0.0,
            TextFormat::simple(FontId::proportional(size), gauge.color),
        );
    }
    let place = Rect::from_center_size(
        center - Vec2::new(0.0, 14.0),
        Vec2::new(radius.x * 2.0, 28.0),
    );
    ui.put(place, Label::new(label).extend());
    ui.vertical_centered(|ui| ui.add(Label::new(RichText::new(&gauge.detail).small()).truncate()));
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Percent,
    Rate,
}

impl Unit {
    pub fn text(self, value: f64) -> String {
        match self {
            Self::Percent => format::percent_exact(Some(value as f32)),
            Self::Rate => format::rate(Some(value)),
        }
    }

    /// The top of the axis for a chart whose highest value is `peak`.
    fn axis_top(self, peak: f64) -> f64 {
        match self {
            Self::Percent => 100.0,
            // Quiet devices still show a scale instead of magnifying noise.
            Self::Rate => round_up(peak.max(10_000.0) * 1.05),
        }
    }
}

pub struct Series<'a> {
    pub name: &'a str,
    pub color: Color32,
    /// Tells two directions of one resource apart without a second color, as WinMon does.
    pub dashed: bool,
    pub metric: &'a dyn Fn(&SystemSample) -> Option<f64>,
}

/// Draws recent history up to now, with a summary line. Missing readings leave gaps.
pub fn chart(
    ui: &mut Ui,
    id: &str,
    history: &History,
    unit: Unit,
    height: f32,
    series: &[Series<'_>],
) {
    let palette = theme::palette(ui);
    let span = history.span().as_secs_f64();
    let now = history.latest().map_or(0.0, |sample| sample.elapsed);
    // Two points for every two pixels is as much as a line can show.
    let resolution = span / f64::from(ui.available_width().max(100.0)) * 2.0;

    let mut peak = 0.0_f64;
    let mut lines = Vec::new();
    // Rows of text need none of the height that buttons get.
    ui.spacing_mut().interact_size.y = 12.0;
    for series in series {
        ui.horizontal(|ui| {
            let mut statistics = Statistics::default();
            history
                .samples()
                .filter_map(series.metric)
                .filter(|value| value.is_finite())
                .for_each(|value| statistics.add(value));
            peak = peak.max(statistics.peak);
            // A chart with one series is named by its title and needs no key.
            if !series.name.is_empty() {
                let (key, _) = ui.allocate_exact_size(Vec2::new(12.0, 12.0), Sense::hover());
                let key = Rect::from_center_size(key.center(), Vec2::new(12.0, 3.0));
                ui.painter().rect_filled(key, 1, series.color);
                if series.dashed {
                    let gap = Rect::from_center_size(key.center(), Vec2::new(4.0, 3.0));
                    ui.painter().rect_filled(gap, 0, palette.card);
                }
            }
            let summary = match statistics.mean() {
                Some(mean) => format!(
                    "average {} · peak {}",
                    unit.text(mean),
                    unit.text(statistics.peak)
                ),
                None => "no readings yet".into(),
            };
            ui.label(
                RichText::new(format!("{} {summary}", series.name).trim())
                    .small()
                    .weak(),
            );
            for run in history.runs(resolution, series.metric) {
                let points: PlotPoints<'_> = run
                    .into_iter()
                    .map(|[at, value]| [at - now, value])
                    .collect();
                let line = Line::new(series.name, points)
                    .color(series.color)
                    .width(2.0);
                lines.push(if series.dashed {
                    line.style(LineStyle::dashed_dense())
                } else {
                    line.fill(0.0).fill_alpha(0.10)
                });
            }
        });
    }
    ui.add_space(2.0);

    let top = unit.axis_top(peak);
    // Charts in one row of cards line up even when one has more keys above it.
    let height = height - 18.0 * series.len().saturating_sub(1) as f32;
    let step = top / if height < 140.0 { 2.0 } else { 4.0 };
    let time_step = time_step(span);
    let labels = ui.visuals().weak_text_color();
    let font = TextStyle::Small.resolve(ui.style());
    let time_axis = AxisHints::new_x()
        .tick_label_color(labels)
        .tick_label_font(font.clone())
        .label_spacing(Rangef::new(20.0, 30.0))
        .formatter(move |mark, _: &RangeInclusive<f64>| {
            // The oldest label would run into the lowest value label.
            if mark.value <= -span {
                String::new()
            } else {
                format::ago(mark.value)
            }
        });
    let value_axis = AxisHints::new_y()
        .tick_label_color(labels)
        .tick_label_font(font)
        .label_spacing(Rangef::new(20.0, 30.0))
        .min_thickness(64.0)
        .formatter(move |mark, _: &RangeInclusive<f64>| match unit {
            Unit::Percent => format!("{:.0}%", mark.value),
            Unit::Rate => format::rate(Some(mark.value)),
        });
    Plot::new(id)
        .height(height)
        .show_background(false)
        .grid_color(palette.border)
        .grid_fade(0.0)
        .allow_axis_zoom_drag(false)
        .allow_boxed_zoom(false)
        .allow_double_click_reset(false)
        .allow_drag(false)
        .allow_scroll(false)
        .allow_zoom(false)
        .set_margin_fraction(Vec2::ZERO)
        .width(ui.available_width() - 12.0)
        .custom_x_axes(vec![time_axis])
        .custom_y_axes(vec![value_axis])
        .y_grid_spacer(move |grid| marks(&grid, step))
        .x_grid_spacer(move |grid| marks(&grid, time_step))
        .label_formatter(move |position| match position {
            HoverPosition::NearDataPoint {
                plot_name,
                position,
                ..
            } => Some(
                format!(
                    "{plot_name} {}\n{}",
                    unit.text(position.y),
                    format::ago(position.x)
                )
                .trim()
                .to_owned(),
            ),
            HoverPosition::Elsewhere { .. } => None,
        })
        .show(ui, |plot| {
            plot.set_plot_bounds(PlotBounds::from_min_max([-span, 0.0], [0.0, top]));
            for line in lines {
                plot.line(line);
            }
        });
}

#[derive(Default)]
struct Statistics {
    count: u32,
    total: f64,
    peak: f64,
}

impl Statistics {
    fn add(&mut self, value: f64) {
        self.count += 1;
        self.total += value;
        self.peak = self.peak.max(value);
    }

    fn mean(&self) -> Option<f64> {
        (self.count > 0).then(|| self.total / f64::from(self.count))
    }
}

/// The next of 1, 2, 4 or 10 times a power of ten, all of which divide evenly into axis steps.
fn round_up(value: f64) -> f64 {
    let magnitude = 10_f64.powf(value.log10().floor());
    [1.0, 2.0, 4.0, 10.0]
        .into_iter()
        .map(|step| step * magnitude)
        .find(|rounded| *rounded >= value)
        .unwrap_or(value)
}

fn time_step(span: f64) -> f64 {
    [15.0, 60.0, 300.0, 600.0]
        .into_iter()
        .find(|step| span / step <= 5.0)
        .unwrap_or(900.0)
}

fn marks(grid: &GridInput, step: f64) -> Vec<GridMark> {
    let (low, high) = grid.bounds;
    // Bounds can be invalid for a frame while a window is being resized.
    if !(high - low).is_finite() || (high - low) / step > 100.0 {
        return Vec::new();
    }
    let first = (low / step).ceil() as i64;
    let last = (high / step).floor() as i64;
    (first..=last)
        .map(|index| GridMark {
            value: index as f64 * step,
            step_size: step,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_tops_are_round_and_cover_the_peak() {
        assert_eq!(round_up(1.0), 1.0);
        assert_eq!(round_up(1.1), 2.0);
        assert_eq!(round_up(41_000.0), 100_000.0);
        for peak in [0.0, 1.0, 9_999.0, 123_456.0, 7.5e9] {
            assert!(Unit::Rate.axis_top(peak) >= peak);
        }
        assert_eq!(Unit::Percent.axis_top(3.0), 100.0);
    }

    #[test]
    fn grid_marks_cover_the_bounds_and_stay_few() {
        let grid = |low, high| GridInput {
            bounds: (low, high),
            base_step_size: 1.0,
        };
        let values: Vec<f64> = marks(&grid(-60.0, 0.0), 15.0)
            .iter()
            .map(|mark| mark.value)
            .collect();
        assert_eq!(values, [-60.0, -45.0, -30.0, -15.0, 0.0]);
        assert!(marks(&grid(0.0, 1e12), 1.0).is_empty());
        assert!(marks(&grid(f64::NEG_INFINITY, 0.0), 1.0).is_empty());
    }

    #[test]
    fn every_history_choice_has_a_readable_time_axis() {
        for minutes in crate::settings::HISTORY_MINUTES {
            let span = f64::from(minutes) * 60.0;
            let labels = span / time_step(span);
            assert!((2.0..=5.0).contains(&labels), "{minutes} minutes: {labels}");
        }
    }
}
