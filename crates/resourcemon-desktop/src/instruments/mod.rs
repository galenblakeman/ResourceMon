//! Instrument dashboards share the main chart's history, range and review.

mod forge;
mod radial;
mod reactor;
mod synapse;
mod telemetry;
mod topograph;

use std::time::Duration;

use eframe::egui::{
    self, Align2, Color32, FontId, Key, Painter, Pos2, Rect, Role, Sense, Stroke, StrokeKind, Ui,
    Vec2, WidgetInfo, pos2, vec2,
};
use resourcemon_core::SystemSample;

use crate::{
    chart::{Chart, Review},
    format,
    lang::tr,
    settings::{Settings, Theme},
    theme::{self, DashboardControls, Palette},
};
use telemetry::{Frame, Timeline};

#[derive(Clone, Copy)]
pub enum View {
    Synapse,
    Reactor,
    Forge,
    Topograph,
}

impl View {
    pub fn of(palette: &Palette) -> Option<Self> {
        match palette.dashboard_controls {
            DashboardControls::Finish(Theme::Synapse) => Some(Self::Synapse),
            DashboardControls::Finish(Theme::Reactor) => Some(Self::Reactor),
            DashboardControls::Finish(Theme::Forge) => Some(Self::Forge),
            DashboardControls::Finish(Theme::Topograph) => Some(Self::Topograph),
            _ => None,
        }
    }

    pub fn name(self) -> String {
        match self {
            Self::Synapse => Theme::Synapse.name(),
            Self::Reactor => Theme::Reactor.name(),
            Self::Forge => Theme::Forge.name(),
            Self::Topograph => Theme::Topograph.name(),
        }
    }

    pub fn fits(size: Vec2) -> bool {
        size.x >= 300.0 && size.y >= 115.0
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
        let palette = chart.palette;
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0, palette.card);
        let area = rect.shrink2(vec2(12.0, 8.0));
        let plot = Plot { painter, palette };
        let title = theme::lettering(palette.design.display, 16.0);
        plot.painter.text(
            area.left_top(),
            Align2::LEFT_TOP,
            self.name(),
            title,
            palette.text,
        );
        let empty = SystemSample::default();
        let sample = chart.history.latest().unwrap_or(&empty);
        let interval = settings.monitoring.interval().as_secs_f64();
        let timeline = Timeline::new(chart.history, review.until(), chart.seconds, interval);
        let frame = Frame::new(chart.devices, sample);
        let playback = timeline.range();
        let active = match self {
            Self::Synapse => frame.active(),
            Self::Reactor => frame.cpu.is_some_and(|cpu| cpu > 0.0),
            Self::Forge | Self::Topograph => false,
        };
        let phase = phase(ui, settings.instrument_motion, review.paused(), active);
        // Absolute controls inside the plot must not move the dashboard's layout cursor.
        let panel = &mut ui.new_child(egui::UiBuilder::new().max_rect(rect));
        let body = area.with_min_y(area.top() + 24.0);
        let hit = match self {
            Self::Synapse => {
                HistoryHit::Linear(synapse::draw(panel, &plot, body, &frame, &timeline, phase))
            }
            Self::Reactor => reactor::draw(&plot, body, &frame, &timeline, phase),
            Self::Forge => forge::draw(&plot, body, &frame, &timeline),
            Self::Topograph => topograph::draw(
                panel,
                &plot,
                body,
                &frame,
                &timeline,
                &mut settings.topograph_flat,
            ),
        };
        let target = hit.rect();
        let response = ui.interact(
            target,
            ui.scope_id().with("instrument timeline"),
            Sense::click(),
        );
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, tr("Chart")));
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
        if let Some(sample) =
            nearest.or_else(|| review.selected().and_then(|at| timeline.nearest(at)))
        {
            let fraction = timeline.position(sample.elapsed);
            hit.mark(&plot, fraction);
            response.clone().on_hover_ui(|ui| {
                if let Some(time) = sample.time {
                    ui.strong(format::time(time));
                }
                let reading = Frame::new(chart.devices, sample);
                ui.label(reading.summary());
                if let HistoryHit::Landscape { first, rows, .. } = hit {
                    ui.separator();
                    ui.strong(tr("Logical processors"));
                    ui.columns(2, |lanes| {
                        for (index, core) in (first..first + rows).enumerate() {
                            let reading = telemetry::core(sample, core).map(|value| value * 100.0);
                            lanes[index % 2].label(format!(
                                "{}  {}",
                                core + 1,
                                format::percent(reading)
                            ));
                        }
                    });
                }
            });
        }
        if response.clicked() && cursor.is_some() {
            return nearest.map(|sample| sample.elapsed);
        }
        if response.has_focus() {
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
    Landscape {
        area: Rect,
        first: usize,
        rows: usize,
    },
    Dial {
        area: Rect,
        center: Pos2,
        radius: f32,
    },
}

impl HistoryHit {
    fn rect(&self) -> Rect {
        match *self {
            Self::Linear(area) | Self::Dial { area, .. } | Self::Landscape { area, .. } => area,
        }
    }

    fn position(&self, point: Pos2) -> Option<f32> {
        match *self {
            Self::Linear(area) | Self::Landscape { area, .. } => {
                Some(((point.x - area.left()) / area.width()).clamp(0.0, 1.0))
            }
            Self::Dial { center, radius, .. } => radial::position(center, radius, point),
        }
    }

    fn mark(&self, plot: &Plot<'_>, at: f32) {
        let ends = match *self {
            Self::Linear(area) | Self::Landscape { area, .. } => {
                let x = area.left() + area.width() * at;
                [pos2(x, area.top()), pos2(x, area.bottom())]
            }
            Self::Dial { center, radius, .. } => [
                radial::point(center, radius * 0.70, at),
                radial::point(center, radius * 1.01, at),
            ],
        };
        plot.line(ends, 1.0, plot.palette.text);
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
        self.painter
            .rect_filled(area, radius, self.palette.background);
        self.painter.rect_stroke(
            area,
            radius,
            Stroke::new(1.0, self.palette.border),
            StrokeKind::Inside,
        );
    }

    fn text(&self, at: Pos2, align: Align2, value: impl ToString, size: f32, color: Color32) {
        self.painter
            .text(at, align, value, FontId::monospace(size), color);
    }

    fn line(&self, points: [Pos2; 2], width: f32, color: Color32) {
        self.painter.line_segment(points, Stroke::new(width, color));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
