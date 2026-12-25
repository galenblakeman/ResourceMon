//! The tour that points at the parts of the window, one after another. The window stays usable meanwhile.

use eframe::egui::{
    Area, Button, Context, Frame, Id, LayerId, Order, Pos2, Rect, RichText, Stroke, StrokeKind, Ui,
    Vec2, pos2, vec2,
};

use crate::{
    lang::{mark, tr},
    settings::Settings,
    tf, theme,
};

/// What a step points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Place {
    Gauges,
    ChartType,
    Range,
    History,
    Lists,
    Search,
    Menus,
}

const STEPS: [(Place, &str, &str); 7] = [
    (
        Place::Gauges,
        mark("Gauges"),
        mark(
            "Each gauge shows what one part of the computer does now, and its highest reading of the last minutes. Point \
             at a gauge for details.",
        ),
    ),
    (
        Place::ChartType,
        mark("Chart type"),
        mark(
            "Compare everything on one graph, enlarge one resource, or see the busiest programs over time. The button \
             beside it chooses what the chart shows.",
        ),
    ),
    (
        Place::Range,
        mark("Time range"),
        mark(
            "Choose how far back the chart goes. Select a point in the chart to see what was busy then. “Resume live” \
             brings you back to now.",
        ),
    ),
    (
        Place::History,
        mark("History"),
        mark(
            "Find peaks and compare the time before and after them. Longer trends and saved incidents are here too.",
        ),
    ),
    (
        Place::Lists,
        mark("Lists"),
        mark(
            "See what is behind the readings. Click a column to sort by it, and right-click a row for what you can do \
             with it.",
        ),
    ),
    (
        Place::Search,
        mark("Search"),
        mark(
            "Type part of a name to shorten the list. Beside it, choose how many rows it has at most.",
        ),
    ),
    (
        Place::Menus,
        mark("Menus"),
        mark(
            "Preferences has themes, automatic captures and what is monitored. The guide under Help explains the rest, and \
             this tour is there too.",
        ),
    ),
];

const WIDTH: f32 = 320.0;
const GAP: f32 = 10.0;

fn id(place: Place) -> Id {
    Id::unique(("tour", place))
}

/// Tells where a part of the window is drawn.
pub fn place(ctx: &Context, place: Place, rect: Rect) {
    ctx.data_mut(|data| data.insert_temp(id(place), rect));
}

pub struct Tour {
    step: usize,
    /// Whether the chart and the lists were hidden before.
    hidden: [bool; 2],
    /// Whether the step is new, so that its button gets the focus.
    fresh: bool,
}

impl Tour {
    /// Shows what the tour points at.
    pub fn new(settings: &mut Settings) -> Self {
        let hidden = [
            std::mem::take(&mut settings.chart_collapsed),
            std::mem::take(&mut settings.activity_collapsed),
        ];
        Self {
            step: 0,
            hidden,
            fresh: true,
        }
    }

    pub fn end(self, settings: &mut Settings) {
        let [chart, activity] = self.hidden;
        settings.chart_collapsed |= chart;
        settings.activity_collapsed |= activity;
    }

    /// Returns whether it goes on.
    pub fn show(&mut self, ui: &Ui) -> bool {
        let (place, title, text) = STEPS[self.step];
        let (ctx, palette) = (ui.ctx(), theme::palette(ui));
        let screen = ctx.content_rect().shrink(4.0);
        let target = ctx.data(|data| data.get_temp::<Rect>(id(place)));
        let target = target.unwrap_or(Rect::from_center_size(screen.center(), Vec2::ZERO));
        let layer = LayerId::new(Order::Foreground, Id::unique("tour mark"));
        let line = Stroke::new(2.0, palette.accent);
        ctx.layer_painter(layer).rect_stroke(
            target.intersect(screen),
            4.0,
            line,
            StrokeKind::Outside,
        );

        let card = Id::unique("tour");
        // As it was in the last frame.
        let size = ctx.memory(|memory| memory.area_rect(card));
        let size = size.map_or(vec2(WIDTH, 140.0), |rect| rect.size());
        let (mut go, mut open) = (0, true);
        Area::new(card)
            .order(Order::Foreground)
            .fixed_pos(beside(screen, target, size))
            .show(ctx, |ui| {
                Frame::popup(ui.style()).inner_margin(12).show(ui, |ui| {
                    ui.set_width(WIDTH - 24.0);
                    ui.label(RichText::new(tr(title)).font(theme::semibold(16.0)));
                    ui.add_space(4.0);
                    ui.label(tr(text));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let step = tf!(
                            "{step} of {count}",
                            step = self.step + 1,
                            count = STEPS.len()
                        );
                        ui.label(RichText::new(step).weak());
                        let back = ui.add_enabled(self.step > 0, Button::new(tr("Previous")));
                        if back.clicked() {
                            go = -1;
                        }
                        let last = self.step + 1 == STEPS.len();
                        let next = ui.button(if last { tr("Finish") } else { tr("Next") });
                        if std::mem::take(&mut self.fresh) {
                            next.request_focus();
                        }
                        if next.clicked() {
                            go = 1;
                        }
                        if !last && ui.button(tr("Close")).clicked() {
                            open = false;
                        }
                    });
                });
            });
        if go != 0 {
            let step = self.step.saturating_add_signed(go);
            open &= step < STEPS.len();
            self.step = step.min(STEPS.len() - 1);
            self.fresh = true;
            ctx.request_repaint();
        }
        open
    }
}

/// Where a card goes: below what it is about, or above it, or over it if neither has room.
fn beside(screen: Rect, target: Rect, size: Vec2) -> Pos2 {
    let below = target.bottom() + GAP;
    let above = target.top() - GAP - size.y;
    let y = if below + size.y <= screen.bottom() {
        below
    } else if above >= screen.top() {
        above
    } else {
        target.top() + GAP
    };
    let most = (screen.max - size).max(screen.min);
    pos2(target.left(), y).clamp(screen.min, most)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_never_leaves_the_window() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let size = vec2(320.0, 140.0);
        for (target, expected) in [
            // Below, above, and over something that fills the window.
            ([10.0, 40.0, 780.0, 100.0], [10.0, 110.0]),
            ([700.0, 500.0, 790.0, 590.0], [480.0, 350.0]),
            ([0.0, 0.0, 800.0, 600.0], [0.0, 10.0]),
        ] {
            let [left, top, right, bottom] = target;
            let target = Rect::from_min_max(pos2(left, top), pos2(right, bottom));
            let at = beside(screen, target, size);
            assert_eq!([at.x, at.y], expected);
            assert!(screen.contains_rect(Rect::from_min_size(at, size)));
        }
    }
}
