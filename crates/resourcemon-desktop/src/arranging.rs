//! Arranging the gauges on the dashboard with the mouse: a gauge is dragged to its place, and what is between two gauges to
//! other widths. Preferences does the same with keys.

use eframe::egui::{
    self, Align2, Area, Context, CursorIcon, FontId, Frame, Id, Key, Modifiers, Order, Pos2, Rect,
    Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use serde::{Deserialize, Serialize};

use crate::{
    app::App,
    dashboard::{Arranged, arrange_beside},
    finishes::Design,
    lang::tr,
    resources::Devices,
    settings::{GaugeSide, GaugeWidth, Settings, ShownGauge},
    theme,
    widgets::announced,
};

/// How near to the edge of a row a gauge is dropped to begin a new one.
const EDGE: f32 = 14.0;

/// What arranging changes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    gauges: Vec<ShownGauge>,
    left: Option<usize>,
    side: GaugeSide,
    beside_chart: Option<bool>,
}

impl Default for Layout {
    fn default() -> Self {
        Self::of(&Settings::default())
    }
}

impl Layout {
    pub fn of(settings: &Settings) -> Self {
        Self {
            gauges: settings.shown_gauges.clone(),
            left: settings.gauges_left,
            side: settings.gauge_side,
            beside_chart: settings.gauges_beside_chart,
        }
    }

    pub fn put(&self, settings: &mut Settings) {
        settings.shown_gauges.clone_from(&self.gauges);
        settings.gauges_left = self.left;
        settings.gauge_side = self.side;
        settings.gauges_beside_chart = self.beside_chart;
    }
}

pub struct Arranging {
    /// What Cancel brings back.
    before: Layout,
    edge: Option<Edge>,
    /// Whether something was dragged in the last frame. Escape ends only that.
    dragging: bool,
    /// Whether the keyboard has still to be led to the buttons.
    fresh: bool,
}

/// What is between two gauges, or at the end of one with a row of its own, while it is dragged.
#[derive(Clone)]
struct Edge {
    id: Id,
    before: Layout,
    /// The gauge before it, among those that are drawn.
    gauge: usize,
    /// Whether there is one after it.
    between: bool,
    /// Where the gauge before it begins, where it is itself, and where the gauge after it ends.
    from: f32,
    at: f32,
    to: f32,
    /// How wide the row is.
    row: f32,
}

/// Where a gauge would go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    /// Into a group, before the gauge that is at this place in it now.
    In { group: usize, at: usize },
    /// Into a row of its own before this one.
    Before(usize),
}

/// The gauges as they are drawn: the rows of a strip, or what is at each side.
struct Groups {
    areas: Vec<Rect>,
    cells: Vec<Vec<Rect>>,
    /// Full-width rows above the side columns.
    across: Vec<Rect>,
    /// Whether the gauges of a group are above each other instead of beside each other.
    stacked: bool,
    /// Whether a gauge can begin a new row.
    rows: bool,
}

impl Groups {
    fn new(placed: &Arranged, cells: &[Rect], sides: [Rect; 2]) -> Self {
        let stacked = placed.side.is_beside() && placed.rows.iter().all(|row| row.len() == 1);
        let across = placed.across.iter().map(|&at| cells[at]).collect();
        let order = placed.order().into_iter();
        let cells: Vec<Rect> = order.filter_map(|at| cells.get(at).copied()).collect();
        if stacked {
            let (left, right) = cells.split_at(placed.left);
            let both = placed.side == GaugeSide::Both;
            let groups = [(sides[0], left), (sides[1], right)].into_iter();
            // An empty side takes gauges too.
            let groups = groups.filter(|(_, cells)| both || !cells.is_empty());
            let (areas, cells) = groups.map(|(area, cells)| (area, cells.to_vec())).unzip();
            return Self {
                areas,
                cells,
                across,
                stacked,
                rows: false,
            };
        }
        let whole = cells.iter().fold(Rect::NOTHING, |all, cell| all | *cell);
        let mut rest = &cells[..];
        let mut groups = Vec::new();
        for row in &placed.rows {
            let (row, others) = rest.split_at(row.len());
            rest = others;
            groups.push(row.to_vec());
        }
        let area = |row: &Vec<Rect>| {
            let row = row.iter().fold(Rect::NOTHING, |all, cell| all | *cell);
            Rect::from_x_y_ranges(whole.x_range(), row.y_range())
        };
        Self {
            areas: groups.iter().map(area).collect(),
            cells: groups,
            across,
            stacked,
            rows: !placed.side.is_beside(),
        }
    }

