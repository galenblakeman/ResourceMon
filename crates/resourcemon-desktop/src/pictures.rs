//! Small drawings for buttons and lists, after those of WinMon. The bundled fonts have no such signs.

use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, vec2};

/// Lines through points of a square of 16 by 16, as WinMon's paths have them.
fn lines(painter: &Painter, center: Pos2, color: Color32, paths: &[&[(f32, f32)]]) {
    // Its paths are drawn at 14 points.
    let scale = 14.0 / 16.0;
    for path in paths {
        let points = path
            .iter()
            .map(|(x, y)| center + vec2(x - 8.0, y - 8.0) * scale)
            .collect();
        painter.add(Shape::line(points, Stroke::new(1.3, color)));
    }
}

pub fn clock(painter: &Painter, center: Pos2, color: Color32) {
    painter.circle_stroke(center, 6.0, Stroke::new(1.3, color));
    lines(
        painter,
        center,
        color,
        &[&[(8.0, 4.0), (8.0, 8.5), (11.0, 10.0)]],
    );
}

pub fn chat(painter: &Painter, center: Pos2, color: Color32) {
    let bubble: &[(f32, f32)] = &[
        (2.0, 2.0),
        (14.0, 2.0),
        (14.0, 11.0),
        (7.0, 11.0),
        (4.0, 14.0),
        (4.0, 11.0),
        (2.0, 11.0),
        (2.0, 2.0),
    ];
    let text: &[(f32, f32)] = &[(5.0, 5.0), (11.0, 5.0)];
    lines(
        painter,
        center,
        color,
        &[bubble, text, &[(5.0, 8.0), (9.0, 8.0)]],
    );
}

pub fn send(painter: &Painter, center: Pos2, color: Color32) {
    let plane: &[(f32, f32)] = &[(2.0, 2.0), (15.0, 8.0), (2.0, 14.0), (4.0, 8.0), (2.0, 2.0)];
    lines(painter, center, color, &[plane, &[(4.0, 8.0), (10.0, 8.0)]]);
}

pub fn stop(painter: &Painter, center: Pos2, color: Color32) {
    painter.rect_filled(Rect::from_center_size(center, Vec2::splat(9.0)), 1, color);
}

pub fn pause(painter: &Painter, center: Pos2, color: Color32) {
    for side in [-2.5, 2.5] {
        let bar = Rect::from_center_size(center + vec2(side, 0.0), vec2(1.6, 10.0));
        painter.rect_filled(bar, 0, color);
    }
}

pub fn play(painter: &Painter, center: Pos2, color: Color32) {
    let corners = [(-3.0, -5.0), (5.0, 0.0), (-3.0, 5.0)];
    let corners = corners.map(|(x, y)| center + vec2(x, y)).to_vec();
    painter.add(Shape::convex_polygon(corners, color, Stroke::NONE));
}

pub fn bulb(painter: &Painter, center: Pos2, color: Color32) {
    painter.circle_stroke(center - vec2(0.0, 1.5), 4.3, Stroke::new(1.3, color));
    let foot: &[(f32, f32)] = &[(6.0, 13.0), (10.0, 13.0)];
    lines(painter, center, color, &[foot, &[(7.0, 15.0), (9.0, 15.0)]]);
}

pub fn shield(painter: &Painter, center: Pos2, color: Color32) {
    let shield: &[(f32, f32)] = &[
        (8.0, 1.0),
        (14.0, 3.5),
        (13.0, 10.0),
        (8.0, 15.0),
        (3.0, 10.0),
        (2.0, 3.5),
        (8.0, 1.0),
    ];
    lines(painter, center, color, &[shield]);
}

/// A funnel, for what the rules catch.
pub fn capture(painter: &Painter, center: Pos2, color: Color32) {
    lines(
        painter,
        center,
        color,
        &[&[(2.0, 3.0), (14.0, 3.0), (8.0, 13.0), (2.0, 3.0)]],
    );
}

pub fn cancel(painter: &Painter, center: Pos2, color: Color32) {
    lines(
        painter,
        center,
        color,
        &[&[(4.0, 4.0), (12.0, 12.0)], &[(12.0, 4.0), (4.0, 12.0)]],
    );
}

/// A disk of old.
pub fn save(painter: &Painter, center: Pos2, color: Color32) {
    let body: &[(f32, f32)] = &[
        (2.0, 2.0),
        (11.0, 2.0),
        (14.0, 5.0),
        (14.0, 14.0),
        (2.0, 14.0),
        (2.0, 2.0),
    ];
    let label: &[(f32, f32)] = &[(5.0, 14.0), (5.0, 9.0), (11.0, 9.0), (11.0, 14.0)];
    lines(
        painter,
        center,
        color,
        &[body, label, &[(5.0, 2.0), (5.0, 5.0), (9.0, 5.0)]],
    );
}

/// Three sliders.
pub fn general(painter: &Painter, center: Pos2, color: Color32) {
    for (y, knob) in [(4.0, 10.0), (8.0, 5.0), (12.0, 11.0)] {
        lines(painter, center, color, &[&[(2.0, y), (14.0, y)]]);
        let at = center + vec2(knob - 8.0, y - 8.0) * 0.875;
        painter.circle_filled(at, 2.0, color);
    }
}

/// A chart on a screen.
pub fn appearance(painter: &Painter, center: Pos2, color: Color32) {
    let screen: &[(f32, f32)] = &[
        (2.0, 2.0),
        (14.0, 2.0),
        (14.0, 12.0),
        (2.0, 12.0),
        (2.0, 2.0),
    ];
    lines(
        painter,
        center,
        color,
        &[
            screen,
            &[(8.0, 12.0), (8.0, 15.0)],
            &[(5.0, 15.0), (11.0, 15.0)],
            &[(4.0, 8.0), (7.0, 5.0), (9.0, 8.0), (12.0, 5.0)],
        ],
    );
}

pub fn devices(painter: &Painter, center: Pos2, color: Color32) {
    let screen: &[(f32, f32)] = &[
        (1.0, 2.0),
        (15.0, 2.0),
        (15.0, 11.0),
        (1.0, 11.0),
        (1.0, 2.0),
    ];
    lines(
        painter,
        center,
        color,
        &[
            screen,
            &[(6.0, 11.0), (6.0, 14.0)],
            &[(10.0, 11.0), (10.0, 14.0)],
            &[(4.0, 14.0), (12.0, 14.0)],
        ],
    );
}

/// Work that goes on behind.
#[cfg(windows)]
pub fn service(painter: &Painter, center: Pos2, color: Color32) {
    lines(
        painter,
        center,
        color,
        &[&[
            (1.0, 9.0),
            (4.0, 9.0),
            (6.0, 3.0),
            (9.0, 13.0),
            (11.0, 7.0),
            (15.0, 7.0),
        ]],
    );
}

pub fn update(painter: &Painter, center: Pos2, color: Color32) {
    lines(
        painter,
        center,
        color,
        &[
            &[(8.0, 2.0), (8.0, 10.0)],
            &[(4.5, 7.0), (8.0, 10.5), (11.5, 7.0)],
        ],
    );
    let tray = Rect::from_center_size(center + vec2(0.0, 5.5), vec2(12.0, 2.0));
    painter.rect_stroke(tray, 0, Stroke::new(1.0, color), StrokeKind::Middle);
}
