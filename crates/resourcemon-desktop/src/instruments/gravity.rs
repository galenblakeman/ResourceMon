use std::{f32::consts::TAU, sync::LazyLock};

use eframe::egui::{
    self, Align2, Color32, Painter, Pos2, Rect, Role, Sense, Shape, Stroke, Ui, Vec2, WidgetInfo,
    pos2, vec2,
};
use resourcemon_core::{SortKey, SystemSample};
use resourcemon_monitor::devices::{Resource, Unit};
use resourcemon_monitor::reading::Reading;

use super::{
    Frame, Plot, Timeline,
    telemetry::{fraction, nonnegative},
};
use crate::{
    activity::Tab, format, lang::tr, settings::Settings, theme::Palette, widgets::named_list,
};

const CELLS: usize = 32;
const RIM: usize = 96;
static ORBIT: LazyLock<[Vec2; RIM + 1]> =
    LazyLock::new(|| std::array::from_fn(|i| Vec2::angled(TAU * (i as f32 / RIM as f32 - 0.25))));

struct Orbit {
    center: Pos2,
    radius: Vec2,
}

impl Orbit {
    fn at(&self, turn: f32, scale: f32) -> Pos2 {
        let ray = Vec2::angled(TAU * (turn - 0.25));
        self.project(ray, scale)
    }

    fn project(&self, direction: Vec2, scale: f32) -> Pos2 {
        let size = self.radius * scale;
        self.center
            + vec2(
                direction.x * size.x,
                (direction.y - 0.22 * direction.x) * size.y,
            )
    }

    fn path(&self, scale: f32, stroke: Stroke) -> Shape {
        Shape::line(
            ORBIT.iter().map(|ray| self.project(*ray, scale)).collect(),
            stroke,
        )
    }

    fn memory(&self, plot: &Plot<'_>, used: Option<f32>) {
        const SCALE: f32 = 0.71;
        for index in 0..CELLS {
            let from = index as f32 / CELLS as f32;
            let end = (index as f32 + 0.72) / CELLS as f32;
            let point = |at| self.at(at - 0.22, SCALE);
            plot.line([point(from), point(end)], 2.0, plot.palette.track);
            if let Some(used) = used.filter(|used| *used > from) {
                plot.line(
                    [point(from), point(used.min(end))],
                    2.5,
                    plot.palette.chart.memory,
                );
            }
        }
    }
}

pub(super) fn preview(painter: &Painter, area: Rect, palette: &Palette) {
    let orbit = Orbit {
        center: area.center(),
        radius: area.size() * vec2(0.44, 0.38),
    };
    for scale in [0.39, 0.71, 1.0] {
        painter.add(orbit.path(scale, Stroke::new(0.75, palette.track)));
    }
    painter.circle_filled(orbit.center, area.height() * 0.12, palette.chart.cpu);
    painter.circle_filled(
        orbit.at(0.33, 1.0),
        area.height() * 0.065,
        palette.chart.gpu,
    );
    painter.circle_filled(
        orbit.at(0.66, 1.0),
        area.height() * 0.045,
        palette.chart.disks[0],
    );
}

