use std::f32::consts::TAU;

use eframe::egui::{Align2, Color32, Pos2, Rect, Stroke, Ui, pos2, vec2};
use resourcemon_monitor::Resource;

use super::{
    Frame, Plot, Timeline,
    telemetry::{core, fraction},
};
use crate::{format, lang::tr};

const NODES: usize = 64;

pub(super) fn draw(
    ui: &mut Ui,
    plot: &Plot<'_>,
    area: Rect,
    frame: &Frame<'_>,
    history: &Timeline<'_>,
    phase: Option<f32>,
) -> Rect {
    let [network, history_area] = layout(area);
    plot.panel(network, 12);
    plot.panel(history_area, 12);
    graph(plot, network.shrink(8.0), frame, phase);

    let control = Rect::from_min_size(history_area.min + vec2(8.0, 5.0), vec2(82.0, 20.0));
    let id = ui.scope_id().with("synapse details");
    let mut details = ui.data(|data| data.get_temp::<bool>(id)).unwrap_or(false);
    if ui
        .put(
            control,
            eframe::egui::Button::selectable(details, tr("Details")).truncate(),
        )
        .clicked()
    {
        details = !details;
        ui.data_mut(|data| data.insert_temp(id, details));
    }
    let trace = history_area.shrink(8.0).with_min_y(control.bottom() + 4.0);
    if details {
        let y = trace.height() / 5.0;
        for (index, row) in frame.summary().lines().enumerate() {
            plot.text(
                trace.min + vec2(0.0, index as f32 * y),
                Align2::LEFT_TOP,
                row,
                10.0,
                plot.palette.text,
            );
        }
        // The historical cursor stays available when the ribbons are expanded into their readings.
    } else {
        let lanes = [
            (tr("CPU"), Resource::Cpu, frame.cpu),
            (tr("Memory"), Resource::Memory, frame.memory),
            (tr("GPU"), Resource::Gpu, frame.gpu),
        ];
        let row = trace.height() / lanes.len() as f32;
        for (index, (name, resource, value)) in lanes.into_iter().enumerate() {
            let lane = Rect::from_min_size(
                trace.min + vec2(0.0, index as f32 * row),
                vec2(trace.width(), row),
            );
            let color = plot.palette.chart.of(resource);
            plot.text(lane.min, Align2::LEFT_TOP, name, 10.0, color);
            plot.text(
                lane.right_top(),
                Align2::RIGHT_TOP,
                format::percent(value.map(|value| value as f32)),
                10.0,
                plot.palette.text,
            );
            let signal = lane
                .with_min_y(lane.top() + 14.0)
                .with_max_y(lane.bottom() - 3.0);
            ribbon(plot, signal, history, color, |sample| {
                fraction(frame.devices.value(resource, sample))
            });
        }
    }
    trace
}

fn layout(area: Rect) -> [Rect; 2] {
    let split = area.left() + area.width() * 0.65;
    [area.with_max_x(split - 4.0), area.with_min_x(split + 4.0)]
}

