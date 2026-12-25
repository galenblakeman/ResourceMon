//! The chart, drawn as WinMon's `CpuGraph.cs` draws it.

use eframe::egui::{
    Align2, Color32, FontId, Mesh, Painter, Pos2, Rect, Response, RichText, Role, Sense, Shape,
    Stroke, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use resourcemon_core::{History, SystemSample};

use crate::{
    format,
    resources::{Devices, Resource},
    theme::Palette,
    widgets::Unit,
};

/// Room for the labels: left, top, right and bottom.
const MARGIN: [f32; 4] = [46.0, 14.0, 10.0, 26.0];
const LABEL: f32 = 12.0;

/// What a chart shows and in which colors.
pub struct Chart<'a> {
    pub history: &'a History,
    pub devices: &'a Devices,
    pub palette: &'a Palette,
    pub seconds: f64,
}

/// The area of a plot and the time it covers.
struct Plot<'a> {
    painter: Painter,
    area: Rect,
    from: f64,
    to: f64,
    palette: &'a Palette,
}

impl Chart<'_> {
    /// Every resource in one plot. Percentages share its scale, and each rate has its own.
    pub fn overlay(&self, ui: &mut Ui, size: Vec2) -> Response {
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        let to = self.history.latest().map_or(0.0, |sample| sample.elapsed);
        let plot = Plot {
            painter: ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())),
            area: Rect::from_min_max(
                rect.min + vec2(MARGIN[0], MARGIN[1]),
                rect.max - vec2(MARGIN[2], MARGIN[3]),
            ),
            from: to - self.seconds,
            to,
            palette: self.palette,
        };
        if !plot.area.is_positive() {
            return response;
        }
        plot.guides(self.seconds);

        let shown: Vec<Resource> = self.devices.shown().collect();
        let mut scale_label = plot.area.right_top() + vec2(-4.0, 4.0);
        for resource in &shown {
            let metric = |sample: &SystemSample| self.devices.value(*resource, sample);
            let unit = self.devices.unit(*resource);
            let samples = self.history.between(plot.from, plot.to);
            let top = unit.axis_top(samples.filter_map(metric).fold(0.0, f64::max));
            if unit == Unit::Rate {
                let name = self.devices.name(*resource);
                let text = format!("{name} scale 0–{}", format::rate(Some(top)));
                let color = resource.color(&self.palette.readout);
                plot.text(scale_label, Align2::RIGHT_TOP, text, color);
                scale_label.y += LABEL + 4.0;
            }
            plot.line(
                self.history,
                &metric,
                top,
                resource.color(&self.palette.chart),
                *resource == Resource::SecondDisk,
                // More than two of them stack into a gray film.
                shown.len() <= 2,
            );
        }

        response.widget_info(|| {
            let sample = self.history.latest();
            let values = sample.map(|sample| {
                let value = |resource: &Resource| {
                    let name = self.devices.name(*resource);
                    format!("{name} {}", self.devices.text(*resource, sample))
                };
                shown.iter().map(value).collect::<Vec<_>>().join(", ")
            });
            let label = format!(
                "Chart of the last {}. Now: {}",
                format::length(self.seconds),
                values.unwrap_or_else(|| "no readings".into())
            );
            WidgetInfo::labeled(Role::Image, true, label)
        });
        self.pointer(&plot, response, &shown)
    }

    /// Marks the moment under the pointer and lists its readings.
    fn pointer(&self, plot: &Plot<'_>, response: Response, shown: &[Resource]) -> Response {
        let Some(pointer) = response.hover_pos().filter(|at| plot.area.contains(*at)) else {
            return response;
        };
        let part = f64::from((pointer.x - plot.area.left()) / plot.area.width());
        let at = plot.from + part * (plot.to - plot.from);
        // Beyond this there are no readings, such as before the application started.
        let near = (self.seconds / 40.0).max(3.0);
        let Some(sample) = self
            .history
            .nearest(at)
            .filter(|sample| (sample.elapsed - at).abs() <= near)
        else {
            return response;
        };
        let line = Stroke::new(1.0, self.palette.weak);
        plot.painter
            .vline(plot.x(sample.elapsed), plot.area.y_range(), line);
        response.on_hover_ui_at_pointer(|ui| {
            ui.label(RichText::new(format::ago(sample.elapsed - plot.to)).strong());
            for resource in shown {
                ui.horizontal(|ui| {
                    ui.spacing_mut().interact_size.y = 14.0;
                    let (key, _) = ui.allocate_exact_size(vec2(10.0, 3.0), Sense::hover());
                    let color = resource.color(&self.palette.chart);
                    ui.painter().rect_filled(key, 1, color);
                    let name = self.devices.name(*resource);
                    let value = self.devices.text(*resource, sample);
                    ui.label(format!("{name}  {value}"));
                });
            }
        })
    }
}

