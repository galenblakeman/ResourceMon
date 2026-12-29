use eframe::egui::{Align2, Button, Color32, Mesh, Pos2, Rect, Stroke, Ui, pos2, vec2};
use resourcemon_core::SystemSample;
use resourcemon_monitor::Resource;

use super::{
    Frame, HistoryHit, Plot, Timeline,
    telemetry::{core, fraction, nonnegative},
};
use crate::{format, lang::tr};

const ROWS: usize = 12;

pub(super) fn draw(
    ui: &mut Ui,
    plot: &Plot<'_>,
    area: Rect,
    frame: &Frame<'_>,
    history: &Timeline<'_>,
    flat: &mut bool,
) -> HistoryHit {
    let [cpu, gpu, side] = layout(area);
    let palette = plot.palette;
    for panel in [cpu, gpu, side] {
        plot.panel(panel, 4);
    }
    let sample_cores = |sample: &SystemSample| sample.cpu.logical.len();
    let cores = history
        .columns()
        .iter()
        .flatten()
        .map(|sample| sample_cores(sample))
        .max()
        .unwrap_or(0)
        .max(sample_cores(frame.sample));
    let id = ui.scope_id().with("topograph core page");
    let pages = cores.div_ceil(ROWS).max(1);
    let mut page = ui
        .data(|data| data.get_temp::<usize>(id))
        .unwrap_or(0)
        .min(pages - 1);
    let control =
        |right, width| Rect::from_min_size(pos2(right - width, cpu.top() + 3.0), vec2(width, 19.0));
    let button = control(cpu.right() - 5.0, 80.0);
    let forced_flat = cpu.height() < 91.0 || cpu.width() < 310.0;
    if !forced_flat
        && ui
            .put(button, Button::selectable(*flat, tr("2D map")).truncate())
            .clicked()
    {
        *flat = !*flat;
    }
    if pages > 1 && cpu.width() >= 250.0 {
        let next = control(button.left() - 4.0, 64.0);
        let previous = control(next.left() - 3.0, 88.0);
        let arrow = |right, active| {
            Button::new(if right { tr("Next") } else { tr("Previous") })
                .truncate()
                .sense(if active {
                    eframe::egui::Sense::click()
                } else {
                    eframe::egui::Sense::hover()
                })
        };
        if ui.put(previous, arrow(false, page > 0)).clicked() {
            page = page.saturating_sub(1);
        }
        if ui.put(next, arrow(true, page + 1 < pages)).clicked() {
            page = (page + 1).min(pages - 1);
        }
        ui.data_mut(|data| data.insert_temp(id, page));
    }
    let first = page * ROWS;
    let rows = cores.saturating_sub(first).min(ROWS);
    let label = if cpu.width() >= 470.0 {
        tr("Logical processors")
    } else {
        tr("CPU")
    };
    let title = if rows > 0 {
        format!("{label}  {}-{}/{cores}", first + 1, first + rows)
    } else {
        label.to_owned()
    };
    plot.text(
        cpu.min + vec2(8.0, 4.0),
        Align2::LEFT_TOP,
        title,
        11.0,
        palette.chart.cpu,
    );
    let cpu_plot = cpu.shrink2(vec2(9.0, 6.0)).with_min_y(cpu.top() + 32.0);
    let flat = *flat || forced_flat;
    if rows == 0 {
        plot.text(
            cpu_plot.center(),
            Align2::CENTER_CENTER,
            tr("Unavailable"),
            11.0,
            palette.weak,
        );
    } else if flat {
        heat(
            plot,
            cpu_plot,
            history,
            rows,
            palette.chart.cpu,
            |sample, row| core(sample, first + row),
        );
    } else {
        surface(plot, cpu_plot, history, first, rows);
    }

    let gpu_area = gpu.shrink2(vec2(9.0, 6.0));
    let gpu_plot = gpu_area.with_min_y(gpu_area.top() + 14.0);
    plot.text(
        gpu_area.min,
        Align2::LEFT_TOP,
        tr("GPU"),
        11.0,
        palette.chart.gpu,
    );
    let annotation = format::percent(frame.gpu.map(|value| value as f32));
    plot.text(
        gpu_area.right_top(),
        Align2::RIGHT_TOP,
        annotation,
        11.0,
        palette.text,
    );
    if flat {
        heat(
            plot,
            gpu_plot,
            history,
            1,
            palette.chart.gpu,
            |sample, _| fraction(frame.devices.value(Resource::Gpu, sample)),
        );
    } else {
        relief(plot, gpu_plot, history, frame);
    }

    let right = side.shrink2(vec2(8.0, 5.0));
    let split = |a, b| {
        right
            .with_min_y(right.top() + right.height() * a)
            .with_max_y(right.top() + right.height() * b)
    };
    memory(plot, split(0.0, 0.26), frame);
    network(plot, split(0.29, 0.65), frame, history);
    temperatures(plot, split(0.68, 1.0), frame, history);
    HistoryHit::Landscape {
        area: cpu_plot.union(gpu_plot),
        first,
        rows,
    }
}