fn graph(plot: &Plot<'_>, area: Rect, frame: &Frame<'_>, phase: Option<f32>) {
    let colors = &plot.palette.chart;
    let center = area.center();
    let radius = (area.width() * 0.20).min(area.height() * 0.39);
    let inner = radius * 0.46;
    for orbit in [inner, radius * 0.72, radius] {
        plot.painter.circle_stroke(
            center,
            orbit,
            Stroke::new(0.7, colors.cpu.gamma_multiply(0.24)),
        );
    }
    let logical = frame.sample.cpu.logical.len();
    let shown = logical.min(NODES);
    for index in 0..shown {
        let (level, on) = (core(frame.sample, index), index % 2);
        let angle = TAU * index as f32 / shown as f32;
        let path = vec2(angle.sin(), -angle.cos());
        let node = center + path * radius * if on == 0 { 1.0 } else { 0.74 };
        let lead = center + path * inner;
        let color = level.map_or(plot.palette.track, |value| {
            colors.cpu.gamma_multiply(0.40 + value * 0.60)
        });
        plot.line(
            [lead, node],
            0.65 + level.unwrap_or(0.0) * 1.8,
            color.gamma_multiply(0.58),
        );
        plot.painter.circle_stroke(
            node,
            2.5 + level.unwrap_or(0.0) * 2.0,
            Stroke::new(0.8, color),
        );
        if let Some(value) = level.filter(|value| *value > 0.0) {
            plot.painter.circle_filled(node, 1.1 + value * 2.3, color);
            if let Some(time) = phase.filter(|_| value >= 0.20) {
                let at = (time * (0.45 + value * 0.45) + index as f32 * 0.17).fract();
                plot.painter
                    .circle_filled(lead.lerp(node, at), 1.0, colors.cpu);
            }
        }
    }
    let radius = inner.max(13.0);
    plot.painter
        .circle_filled(center, radius, plot.palette.card);
    plot.painter
        .circle_stroke(center, radius, Stroke::new(1.5, colors.cpu));
    plot.text(
        center - vec2(0.0, 5.0),
        Align2::CENTER_CENTER,
        format::percent(frame.cpu.map(|value| value as f32)),
        (radius * 0.49).clamp(9.0, 20.0),
        plot.palette.text,
    );
    plot.text(
        center + vec2(0.0, 8.0),
        Align2::CENTER_CENTER,
        tr("CPU"),
        10.0,
        colors.cpu,
    );

    let left = area.left() + area.width() * 0.17;
    let right = area.right() - area.width() * 0.17;
    let upper = area.top() + area.height() * 0.27;
    let lower = area.bottom() - area.height() * 0.26;
    let gpu = pos2(left, upper);
    let memory = pos2(right, upper);
    branch(
        plot,
        center,
        gpu,
        inner,
        colors.gpu,
        fraction(frame.gpu),
        phase,
    );
    branch(
        plot,
        center,
        memory,
        inner,
        colors.memory,
        fraction(frame.memory),
        None,
    );

    let tile = (area.width() * 0.022).clamp(4.0, 11.0);
    for x in -1..=1 {
        for y in -1..=1 {
            let node = gpu + vec2(x as f32, y as f32) * (tile + 2.0);
            let fill = if x == 0 && y == 0 {
                fraction(frame.gpu).map_or(plot.palette.card, |value| {
                    colors.gpu.gamma_multiply(0.22 + value * 0.78)
                })
            } else {
                plot.palette.card
            };
            plot.painter
                .rect_filled(Rect::from_center_size(node, vec2(tile, tile)), 2, fill);
            plot.painter.rect_stroke(
                Rect::from_center_size(node, vec2(tile, tile)),
                2,
                Stroke::new(0.7, colors.gpu),
                eframe::egui::StrokeKind::Inside,
            );
        }
    }
    let spread = (area.width() * 0.11).clamp(18.0, 77.0);
    for index in 0..8 {
        let x = memory.x + spread * (index as f32 / 7.0 - 0.5);
        let grip = pos2(x, memory.y + if index % 2 == 0 { -5.0 } else { 5.0 });
        plot.line([pos2(x, memory.y), grip], 1.0, colors.memory);
        plot.painter
            .circle_stroke(grip, 3.2, Stroke::new(1.0, colors.memory));
        if let Some(value) = fraction(frame.memory) {
            let fill = (value * 8.0 - index as f32).clamp(0.0, 1.0);
            plot.painter
                .circle_filled(grip, 2.6 * fill.sqrt(), colors.memory);
        }
    }
    for (point, name, value, color) in [
        (gpu, tr("GPU"), frame.gpu, colors.gpu),
        (memory, tr("Memory"), frame.memory, colors.memory),
    ] {
        plot.text(
            point - vec2(0.0, tile * 1.5 + 4.0),
            Align2::CENTER_BOTTOM,
            name,
            10.0,
            color,
        );
        plot.text(
            point + vec2(0.0, tile * 1.5 + 4.0),
            Align2::CENTER_TOP,
            format::percent(value.map(|value| value as f32)),
            12.0,
            plot.palette.text,
        );
    }
    for (x, label, values, color) in [
        (left, tr("Disk"), frame.disk, colors.disks[0]),
        (right, tr("Network"), frame.network, colors.network),
    ] {
        let end = pos2(x, lower);
        for (index, rate) in values.into_iter().enumerate() {
            let offset = vec2(0.0, (index as f32 - 0.5) * 7.0);
            // Logarithmic emphasis conveys throughput without assuming a link or drive capacity.
            let weight = rate.map(|rate| ((rate + 1.0).log10() / 9.0).min(1.0) as f32);
            let [from, to] = if index == 0 {
                [end, center]
            } else {
                [center, end]
            };
            branch(
                plot,
                from + offset,
                to + offset,
                inner,
                color,
                weight,
                phase,
            );
        }
        plot.painter
            .circle_stroke(end, 8.0, Stroke::new(1.0, color));
        plot.text(
            end + vec2(0.0, 10.0),
            Align2::CENTER_TOP,
            label,
            10.0,
            color,
        );
        if area.height() >= 155.0 {
            let rates = format!("{} / {}", format::rate(values[0]), format::rate(values[1]));
            plot.text(
                end + vec2(0.0, 24.0),
                Align2::CENTER_TOP,
                rates,
                10.0,
                plot.palette.text,
            );
        }
    }
    if area.height() >= 145.0 {
        plot.text(
            pos2(center.x, area.bottom()),
            Align2::CENTER_BOTTOM,
            format!("{}  {shown}/{logical}", tr("Logical processors")),
            10.0,
            plot.palette.weak,
        );
    }
}