    fn target(&self, at: Pos2, from_across: bool) -> Option<Target> {
        if from_across
            && let (Some(first), Some(last)) = (self.across.first(), self.across.last())
            && first.union(*last).contains(at)
        {
            let before = self.across.iter().filter(|row| row.center().y < at.y);
            return Some(Target::Before(before.count()));
        }
        if self.stacked {
            let far = |area: &Rect| (at.x - area.center().x).abs();
            let groups = self.areas.iter().enumerate();
            let (group, _) =
                groups.min_by(|(_, one), (_, other)| far(one).total_cmp(&far(other)))?;
            let above = |cell: &&Rect| cell.center().y < at.y;
            let at = self.cells[group].iter().filter(above).count();
            return Some(Target::In { group, at });
        }
        if self.rows {
            let ends = self.areas.iter().map(|row| row.top());
            let ends = ends.chain(self.areas.last().map(|row| row.bottom()));
            if let Some(row) = ends.into_iter().position(|y| (at.y - y).abs() <= EDGE) {
                return Some(Target::Before(row));
            }
        }
        let group = self
            .areas
            .iter()
            .position(|row| row.y_range().contains(at.y))?;
        let before = |cell: &&Rect| cell.center().x < at.x;
        let at = self.cells[group].iter().filter(before).count();
        Some(Target::In { group, at })
    }

    /// The line that shows where the gauge would go.
    fn mark(&self, target: Target) -> [Pos2; 2] {
        let level = |area: Rect, y| [pos2(area.left(), y), pos2(area.right(), y)];
        match target {
            Target::Before(row) => {
                let rows = if self.across.is_empty() {
                    &self.areas
                } else {
                    &self.across
                };
                let area = rows[row.min(rows.len() - 1)];
                let y = if row < rows.len() {
                    area.top()
                } else {
                    area.bottom()
                };
                level(area, y)
            }
            Target::In { group, at } => {
                let (area, cells) = (self.areas[group], &self.cells[group]);
                if self.stacked {
                    let end = cells.last().map_or(area.top(), |cell| cell.bottom());
                    level(area, cells.get(at).map_or(end, |cell| cell.top()))
                } else {
                    let end = cells.last().map_or(area.left(), |cell| cell.right());
                    let x = cells.get(at).map_or(end, |cell| cell.left());
                    [pos2(x, area.top()), pos2(x, area.bottom())]
                }
            }
        }
    }
}

/// Moves the item that is at `from`, counted through all groups.
fn moved<T>(groups: Vec<Vec<T>>, from: usize, to: Target) -> Vec<Vec<T>> {
    let (mut held, mut at) = (None, 0);
    let mut take = |item| {
        at += 1;
        if at == from + 1 {
            held = Some(item);
            None
        } else {
            Some(item)
        }
    };
    // Its place stays until it has the new one, which was counted with it.
    let groups = groups.into_iter();
    let mut groups: Vec<Vec<Option<T>>> = groups
        .map(|group| group.into_iter().map(&mut take).collect())
        .collect();
    match to {
        Target::In { group, at } => groups[group].insert(at, held),
        Target::Before(row) => groups.insert(row, vec![held]),
    }
    let groups = groups.into_iter();
    groups
        .map(|group| group.into_iter().flatten().collect())
        .collect()
}

/// Whether the user gave a gauge a width or a new row.
fn has_own_rows(settings: &Settings, devices: &Devices) -> bool {
    let mut drawn = settings.drawn(devices).into_iter().enumerate();
    drawn.any(|(at, (_, gauge))| gauge.width != GaugeWidth::Normal || at > 0 && gauge.new_row)
}

