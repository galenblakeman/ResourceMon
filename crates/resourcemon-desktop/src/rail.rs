//! The blocks of color on the left that hold the choices of the chart and of the lists, and the bands that part them from
//! the gauges. Only the theme LCARS has them.

use eframe::egui::{Color32, CornerRadius, Painter, Rangef, Rect, Shape, Stroke, pos2, vec2};
use std::f32::consts::FRAC_PI_2;

use crate::settings::MIN_WINDOW;

/// How wide the blocks are, with what is on both sides of them.
const WIDTH: f32 = 112.0;
const BEFORE: f32 = 8.0;
const AFTER: f32 = 12.0;
/// What they and the margin on the right take of the width.
const SIDES: f32 = 2.0 * BEFORE + WIDTH + AFTER;
/// The least width of a window with them.
const LEAST: f32 = 860.0;
/// The same with the gauges beside them, which leaves the chart and the lists as wide as the smallest window.
const LEAST_BESIDE: f32 = MIN_WINDOW[0] + SIDES;
/// The two bands with the gap between them and the one below.
pub const BANDS: f32 = 2.0 * BAND + 2.0 * GAP;
const BAND: f32 = 12.0;
pub const GAP: f32 = 4.0;
/// The least height of a block.
const BLOCK: f32 = 24.0;
/// How far the second band reaches down on the left.
const DOWN: f32 = 18.0;

/// Where the blocks are, and what they leave of an area, `beside` the gauges or with them above or below. `None` if that
/// would be too narrow.
pub fn place(area: Rect, beside: bool) -> Option<(Rangef, Rect)> {
    let least = if beside { LEAST_BESIDE } else { LEAST };
    (area.width() >= least).then(|| {
        let left = area.left() + BEFORE;
        let rest = area.with_min_x(left + WIDTH + AFTER);
        let rest = rest.with_max_x(area.right() - BEFORE);
        (Rangef::new(left, left + WIDTH), rest)
    })
}

/// Places for blocks above each other. `None` if they do not fit.
pub fn stack(area: Rect, count: usize) -> Option<Vec<Rect>> {
    let pitch = (area.height() + GAP) / count as f32;
    (pitch >= BLOCK + GAP).then(|| {
        let at = |index: usize| area.top() + index as f32 * pitch;
        let block = |index| Rect::from_x_y_ranges(area.x_range(), at(index)..=at(index + 1) - GAP);
        (0..count).map(block).collect()
    })
}

/// What the second band leaves of the blocks beside the chart.
pub fn below_band(area: Rect) -> Rect {
    area.with_min_y(area.top() + DOWN + GAP)
}

/// Draws two blocks beside gauges.
pub fn beside(painter: &Painter, area: Rect, colors: [Color32; 2]) {
    let middle = area.top() + area.height() * 0.45;
    for (from, to, color) in [
        (area.top(), middle, colors[0]),
        (middle, area.bottom(), colors[1]),
    ] {
        painter.rect_filled(
            Rect::from_x_y_ranges(area.x_range(), from..=to - GAP),
            0,
            color,
        );
    }
}

/// Draws the blocks beside the gauges and the two bands below them, which turn into the column of blocks.
pub fn bands(
    painter: &Painter,
    column: Rangef,
    gauges: Rect,
    [one, two, three, four]: [Color32; 4],
    accent: Color32,
    background: Color32,
) {
    let across = Rangef::new(column.max, gauges.right());
    let turn = gauges.bottom() - 30.0;
    let blocks = Rect::from_x_y_ranges(column, gauges.top()..=turn);
    beside(painter, blocks, [two, three]);
    let first = Rangef::new(gauges.bottom(), gauges.bottom() + BAND);
    let second = Rangef::new(first.max + GAP, first.max + GAP + BAND);
    let round = |sw, nw| CornerRadius {
        sw,
        nw,
        ..CornerRadius::ZERO
    };
    let above = Rect::from_x_y_ranges(column, turn..=first.max);
    painter.rect_filled(above, round(30, 0), one);
    let below = Rect::from_x_y_ranges(column, second.min..=second.max + GAP + DOWN);
    painter.rect_filled(below, round(0, 28), accent);
    // The inner side of the turns.
    fillet(painter, pos2(column.max, first.min), -1.0, one, background);
    fillet(
        painter,
        pos2(column.max, second.max),
        1.0,
        accent,
        background,
    );
    let bars = [
        (
            first,
            [
                (0.16, one),
                (0.16, two),
                (0.05, three),
                (0.53, one),
                (0.1, four),
            ],
        ),
        (
            second,
            [
                (0.16, accent),
                (0.08, three),
                (0.5, accent),
                (0.16, two),
                (0.1, one),
            ],
        ),
    ];
    for (band, parts) in bars {
        let mut left = across.min;
        for (index, (part, color)) in parts.into_iter().enumerate() {
            let right = left + across.span() * part;
            // The first part belongs to the turn.
            let from = if index == 0 { left } else { left + GAP };
            painter.rect_filled(Rect::from_x_y_ranges(from..=right, band), 0, color);
            left = right;
        }
    }
}

/// Fills the corner between a column on the left and a band on the right, up or down from `corner`, but for a quarter of
/// a circle.
fn fillet(
    painter: &Painter,
    corner: eframe::egui::Pos2,
    down: f32,
    color: Color32,
    behind: Color32,
) {
    const RADIUS: f32 = 12.0;
    let center = corner + vec2(RADIUS, down * RADIUS);
    painter.rect_filled(Rect::from_two_pos(corner, center), 0, color);
    let edge = (0..=8_u8).map(|step| {
        let angle = FRAC_PI_2 * f32::from(step) / 8.0;
        center - RADIUS * vec2(angle.cos(), down * angle.sin())
    });
    let quarter = std::iter::once(center).chain(edge).collect();
    painter.add(Shape::convex_polygon(quarter, behind, Stroke::NONE));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_fill_their_column_or_give_way() {
        let area = Rect::from_min_size(pos2(8.0, 100.0), vec2(WIDTH, 136.0));
        let blocks = stack(area, 5).unwrap();
        assert_eq!(blocks.len(), 5);
        assert_eq!(blocks[0].min, area.min);
        assert!((blocks[4].bottom() - area.bottom()).abs() < 0.01);
        assert!(
            blocks
                .windows(2)
                .all(|two| two[1].top() - two[0].bottom() > GAP - 0.01)
        );
        assert_eq!(stack(area, 6), None);
        assert_eq!(
            place(
                Rect::from_min_size(area.min, vec2(LEAST - 1.0, 500.0)),
                false
            ),
            None
        );
        // Beside the gauges, what is left is as wide as the smallest window.
        let narrow = Rect::from_min_size(area.min, vec2(LEAST_BESIDE, 500.0));
        let (_, rest) = place(narrow, true).unwrap();
        assert_eq!(rest.width(), MIN_WINDOW[0]);
    }
}