fn branch(
    plot: &Plot<'_>,
    from: Pos2,
    to: Pos2,
    inner: f32,
    color: Color32,
    value: Option<f32>,
    phase: Option<f32>,
) {
    let distance = from.distance(to);
    if distance <= inner * 2.0 {
        return;
    }
    let away = (to - from).normalized();
    let across = vec2(-away.y, away.x);
    let a = from + away * inner;
    let b = to - away * inner;
    let bend = a.lerp(b, 0.5) + across * distance * 0.14;
    let point = |t: f32| a.lerp(bend, t).lerp(bend.lerp(b, t), t);
    let width = value.unwrap_or(0.0);
    let ink = value.map_or(plot.palette.track, |_| {
        color.gamma_multiply(0.33 + width * 0.60)
    });
    let mut previous = a;
    for index in 1..=12 {
        let next = point(index as f32 / 12.0);
        plot.line([previous, next], 0.8 + width * 2.0, ink);
        previous = next;
    }
    if width > 0.0 {
        let position = phase.map_or(0.56, |time| (time * (0.25 + 0.75 * width)).fract());
        let head = point(position);
        let tail = head - away * 5.0;
        plot.line([tail + across * 2.5, head], 1.15, color);
        plot.line([tail - across * 2.5, head], 1.15, color);
    }
}

fn ribbon(
    plot: &Plot<'_>,
    area: Rect,
    history: &Timeline<'_>,
    color: Color32,
    value: impl Fn(&resourcemon_core::SystemSample) -> Option<f32>,
) {
    if area.height() <= 1.0 {
        return;
    }
    plot.painter.hline(
        area.x_range(),
        area.bottom(),
        Stroke::new(0.7, plot.palette.border),
    );
    let mut previous: Option<(&resourcemon_core::SystemSample, Pos2)> = None;
    for sample in history.columns() {
        let point = sample.and_then(|sample| {
            let level = value(sample)?;
            let point = pos2(
                area.left() + area.width() * history.position(sample.elapsed),
                area.bottom() - area.height() * level,
            );
            Some((sample, point))
        });
        if let Some((sample, next)) = point {
            if let Some((_, last)) =
                previous.filter(|(before, _)| history.connected(before, sample))
            {
                plot.line([last, next], 6.0, color.gamma_multiply(0.15));
                plot.line([last, next], 1.5, color);
            } else {
                plot.painter.circle_filled(next, 1.5, color);
            }
        }
        previous = point;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graph_and_ribbons_have_separate_space_at_supported_widths() {
        for width in [276.0, 600.0, 1100.0, 2500.0] {
            let area = Rect::from_min_size(Pos2::ZERO, vec2(width, 110.0));
            let [graph, ribbons] = layout(area);
            assert!(area.contains_rect(graph) && area.contains_rect(ribbons));
            assert!(ribbons.width() >= 82.0);
            assert!(!graph.intersects(ribbons));
        }
    }
}
