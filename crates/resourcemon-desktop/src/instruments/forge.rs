use std::f32::consts::PI;

use eframe::egui::{Align2, Color32, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};
use resourcemon_core::SystemSample;
use resourcemon_monitor::Resource;

use super::{Frame, HistoryHit, Plot, Timeline, telemetry::fraction};
use crate::{finishes::Alert, format, lang::tr};

pub(super) fn draw(
    plot: &Plot<'_>,
    area: Rect,
    frame: &Frame<'_>,
    timeline: &Timeline<'_>,
) -> HistoryHit {
    let [gauges, capacity, scope] = layout(area);
    let palette = plot.palette;
    let colors = &palette.chart;
    let gauge = |top, bottom| Rect::from_x_y_ranges(gauges.x_range(), top..=bottom);
    let middle = gauges.center().y;
    meter(
        plot,
        gauge(gauges.top(), middle - 3.0),
        tr("CPU"),
        frame.cpu,
        colors.cpu,
    );
    meter(
        plot,
        gauge(middle + 3.0, gauges.bottom()),
        tr("GPU"),
        frame.gpu,
        colors.gpu,
    );
    plate(plot, capacity);
    let towers = capacity.shrink(5.0);
    let vram = frame.devices.gpu(frame.sample).and_then(|gpu| {
        let total = gpu.memory_total.filter(|total| *total > 0)?;
        Some(gpu.memory_used? as f64 / total as f64 * 100.0)
    });
    for (index, (name, value, color)) in [
        (tr("Memory"), frame.memory, colors.memory),
        (tr("GPU memory"), vram, colors.gpu),
    ]
    .into_iter()
    .enumerate()
    {
        let height = towers.height() * 0.5;
        let top = towers.top() + index as f32 * height;
        let area = towers.with_min_y(top).with_max_y(top + height - 1.0);
        reservoir(plot, area, name, value, color);
    }
    plate(plot, scope);
    let screen = scope.shrink2(vec2(9.0, 6.0));
    let label = tr("History");
    plot.text(screen.min, Align2::LEFT_TOP, label, 12.0, palette.weak);
    if screen.width() >= 175.0 {
        plot.text(
            screen.right_top(),
            Align2::RIGHT_TOP,
            tr("GPU"),
            11.0,
            colors.gpu,
        );
        plot.text(
            screen.right_top() - vec2(34.0, 0.0),
            Align2::RIGHT_TOP,
            tr("CPU"),
            11.0,
            colors.cpu,
        );
    }
    let traces = screen
        .with_min_y(screen.top() + 18.0)
        .with_max_y(screen.bottom() - 24.0);
    oscilloscope(plot, traces, frame, timeline);
    let y = screen.bottom();
    let values =
        |pair: [Option<f64>; 2]| format!("{} / {}", format::rate(pair[0]), format::rate(pair[1]));
    let foot = Plot {
        painter: plot.painter.with_clip_rect(screen),
        palette,
    };
    foot.text(
        pos2(screen.left(), y - 12.0),
        Align2::LEFT_BOTTOM,
        format!("{}  {}", tr("Disk"), values(frame.disk)),
        11.0,
        colors.disks[0],
    );
    foot.text(
        pos2(screen.left(), y),
        Align2::LEFT_BOTTOM,
        format!("{}  {}", tr("Network"), values(frame.network)),
        11.0,
        colors.network,
    );
    HistoryHit::Linear(traces)
}

fn layout(area: Rect) -> [Rect; 3] {
    let a = area.left() + area.width() * 0.30;
    let b = area.left() + area.width() * 0.48;
    [
        area.with_max_x(a - 3.0),
        area.with_min_x(a + 3.0).with_max_x(b - 3.0),
        area.with_min_x(b + 3.0),
    ]
}