/// The dashboard that is arranged.
struct Board<'a> {
    settings: &'a Settings,
    devices: &'a Devices,
    design: &'a Design,
    room: Vec2,
    placed: &'a Arranged,
}

impl Board<'_> {
    fn arrange(&self, settings: &Settings) -> Arranged {
        let taken = self.placed.taken;
        arrange_beside(settings, self.devices, self.design, self.room, taken)
    }

    /// The settings after a gauge was dropped. `None` if that changes nothing or there is no room for it.
    fn dropped(&self, from: usize, to: Target) -> Option<Settings> {
        let drawn = self.settings.drawn(self.devices).into_iter();
        let all: Vec<ShownGauge> = drawn.map(|(_, gauge)| gauge).collect();
        let across = &self.placed.across;
        if self.placed.side.is_beside()
            && let Target::Before(to) = to
        {
            let from = across.iter().position(|&at| at == from)?;
            let to = to - usize::from(from < to);
            if from == to {
                return None;
            }
            // Only the full-width gauges change places. The side columns keep their order.
            let mut rows: Vec<_> = across.iter().map(|&at| all[at].clone()).collect();
            let gauge = rows.remove(from);
            rows.insert(to, gauge);
            let mut next = all;
            for (&at, gauge) in across.iter().zip(rows) {
                next[at] = gauge;
            }
            let mut settings = self.settings.clone();
            settings.put_gauges(self.devices, next);
            return Some(settings);
        }
        let order = self.placed.order();
        let mut drawn = order.iter().map(|at| all[*at].clone());
        let beside = self.placed.side.is_beside();
        let both = self.placed.side == GaugeSide::Both;
        let groups: Vec<Vec<ShownGauge>> = if both {
            let left = drawn.by_ref().take(self.placed.left).collect();
            vec![left, drawn.collect()]
        } else if beside && self.placed.rows.iter().all(|row| row.len() == 1) {
            vec![drawn.collect()]
        } else {
            let rows = self.placed.rows.iter();
            rows.map(|row| drawn.by_ref().take(row.len()).collect())
                .collect()
        };
        let mut next = groups.clone();
        if let Some(from) = order.iter().position(|at| *at == from) {
            next = moved(next, from, to);
        } else {
            // From its row above the chart to the others.
            let width = GaugeWidth::Normal;
            next.push(vec![ShownGauge {
                width,
                ..all[from].clone()
            }]);
            next = moved(next, order.len(), to);
            next.pop();
        }
        if !both {
            next.retain(|group| !group.is_empty());
        }
        if next == groups {
            return None;
        }
        let mut settings = self.settings.clone();
        let own = !beside && (self.placed.own || matches!(to, Target::Before(_)));
        if own {
            // The rows are now as they were seen.
            for (row, gauges) in next.iter_mut().enumerate() {
                let shared = gauges.len() > 1;
                for (at, gauge) in gauges.iter_mut().enumerate() {
                    gauge.new_row = row > 0 && at == 0;
                    if shared && gauge.width == GaugeWidth::Row {
                        gauge.width = GaugeWidth::Normal;
                    }
                }
            }
        }
        let lengths: Vec<usize> = next.iter().map(Vec::len).collect();
        let mut next: Vec<ShownGauge> = next.into_iter().flatten().collect();
        for at in across.iter().filter(|at| **at != from) {
            next.insert((*at).min(next.len()), all[*at].clone());
        }
        settings.put_gauges(self.devices, next);
        // Half of the height is at the left until a gauge changes the side.
        let left = |settings: &Settings| self.arrange(settings).left;
        if both && (settings.gauges_left.is_some() || left(&settings) != lengths[0]) {
            settings.set_left(self.devices, lengths[0]);
        }
        let fits = |placed: Arranged| {
            let rows = placed.rows.iter().map(Vec::len);
            placed.side == self.placed.side
                && (!both || placed.left == lengths[0])
                && (!own || rows.eq(lengths))
        };
        fits(self.arrange(&settings)).then_some(settings)
    }

    /// The settings with the widths that bring an edge nearest to `x`.
    fn pulled(&self, edge: &Edge, x: f32) -> Settings {
        let mut before = self.settings.clone();
        edge.before.put(&mut before);
        let gauges = before.drawn(self.devices).into_iter();
        let gauges: Vec<ShownGauge> = gauges.map(|(_, gauge)| gauge).collect();
        let mut best = ((edge.at - x).abs(), before.clone());
        for after in 0..=usize::from(edge.between) {
            for (width, _) in GaugeWidth::ALL {
                let gauge = edge.gauge + after;
                let mut gauges = gauges.clone();
                // A disk can disappear while its edge is held.
                let Some(one) = gauges.get_mut(gauge) else {
                    continue;
                };
                one.width = width;
                let mut settings = before.clone();
                settings.put_gauges(self.devices, gauges);
                let placed = self.arrange(&settings);
                if !placed.own && has_own_rows(&settings, self.devices) {
                    // There is no room for these rows.
                    continue;
                }
                let part = placed.rows.iter().flatten().nth(gauge);
                let wide = edge.row * part.copied().unwrap_or_default();
                let at = if after == 0 {
                    edge.from + wide
                } else {
                    edge.to - wide
                };
                let far = (at - x).abs();
                // Equally near, what is there already stays.
                if far < best.0 - 0.5 {
                    best = (far, settings);
                }
            }
        }
        best.1
    }
}

