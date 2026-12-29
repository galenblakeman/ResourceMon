use eframe::egui::{Align2, Color32, Rect, Stroke, pos2, vec2};
use resourcemon_monitor::Resource;

use super::{
    Frame, HistoryHit, Plot, Timeline, radial,
    telemetry::{fraction, nonnegative},
};
use crate::{finishes::Alert, format, lang::tr};

pub(super) fn draw(
    plot: &Plot<'_>,
    area: Rect,
    frame: &Frame<'_>,
    history: &Timeline<'_>,
    phase: Option<f32>,
) -> HistoryHit {
    let [left, main, right] = layout(area);
    let gpu = frame.devices.gpu(frame.sample);
    let cpu_temp = frame
        .sample
        .cpu
        .temperature
        .filter(|value| value.is_finite());
    let gpu_temp = gpu
        .and_then(|gpu| gpu.temperature)
        .filter(|value| value.is_finite());
    let watts = |value: Option<f32>| nonnegative(value.map(f64::from)).map(|value| value as f32);
    let power = watts(frame.sample.cpu.power);
    let gpu_power = gpu.and_then(|gpu| watts(gpu.power));
    let gpu_limit = gpu.and_then(|gpu| watts(gpu.power_percent));
    let percentage = |value: Option<f64>| format::percent(value.map(|value| value as f32));
    let thermal = |value: Option<f32>| value.map(f64::from).and_then(|value| fraction(Some(value)));
    let resource = &plot.palette.chart;
    let card = |name, value, scale, color| Meter {
        name,
        value,
        scale,
        color,
    };

    bank(
        plot,
        left,
        [
            card(
                tr("CPU temperature"),
                format::temperature(cpu_temp),
                thermal(cpu_temp),
                plot.palette.temperature,
            ),
            card(
                tr("Memory"),
                percentage(frame.memory),
                fraction(frame.memory),
                resource.memory,
            ),
            card(
                tr("CPU power"),
                format::watts(power),
                None,
                plot.palette.accent,
            ),
        ],
    );
    bank(
        plot,
        right,
        [
            card(
                tr("GPU temperature"),
                format::temperature(gpu_temp),
                thermal(gpu_temp),
                plot.palette.temperature,
            ),
            card(
                tr("GPU power"),
                gpu_power.map_or_else(
                    || format::percent(gpu_limit),
                    |value| format::watts(Some(value)),
                ),
                fraction(gpu_limit.map(f64::from)),
                resource.gpu,
            ),
            card(tr("Disk"), traffic(frame.disk), None, resource.disks[0]),
            card(
                tr("Network"),
                traffic(frame.network),
                None,
                resource.network,
            ),
        ],
    );

    plot.panel(main, 5);
    let center = main.center() + vec2(0.0, 2.0);
    let r = (main.width().min(main.height()) * 0.44).max(25.0);
    let cpu = fraction(frame.cpu);
    let gpu = fraction(frame.gpu);
    let alert = severity(frame, cpu_temp, gpu_temp);
    let color = plot.palette.alert(frame.cpu).unwrap_or(resource.cpu);
    let core = r * 0.54;
    for radius in [r * 0.45, r * 0.69, r * 0.82, r] {
        plot.painter
            .circle_stroke(center, radius, Stroke::new(0.65, plot.palette.border));
    }

    for index in 0..=60 {
        let at = index as f32 / 60.0;
        let long = index % 5 == 0;
        let inside = r * if long { 0.91 } else { 0.95 };
        plot.line(
            [
                radial::point(center, inside, at),
                radial::point(center, r, at),
            ],
            if long { 1.1 } else { 0.65 },
            plot.palette.track,
        );
    }
    for (index, value, radius, ink) in [(0, cpu, core, color), (1, gpu, r * 0.65, resource.gpu)] {
        for segment in 0..48 {
            let part = segment as f32 / 48.0;
            let fill = ((value.unwrap_or(0.0) - part) * 48.0).clamp(0.0, 1.0);
            let stroke = if index == 0 { 3.6 } else { 2.2 };
            let line = |end| {
                [
                    radial::point(center, radius, part),
                    radial::point(center, radius, end),
                ]
            };
            plot.line(line(part + 0.75 / 48.0), stroke, plot.palette.track);
            if fill > 0.0 {
                plot.line(line(part + fill * 0.75 / 48.0), stroke, ink);
            }
        }
    }

    // The two time traces share a clockwise scale but occupy separate radial bands.
    for sample in history.columns().iter().flatten() {
        let at = history.position(sample.elapsed);
        for (metric, base, ink) in [
            (Resource::Cpu, r * 0.83, resource.cpu),
            (Resource::Gpu, r * 0.73, resource.gpu),
        ] {
            if let Some(value) = fraction(frame.devices.value(metric, sample)) {
                plot.line(
                    [
                        radial::point(center, base, at),
                        radial::point(center, base + r * 0.075 * value, at),
                    ],
                    1.0,
                    ink,
                );
            }
        }
    }
    if let (Some(time), Some(level)) = (phase, cpu.filter(|value| *value > 0.0)) {
        let at = (time * (0.14 + level * 0.24)).fract() * level;
        plot.painter
            .circle_filled(radial::point(center, core, at), 2.5, plot.palette.text);
    }
    plot.text(
        center - vec2(0.0, core * 0.18),
        Align2::CENTER_CENTER,
        percentage(frame.cpu),
        (r * 0.28).clamp(13.0, 35.0),
        color,
    );
    plot.text(
        center + vec2(0.0, core * 0.31),
        Align2::CENTER_CENTER,
        tr("CPU"),
        (r * 0.13).clamp(9.0, 14.0),
        plot.palette.text,
    );
    if main.height() >= 125.0 {
        plot.text(
            center + vec2(0.0, r * 0.76),
            Align2::CENTER_CENTER,
            format!("{}  {}", tr("GPU"), percentage(frame.gpu)),
            11.0,
            resource.gpu,
        );
    }
    if let Some((critical, sensor)) = alert {
        let caption = if critical {
            tr("Critical")
        } else {
            tr("Warning")
        };
        let ink = if critical {
            plot.palette.critical
        } else {
            plot.palette.warning
        };
        plot.text(
            pos2(main.center().x, main.top() + 4.0),
            Align2::CENTER_TOP,
            format!("{caption} · {sensor}"),
            12.0,
            ink,
        );
    }
    HistoryHit::Dial {
        area: main,
        center,
        radius: r,
    }
}