fn plate(plot: &Plot<'_>, area: Rect) {
    plot.panel(area, 0);
    plot.painter.rect_stroke(
        area.shrink(2.0),
        0,
        Stroke::new(1.0, plot.palette.control),
        StrokeKind::Inside,
    );
    for point in [
        area.left_top(),
        area.right_top(),
        area.left_bottom(),
        area.right_bottom(),
    ] {
        let point = point.lerp(area.center(), 0.041);
        plot.painter.circle_filled(point, 1.3, plot.palette.track);
    }
}

fn meter(plot: &Plot<'_>, area: Rect, label: &str, value: Option<f64>, tone: Color32) {
    plate(plot, area);
    let color = plot.palette.alert(value).unwrap_or(tone);
    let point = pos2(area.left() + area.width() * 0.35, area.bottom() - 10.0);
    let radius = (area.width() * 0.22).min(area.height() - 19.0).max(8.0);
    let angle = |fraction: f32| PI * (1.10 + 0.80 * fraction);
    let position = |fraction, radius| {
        let (sin, cos) = angle(fraction).sin_cos();
        point + vec2(cos, sin) * radius
    };
    let ink = plot.palette.weak;
    for index in 0..=20 {
        let sample = index as f32 / 20.0;
        let long = index % 5 == 0;
        let length = if long { 0.16 } else { 0.10 };
        plot.line(
            [
                position(sample, radius * (1.0 - length)),
                position(sample, radius),
            ],
            if long { 1.2 } else { 0.7 },
            ink,
        );
        if long && radius >= 34.0 {
            plot.text(
                position(sample, radius * 1.13),
                Align2::CENTER_CENTER,
                index * 5,
                8.0,
                ink,
            );
        }
    }
    if let Some(level) = fraction(value) {
        plot.line([point, position(level, radius * 0.81)], 1.8, color);
        plot.painter.circle_filled(point, 3.2, color);
    }
    plot.text(
        area.left_top() + vec2(8.0, 3.0),
        Align2::LEFT_TOP,
        label,
        11.0,
        tone,
    );
    let display = area
        .with_min_x(area.left() + area.width() * 0.62)
        .shrink2(vec2(5.0, area.height() * 0.25));
    if display.width() >= 29.0 {
        plot.painter.rect(
            display,
            1,
            plot.palette.card,
            Stroke::new(1.0, plot.palette.track),
            StrokeKind::Inside,
        );
    }
    let readout = if let Some(value) = value {
        format!("{value:.0}")
    } else {
        "-".to_owned()
    };
    digits(plot, display.shrink2(vec2(3.0, 0.0)), &readout, color);
    if area.height() >= 47.0 {
        let status = match (Alert::critical(value), value) {
            (Some(true), _) => tr("Critical").into(),
            (Some(false), _) => tr("Warning").into(),
            (None, None) => tr("Unavailable").into(),
            (None, value) => format::percent(value.map(|value| value as f32)),
        };
        plot.text(
            display.right_bottom() + vec2(0.0, 13.0),
            Align2::RIGHT_BOTTOM,
            status,
            11.0,
            color,
        );
    }
}

