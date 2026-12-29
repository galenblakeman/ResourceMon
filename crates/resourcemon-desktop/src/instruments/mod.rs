//! Instrument dashboards share the main chart's history, range and review.

mod radial;
mod reactor;
mod synapse;
mod telemetry;

use std::time::Duration;

use eframe::egui::{
    self, Align2, Color32, FontId, Key, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2,
    pos2, vec2,
};
use resourcemon_core::SystemSample;

use crate::{
    chart::{Chart, ChartKind, Review},
    format,
    lang::tr,
    settings::Settings,
    theme::{DashboardControls, Palette},
};
use telemetry::{Frame, Timeline};

#[derive(Clone, Copy)]
pub enum View {
    Synapse,
    Reactor,
}

impl View {
    pub fn of(kind: ChartKind) -> Option<Self> {
        match kind {
            ChartKind::SystemMap => Some(Self::Synapse),
            ChartKind::LoadDial => Some(Self::Reactor),
            _ => None,
        }
    }

    /// The one that a theme begins with.
    pub fn of_theme(palette: &Palette) -> Option<Self> {
        let DashboardControls::Finish(theme) = palette.dashboard_controls else {
            return None;
        };
        theme.chart().and_then(Self::of)
    }

    /// Buckets of the timeline. The charts of Reactor are wide enough to choose a sample every second.
    fn columns(self) -> usize {
        match self {
            Self::Synapse => 40,
            Self::Reactor => 120,
        }
    }

    /// The readings of a moment as text.
    fn describe(self, frame: &Frame<'_>, palette: &Palette) -> String {
        let mut text = frame.summary();
        if matches!(self, Self::Reactor) {
            text += &reactor::describe(palette, frame);
        }
        text
    }

    pub fn fits(size: Vec2) -> bool {
        size.x >= 300.0 && size.y >= 115.0
    }

    /// Draw the geometry of each instrument in the gallery, without preview readings.
    pub fn preview(self, painter: &Painter, area: Rect, palette: &Palette) {
        let center = area.center();
        let radius = area.height() * 0.43;
        let accent = Stroke::new(0.9, palette.accent);
        let grid = Stroke::new(0.8, palette.track);
        match self {
            Self::Synapse => {
                painter.circle_stroke(center, radius * 0.30, accent);
                for index in 0..8 {
                    let direction = Vec2::angled(std::f32::consts::TAU * index as f32 / 8.0);
                    let node = center + direction * radius;
                    painter.line_segment([center + direction * radius * 0.30, node], grid);
                    painter.circle_filled(node, 1.1, palette.accent);
                }
            }
            Self::Reactor => {
                for factor in [0.47, 0.66, 0.84, 1.0] {
                    painter.circle_stroke(
                        center,
                        radius * factor,
                        if factor < 0.8 { accent } else { grid },
                    );
                }
                for sign in [-1.0, 1.0] {
                    let x = center.x + radius * 1.6 * sign;
                    for offset in [-0.55, 0.0, 0.55] {
                        painter.line_segment(
                            [
                                pos2(x - radius * 0.5, center.y + offset * radius),
                                pos2(x + radius * 0.5, center.y + offset * radius),
                            ],
                            grid,
                        );
                    }
                }
            }
        }
    }

