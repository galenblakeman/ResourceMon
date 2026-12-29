use eframe::egui::{Align2, Color32, Pos2, Rect, Shape, Stroke, pos2, vec2};
use resourcemon_core::{History, SystemSample};
use resourcemon_monitor::Resource;

use super::{
    Frame, HistoryHit, Plot, Timeline, radial,
    telemetry::{fraction, nonnegative},
};
use crate::{chart, finishes::Alert, format, lang::tr, theme::Palette};

/// Bars of each history band around the dial.
const BARS: usize = 90;
/// A narrower wing has no room for the name and the reading.
const MIN_WING: f32 = 140.0;
const MIN_LANE: f32 = 54.0;
const GAP: f32 = 6.0;
/// Room above the dial for a warning, and below it for the time.
const CAPTION: f32 = 16.0;
const FOOT: f32 = 14.0;

type Metric<'a> = Box<dyn Fn(&SystemSample) -> Option<f64> + 'a>;

/// The history of one sensor beside the dial.
struct Lane<'a> {
    name: &'static str,
    color: Color32,
    /// The top of the scale, or `None` for one that follows the highest reading in view.
    top: Option<f64>,
    text: fn(Option<f32>) -> String,
    value: Metric<'a>,
}

impl Lane<'_> {
    fn reading(&self, sample: &SystemSample) -> String {
        (self.text)((self.value)(sample).map(|value| value as f32))
    }
}

/// `ends` name the first and the last moment of the timeline.
pub(super) fn draw(
    plot: &Plot<'_>,
    area: Rect,
    frame: &Frame<'_>,
    timeline: &Timeline<'_>,
    history: &History,
    phase: Option<f32>,
    ends: [String; 2],
) -> HistoryHit {
    let seen: Vec<_> = timeline.columns().iter().flatten().copied().collect();
    let sensors = lanes(plot.palette, frame, &seen);
    let (wings, main) = layout(area, [0, 1].map(|side| !sensors[side].is_empty()));
    let mut plots = Vec::new();
    for (wing, lanes) in wings.into_iter().zip(&sensors) {
        let Some(wing) = wing else { continue };
        let count = lanes.len().min((wing.height() / MIN_LANE) as usize).max(1);
        let height = (wing.height() + GAP) / count as f32;
        for (index, lane) in lanes.iter().take(count).enumerate() {
            let cell = Rect::from_min_size(
                wing.min + vec2(0.0, index as f32 * height),
                vec2(wing.width(), height - GAP),
            );
            plots.push(trace(plot, cell, lane, frame, timeline, history));
        }
    }

    let resource = &plot.palette.chart;
    let (center, r) = dial(main);
    let cpu = fraction(frame.cpu);
    let color = plot.palette.alert(frame.cpu).unwrap_or(resource.cpu);
    let percentage = |value: Option<f64>| format::percent(value.map(|value| value as f32));
    for (metric, ink, base, reach) in [
        (Resource::Cpu, resource.cpu, 0.70, 0.28),
        (Resource::Gpu, resource.gpu, 0.51, 0.16),
    ] {
        ring(plot, center, r * base);
        let levels = levels(history, timeline.range(), |sample| {
            nonnegative(frame.devices.value(metric, sample))
        });
        let pitch = r * (base + reach / 2.0) * radial::SWEEP / BARS as f32;
        for (index, level) in levels.into_iter().enumerate() {
            // Zero is a dot on the ring, and a missing reading leaves a gap.
            let Some(level) = level else { continue };
            let at = (index as f32 + 0.5) / BARS as f32;
            let part = ((level / 100.0) as f32).clamp(0.02, 1.0);
            let radii = [r * base, r * (base + reach * part)];
            plot.line(
                radii.map(|radius| radial::point(center, radius, at)),
                (pitch * 0.7).max(1.0),
                plot.palette.alert(Some(level)).unwrap_or(ink),
            );
        }
    }
    ring(plot, center, r);

    let core = r * 0.435;
    for segment in 0..48 {
        let part = segment as f32 / 48.0;
        let fill = ((cpu.unwrap_or(0.0) - part) * 48.0).clamp(0.0, 1.0);
        let line = |end| [part, end].map(|at| radial::point(center, core, at));
        plot.line(line(part + 0.75 / 48.0), 3.6, plot.palette.track);
        if fill > 0.0 {
            plot.line(line(part + fill * 0.75 / 48.0), 3.6, color);
        }
    }
    if let (Some(time), Some(level)) = (phase, cpu.filter(|value| *value > 0.0)) {
        let at = (time * (0.14 + level * 0.24)).fract() * level;
        plot.painter
            .circle_filled(radial::point(center, core, at), 2.5, plot.palette.text);
    }
    plot.text(
        center - vec2(0.0, core * 0.12),
        Align2::CENTER_CENTER,
        percentage(frame.cpu),
        // "100.0%" ends before the ring.
        (r * 0.19).clamp(9.0, 34.0),
        color,
    );
    plot.text(
        center + vec2(0.0, core * 0.42),
        Align2::CENTER_CENTER,
        tr("CPU"),
        (r * 0.1).clamp(8.0, 14.0),
        plot.palette.text,
    );
    if r >= 70.0 {
        plot.text(
            center + vec2(0.0, r * 0.6),
            Align2::CENTER_CENTER,
            format!("{}  {}", tr("GPU"), percentage(frame.gpu)),
            11.0,
            resource.gpu,
        );
        for (side, end) in [-0.6, 0.6].into_iter().zip(ends) {
            plot.text(
                center + r * vec2(side, 0.72),
                Align2::CENTER_TOP,
                end,
                10.0,
                plot.palette.weak,
            );
        }
    }

    let finite = |celsius: Option<f32>| celsius.filter(|value| value.is_finite());
    let gpu = frame.devices.gpu(frame.sample);
    let alert = severity(
        frame,
        finite(frame.sample.cpu.temperature),
        finite(gpu.and_then(|gpu| gpu.temperature)),
    );
    if let Some((critical, sensor)) = alert {
        let (caption, ink) = if critical {
            (tr("Critical"), plot.palette.critical)
        } else {
            (tr("Warning"), plot.palette.warning)
        };
        let text = format!("{caption} · {sensor}");
        // A letter is 0.6 of its size wide. Long translations stay between the wings.
        let fits = main.width() / (0.6 * text.chars().count() as f32);
        plot.text(
            pos2(center.x, center.y - r - CAPTION),
            Align2::CENTER_TOP,
            text,
            fits.min(12.0),
            ink,
        );
    }
    HistoryHit::Dial {
        area,
        center,
        radius: r,
        lanes: plots,
    }
}