pub(super) fn draw(
    ui: &mut Ui,
    plot: &Plot<'_>,
    area: Rect,
    frame: &Frame<'_>,
    (timeline, reviewed): (&Timeline<'_>, Option<&SystemSample>),
    shown: &[Resource],
    settings: &mut Settings,
) -> Rect {
    let width = (area.width() * 0.30).clamp(114.0, 285.0);
    let split = area.right() - width;
    let map = area.with_max_x(split - 5.0);
    let detail = area.with_min_x(split + 3.0);
    plot.panel(map, 8);
    plot.panel(detail, 8);
    let id = ui.scope_id().with("gravity focus");
    let mut selected = ui
        .data(|data| data.get_temp::<Resource>(id))
        .filter(|resource| shown.contains(resource))
        .or_else(|| {
            shown.iter().copied().find(|resource| {
                nonnegative(frame.devices.value(*resource, frame.sample)).is_some()
            })
        })
        .or_else(|| shown.iter().copied().next())
        .unwrap_or(Resource::Cpu);

    let map_plot = Plot {
        painter: plot.painter.with_clip_rect(map),
        palette: plot.palette,
    };
    map_contents(ui, &map_plot, map, frame, shown, &mut selected, settings);
    let trace = inspector(
        ui,
        plot,
        detail.shrink(8.0),
        frame,
        (timeline, reviewed),
        shown,
        &mut selected,
    );
    ui.data_mut(|data| data.insert_temp(id, selected));
    trace
}

fn map_contents(
    ui: &mut Ui,
    plot: &Plot<'_>,
    area: Rect,
    frame: &Frame<'_>,
    shown: &[Resource],
    selected: &mut Resource,
    settings: &mut Settings,
) {
    let palette = plot.palette;
    let grid = Stroke::new(0.65, palette.background.lerp_to_gamma(palette.track, 0.37));
    for index in 1..8 {
        let at = index as f32 / 8.0;
        plot.painter
            .vline(area.lerp_inside(vec2(at, 0.0)).x, area.y_range(), grid);
    }
    for index in 1..6 {
        let at = index as f32 / 6.0;
        plot.painter
            .hline(area.x_range(), area.lerp_inside(vec2(0.0, at)).y, grid);
    }

    let compact = area.height() < 178.0 || area.width() < 345.0;
    let orbit = Orbit {
        center: area.center() - vec2(0.0, 2.0),
        radius: area.size() * vec2(0.43, if compact { 0.28 } else { 0.34 }),
    };
    for scale in [0.44, 1.0] {
        plot.painter
            .add(orbit.path(scale, Stroke::new(0.85, palette.track)));
    }
    if shown.contains(&Resource::Memory) {
        orbit.memory(plot, fraction(frame.memory));
    }

    if !compact {
        satellites(ui, plot, area, &orbit, frame.sample, settings);
    }
    let radius = (area.height() * 0.085).clamp(8.0, 30.0);
    if shown.contains(&Resource::Cpu) && !compact {
        core_ring(plot, orbit.center, radius + 7.0, &frame.sample.cpu.logical);
    }
    for &resource in shown {
        let (at, size, above) = match resource {
            Resource::Cpu => (orbit.center, radius, false),
            Resource::Memory => (orbit.at(0.83, 0.71), radius * 0.18, true),
            Resource::Gpu => (orbit.at(0.32, 0.97), radius * 0.61, false),
            Resource::Disk(0) => (orbit.at(0.64, 0.99), radius * 0.34, false),
            Resource::Disk(1) if !compact => (orbit.at(0.72, 0.86), radius * 0.29, true),
            Resource::Network => (orbit.at(0.14, 0.95), radius * 0.31, true),
            Resource::Disk(_) => continue,
        };
        node(ui, plot, area, frame, (resource, at, size, above), selected);
    }
}

fn core_ring(plot: &Plot<'_>, center: Pos2, radius: f32, logical: &[f32]) {
    let group = logical.len().max(1).div_ceil(CELLS);
    let count = logical.len().div_ceil(group);
    for (index, cores) in logical.chunks(group).enumerate() {
        let (sum, valid) = cores
            .iter()
            .filter_map(|value| fraction(Some(f64::from(*value))))
            .fold((0.0, 0), |(sum, valid), value| (sum + value, valid + 1));
        let at = center + Vec2::angled(TAU * index as f32 / count as f32) * radius;
        if valid > 0 {
            let level = sum / valid as f32;
            let color = plot
                .palette
                .track
                .lerp_to_gamma(plot.palette.chart.cpu, 0.25 + 0.75 * level);
            plot.painter.circle_filled(at, 1.0 + 1.35 * level, color);
        } else {
            plot.painter
                .circle_stroke(at, 1.2, Stroke::new(0.7, plot.palette.track));
        }
    }
}

fn satellites(
    ui: &mut Ui,
    plot: &Plot<'_>,
    area: Rect,
    orbit: &Orbit,
    sample: &SystemSample,
    settings: &mut Settings,
) {
    let programs = sample
        .apps
        .top
        .iter()
        .filter_map(|app| {
            let load = fraction(app.value(SortKey::Cpu))?;
            Some((app.name.as_ref(), load))
        })
        .take(5);
    let mut tooltip = String::new();
    for (index, (name, load)) in programs.enumerate() {
        let point = orbit.at(0.85 + index as f32 * 0.021, 1.0);
        let color = plot
            .palette
            .track
            .lerp_to_gamma(plot.palette.accent, 0.45 + load * 0.55);
        plot.painter.circle_filled(point, 2.0 + load * 1.5, color);
        use std::fmt::Write as _;
        let _ = writeln!(tooltip, "{}  {}", name, format::percent(Some(load * 100.0)));
    }
    let button = Rect::from_min_size(area.min + vec2(8.0, 7.0), vec2(112.0, 21.0));
    let response = ui.put(button, egui::Button::new(tr("Processes")).truncate());
    if !tooltip.is_empty() {
        response.clone().on_hover_text(tooltip);
    }
    if response.clicked() {
        settings.activity = Tab::Processes;
        settings.activity_collapsed = false;
    }
}

fn node(
    ui: &mut Ui,
    plot: &Plot<'_>,
    area: Rect,
    frame: &Frame<'_>,
    (resource, at, radius, above): (Resource, Pos2, f32, bool),
    selected: &mut Resource,
) {
    let palette = plot.palette;
    let name = frame.devices.name(resource);
    let unit = frame.devices.unit(resource);
    let value = nonnegative(frame.devices.value(resource, frame.sample));
    let value_text = value.map_or_else(|| format::MISSING.into(), |level| unit.text(level));
    let color = palette.chart.of(resource);
    let height = 15.0;
    let title = format!("{name}  {value_text}");
    let text = plot.painter.layout_no_wrap(
        title.clone(),
        egui::FontId::proportional(11.0),
        Color32::PLACEHOLDER,
    );
    let width = (text.size().x + 8.0).min(area.width() * 0.30);
    let label_at = pos2(
        at.x.clamp(
            area.left() + width / 2.0 + 2.0,
            area.right() - width / 2.0 - 2.0,
        ),
        (at.y + if above { -1.0 } else { 1.0 } * (radius + 11.0)).clamp(
            area.top() + height / 2.0 + 1.0,
            area.bottom() - height / 2.0 - 1.0,
        ),
    );
    let label = Rect::from_center_size(label_at, vec2(width, height));
    let body = Rect::from_center_size(at, Vec2::splat((2.0 * radius + 8.0).max(18.0)));
    let response = ui.interact(
        label.union(body),
        ui.scope_id().with(resource.key()),
        Sense::click(),
    );
    if response.clicked() {
        *selected = resource;
    }
    let chosen = *selected == resource;
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &title));
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_selected(chosen));
    let focus = response.has_focus();
    let hovered = response.hovered();
    response.on_hover_text(&title);

    if value.is_some() {
        let level = if unit == Unit::Percent {
            fraction(value).unwrap_or_default()
        } else {
            0.4
        };
        let glow = 0.1 + 0.18 * level;
        for (size, light) in [
            (1.56, glow * 0.40),
            (1.25, glow),
            (1.0, 0.65 + 0.35 * level),
        ] {
            let shade = palette.background.lerp_to_gamma(color, light);
            plot.painter.circle_filled(at, radius * size, shade);
        }
        if radius >= 6.0 {
            let glint = palette.text.lerp_to_gamma(color, 0.35);
            plot.painter
                .circle_filled(at - vec2(0.24, 0.26) * radius, radius * 0.25, glint);
        }
    } else {
        plot.painter
            .circle_stroke(at, radius.max(3.0), Stroke::new(1.0, palette.track));
    }
    if chosen || focus || hovered {
        let ink = if focus { palette.text } else { palette.accent };
        plot.painter.circle_stroke(
            at,
            radius + 4.0,
            Stroke::new(if chosen { 1.6 } else { 0.9 }, ink),
        );
    }
    if let Some(critical) =
        crate::finishes::Alert::critical(value.filter(|_| unit == Unit::Percent))
    {
        let warn = at + vec2(radius * 0.75 + 5.0, -radius * 0.75);
        let size = if critical { 4.0 } else { 3.0 };
        plot.painter.add(crate::pictures::diamond(
            warn,
            size,
            Color32::TRANSPARENT,
            Stroke::new(1.4, palette.text),
        ));
    }
    plot.painter.rect_filled(
        label,
        3,
        if chosen {
            palette.selected
        } else {
            palette.background
        },
    );
    plot.painter.with_clip_rect(label).galley(
        label.center() - text.size() / 2.0,
        text,
        if chosen {
            palette.selected_text
        } else {
            palette.text
        },
    );
    if resource == Resource::Network {
        for (index, rate) in frame.network.into_iter().enumerate() {
            if rate.is_some_and(|rate| rate > 0.0) {
                let sign = if index == 0 { -1.0 } else { 1.0 };
                let tail = at + vec2(8.0 * sign, radius + 6.0 + index as f32 * 4.0);
                plot.painter
                    .arrow(tail, vec2(14.0 * sign, 0.0), Stroke::new(0.8, color));
            }
        }
    }
}