fn digits(plot: &Plot<'_>, area: Rect, text: &str, color: Color32) {
    const DIGITS: [u8; 10] = [0x77, 0x24, 0x5D, 0x6D, 0x2E, 0x6B, 0x7B, 0x25, 0x7F, 0x6F];
    const BARS: [[f32; 4]; 7] = [
        [0.12, 0.0, 0.88, 0.0],
        [0.0, 0.08, 0.0, 0.43],
        [1.0, 0.08, 1.0, 0.43],
        [0.12, 0.5, 0.88, 0.5],
        [0.0, 0.57, 0.0, 0.92],
        [1.0, 0.57, 1.0, 0.92],
        [0.12, 1.0, 0.88, 1.0],
    ];
    let count = text.len().max(1) as f32;
    let width = (area.width() / count - 4.0).min(16.0);
    let height = (width * 1.8).min(area.height() * 0.60);
    if width < 4.0 || height < 8.0 {
        plot.text(area.right_center(), Align2::RIGHT_CENTER, text, 10.0, color);
        return;
    }
    let start = area.right() - (width + 4.0) * count + 4.0;
    for (index, byte) in text.bytes().enumerate() {
        let bits = if byte.is_ascii_digit() {
            DIGITS[usize::from(byte - b'0')]
        } else {
            0x08
        };
        let x = start + index as f32 * (width + 4.0);
        let y = area.center().y - height * 0.56;
        for (index, [a, b, c, d]) in BARS.into_iter().enumerate() {
            let ink = if bits & (1 << index) != 0 {
                color
            } else {
                plot.palette.control
            };
            plot.line(
                [
                    pos2(x + width * a, y + height * b),
                    pos2(x + width * c, y + height * d),
                ],
                2.0,
                ink,
            );
        }
    }
}

fn reservoir(plot: &Plot<'_>, area: Rect, name: &str, value: Option<f64>, color: Color32) {
    let palette = plot.palette;
    let bar = area
        .with_min_y(area.top() + 13.0)
        .with_max_x(area.left() + area.width() * 0.41);
    let slots = ((bar.height() / 6.0) as usize).clamp(3, 20);
    let stride = bar.height() / slots as f32;
    if stride > 1.0 {
        for index in 0..slots {
            let pos = bar.bottom() - index as f32 * stride;
            let cell = bar.with_min_y(pos - stride + 1.0).with_max_y(pos);
            plot.painter.rect_filled(cell, 0, palette.control);
            if let Some(level) = fraction(value) {
                let fill = (level * slots as f32 - index as f32).clamp(0.0, 1.0);
                if fill > 0.0 {
                    plot.painter.rect_filled(
                        cell.with_min_y(cell.bottom() - cell.height() * fill),
                        0,
                        color,
                    );
                }
            }
        }
    }
    let panel = Plot {
        painter: plot.painter.with_clip_rect(area),
        palette,
    };
    panel.text(area.left_top(), Align2::LEFT_TOP, name, 10.0, palette.weak);
    panel.text(
        area.right_center(),
        Align2::RIGHT_CENTER,
        format::percent(value.map(|value| value as f32)),
        if area.width() >= 108.0 { 14.0 } else { 10.0 },
        palette.text,
    );
}

fn oscilloscope(plot: &Plot<'_>, area: Rect, frame: &Frame<'_>, timeline: &Timeline<'_>) {
    let palette = plot.palette;
    plot.painter.rect_filled(area, 0, palette.card);
    for index in 0..=10 {
        let x = area.left() + area.width() * index as f32 / 10.0;
        plot.painter
            .vline(x, area.y_range(), Stroke::new(0.65, palette.border));
    }
    for index in 0..=4 {
        let y = area.top() + area.height() * index as f32 / 4.0;
        plot.painter
            .hline(area.x_range(), y, Stroke::new(0.65, palette.border));
    }
    for (metric, color) in [
        (Resource::Gpu, palette.chart.gpu),
        (Resource::Cpu, palette.chart.cpu),
    ] {
        let mut previous: Option<(&SystemSample, Pos2)> = None;
        for sample in timeline.columns() {
            let point = sample.and_then(|sample| {
                let value = fraction(frame.devices.value(metric, sample))?;
                let x = area.left() + area.width() * timeline.position(sample.elapsed);
                Some((sample, pos2(x, area.bottom() - area.height() * value)))
            });
            if let Some((sample, point)) = point {
                if let Some((_, last)) =
                    previous.filter(|(before, _)| timeline.connected(before, sample))
                {
                    plot.line([last, point], 4.0, color.gamma_multiply(0.14));
                    plot.line([last, point], 1.4, color);
                } else {
                    plot.painter.circle_filled(point, 1.5, color);
                }
            }
            previous = point;
        }
    }
}