impl Plot<'_> {
    fn x(&self, elapsed: f64) -> f32 {
        let part = (elapsed - self.from) / (self.to - self.from);
        self.area.left() + self.area.width() * part as f32
    }

    fn text(&self, at: Pos2, align: Align2, text: String, color: Color32) {
        self.painter
            .text(at, align, text, FontId::proportional(LABEL), color);
    }

    /// The surface, lines at every quarter, and the labels of both axes.
    fn guides(&self, seconds: f64) {
        let (area, palette) = (self.area, self.palette);
        self.painter.rect_filled(area, 0, palette.card);
        for quarter in 0..=4_u8 {
            let part = f32::from(quarter) / 4.0;
            let y = area.top() + area.height() * part;
            let line = Stroke::new(1.0, palette.border);
            self.painter.hline(area.x_range(), y, line);
            let label = pos2(area.left() - 8.0, y);
            // A low chart has room for fewer labels.
            let every = match area.height() {
                ..32.0 => 4,
                32.0..64.0 => 2,
                _ => 1,
            };
            if quarter % every == 0 {
                let text = format!("{}%", 100 - 25 * quarter);
                self.text(label, Align2::RIGHT_CENTER, text, palette.weak);
            }

            let x = area.left() + area.width() * part;
            self.painter.vline(x, area.y_range(), line);
            // Labels at every quarter would touch in a narrow window.
            let narrow = area.width() < 320.0 && quarter % 2 == 1;
            if quarter == 4 || narrow {
                continue;
            }
            let time = format::length(seconds * f64::from(1.0 - part));
            let (align, text) = if quarter == 0 {
                (Align2::LEFT_TOP, format!("{time} ago"))
            } else {
                (Align2::CENTER_TOP, time)
            };
            self.text(pos2(x, area.bottom() + 6.0), align, text, palette.weak);
        }
    }

    fn line(
        &self,
        history: &History,
        metric: &dyn Fn(&SystemSample) -> Option<f64>,
        top: f64,
        color: Color32,
        dashed: bool,
        wash: bool,
    ) {
        let painter = self.painter.with_clip_rect(
            self.area
                .expand2(vec2(0.0, 1.0))
                .intersect(self.painter.clip_rect()),
        );
        // Two points for every two pixels is as much as a line can show.
        let resolution = (self.to - self.from) / f64::from(self.area.width()) * 2.0;
        let bottom = self.area.bottom();
        for run in history.runs(self.from, self.to, resolution, metric) {
            let line: Vec<Pos2> = run
                .into_iter()
                .map(|[at, value]| {
                    let level = (value / top).clamp(0.0, 1.0) as f32;
                    pos2(self.x(at), bottom - self.area.height() * level)
                })
                .collect();
            if wash {
                painter.add(below(&line, bottom, color.gamma_multiply(0.10)));
            }
            let stroke = Stroke::new(1.5, color);
            if dashed {
                painter.extend(Shape::dashed_line(&line, stroke, 5.0, 3.0));
            } else {
                painter.add(Shape::line(line, stroke));
            }
        }
    }
}

/// The area between a line and the bottom of its plot.
pub fn below(line: &[Pos2], bottom: f32, color: Color32) -> Mesh {
    let mut mesh = Mesh::default();
    for (index, point) in (0_u32..).zip(line) {
        mesh.colored_vertex(*point, color);
        mesh.colored_vertex(pos2(point.x, bottom), color);
        if index > 0 {
            let corner = index * 2;
            mesh.add_triangle(corner - 2, corner - 1, corner);
            mesh.add_triangle(corner - 1, corner, corner + 1);
        }
    }
    mesh
}
