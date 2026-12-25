//! Pieces shared by the pages: cards, figures, meters and charts.

use std::ops::RangeInclusive;

use eframe::egui::{
    Color32, CornerRadius, Frame, Margin, Rangef, Rect, RichText, Sense, Stroke, TextStyle, Ui,
    Vec2,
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
    pub fn axis_top(self, peak: f64) -> f64 {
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