impl App {
    /// Lets the user arrange the gauges, for which only the whole window has room.
    pub fn start_arranging(&mut self, ctx: &Context) {
        if self.store.settings.compact {
            self.set_compact(ctx, false);
        }
        self.end_tour();
        if self.arranging.is_none() {
            self.arranging = Some(Arranging {
                before: Layout::of(&self.store.settings),
                edge: None,
                dragging: false,
                fresh: true,
            });
        }
    }

    /// Changes the gauges here, and in Preferences unless they were changed there.
    pub fn put_layout(&mut self, layout: &Layout) {
        let theme = self.store.settings.theme;
        let before = Layout::of(&self.store.settings);
        layout.put(&mut self.store.settings);
        if let Some(preferences) = &mut self.preferences {
            preferences.follow_gauges(theme, &before, layout);
        }
    }

    fn cancel_arranging(&mut self) {
        if let Some(arranging) = self.arranging.take() {
            self.put_layout(&arranging.before);
        }
    }

    /// Escape gives back what was there before the drag, or before all of them.
    pub fn arranging_keys(&mut self, ctx: &Context) {
        let Some(arranging) = &self.arranging else {
            return;
        };
        let dragging = arranging.dragging;
        let free = !egui::Popup::is_any_open(ctx);
        let escape = |input: &mut egui::InputState| input.consume_key(Modifiers::NONE, Key::Escape);
        // A drag ends by itself.
        if free && ctx.input_mut(escape) && !dragging {
            self.cancel_arranging();
        }
    }

