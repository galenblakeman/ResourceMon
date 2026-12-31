//! What an answer shows besides its text: charts of the readings that it used, and the way to a moment or a program.
//! All of it comes from the readings. The words of the model only choose among them.

use std::collections::BTreeSet;

use eframe::egui::{
    Align, Align2, FontId, Label, Layout, Rect, RichText, Role, ScrollArea, Sense, Stroke,
    TextStyle, Ui, WidgetInfo, pos2, vec2,
};
use resourcemon_core::{ProcessKey, milliseconds};
use resourcemon_monitor::{
    format,
    measures::{self, MEASURES, time},
};
use serde_json::Value;

use super::talk::{DESKTOP_CONTEXT, Reading};
use crate::{
    lang::tr,
    resources::{Devices, Resource},
    tf, theme,
    trends::top,
    widgets::{expander, labels_width},
};

const MAX_CHARTS: usize = 3;
const MAX_BARS: usize = 8;
/// Readings further apart than this have others between them that are missing. The longest step is a minute.
const MAX_STEP: i64 = 90_000;
const HOUR: i64 = 3_600_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    /// In milliseconds since 1970.
    at: i64,
    value: Option<f64>,
    /// The highest within a minute.
    most: Option<f64>,
    after_gap: bool,
}

/// What programs are compared by.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Used {
    Cpu,
    Io,
    Network,
    Gpu,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Chart {
    Line {
        measure: usize,
        minutes: bool,
        points: Vec<Point>,
    },
    Bars(Used, Vec<(String, f64)>),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Seen {
    pub charts: Vec<Chart>,
    /// In milliseconds since 1970, and what was measured.
    pub moment: Option<(i64, usize)>,
    /// Programs that the answer names, in its order.
    pub programs: Vec<String>,
    /// The requested Processes action, with the lifetime verified again when used.
    pub process: Option<(String, ProcessKey)>,
}

impl Seen {
    pub fn of(readings: &[Reading], answer: &str) -> Self {
        let mut charts: Vec<Chart> = Vec::new();
        let (mut moments, mut names) = (Vec::new(), BTreeSet::new());
        let mut process = None;
        for reading in readings {
            let Ok(value) = serde_json::from_str::<Value>(&reading.result) else {
                continue;
            };
            if reading.tool == DESKTOP_CONTEXT && value["show_in_processes"] == true {
                process = exact_process(&value["selection"]);
            }
            // A summary has several measures.
            let one = std::slice::from_ref(&value);
            for part in value["metrics"].as_array().map_or(one, |all| all) {
                moments.extend(moment(part));
            }
            programs(&value, &mut names);
            match chart(&value, &reading.arguments) {
                Some(Chart::Line {
                    measure,
                    minutes,
                    points,
                }) => {
                    let same = charts.iter_mut().find_map(|chart| match chart {
                        Chart::Line {
                            measure: other,
                            minutes: kind,
                            points,
                        } if (*other, *kind) == (measure, minutes) => Some(points),
                        _ => None,
                    });
                    // The model reads a long time in pages.
                    if let Some(before) = same {
                        before.extend(points);
                        before.sort_by_key(|point| point.at);
                        before.dedup_by_key(|point| point.at);
                    } else {
                        charts.push(Chart::Line {
                            measure,
                            minutes,
                            points,
                        });
                    }
                }
                Some(bars) => charts.push(bars),
                None => {}
            }
        }
        charts.retain(|chart| match chart {
            Chart::Line { points, .. } => points.iter().filter(|p| p.value.is_some()).count() > 1,
            Chart::Bars(_, bars) => bars.len() > 1,
        });
        charts.truncate(MAX_CHARTS);
        let lower = answer.to_lowercase();
        let named = names.into_iter();
        let named = named.filter_map(|name| Some((mentioned(&lower, &name)?, name)));
        let mut named: Vec<_> = named.collect();
        named.sort();
        Self {
            charts,
            // Of several that the answer tells the time of, or of none, the last one.
            moment: moments
                .into_iter()
                .max_by_key(|(at, _)| answer.contains(&format::hour(time(*at)))),
            programs: named.into_iter().map(|(_, name)| name).collect(),
            process,
        }
    }
}

fn exact_process(value: &Value) -> Option<(String, ProcessKey)> {
    Some((
        value["name"].as_str()?.into(),
        ProcessKey {
            pid: value["pid"].as_u64()?.try_into().ok()?,
            started: value["start_token"].as_str()?.parse().ok()?,
        },
    ))
}

fn at(value: &Value) -> Option<i64> {
    format::from_utc(value.as_str()?).ok().map(milliseconds)
}

fn moment(value: &Value) -> Option<(i64, usize)> {
    let measure = measures::find(value["metric"].as_str()?).ok()?;
    let at = at(&value["at_utc"]).or_else(|| at(&value["peak_utc"]))?;
    Some((at, measure))
}

fn programs(value: &Value, names: &mut BTreeSet<String>) {
    for list in ["programs", "processes", "apps"] {
        let list = value[list].as_array().into_iter().flatten();
        names.extend(list.filter_map(|one| one["name"].as_str().map(Into::into)));
    }
    for point in value["points"].as_array().into_iter().flatten() {
        programs(point, names);
    }
}

/// Where a text in lower case has the name of a program, with or without its extension.
fn mentioned(text: &str, name: &str) -> Option<usize> {
    let name = name.to_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    if name.is_empty() {
        return None;
    }
    let mut found = text.match_indices(name).map(|(at, _)| at);
    found.find(|at| {
        let before = text[..*at].chars().next_back();
        let after = text[at + name.len()..].chars().next();
        ![before, after]
            .into_iter()
            .flatten()
            .any(char::is_alphanumeric)
    })
}

fn chart(value: &Value, arguments: &str) -> Option<Chart> {
    if let Some(points) = value["points"].as_array() {
        let measure = measures::find(value["metric"].as_str()?).ok()?;
        let minutes = points.first()?.get("minute_utc").is_some();
        let keys = if minutes {
            ["minute_utc", "average", "most"]
        } else {
            ["timestamp_utc", "value", "value"]
        };
        let points = points.iter().filter_map(|point| {
            Some(Point {
                at: at(&point[keys[0]])?,
                value: point[keys[1]].as_f64(),
                most: point[keys[2]].as_f64(),
                after_gap: point["after_gap"] == true,
            })
        });
        let mut points: Vec<Point> = points.collect();
        points.sort_by_key(|point| point.at);
        return Some(Chart::Line {
            measure,
            minutes,
            points,
        });
    }
    let programs = value["programs"].as_array()?;
    programs.first()?.get("cpu_seconds")?;
    let arguments: Value = serde_json::from_str(arguments).unwrap_or_default();
    let (used, keys): (_, &[&str]) = match arguments["sort"].as_str().unwrap_or("cpu-time").trim() {
        "cpu-time" => (Used::Cpu, &["cpu_seconds"]),
        "io" => (Used::Io, &["io_bytes"]),
        "network" => (Used::Network, &["received_bytes", "sent_bytes"]),
        "gpu-time" => (Used::Gpu, &["gpu_seconds"]),
        _ => return None,
    };
    let bars = programs.iter().filter_map(|program| {
        let known = keys.iter().filter_map(|key| program[*key].as_f64());
        let sum: f64 = known.sum();
        (sum > 0.0).then(|| Some((program["name"].as_str()?.to_owned(), sum)))?
    });
    Some(Chart::Bars(used, bars.take(MAX_BARS).collect()))
}

pub fn show(ui: &mut Ui, chart: &Chart, devices: &Devices) {
    ui.add_space(6.0);
    match chart {
        Chart::Line {
            measure, points, ..
        } => {
            line(ui, *measure, points, devices);
            data(ui, *measure, points);
        }
        Chart::Bars(used, programs) => bars(ui, *used, programs),
    }
}

fn title(ui: &mut Ui, title: &str) {
    ui.label(RichText::new(title).font(theme::semibold(13.0)));
}

fn line(ui: &mut Ui, measure: usize, points: &[Point], devices: &Devices) {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return;
    };
    let (_, resource, part) = MEASURES[measure];
    let name = measures::name(devices, resource, part);
    title(ui, &name);
    let palette = theme::palette(ui);
    let size = vec2(ui.available_width(), 120.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response
        .widget_info(|| WidgetInfo::labeled(Role::Image, true, tf!("{title} chart", title = name)));
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let most = points.iter().filter_map(|point| point.most);
    let top = top(part, most.fold(0.0, f64::max));
    let label = |part_of: f32| format::short(measures::text(part, top * f64::from(part_of)));
    let steps = [0.0, 0.5, 1.0];
    let left = labels_width(&painter, steps.map(label));
    let area = Rect::from_min_max(rect.min + vec2(left, 8.0), rect.max - vec2(8.0, 20.0));
    if !area.is_positive() {
        return;
    }
    let font = FontId::proportional(12.0);
    for step in steps {
        let y = area.bottom() - area.height() * step;
        painter.hline(area.x_range(), y, Stroke::new(1.0, palette.border));
        let place = pos2(area.left() - 6.0, y);
        painter.text(
            place,
            Align2::RIGHT_CENTER,
            label(step),
            font.clone(),
            palette.weak,
        );
    }
    let length = (last.at - first.at).max(1);
    let when = |at: i64| {
        let at = time(at);
        match length {
            ..HOUR => format::time(at),
            HOUR..=43_200_000 => format::hour(at),
            _ => format!("{} {}", format::day(at), format::hour(at)),
        }
    };
    for (x, align, at) in [
        (area.left(), Align2::LEFT_TOP, first.at),
        (area.right(), Align2::RIGHT_TOP, last.at),
    ] {
        let place = pos2(x, area.bottom() + 4.0);
        painter.text(place, align, when(at), font.clone(), palette.weak);
    }
    let x = |at: i64| area.left() + area.width() * ((at - first.at) as f64 / length as f64) as f32;
    let y = |value: f64| area.bottom() - area.height() * (value / top).clamp(0.0, 1.0) as f32;
    let color = palette.chart.of(resource);
    let mut before: Option<(i64, f64)> = None;
    for point in points {
        let Some(value) = point.value else {
            before = None;
            continue;
        };
        let here = pos2(x(point.at), y(value));
        match before.filter(|(at, _)| !point.after_gap && point.at - at <= MAX_STEP) {
            Some((at, value)) => {
                let ends = [pos2(x(at), y(value)), here];
                painter.line_segment(ends, Stroke::new(1.5, color));
            }
            // One without neighbors would be invisible as a line.
            None => {
                painter.circle_filled(here, 1.0, color);
            }
        }
        if let Some(most) = point.most.filter(|most| *most > value) {
            let mark = Rect::from_center_size(pos2(here.x, y(most)), vec2(1.5, 2.0));
            painter.rect_filled(mark, 0, color.gamma_multiply(0.6));
        }
        before = Some((point.at, value));
    }
    let Some(pointer) = response.hover_pos().filter(|at| area.contains(*at)) else {
        return;
    };
    let known = points.iter().filter(|point| point.value.is_some());
    let nearest = known.min_by(|a, b| {
        let away = |point: &Point| (x(point.at) - pointer.x).abs();
        away(a).total_cmp(&away(b))
    });
    if let Some((point, value)) = nearest.and_then(|point| Some((point, point.value?))) {
        painter.vline(x(point.at), area.y_range(), Stroke::new(1.0, palette.weak));
        let text = format!(
            "{} · {}",
            format::date_and_time(time(point.at)),
            measures::text(part, value)
        );
        response.on_hover_text_at_pointer(text);
    }
}

/// The readings of a chart as text, for those who cannot see or point at it.
fn data(ui: &mut Ui, measure: usize, points: &[Point]) {
    let id = ui.scope_id().with("data");
    expander(ui, id, tr("View data"), |ui| {
        let (_, _, part) = MEASURES[measure];
        let height = ui.text_style_height(&TextStyle::Body);
        ScrollArea::vertical()
            .max_height(180.0)
            .auto_shrink([false, true])
            .show_rows(ui, height, points.len(), |ui, rows| {
                for point in &points[rows] {
                    let value = |value| measures::text(part, value);
                    let mut text = format::date_and_time(time(point.at));
                    text += " · ";
                    text += &point.value.map_or(format::MISSING.into(), value);
                    if let Some(most) = point.most.filter(|most| Some(*most) != point.value) {
                        text += " · ";
                        text += &tf!("Peak {percent}", percent = value(most));
                    }
                    ui.add(Label::new(text).truncate());
                }
            });
    });
}

fn bars(ui: &mut Ui, used: Used, programs: &[(String, f64)]) {
    let (name, resource) = match used {
        Used::Cpu => (tr("CPU time"), Resource::Cpu),
        Used::Io => ("I/O", Resource::Disk(0)),
        Used::Network => (tr("Network"), Resource::Network),
        Used::Gpu => (tr("GPU time"), Resource::Gpu),
    };
    title(ui, name);
    let palette = theme::palette(ui);
    let most = programs.iter().map(|(_, value)| *value).fold(0.0, f64::max);
    for (name, value) in programs {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(match used {
                    Used::Cpu | Used::Gpu => format::spent(Some(*value)),
                    Used::Io | Used::Network => format::bytes(Some(*value as u64)),
                });
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(Label::new(name).truncate());
                });
            });
        });
        let size = vec2(ui.available_width(), 4.0);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect_filled(rect, 2, palette.border);
        let width = rect.width() * (value / most) as f32;
        let filled = rect.with_max_x(rect.left() + width);
        ui.painter()
            .rect_filled(filled, 2, palette.chart.of(resource));
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn reading(arguments: &Value, result: &Value) -> Reading {
        Reading {
            tool: "any".into(),
            arguments: arguments.to_string(),
            result: result.to_string(),
        }
    }

    #[test]
    fn pages_of_a_timeline_make_one_chart() {
        let page = |minutes: [u32; 2]| {
            let points = minutes.map(|minute| {
                json!({ "minute_utc": format!("2026-01-31T08:{minute:02}:00Z"), "average": 5.0, "most": 9.0 })
            });
            let value = json!({ "metric": "cpu_percent", "peak_utc": "2026-01-31T08:03:10Z", "points": points });
            reading(&json!({}), &value)
        };
        let error = Reading {
            result: "Nothing was recorded then.".into(),
            ..page([0, 0])
        };
        let seen = Seen::of(&[page([3, 4]), error, page([1, 3])], "It was busy.");
        let [
            Chart::Line {
                points, minutes, ..
            },
        ] = &*seen.charts
        else {
            panic!("{:?}", seen.charts);
        };
        let first = at(&json!("2026-01-31T08:01:00Z")).unwrap();
        let minute = |point: &Point| (point.at - first) / 60_000;
        assert_eq!(points.iter().map(minute).collect::<Vec<_>>(), [0, 2, 3]);
        assert!(*minutes);
        assert_eq!(seen.moment, Some((first + 130_000, 0)));
    }

    #[test]
    fn a_process_is_shown_only_if_it_is_known_exactly() {
        let of = |shown: bool, selection: Value| {
            let context = json!({ "show_in_processes": shown, "selection": selection });
            let read = Reading {
                tool: DESKTOP_CONTEXT.into(),
                ..reading(&json!({}), &context)
            };
            Seen::of(&[read], "").process
        };
        let selection = json!({ "name": "a.exe", "pid": 7, "start_token": "42" });
        let key = ProcessKey {
            pid: 7,
            started: 42,
        };
        assert_eq!(of(true, selection.clone()), Some(("a.exe".into(), key)));
        assert_eq!(of(false, selection.clone()), None, "nobody asked for it");
        for (field, wrong) in [
            ("name", Value::Null),
            ("pid", json!(-1)),
            ("pid", json!(1_u64 << 40)),
            ("start_token", json!("soon")),
            ("start_token", json!(42)),
        ] {
            let mut selection = selection.clone();
            selection[field] = wrong;
            assert_eq!(of(true, selection.clone()), None, "{selection}");
        }
    }

    #[test]
    fn a_missing_reading_is_no_zero_and_one_alone_no_chart() {
        let point = |second: u32, value: Option<f64>| json!({ "timestamp_utc": format!("2026-01-31T08:00:{second:02}Z"), "value": value });
        let of = |points: &[Value]| {
            let value = json!({ "metric": "gpu_percent", "points": points });
            Seen::of(&[reading(&json!({}), &value)], "").charts
        };
        assert!(of(&[point(1, Some(5.0)), point(2, None)]).is_empty());
        let charts = of(&[point(1, Some(5.0)), point(2, None), point(3, Some(6.0))]);
        let [Chart::Line { points, .. }] = &*charts else {
            panic!("{charts:?}");
        };
        assert_eq!(points[1].value, None);
    }

    #[test]
    fn the_answer_chooses_the_moment_and_the_programs() {
        let peak = |metric: &str, time: &str| json!({ "metric": metric, "peak_utc": time });
        let (cpu, memory) = ("2026-01-31T08:03:10Z", "2026-01-31T09:14:20Z");
        let summary = json!({ "metrics": [peak("cpu", cpu), peak("memory", memory)] });
        let list = json!({ "processes": [{ "name": "node.exe" }, { "name": "Build Tool.exe" }, { "name": "go" }] });
        let readings = [reading(&json!({}), &summary), reading(&json!({}), &list)];
        let cpu = at(&json!(cpu)).unwrap();
        let hour = format::hour(time(cpu));
        let answer = format!("At {hour} **build tool** and `node.exe` were good.");
        let seen = Seen::of(&readings, &answer);
        assert_eq!(seen.moment.map(|(at, _)| at), Some(cpu));
        assert_eq!(seen.programs, ["Build Tool.exe", "node.exe"]);
        let seen = Seen::of(&readings, "Nothing.");
        assert_eq!(seen.moment.map(|(_, measure)| measure), Some(1), "the last");
        assert!(seen.programs.is_empty());
    }

    #[test]
    fn programs_are_compared_by_what_they_were_sorted_by() {
        let one = |name: &str, received: Option<u32>| json!({ "name": name, "cpu_seconds": 1.0, "received_bytes": received, "sent_bytes": 1 });
        let value = json!({ "programs": [one("a", Some(7)), one("b", None)] });
        let of = |sort: &str| Seen::of(&[reading(&json!({ "sort": sort }), &value)], "").charts;
        let bars = vec![("a".to_owned(), 8.0), ("b".to_owned(), 1.0)];
        assert_eq!(of("network"), [Chart::Bars(Used::Network, bars)]);
        assert!(of("last-active").is_empty() && of("gpu-time").is_empty());
    }

    #[test]
    fn bars_tell_the_amount_in_the_unit_of_what_was_compared() {
        use egui_kittest::{Harness, kittest::Queryable};
        for (used, name, amount) in [
            (Used::Cpu, "CPU time", "2.0 s"),
            (Used::Gpu, "GPU time", "2.0 s"),
            (Used::Io, "I/O", "2 B"),
            (Used::Network, "Network", "2 B"),
        ] {
            let chart = Chart::Bars(used, vec![("a.exe".into(), 2.0), ("b.exe".into(), 1.0)]);
            let mut themed = false;
            let mut harness = Harness::new_ui(move |ui| {
                if std::mem::replace(&mut themed, true) {
                    show(ui, &chart, &Devices::default());
                } else {
                    theme::install_fonts(ui.ctx());
                }
            });
            harness.run_steps(3);
            for label in [name, "a.exe", "b.exe", amount] {
                harness.get_by_label(label);
            }
        }
    }
}
