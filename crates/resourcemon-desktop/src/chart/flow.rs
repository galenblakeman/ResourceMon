//! The Program usage chart: bands lead from each resource to the programs that use it. It has no time axis.

use eframe::egui::{Align2, Color32, Rect, Response, RichText, Shape, Stroke, Ui, pos2, vec2};
use resourcemon_core::{SortKey, SystemSample};
use resourcemon_monitor::flow::Flow;

use super::{
    Chart, GAP, LABEL, Lane, Plot, Review, TOP, apart, between, keep, percent, reading, shortened,
};
use crate::{format, lang::tr, resources::Resource, tf, widgets::pointed};

/// The width of the bars at both ends of the bands.
const BAR: f32 = 10.0;
/// The most room between two resources.
const APART: f32 = 14.0;
/// The height of one line of text, and of a name with a line below it.
const ROW: f32 = 17.0;
const ROWS: f32 = 32.0;
/// The most programs shown on their own.
pub(super) const MOST: usize = 10;

/// What is at the right end of bands, with its part of each resource.
struct End {
    name: String,
    parts: Vec<f64>,
}

/// What the pointer is at.
#[derive(Clone, Copy, PartialEq)]
enum At {
    Resource(usize),
    End(usize),
}

impl Chart<'_> {
    /// Shows the chosen moment, or else the average of the time shown, which does not jump with each reading.
    pub(super) fn flow(
        &self,
        plot: &mut Plot<'_>,
        rect: Rect,
        response: &Response,
        review: &mut Review,
    ) {
        let chosen = review.selected.and_then(|at| self.history.nearest(at));
        // Only the background service tells what programs receive and send.
        let traffic = |sample: &SystemSample| sample.apps.knows(SortKey::Network);
        let traffic = match chosen {
            Some(sample) => traffic(sample),
            None => self.history.between(plot.from, plot.to).any(traffic),
        };
        let shown = self.shown.iter().copied();
        let shown = shown.filter(|one| *one != Resource::Network || traffic);
        let resources: Vec<Resource> = shown.collect();
        if resources.is_empty() {
            plot.message(tr("No resource is chosen in the chart options."));
            return;
        }
        let flow = match chosen {
            Some(sample) => Flow::new(self.devices, &resources, std::iter::once(sample)),
            None => {
                let samples = self.history.between(plot.from, plot.to);
                Flow::new(self.devices, &resources, samples)
            }
        };
        self.caption(plot, rect, &resources, chosen.map(|sample| sample.elapsed));

        let height = plot.area.height();
        let names = flow.programs.iter().map(|(name, _)| name);
        // More than a few only if each has room for two lines, and "Everything else" too.
        let roomy = ((height / ROWS) as usize).saturating_sub(1);
        let count = roomy.clamp(TOP, MOST).min((height / ROW) as usize);
        let names: Vec<_> = names.take(count).collect();
        keep(&mut review.places, &names);
        let mut ends: Vec<End> = Vec::new();
        for slot in review.places.iter().flatten() {
            let program = flow.programs.iter().find(|(name, _)| name == slot);
            ends.extend(program.map(|(_, parts)| End {
                name: shortened(self.title(slot)),
                parts: parts.clone(),
            }));
        }
        let rest = flow.levels.iter().enumerate().map(|(index, level)| {
            let named = ends.iter().map(|end| end.parts[index]).sum::<f64>();
            (level.unwrap_or(0.0) - named).max(0.0)
        });
        let rest: Vec<f64> = rest.collect();
        if flow.levels.iter().flatten().any(|level| *level > 0.0) {
            ends.push(End {
                name: tr("Everything else").into(),
                parts: rest,
            });
        }

        let count = resources.len() as f32;
        let gap = APART.min(0.3 * height / count);
        let whole = (height - gap * (count - 1.0)) / count;
        let size = |part: f64| whole * (part / 100.0) as f32;
        let names = resources.iter().map(|one| self.devices.name(*one));
        plot.make_room(names.chain([format::percent(Some(100.0))]));
        // Two lines for each only if they do not touch.
        let detailed = height >= ROWS * ends.len() as f32;
        let details: Vec<String> = ends
            .iter()
            .map(|end| self.most(&resources, &end.parts))
            .collect();
        let texts = ends.iter().map(|end| &end.name);
        let texts = texts.chain(details.iter().filter(|_| detailed));
        let width = |text: &String| plot.layout(text.clone(), self.palette.text).size().x;
        let widest = texts.map(width).fold(0.0, f32::max);
        plot.area.max.x -= widest.min(0.4 * rect.width()) + GAP;
        let area = plot.area;
        if area.width() < 4.0 * BAR {
            return;
        }
        plot.background(area);

        let tops: Vec<f32> = (0..resources.len())
            .map(|index| area.top() + index as f32 * (whole + gap))
            .collect();
        let used = |end: &End| size(end.parts.iter().sum());
        let free = height - ends.iter().map(used).sum::<f32>();
        let between_ends = free.max(0.0) / ends.len().saturating_sub(1).max(1) as f32;
        let mut top = area.top();
        let mut middles = Vec::new();
        let mut starts = Vec::new();
        for end in &ends {
            starts.push(top);
            middles.push(top + used(end) / 2.0);
            top += used(end) + between_ends;
        }
        let row = if detailed { ROWS } else { ROW };
        let within = [area.top() + row / 2.0, area.bottom() - row / 2.0];
        apart(&mut middles, row, within);

        let pointer = pointed(response).filter(|at| rect.contains(*at));
        let nearest = |places: &[f32], y: f32| {
            let away = |index: &usize| (places[*index] - y).abs();
            (0..places.len()).min_by(|a, b| away(a).total_cmp(&away(b)))
        };
        let at = pointer.and_then(|pointer| {
            if pointer.x < area.center().x {
                let middles: Vec<f32> = tops.iter().map(|top| top + whole / 2.0).collect();
                nearest(&middles, pointer.y).map(At::Resource)
            } else {
                nearest(&middles, pointer.y).map(At::End)
            }
        });

        let mut from = tops.clone();
        for (place, (end, start)) in ends.iter().zip(&starts).enumerate() {
            let mut to = *start;
            for (index, resource) in resources.iter().enumerate() {
                let high = size(end.parts[index]);
                if high <= 0.0 {
                    continue;
                }
                let color = self.palette.chart.of(*resource);
                let strength = match at {
                    None => 0.42,
                    Some(at) if at == At::Resource(index) || at == At::End(place) => 0.65,
                    Some(_) => 0.12,
                };
                band(plot, [from[index], to], high, color, strength);
                let bar = pos2(area.right() - BAR, to);
                let bar = Rect::from_min_size(bar, vec2(BAR, high));
                plot.painter.rect_filled(bar, 0, color);
                from[index] += high;
                to += high;
            }
        }
        for ((resource, top), level) in resources.iter().zip(&tops).zip(&flow.levels) {
            let bar = Rect::from_min_size(pos2(area.left(), *top), vec2(BAR, whole));
            plot.painter.rect_filled(bar, 0, self.palette.track);
            let full = bar.with_max_y(top + size(level.unwrap_or(0.0)));
            let color = self.palette.chart.of(*resource);
            plot.painter.rect_filled(full, 0, color);
            // Names would touch. The hint still has them.
            if whole < 8.0 {
                continue;
            }
            plot.lane(&Lane {
                // Without a width, so that no line crosses the bands. Two lines may use the room between bars.
                area: bar.with_max_x(bar.left()).expand2(vec2(0.0, gap / 2.0)),
                name: self.devices.name(*resource),
                scale: Some(format::percent(level.map(|level| level as f32))),
                color: self.palette.readout.of(*resource),
            });
        }
        for ((end, details), middle) in ends.iter().zip(details).zip(&middles) {
            let place = pos2(area.right() + GAP, *middle);
            let line = if detailed {
                vec2(0.0, LABEL / 2.0 + 1.0)
            } else {
                vec2(0.0, 0.0)
            };
            let (text, weak) = (self.palette.text, self.palette.weak);
            plot.text(place - line, Align2::LEFT_CENTER, end.name.clone(), text);
            if detailed {
                plot.text(place + line, Align2::LEFT_CENTER, details, weak);
            }
        }

        let Some(at) = at else {
            return;
        };
        let value = |part: f64| format::percent(Some(part as f32));
        response
            .clone()
            .on_hover_ui_at_pointer(|ui: &mut Ui| match at {
                At::Resource(index) => {
                    let resource = resources[index];
                    let level = format::percent(flow.levels[index].map(|level| level as f32));
                    let title = format!("{}  {level}", self.devices.name(resource));
                    ui.label(RichText::new(title).strong());
                    let color = self.palette.chart.of(resource);
                    for end in &ends {
                        reading(ui, color, &end.name, &value(end.parts[index]));
                    }
                }
                At::End(place) => {
                    ui.label(RichText::new(&ends[place].name).strong());
                    for (resource, part) in resources.iter().zip(&ends[place].parts) {
                        let color = self.palette.chart.of(*resource);
                        reading(ui, color, &self.devices.name(*resource), &value(*part));
                    }
                }
            });
    }

    /// The two resources of which a program uses most, as text.
    fn most(&self, resources: &[Resource], parts: &[f64]) -> String {
        let mut order: Vec<_> = resources.iter().zip(parts).collect();
        // Less would be written as zero.
        order.retain(|(_, part)| **part >= 0.5);
        order.sort_by(|a, b| b.1.total_cmp(a.1));
        let text = |(resource, part): &(&Resource, &f64)| {
            let part = percent((**part / 100.0) as f32);
            format!("{} {part}", self.devices.name(**resource))
        };
        let texts: Vec<String> = order.iter().take(2).map(text).collect();
        texts.join(" · ")
    }

    /// Below the chart: what time it shows, and what it cannot know exactly. That matters more if there is no room for both.
    fn caption(&self, plot: &Plot<'_>, rect: Rect, resources: &[Resource], chosen: Option<f64>) {
        let y = plot.area.bottom() + 6.0;
        let weak = self.palette.weak;
        let mut free = rect.right() - 10.0;
        let disks = [Resource::Disk, Resource::SecondDisk];
        if resources.iter().any(|one| disks.contains(one)) {
            let note = tr("Disk shares are estimated").into();
            free = plot
                .text(pos2(free, y), Align2::RIGHT_TOP, note, weak)
                .left()
                - 16.0;
        }
        let time = match chosen {
            Some(at) => self.clock(at).unwrap_or_default(),
            None => tf!(
                "Average of the last {time}",
                time = format::length(self.seconds)
            ),
        };
        let time = plot.layout(time, weak);
        let at = pos2(rect.left() + 4.0, y);
        if at.x + time.size().x <= free {
            plot.painter.galley(at, time, weak);
        }
    }
}

/// A band from below `from` on the left to below `to` on the right.
fn band(plot: &Plot<'_>, [from, to]: [f32; 2], high: f32, color: Color32, strength: f32) {
    const STEPS: u8 = 32;
    let (left, right) = (plot.area.left() + BAR + 2.0, plot.area.right() - BAR - 2.0);
    let upper = (0..=STEPS).map(|step| {
        let part = f32::from(step) / f32::from(STEPS);
        let eased = part * part * (3.0 - 2.0 * part);
        pos2(left + (right - left) * part, from + (to - from) * eased)
    });
    let upper: Vec<_> = upper.collect();
    let lower = upper.iter().map(|point| *point + vec2(0.0, high));
    let lower: Vec<_> = lower.collect();
    let color = color.gamma_multiply(strength);
    // A mesh has rough edges, and one thinner than a point would have gaps. A line alone stands for that, a faint one, so
    // that it looks small.
    let edge = Stroke::new(1.0, color.gamma_multiply(high.clamp(0.25, 1.0)));
    if high >= 1.0 {
        let area = between(&upper, lower.iter().map(|point| point.y), color);
        plot.painter.add(area);
        plot.painter.add(Shape::line(lower, edge));
    }
    plot.painter.add(Shape::line(upper, edge));
}