fn inspector(
    ui: &mut Ui,
    plot: &Plot<'_>,
    area: Rect,
    frame: &Frame<'_>,
    (timeline, reviewed): (&Timeline<'_>, Option<&SystemSample>),
    shown: &[Resource],
    resource: &mut Resource,
) -> Rect {
    let heading = area.with_max_y(area.top() + 22.0);
    let heading = ui.scope_builder(egui::UiBuilder::new().max_rect(heading), |ui| {
        let list = egui::ComboBox::from_id_salt("inspected resource")
            .selected_text(frame.devices.name(*resource))
            .width(heading.width())
            .truncate()
            .show_ui(ui, |ui| {
                for &one in shown {
                    ui.selectable_value(resource, one, frame.devices.name(one));
                }
            });
        named_list(list.response, tr("Resource")).rect
    });
    let resource = *resource;
    let reading = Reading::Whole(resource);
    let sample = reviewed.unwrap_or(frame.sample);
    let unit = reading.unit(frame.devices);
    let (value, detail) = reading.gauge_text(frame.devices, sample);
    let value = nonnegative(reading.value(frame.devices, sample))
        .map_or_else(|| format::MISSING.into(), |_| value);
    let short = area.height() < 150.0;
    let temporal = reviewed.and_then(|sample| sample.time).map(format::time);
    let history_time = temporal.as_deref().unwrap_or_else(|| tr("Now"));
    let top = heading.inner.bottom();
    let ink = plot.palette.text;
    let text_size = if short { 13.0 } else { 21.0 };
    plot.text(
        pos2(area.left(), top + 3.0),
        Align2::LEFT_TOP,
        value,
        text_size,
        ink,
    );
    let mut history_top = top + text_size + 6.0;
    if !short {
        let detail = match resource {
            Resource::Cpu => {
                let watts = sample
                    .cpu
                    .power
                    .filter(|power| power.is_finite() && *power >= 0.0);
                format!("{detail}  ·  {}", format::watts(watts))
            }
            Resource::Disk(_) => {
                let [read, write] = reading
                    .directions(frame.devices, sample)
                    .unwrap_or_default()
                    .map(nonnegative);
                format!(
                    "{} {}  ·  {} {}",
                    tr("Read"),
                    format::rate(read),
                    tr("Write"),
                    format::rate(write)
                )
            }
            _ => detail,
        };
        plot.painter.with_clip_rect(area).text(
            pos2(area.left(), history_top),
            Align2::LEFT_TOP,
            detail,
            egui::FontId::proportional(11.0),
            ink,
        );
        history_top += 20.0;
    }
    let axis = if unit == Unit::Rate || matches!(resource, Resource::Disk(_)) {
        Unit::Rate
    } else {
        unit
    };
    let rates = |sample: &SystemSample| -> [Option<f64>; 2] {
        if axis == Unit::Rate {
            reading
                .directions(frame.devices, sample)
                .unwrap_or_default()
                .map(nonnegative)
        } else {
            [nonnegative(reading.value(frame.devices, sample)), None]
        }
    };
    let peak = timeline
        .columns()
        .iter()
        .flatten()
        .flat_map(|sample| rates(sample))
        .flatten()
        .fold(0.0, f64::max);
    let limit = axis.axis_top(peak);
    let trace = area.with_min_y((history_top + 14.0).min(area.bottom() - 4.0));
    if trace.height() > 8.0 {
        plot.text(
            pos2(area.left(), history_top),
            Align2::LEFT_TOP,
            axis.scale(limit),
            10.0,
            plot.palette.weak,
        );
        plot.text(
            pos2(area.right(), history_top),
            Align2::RIGHT_TOP,
            history_time,
            10.0,
            plot.palette.weak,
        );
    }
    trace_history(
        plot,
        trace,
        timeline,
        limit,
        [plot.palette.chart.of(resource), plot.palette.accent],
        rates,
    );
    trace
}

fn trace_history(
    plot: &Plot<'_>,
    area: Rect,
    timeline: &Timeline<'_>,
    top: f64,
    colors: [Color32; 2],
    series: impl Fn(&SystemSample) -> [Option<f64>; 2],
) {
    for at in [0.0, 0.5, 1.0] {
        let y = area.top() + at * area.height();
        plot.painter
            .hline(area.x_range(), y, Stroke::new(0.7, plot.palette.track));
    }
    let mut previous = None;
    let mut points = [None; 2];
    for sample in timeline.columns() {
        let Some(sample) = *sample else {
            previous = None;
            points = [None; 2];
            continue;
        };
        let connected = previous.is_some_and(|older| timeline.connected(older, sample));
        let x = area.left() + area.width() * timeline.position(sample.elapsed);
        for (index, value) in series(sample).into_iter().enumerate() {
            let point = value.map(|value| {
                pos2(
                    x,
                    area.bottom() - area.height() * (value / top).clamp(0.0, 1.0) as f32,
                )
            });
            if let Some((start, end)) = points[index].zip(point).filter(|_| connected) {
                plot.line([start, end], 1.4, colors[index]);
            } else if let Some(at) = point {
                plot.painter.circle_filled(at, 1.3, colors[index]);
            }
            points[index] = point;
        }
        previous = Some(sample);
    }
}