/// The sensors beside the dial as text, without those that this computer does not have.
pub(super) fn describe(palette: &Palette, frame: &Frame<'_>) -> String {
    let lanes = lanes(palette, frame, &[frame.sample]);
    let line = |lane: &Lane<'_>| format!("\n{}  {}", lane.name, lane.reading(frame.sample));
    lanes.iter().flatten().map(line).collect()
}

/// Temperature and power of the processor and of the graphics card, where one of the samples has them.
fn lanes<'a>(palette: &Palette, frame: &Frame<'a>, seen: &[&SystemSample]) -> [Vec<Lane<'a>>; 2] {
    let devices = frame.devices;
    // Some drivers only tell the share of the limit.
    let in_watts = seen
        .iter()
        .any(|sample| devices.gpu(sample).is_some_and(|gpu| gpu.power.is_some()));
    let mut lanes = [
        vec![
            Lane {
                name: tr("CPU temperature"),
                color: palette.temperature,
                top: Some(100.0),
                text: format::temperature,
                value: Box::new(|sample| sample.cpu.temperature.map(f64::from)),
            },
            Lane {
                name: tr("CPU power"),
                color: palette.chart.cpu,
                top: None,
                text: format::watts,
                value: Box::new(|sample| nonnegative(sample.cpu.power.map(f64::from))),
            },
        ],
        vec![
            Lane {
                name: tr("GPU temperature"),
                color: palette.temperature,
                top: Some(100.0),
                text: format::temperature,
                value: Box::new(move |sample| devices.gpu(sample)?.temperature.map(f64::from)),
            },
            Lane {
                name: tr("GPU power"),
                color: palette.chart.gpu,
                top: (!in_watts).then_some(100.0),
                text: if in_watts {
                    format::watts
                } else {
                    format::percent
                },
                value: Box::new(move |sample| {
                    let gpu = devices.gpu(sample)?;
                    let value = if in_watts {
                        gpu.power
                    } else {
                        gpu.power_percent
                    };
                    nonnegative(value.map(f64::from))
                }),
            },
        ],
    ];
    for wing in &mut lanes {
        wing.retain(|lane| {
            let mut values = seen.iter().filter_map(|sample| (lane.value)(sample));
            values.any(f64::is_finite)
        });
    }
    lanes
}