fn layout(area: Rect) -> [Rect; 3] {
    let x = area.left() + area.width() * 0.69;
    let y = area.top() + area.height() * 0.64;
    [
        area.with_max_x(x - 4.0).with_max_y(y - 3.0),
        area.with_max_x(x - 4.0).with_min_y(y + 3.0),
        area.with_min_x(x + 4.0),
    ]
}

/// Time maps only to x. Depth and elevation change y without shifting historical hit targets.
fn elevation(area: Rect, time: f32, row: f32, level: f32) -> Pos2 {
    pos2(
        area.left() + area.width() * time,
        area.top() + area.height() * (0.69 - 0.15 * time + 0.29 * row - 0.53 * level),
    )
}

fn surface(plot: &Plot<'_>, area: Rect, history: &Timeline<'_>, first: usize, rows: usize) {
    let color = plot.palette.chart.cpu;
    let row_y = |row| (row as f32 / rows.saturating_sub(1).max(1) as f32).clamp(0.0, 1.0);
    for tick in 0..=8 {
        let time = tick as f32 / 8.0;
        plot.line(
            [
                elevation(area, time, 0.0, 0.0),
                elevation(area, time, 1.0, 0.0),
            ],
            0.7,
            plot.palette.border,
        );
    }
    let mut mesh = Mesh::default();
    let mut lines = Vec::with_capacity(history.columns().len() * rows);
    for index in 0..rows {
        let depth = row_y(index);
        plot.line(
            [
                elevation(area, 0.0, depth, 0.0),
                elevation(area, 1.0, depth, 0.0),
            ],
            0.6,
            plot.palette.border,
        );
        for adjacent in history.columns().windows(2) {
            let [Some(a), Some(b)] = adjacent else {
                continue;
            };
            if !history.connected(a, b) {
                continue;
            }
            let t0 = history.position(a.elapsed);
            let t1 = history.position(b.elapsed);
            let [Some(a0), Some(b0)] = [core(a, first + index), core(b, first + index)] else {
                continue;
            };
            let front = [
                elevation(area, t0, depth, a0),
                elevation(area, t1, depth, b0),
            ];
            lines.push((front, 0.75, color.gamma_multiply(0.40 + (a0 + b0) * 0.28)));
            if index + 1 == rows {
                continue;
            }
            let [Some(a1), Some(b1)] = [core(a, first + index + 1), core(b, first + index + 1)]
            else {
                continue;
            };
            let next = row_y(index + 1);
            let vertices = [
                (front[0], a0),
                (front[1], b0),
                (elevation(area, t0, next, a1), a1),
                (elevation(area, t1, next, b1), b1),
            ];
            let offset = mesh.vertices.len() as u32;
            for (point, level) in vertices {
                mesh.colored_vertex(
                    point,
                    plot.palette.card.lerp_to_gamma(color, 0.12 + 0.56 * level),
                );
            }
            for triangle in [[0, 1, 2], [1, 2, 3]] {
                mesh.add_triangle(
                    offset + triangle[0],
                    offset + triangle[1],
                    offset + triangle[2],
                );
                let triangle = triangle.map(|index| vertices[index as usize]);
                for level in [0.25, 0.50, 0.75] {
                    if let Some(contour) = contour(triangle, level) {
                        lines.push((contour, 0.9, color));
                    }
                }
            }
        }
    }
    plot.painter.add(mesh);
    for (points, width, color) in lines {
        plot.line(points, width, color);
    }
}

fn contour(triangle: [(Pos2, f32); 3], level: f32) -> Option<[Pos2; 2]> {
    let mut points = [[0, 1], [1, 2], [2, 0]].into_iter().filter_map(|[a, b]| {
        let [(p, lo), (q, hi)] = [triangle[a], triangle[b]];
        ((lo < level) != (hi < level)).then(|| p.lerp(q, (level - lo) / (hi - lo)))
    });
    Some([points.next()?, points.next()?])
}