fn layout(area: Rect) -> [Rect; 3] {
    let side = (area.width() * 0.25).min(270.0);
    let left = area.with_max_x(area.left() + side);
    let right = area.with_min_x(area.right() - side);
    [
        left,
        area.with_min_x(left.right() + 8.0)
            .with_max_x(right.left() - 8.0),
        right,
    ]
}

fn traffic(values: [Option<f64>; 2]) -> String {
    format!("{} / {}", format::rate(values[0]), format::rate(values[1]))
}

struct Meter<'a> {
    name: &'a str,
    value: String,
    scale: Option<f32>,
    color: Color32,
}

fn bank<const N: usize>(plot: &Plot<'_>, area: Rect, meters: [Meter<'_>; N]) {
    let height = area.height() / N as f32;
    for (index, meter) in meters.into_iter().enumerate() {
        let cell = Rect::from_min_size(
            area.min + vec2(0.0, index as f32 * height),
            vec2(area.width(), height - 3.0),
        );
        plot.panel(cell, 3);
        let label = cell.left_top() + vec2(6.0, 2.0);
        let at = cell.right_bottom() - vec2(6.0, 3.0);
        let text_size = if cell.width() >= 162.0 { 11.0 } else { 9.0 };
        let labels_side_by_side = cell.height() < 31.0 && cell.width() >= 155.0;
        let painter = plot.painter.with_clip_rect(cell.shrink(2.0));
        let cell_plot = Plot {
            painter,
            palette: plot.palette,
        };
        let large = cell.height() >= 58.0 && cell.width() >= 135.0;
        if large {
            cell_plot.text(
                label + vec2(3.0, 3.0),
                Align2::LEFT_TOP,
                meter.name,
                12.0,
                meter.color,
            );
            let digits = if meter.value.len() > 19 { 15.0 } else { 20.0 };
            cell_plot.text(
                pos2(at.x - 3.0, cell.center().y + 2.0),
                Align2::RIGHT_CENTER,
                meter.value,
                digits,
                plot.palette.text,
            );
        } else if cell.height() >= 26.0 || labels_side_by_side {
            cell_plot.text(label, Align2::LEFT_TOP, meter.name, text_size, meter.color);
            cell_plot.text(
                at,
                Align2::RIGHT_BOTTOM,
                meter.value,
                text_size,
                plot.palette.text,
            );
        } else {
            let name = format!("{} {}", meter.name, meter.value);
            cell_plot.text(label, Align2::LEFT_TOP, name, 9.0, plot.palette.text);
        }
        if let Some(scale) = meter.scale.filter(|_| cell.height() >= 36.0) {
            let y = cell.bottom() - 7.0;
            let count = if large { 24 } else { 12 };
            let width = if large {
                cell.width() - 18.0
            } else {
                cell.width() * 0.34
            };
            let stride = width / count as f32;
            for index in 0..count {
                let x = cell.left() + 9.0 + index as f32 * stride;
                let height = if index % 6 == 0 { 3.0 } else { 1.8 };
                let color = if scale * count as f32 > index as f32 {
                    meter.color
                } else {
                    plot.palette.track
                };
                cell_plot.line([pos2(x, y), pos2(x + stride * 0.69, y)], height, color);
            }
        }
    }
}

fn severity(frame: &Frame<'_>, cpu: Option<f32>, gpu: Option<f32>) -> Option<(bool, &'static str)> {
    // Temperature offsets match Reading::strain. Round neither utilization nor degrees for thresholds.
    [
        (
            cpu.map(|value| f64::from(value) - 5.0),
            tr("CPU temperature"),
        ),
        (gpu.map(f64::from), tr("GPU temperature")),
        (frame.cpu, tr("CPU")),
        (frame.gpu, tr("GPU")),
        (frame.memory, tr("Memory")),
    ]
    .into_iter()
    .filter_map(|(value, name)| Some((Alert::critical(value)?, name)))
    .max_by_key(|(critical, _)| *critical)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reactor_indicates_hot_sensors_even_when_load_is_unavailable() {
        let sample = resourcemon_core::SystemSample::default();
        let devices = crate::resources::Devices::new(&Default::default(), &sample);
        let frame = Frame::new(&devices, &sample);
        assert_eq!(severity(&frame, None, None), None);
        assert_eq!(severity(&frame, Some(89.9), Some(84.9)), None);
        assert_eq!(
            severity(&frame, Some(90.0), None),
            Some((false, "CPU temperature"))
        );
        assert_eq!(
            severity(&frame, Some(90.0), Some(95.0)),
            Some((true, "GPU temperature"))
        );
    }
}