    pub fn show(
        self,
        ui: &mut Ui,
        size: Vec2,
        chart: &Chart<'_>,
        settings: &mut Settings,
        review: &mut Review,
    ) -> Option<f64> {
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        if !ui.is_rect_visible(rect) {
            return None;
        }
        let palette = chart.palette.chart_surface();
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0, palette.card);
        let area = rect.shrink2(vec2(12.0, 8.0));
        let plot = Plot { painter, palette };
        let empty = SystemSample::default();
        // The whole view shows the moment under review, or else the latest one.
        let selected = review.selected().and_then(|at| chart.history.nearest(at));
        let sample = selected.or(chart.history.latest()).unwrap_or(&empty);
        let interval = settings.monitoring.interval().as_secs_f64();
        let timeline = Timeline::new(
            chart.history,
            review.until(),
            chart.seconds,
            interval,
            self.columns(),
        );
        let frame = Frame::new(chart.devices, sample);
        let playback = timeline.range();
        let active = match self {
            Self::Synapse => frame.active(),
            Self::Reactor => frame.cpu.is_some_and(|cpu| cpu > 0.0),
        };
        let phase = phase(ui, settings.instrument_motion, review.paused(), active);
        let hit = match self {
            Self::Synapse => {
                HistoryHit::Linear(synapse::draw(&plot, area, &frame, &timeline, phase))
            }
            Self::Reactor => {
                let clock = |at| chart.clock(at).unwrap_or_default();
                let end = if review.paused() {
                    clock(playback[1])
                } else {
                    tr("Now").into()
                };
                let ends = [clock(playback[0]), end];
                reactor::draw(&plot, area, &frame, &timeline, chart.history, phase, ends)
            }
        };
        let target = hit.rect();
        let response = ui.interact(
            target,
            ui.scope_id().with("instrument timeline"),
            Sense::click(),
        );
        chart.describe(&response, review);
        if review.take_focus() {
            response.request_focus();
        }
        if response.has_focus() {
            plot.painter.rect_stroke(
                target,
                2,
                Stroke::new(1.0, palette.accent),
                StrokeKind::Inside,
            );
        }
        let cursor = response
            .hover_pos()
            .and_then(|point| hit.position(point))
            .map(|fraction| playback[0] + f64::from(fraction) * (playback[1] - playback[0]));
        let nearest = cursor.and_then(|at| timeline.nearest(at));
        let held = review.selected().and_then(|at| timeline.nearest(at));
        if let Some(sample) = nearest.or(held) {
            let fraction = timeline.position(sample.elapsed);
            hit.mark(&plot, fraction);
        }
        if selected.is_some() {
            let described = self.describe(&frame, palette);
            ui.ctx()
                .accesskit_node_builder(response.id, |node| node.set_description(described));
        }
        response.clone().on_hover_ui(|ui| {
            if let Some(sample) = nearest {
                if let Some(time) = sample.time {
                    ui.strong(format::time(time));
                }
                let reading = Frame::new(chart.devices, sample);
                ui.label(self.describe(&reading, palette));
                ui.separator();
            }
            ui.label(tr(
                "Click a sample to review it. Use Left and Right to step through history.",
            ));
        });
        if response.clicked() && cursor.is_some() {
            return nearest.map(|sample| sample.elapsed);
        }
        if response.has_focus() {
            // Or these keys would move the focus away too.
            let filter = egui::EventFilter {
                horizontal_arrows: true,
                ..Default::default()
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
            if ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, Key::Home)) {
                let first = timeline.columns().iter().flatten().next();
                return first.map(|sample| sample.elapsed);
            }
            let direction = ui.input_mut(|input| {
                i8::from(input.consume_key(egui::Modifiers::NONE, Key::ArrowRight))
                    - i8::from(input.consume_key(egui::Modifiers::NONE, Key::ArrowLeft))
            });
            if direction != 0 {
                let at = review.selected().unwrap_or(playback[1]);
                return timeline.step(at, direction).map(|sample| sample.elapsed);
            }
        }
        None
    }
}

enum HistoryHit {
    Linear(Rect),
    Dial {
        area: Rect,
        center: Pos2,
        radius: f32,
        /// The charts beside it, with the same time from left to right.
        lanes: Vec<Rect>,
    },
}

impl HistoryHit {
    fn rect(&self) -> Rect {
        match *self {
            Self::Linear(area) | Self::Dial { area, .. } => area,
        }
    }

    fn position(&self, point: Pos2) -> Option<f32> {
        let along = |area: &Rect| ((point.x - area.left()) / area.width()).clamp(0.0, 1.0);
        match self {
            Self::Linear(area) => Some(along(area)),
            Self::Dial {
                center,
                radius,
                lanes,
                ..
            } => {
                let lane = lanes.iter().find(|lane| lane.contains(point));
                lane.map(along)
                    .or_else(|| radial::position(*center, *radius, point))
            }
        }
    }