fn heat(
    plot: &Plot<'_>,
    area: Rect,
    history: &Timeline<'_>,
    rows: usize,
    color: Color32,
    level: impl Fn(&SystemSample, usize) -> Option<f32>,
) {
    let width = area.width() / history.columns().len() as f32;
    let height = area.height() / rows as f32;
    if width < 1.0 || height < 1.0 {
        return;
    }
    for (column, sample) in history.columns().iter().enumerate() {
        for row in 0..rows {
            let value = sample.and_then(|sample| level(sample, row));
            let color = value.map_or(plot.palette.card, |value| {
                plot.palette.card.lerp_to_gamma(color, 0.15 + 0.85 * value)
            });
            let point = area.min + vec2(width * column as f32, height * row as f32);
            plot.painter.rect_filled(
                Rect::from_min_size(point, vec2(width - 0.8, height - 0.7)),
                0,
                color,
            );
        }
    }
}

fn relief(plot: &Plot<'_>, area: Rect, history: &Timeline<'_>, frame: &Frame<'_>) {
    let color = plot.palette.chart.gpu;
    let mut mesh = Mesh::default();
    let mut lines = Vec::with_capacity(history.columns().len());
    for adjacent in history.columns().windows(2) {
        let [Some(a), Some(b)] = adjacent else {
            continue;
        };
        if !history.connected(a, b) {
            continue;
        }
        let value = |sample| fraction(frame.devices.value(Resource::Gpu, sample));
        let [Some(a0), Some(b0)] = [value(a), value(b)] else {
            continue;
        };
        let t0 = history.position(a.elapsed);
        let t1 = history.position(b.elapsed);
        let points = [
            elevation(area, t0, 0.9, a0),
            elevation(area, t1, 0.9, b0),
            elevation(area, t0, 0.9, 0.0),
            elevation(area, t1, 0.9, 0.0),
        ];
        let start = mesh.vertices.len() as u32;
        for (index, point) in points.into_iter().enumerate() {
            let ink = if index < 2 {
                color.gamma_multiply(0.59)
            } else {
                plot.palette.card
            };
            mesh.colored_vertex(point, ink);
        }
        mesh.add_triangle(start, start + 1, start + 2);
        mesh.add_triangle(start + 1, start + 2, start + 3);
        lines.push([points[0], points[1]]);
    }
    plot.painter.add(mesh);
    plot.line(
        [
            elevation(area, 0.0, 0.9, 0.0),
            elevation(area, 1.0, 0.9, 0.0),
        ],
        1.0,
        plot.palette.border,
    );
    for line in lines {
        plot.line(line, 1.4, color);
    }
    if frame.gpu.is_none() {
        plot.text(
            area.center(),
            Align2::CENTER_CENTER,
            tr("Unavailable"),
            10.0,
            plot.palette.weak,
        );
    }
}

fn memory(plot: &Plot<'_>, area: Rect, frame: &Frame<'_>) {
    let color = plot.palette.chart.memory;
    plot.text(area.min, Align2::LEFT_TOP, tr("Memory"), 11.0, color);
    plot.text(
        area.right_top(),
        Align2::RIGHT_TOP,
        format::percent(frame.memory.map(|value| value as f32)),
        10.0,
        plot.palette.text,
    );
    let bar = area.with_min_y(area.top() + 15.0);
    if bar.height() > 3.0 {
        let width = bar.width() / 5.0;
        for index in 0..5 {
            let strip = Rect::from_min_size(
                bar.min + vec2(index as f32 * width, 0.0),
                vec2(width - 2.0, bar.height().min(18.0)),
            );
            plot.painter.rect_filled(strip, 1, plot.palette.control);
            if let Some(level) = fraction(frame.memory) {
                let fill = (level * 5.0 - index as f32).clamp(0.0, 1.0);
                plot.painter.rect_filled(
                    strip.with_max_x(strip.left() + strip.width() * fill),
                    1,
                    color.gamma_multiply(0.55 + 0.08 * index as f32),
                );
            }
        }
    }
    if area.height() >= 49.0 && frame.sample.memory.total > 0 {
        plot.text(
            area.left_bottom(),
            Align2::LEFT_BOTTOM,
            format::part(
                Some(frame.sample.memory.used),
                Some(frame.sample.memory.total),
            ),
            10.0,
            plot.palette.text,
        );
    }
}