/// Draws one sensor, and returns where its time axis is.
fn trace(
    plot: &Plot<'_>,
    cell: Rect,
    lane: &Lane<'_>,
    frame: &Frame<'_>,
    timeline: &Timeline<'_>,
    history: &History,
) -> Rect {
    plot.panel(cell, 3);
    let large = cell.height() >= 90.0 && cell.width() >= 200.0;
    let (name, digits, head) = if large {
        (12.0, 20.0, 29.0)
    } else {
        (9.0, 12.0, 18.0)
    };
    let value = plot.text(
        cell.right_top() + vec2(-8.0, 3.0),
        Align2::RIGHT_TOP,
        lane.reading(frame.sample),
        digits,
        plot.palette.text,
    );
    // A long name ends before the reading.
    let header = cell.with_max_x(value.left() - 4.0);
    Plot {
        painter: plot.painter.with_clip_rect(header),
        palette: plot.palette,
    }
    .text(
        pos2(cell.left() + 8.0, value.center().y),
        Align2::LEFT_CENTER,
        lane.name,
        name,
        lane.color,
    );

    // The latest reading has a dot, which needs room.
    let area = Rect::from_min_max(cell.min + vec2(8.0, head), cell.max - vec2(11.0, 7.0));
    for part in [0.0, 0.5, 1.0] {
        let y = area.top() + area.height() * part;
        let grid = Stroke::new(0.7, plot.palette.track);
        plot.painter.hline(area.x_range(), y, grid);
    }
    let [from, to] = timeline.range();
    let resolution = (to - from) / f64::from(area.width().max(1.0));
    let runs = history.runs(from, to, resolution, &lane.value);
    let highest = runs.iter().flatten().map(|point| point[1]);
    let top = lane
        .top
        .unwrap_or_else(|| chart::scale(highest.fold(0.0, f64::max)));
    if area.height() >= 60.0 {
        plot.text(
            area.min + vec2(0.0, 1.0),
            Align2::LEFT_TOP,
            (lane.text)(Some(top as f32)),
            9.0,
            plot.palette.weak,
        );
    }
    let visible = cell.with_min_x(area.left());
    let painter = plot
        .painter
        .with_clip_rect(visible.intersect(plot.painter.clip_rect()));
    let place = |[at, value]: [f64; 2]| {
        let part = [(at - from) / (to - from), (value / top).clamp(0.0, 1.0)];
        area.left_bottom() + vec2(part[0] as f32, -part[1] as f32) * area.size()
    };
    for run in runs {
        let last = run[run.len() - 1];
        let line: Vec<_> = run.into_iter().map(place).collect();
        if last[0] == to || line.len() == 1 {
            painter.circle_filled(place(last), 3.0, lane.color);
        }
        let shade = lane.color.gamma_multiply(0.16);
        painter.add(chart::below(&line, area.bottom(), shade));
        painter.add(Shape::line(line, Stroke::new(1.5, lane.color)));
    }
    area
}

/// The highest reading of each bar. A reading stands for the time since the one before it, so a slow interval leaves
/// no gaps, and time without readings stays empty.
fn levels(
    history: &History,
    [from, to]: [f64; 2],
    metric: impl Fn(&SystemSample) -> Option<f64>,
) -> [Option<f64>; BARS] {
    let bar = |at: f64| ((at - from) / (to - from) * BARS as f64) as usize;
    let mut levels = [None; BARS];
    for run in history.runs(from, to, 0.0, metric) {
        let mut before = run[0][0];
        for [at, value] in run {
            // A run also has a reading on each side of the range.
            if (from..=to).contains(&at) {
                for level in &mut levels[bar(before).min(BARS - 1)..=bar(at).min(BARS - 1)] {
                    *level = Some(level.map_or(value, |level: f64| level.max(value)));
                }
            }
            before = at;
        }
    }
    levels
}