    fn mark(&self, plot: &Plot<'_>, at: f32) {
        let across = |area: &Rect| {
            let x = area.left() + area.width() * at;
            plot.line(
                [pos2(x, area.top()), pos2(x, area.bottom())],
                1.0,
                plot.palette.text,
            );
        };
        match self {
            Self::Linear(area) => across(area),
            Self::Dial {
                center,
                radius,
                lanes,
                ..
            } => {
                lanes.iter().for_each(across);
                let ends = [0.50, 1.01].map(|part| radial::point(*center, radius * part, at));
                plot.line(ends, 1.0, plot.palette.text);
            }
        }
    }
}

fn animate(enabled: bool, paused: bool, focused: bool, minimized: bool, active: bool) -> bool {
    enabled && !paused && focused && !minimized && active
}

fn phase(ui: &Ui, enabled: bool, paused: bool, active: bool) -> Option<f32> {
    let time = ui.input(|input| {
        animate(
            enabled,
            paused,
            input.focused,
            input.viewport().minimized == Some(true),
            active,
        )
        .then_some(input.time)
    })?;
    ui.ctx().request_repaint_after(Duration::from_millis(125));
    Some((time % 60.0) as f32)
}

struct Plot<'a> {
    painter: Painter,
    palette: &'a Palette,
}

impl Plot<'_> {
    fn panel(&self, area: Rect, radius: u8) {
        // The screen of Studio 84 has another color than its window.
        let fill = if self.palette.instrument_grid {
            self.palette.card
        } else {
            self.palette.background
        };
        self.painter.rect_filled(area, radius, fill);
        self.painter.rect_stroke(
            area,
            radius,
            Stroke::new(1.0, self.palette.border),
            StrokeKind::Inside,
        );
    }

    fn text(
        &self,
        at: Pos2,
        align: Align2,
        value: impl ToString,
        size: f32,
        color: Color32,
    ) -> Rect {
        self.painter
            .text(at, align, value, FontId::monospace(size), color)
    }

    fn line(&self, points: [Pos2; 2], width: f32, color: Color32) {
        self.painter.line_segment(points, Stroke::new(width, color));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many shapes the picture of the instrument has, all of them inside its place.
    fn drawn(view: View, area: Rect) -> usize {
        let ctx = egui::Context::default();
        let mut palette = Palette::default();
        // Without colors nothing would count as drawn.
        (palette.accent, palette.track) = (Color32::WHITE, Color32::GRAY);
        let mut output = ctx.run_ui(Default::default(), |ui| {
            view.preview(ui.painter(), area, &palette);
        });
        output.textures_delta.clear();
        let shapes = output
            .shapes
            .iter()
            .map(|one| one.shape.visual_bounding_rect());
        let shapes: Vec<Rect> = shapes.filter(|place| place.is_positive()).collect();
        for place in &shapes {
            assert!(area.contains_rect(*place), "{place:?} is outside {area:?}");
        }
        shapes.len()
    }

    #[test]
    fn each_instrument_has_its_own_picture_in_the_gallery() {
        let area = Rect::from_min_size(pos2(20.0, 30.0), vec2(160.0, 60.0));
        assert_eq!(drawn(View::Synapse, area), 17, "a hub with eight nodes");
        assert_eq!(drawn(View::Reactor, area), 10, "four rings between wings");
    }

    #[test]
    fn motion_requires_a_visible_focused_live_view_with_activity() {
        assert!(animate(true, false, true, false, true));
        assert!(!animate(false, false, true, false, true));
        assert!(!animate(true, true, true, false, true));
        assert!(!animate(true, false, false, false, true));
        assert!(!animate(true, false, true, true, true));
        assert!(!animate(true, false, true, false, false));
    }
}