    /// Lets the gauges be dragged that were just drawn in `room`. `sides` is where they are beside the chart, and `rest` the chart
    /// and the lists.
    pub fn arrange_gauges(
        &mut self,
        ui: &Ui,
        placed: &Arranged,
        room: Vec2,
        sides: [Rect; 2],
        rest: Rect,
    ) {
        let Some(mut arranging) = self.arranging.take() else {
            return;
        };
        let palette = theme::palette(ui);
        let settings = self.store.settings.clone();
        let (devices, design) = (&self.devices, &palette.design);
        let board = Board {
            settings: &settings,
            devices,
            design,
            room,
            placed,
        };
        let groups = Groups::new(placed, &self.gauge_cells, sides);
        let released = ui.input(|input| input.pointer.primary_released());
        let pointer = ui.input(|input| input.pointer.latest_pos());
        let inside = StrokeKind::Inside;
        let painter = ui.painter();
        let mut next = None;
        arranging.dragging = false;

        let drawn = settings.drawn(devices).into_iter();
        for (index, ((reading, _), cell)) in drawn.zip(&self.gauge_cells).enumerate() {
            let id = Id::unique(("arrange", reading.key()));
            let drag = ui.interact(*cell, id, Sense::DRAG);
            let held = drag.dragged();
            let drag = drag.on_hover_and_drag_cursor(if held {
                CursorIcon::Grabbing
            } else {
                CursorIcon::Grab
            });
            let color = if held || drag.hovered() {
                palette.accent
            } else {
                palette.weak
            };
            let panel = cell.shrink(2.0);
            let line = Stroke::new(1.0, color);
            painter.rect_stroke(panel, palette.corners(4), line, inside);
            let Some(at) = pointer.filter(|_| held || drag.drag_stopped() && released) else {
                continue;
            };
            let target = groups.target(at, placed.across.contains(&index));
            let after = target.and_then(|target| Some((target, board.dropped(index, target)?)));
            if !held {
                next = after.map(|(_, settings)| settings);
                continue;
            }
            arranging.dragging = true;
            painter.rect_filled(panel, 0, palette.background.gamma_multiply(0.6));
            if let Some((target, _)) = after {
                let line = Stroke::new(3.0, palette.accent);
                painter.line_segment(groups.mark(target), line);
            }
            // Its name goes with the pointer.
            let over = ui
                .ctx()
                .layer_painter(egui::LayerId::new(Order::Tooltip, id));
            let name = over.layout_no_wrap(
                reading.name(devices),
                FontId::proportional(14.0),
                palette.text,
            );
            let place = Rect::from_center_size(at, name.size() + vec2(24.0, 14.0));
            let line = Stroke::new(1.0, palette.accent);
            over.rect(place, palette.corners(4), palette.control, line, inside);
            let text = Align2::CENTER_CENTER.align_size_within_rect(name.size(), place);
            over.galley(text.min, name, palette.text);
        }

        if let Some(edge) = arranging.edge.take() {
            // It stays under the pointer, also when its gauges go elsewhere.
            let place = Rect::from_center_size(pointer.unwrap_or_default(), Vec2::splat(8.0));
            let drag = ui.interact(place, edge.id, Sense::DRAG);
            let drag = drag.on_hover_and_drag_cursor(CursorIcon::ResizeHorizontal);
            let ended = drag.drag_stopped() && released;
            if let Some(at) = pointer.filter(|_| drag.dragged() || ended) {
                next = Some(board.pulled(&edge, at.x));
            } else {
                let mut before = settings.clone();
                edge.before.put(&mut before);
                next = Some(before);
            }
            arranging.dragging = drag.dragged();
            arranging.edge = drag.dragged().then_some(edge);
        } else if groups.rows && (placed.own || !has_own_rows(&settings, devices)) {
            let mut first = 0;
            for (row, parts) in groups.cells.iter().zip(&placed.rows) {
                for (index, cell) in row.iter().enumerate() {
                    let after = row.get(index + 1);
                    if after.is_none() && (row.len() > 1 || !placed.own) {
                        continue;
                    }
                    let gauge = first + index;
                    let id = Id::unique(("arrange the edge", gauge));
                    let x = after.map_or(cell.right() - 4.0, |_| cell.right());
                    let place = Rect::from_center_size(pos2(x, cell.center().y), vec2(8.0, 40.0));
                    let drag = ui.interact(place, id, Sense::DRAG);
                    let drag = drag.on_hover_and_drag_cursor(CursorIcon::ResizeHorizontal);
                    let color = if drag.hovered() {
                        palette.accent
                    } else {
                        palette.weak
                    };
                    painter.rect_filled(place.shrink2(vec2(2.0, 4.0)), 2, color);
                    if drag.drag_started() {
                        arranging.dragging = true;
                        arranging.edge = Some(Edge {
                            id,
                            before: Layout::of(&settings),
                            gauge,
                            between: after.is_some(),
                            from: cell.left(),
                            at: cell.right(),
                            to: after.map_or(cell.right(), |after| after.right()),
                            row: cell.width() / parts[index],
                        });
                    }
                }
                first += row.len();
            }
        }

        let about = match placed.side {
            GaugeSide::Both => tr("Drag a gauge to move it, also to the other side."),
            side if side.is_beside() => tr("Drag a gauge to move it."),
            _ => tr(
                "Drag a gauge to move it, or to the edge of a row to begin a new one. Drag the edge between two gauges to change their widths.",
            ),
        };
        let (mut keep, mut cancel) = (false, false);
        let card = Area::new(Id::unique("arranging")).order(Order::Foreground);
        let card = card.pivot(Align2::CENTER_CENTER).fixed_pos(rest.center());
        card.show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).inner_margin(12).show(ui, |ui| {
                ui.set_width(300.0);
                announced(&ui.label(about));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let button = ui.button(tr("Keep changes"));
                    if std::mem::take(&mut arranging.fresh) {
                        button.request_focus();
                    }
                    keep = button.clicked();
                    cancel = ui.button(tr("Cancel")).clicked();
                });
            });
        });

        self.arranging = Some(arranging);
        if let Some(next) = next {
            let layout = Layout::of(&next);
            if layout != Layout::of(&settings) {
                self.put_layout(&layout);
                ui.ctx().request_repaint();
            }
        }
        if cancel {
            self.cancel_arranging();
        } else if keep {
            self.arranging = None;
            self.store.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dashboard::arrange;

    #[test]
    fn a_gauge_moves_within_its_group_to_another_and_to_a_new_row() {
        let groups = vec![vec![1, 2, 3], vec![4, 5]];
        let to = |group, at| Target::In { group, at };
        let after = |from, target| moved(groups.clone(), from, target);
        // Both sides of a gauge are its own place.
        assert_eq!(after(1, to(0, 1)), groups);
        assert_eq!(after(1, to(0, 2)), groups);
        assert_eq!(after(0, to(0, 3)), [vec![2, 3, 1], vec![4, 5]]);
        assert_eq!(after(0, to(1, 1)), [vec![2, 3], vec![4, 1, 5]]);
        assert_eq!(after(4, to(0, 0)), [vec![5, 1, 2, 3], vec![4]]);
        assert_eq!(
            after(1, Target::Before(1)),
            [vec![1, 3], vec![2], vec![4, 5]]
        );
        assert_eq!(
            after(3, Target::Before(2)),
            [vec![1, 2, 3], vec![5], vec![4]]
        );
    }

    #[test]
    fn a_new_row_needs_room_and_keeps_the_others_as_they_were_seen() {
        let devices = Devices::default();
        let design = &Design::PLAIN;
        let settings = Settings {
            gauge_side: GaugeSide::Top,
            ..Default::default()
        };
        let dropped = |settings: &Settings, high, from, to| {
            let room = vec2(1_000.0, high);
            let placed = &arrange(settings, &devices, design, room);
            let board = Board {
                settings,
                devices: &devices,
                design,
                room,
                placed,
            };
            board.dropped(from, to)
        };
        let below = Target::Before(1);
        assert!(dropped(&settings, 250.0, 0, below).is_none());
        let settings = dropped(&settings, 800.0, 0, below).unwrap();
        let rows = |settings: &Settings| {
            let placed = arrange(settings, &devices, design, vec2(1_000.0, 800.0));
            placed.rows.iter().map(Vec::len).collect::<Vec<_>>()
        };
        assert_eq!(rows(&settings), [4, 1]);
        // The last one of a row takes the row with it, and it is automatic again.
        let first = Target::In { group: 0, at: 0 };
        let settings = dropped(&settings, 800.0, 4, first).unwrap();
        assert_eq!(rows(&settings), [5]);
        assert!(!has_own_rows(&settings, &devices));
        assert_eq!(
            Layout::of(&settings).gauges,
            Settings::default().shown_gauges
        );
    }
}