fn network(plot: &Plot<'_>, area: Rect, frame: &Frame<'_>, history: &Timeline<'_>) {
    let green = plot.palette.chart.network;
    let purple = plot.palette.chart.gpu;
    plot.text(area.min, Align2::LEFT_TOP, tr("Network"), 11.0, green);
    let reads = |sample: &SystemSample| {
        let network = frame.devices.network(sample);
        [
            network.and_then(|net| nonnegative(net.receive)),
            network.and_then(|net| nonnegative(net.transmit)),
        ]
    };
    let wave = area
        .with_min_y(area.top() + 15.0)
        .with_max_y(area.bottom() - 12.0);
    if wave.is_positive() {
        plot.painter.hline(
            wave.x_range(),
            wave.center().y,
            Stroke::new(0.7, plot.palette.track),
        );
        let peak = history
            .columns()
            .iter()
            .flatten()
            .flat_map(|sample| reads(sample))
            .flatten()
            .fold(0.0, f64::max);
        for sample in history.columns().iter().flatten() {
            let x = wave.left() + wave.width() * history.position(sample.elapsed);
            for (value, sign, color) in [
                (reads(sample)[0], -1.0, green),
                (reads(sample)[1], 1.0, purple),
            ] {
                if let Some(rate) = value.filter(|rate| *rate > 0.0 && peak > 0.0) {
                    let mid = wave.center().y;
                    let amplitude = (rate / peak).sqrt() as f32 * wave.height() * 0.48;
                    plot.line([pos2(x, mid), pos2(x, mid + sign * amplitude)], 1.65, color);
                }
            }
        }
    }
    if area.height() >= 31.0 {
        plot.text(
            area.left_bottom(),
            Align2::LEFT_BOTTOM,
            format!(
                "{} / {}",
                format::rate(frame.network[0]),
                format::rate(frame.network[1])
            ),
            9.0,
            plot.palette.text,
        );
    }
}

fn temperatures(plot: &Plot<'_>, area: Rect, frame: &Frame<'_>, history: &Timeline<'_>) {
    let thermal = |sample: &SystemSample, resource| {
        frame
            .devices
            .temperature(resource, sample)
            .filter(|value| value.is_finite())
    };
    for (index, resource, label, color) in [
        (
            0,
            Resource::Cpu,
            tr("CPU temperature"),
            plot.palette.temperature,
        ),
        (
            1,
            Resource::Gpu,
            tr("GPU temperature"),
            plot.palette.chart.gpu,
        ),
    ] {
        let height = area.height() * 0.50;
        let lane = Rect::from_min_size(
            area.min + vec2(0.0, index as f32 * height),
            vec2(area.width(), height),
        );
        if lane.height() < 12.0 {
            continue;
        }
        let local = Plot {
            painter: plot.painter.with_clip_rect(lane),
            palette: plot.palette,
        };
        let current = format::temperature(thermal(frame.sample, resource));
        local.text(lane.min, Align2::LEFT_TOP, label, 9.0, plot.palette.weak);
        if area.width() >= 145.0 {
            local.text(
                lane.right_top(),
                Align2::RIGHT_TOP,
                current,
                9.0,
                plot.palette.text,
            );
        }
        heat(
            plot,
            lane.with_min_y(lane.top() + 12.0)
                .with_max_y(lane.bottom() - 2.0),
            history,
            1,
            color,
            |sample, _| {
                thermal(sample, resource).map(|value| ((value - 25.0) / 75.0).clamp(0.0, 1.0))
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projection_preserves_times_and_raises_a_busier_core() {
        let area = Rect::from_min_max(pos2(10.0, 20.0), pos2(450.0, 220.0));
        let low = elevation(area, 0.5, 0.5, 0.0);
        let high = elevation(area, 0.5, 0.5, 1.0);
        assert!(area.contains(high) && area.contains(low));
        assert_eq!(high.x, low.x);
        assert!(high.y < low.y);
    }

    #[test]
    fn contour_crossings_are_interpolated_along_edges() {
        let triangle = [
            (pos2(0.0, 0.0), 0.0),
            (pos2(2.0, 0.0), 1.0),
            (pos2(0.0, 2.0), 0.0),
        ];
        assert_eq!(
            contour(triangle, 0.5),
            Some([pos2(1.0, 0.0), pos2(1.0, 1.0)])
        );
        assert_eq!(contour(triangle, 1.1), None);
    }
}