fn ring(plot: &Plot<'_>, center: Pos2, radius: f32) {
    let points = (0..=72).map(|step| radial::point(center, radius, step as f32 / 72.0));
    let line = Stroke::new(0.8, plot.palette.border);
    plot.painter.add(Shape::line(points.collect(), line));
}

/// Center and radius. The dial is open at the bottom, so it reaches less far down than up.
fn dial(main: Rect) -> (Pos2, f32) {
    const DOWN: f32 = 0.72;
    let height = main.height() - CAPTION - FOOT;
    let r = (height / (1.0 + DOWN)).min(main.width() / 2.0 - 2.0);
    let free = height - r * (1.0 + DOWN);
    let top = main.top() + CAPTION + free / 2.0;
    (pos2(main.center().x, top + r), r)
}

/// The dial takes what its height allows, and the wings get the rest: a quarter to a third of the width each, unless
/// that is too narrow.
fn layout(area: Rect, wings: [bool; 2]) -> ([Option<Rect>; 2], Rect) {
    let (_, r) = dial(area);
    let count = wings.iter().filter(|wing| **wing).count().max(1) as f32;
    let free = (area.width() - 2.0 * r - 4.0) / count - 2.0 * GAP;
    let width = free.clamp(area.width() * 0.26, area.width() * 0.33);
    let [left, right] = wings.map(|wing| wing && width >= MIN_WING);
    let mut main = area;
    if left {
        main.min.x += width + 2.0 * GAP;
    }
    if right {
        main.max.x -= width + 2.0 * GAP;
    }
    (
        [
            left.then(|| area.with_max_x(area.left() + width)),
            right.then(|| area.with_min_x(area.right() - width)),
        ],
        main,
    )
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

    #[test]
    fn the_dial_and_its_wings_share_the_area_at_every_size() {
        for (size, wide) in [
            (vec2(276.0, 99.0), false),
            (vec2(400.0, 400.0), false),
            (vec2(576.0, 180.0), true),
            (vec2(740.0, 470.0), true),
            (vec2(1076.0, 330.0), true),
            (vec2(2500.0, 300.0), true),
        ] {
            let area = Rect::from_min_size(pos2(12.0, 8.0), size);
            for sensors in [[true; 2], [true, false], [false; 2]] {
                let (wings, main) = layout(area, sensors);
                assert_eq!(
                    wings.map(|wing| wing.is_some()),
                    sensors.map(|has| has && wide)
                );
                let (center, r) = dial(main);
                let round = Rect::from_center_size(center, vec2(2.0 * r, 2.0 * r))
                    .with_max_y(center.y + 0.72 * r + FOOT);
                assert!(r > 25.0 && main.expand(0.01).contains_rect(round), "{size}");
                for wing in wings.into_iter().flatten() {
                    assert!(area.contains_rect(wing) && !wing.intersects(main), "{size}");
                }
            }
        }
    }

    #[test]
    fn bars_keep_spikes_and_only_leave_gaps_where_readings_are_missing() {
        let mut history = History::new(std::time::Duration::from_secs(180));
        // Slower than the bars, without readings from 45 to 75 seconds and with one spike.
        for elapsed in (0..=180).step_by(5) {
            let mut sample = SystemSample {
                elapsed: elapsed.into(),
                ..Default::default()
            };
            sample.cpu.total = match elapsed {
                45..=75 => None,
                100 => Some(99.0),
                _ => Some(0.0),
            };
            history.push(sample, std::time::Duration::from_secs(5));
        }
        let cpu = |sample: &SystemSample| sample.cpu.total.map(f64::from);
        let bars = levels(&history, [0.0, 180.0], cpu);
        let at = |second: usize| bars[second / 2];
        assert_eq!([at(0), at(40), at(80), at(179)], [Some(0.0); 4]);
        assert_eq!([at(44), at(60), at(76)], [None; 3]);
        assert_eq!(at(100), Some(99.0));
        assert_eq!(at(110), Some(0.0));
        assert_eq!(
            levels(&History::new(Default::default()), [0.0, 1.0], cpu),
            [None; BARS]
        );
    }
}
