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

/// A part of a circle of WinMon's paths, between two angles in degrees.
fn arc(center: (f32, f32), radius: f32, from: f32, to: f32) -> Vec<(f32, f32)> {
    let angles = (0..=24_u8).map(|step| from + (to - from) * f32::from(step) / 24.0);
    let angles = angles.map(f32::to_radians);
    angles
        .map(|angle| {
            (
                center.0 + radius * angle.cos(),
                center.1 + radius * angle.sin(),
            )
        })
        .collect()
}

pub fn refresh(painter: &Painter, center: Pos2, color: Color32) {
    let arrow: &[(f32, f32)] = &[(13.0, 1.0), (13.0, 5.0), (9.0, 5.0)];
    let turn = arc((8.2, 8.6), 6.0, -36.0, -346.0);
    lines(painter, center, color, &[&turn, arrow]);
}

/// A small gauge.
pub fn peak(painter: &Painter, center: Pos2, color: Color32) {
    let scale = arc((8.0, 13.0), 6.0, 180.0, 360.0);
    lines(
        painter,
        center,
        color,
        &[&scale, &[(9.25, 10.83), (11.75, 6.5)]],
    );
}

pub fn left(painter: &Painter, center: Pos2, color: Color32) {
    lines(
        painter,
        center,
        color,
        &[&[(10.0, 3.0), (5.0, 8.0), (10.0, 13.0)]],
    );
}

pub fn right(painter: &Painter, center: Pos2, color: Color32) {
    lines(
        painter,
        center,
        color,
        &[&[(6.0, 3.0), (11.0, 8.0), (6.0, 13.0)]],
    );
}

pub fn up(painter: &Painter, center: Pos2, color: Color32) {
    crate::widgets::chevron(painter, center, color, 2.0);
}

pub fn down(painter: &Painter, center: Pos2, color: Color32) {
    crate::widgets::chevron(painter, center, color, 0.0);
}

pub fn folder(painter: &Painter, center: Pos2, color: Color32) {
    let folder: &[(f32, f32)] = &[
        (1.0, 13.0),
        (1.0, 3.0),
        (6.0, 3.0),
        (8.0, 5.0),
        (15.0, 5.0),
        (15.0, 13.0),
        (1.0, 13.0),
    ];
    lines(
        painter,
        center,
        color,
        &[folder, &[(1.0, 7.0), (15.0, 7.0)]],
    );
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

pub fn pin(painter: &Painter, center: Pos2, color: Color32) {
    let line = Stroke::new(1.0, color);
    let head = Rect::from_center_size(center - vec2(0.0, 3.0), vec2(5.0, 6.0));
    painter.rect_stroke(head, 1, line, StrokeKind::Middle);
    painter.hline(center.x - 5.0..=center.x + 5.0, center.y + 0.5, line);
    painter.vline(center.x, center.y + 0.5..=center.y + 6.0, line);
}

/// A clock whose hands were turned back.
pub fn history(painter: &Painter, center: Pos2, color: Color32) {
    let turn = arc((7.67, 7.96), 6.0, -160.9, 149.5);
    let arrow: &[(f32, f32)] = &[(2.0, 2.0), (2.0, 6.0), (6.0, 6.0)];
    let hands: &[(f32, f32)] = &[(8.0, 4.0), (8.0, 8.0), (11.0, 10.0)];
    lines(painter, center, color, &[&turn, arrow, hands]);
}

pub fn new_chat(painter: &Painter, center: Pos2, color: Color32) {
    let bubble: &[(f32, f32)] = &[
        (2.0, 2.0),
        (14.0, 2.0),
        (14.0, 11.0),
        (7.0, 11.0),
        (3.0, 14.0),
        (3.0, 11.0),
        (2.0, 11.0),
        (2.0, 2.0),
    ];
    let plus: [&[(f32, f32)]; 2] = [&[(5.5, 6.5), (10.5, 6.5)], &[(8.0, 4.0), (8.0, 9.0)]];
    lines(painter, center, color, &[bubble, plus[0], plus[1]]);
}

pub fn person(painter: &Painter, center: Pos2, color: Color32) {
    let head = arc((8.0, 4.25), 2.75, 0.0, 360.0);
    let mut body = vec![(3.0, 14.5)];
    // Shoulders are wider than high.
    let shoulders = arc((0.0, 0.0), 1.0, 180.0, 360.0);
    body.extend(
        shoulders
            .iter()
            .map(|(x, y)| (8.0 + 5.0 * x, 12.5 + 4.0 * y)),
    );
    body.extend([(13.0, 14.5), (3.0, 14.5)]);
    lines(painter, center, color, &[&head, &body]);
}

pub fn robot(painter: &Painter, center: Pos2, color: Color32) {
    let scale = 14.0 / 16.0;
    let head = Rect::from_center_size(center + vec2(0.0, 1.5) * scale, vec2(11.0, 9.0) * scale);
    let line = Stroke::new(1.3, color);
    painter.rect_stroke(head, 2.2, line, StrokeKind::Middle);
    lines(
        painter,
        center,
        color,
        &[
            &[(8.0, 5.0), (8.0, 2.0)],
            &[(1.0, 8.0), (1.0, 11.0)],
            &[(15.0, 8.0), (15.0, 11.0)],
        ],
    );
    for side in [-2.0, 2.0] {
        painter.circle_filled(center + vec2(side, 1.5) * scale, 1.0, color);
    }
}

/// Two sheets.
pub fn copy(painter: &Painter, center: Pos2, color: Color32) {
    let front: &[(f32, f32)] = &[
        (5.0, 5.0),
        (14.0, 5.0),
        (14.0, 14.0),
        (5.0, 14.0),
        (5.0, 5.0),
    ];
    let back: &[(f32, f32)] = &[(2.0, 11.0), (2.0, 2.0), (11.0, 2.0)];
    lines(painter, center, color, &[front, back]);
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

pub fn diamond(center: Pos2, radius: f32, fill: Color32, stroke: Stroke) -> Shape {
    let corners = [
        vec2(0.0, -radius),
        vec2(radius, 0.0),
        vec2(0.0, radius),
        vec2(-radius, 0.0),
    ];
    Shape::convex_polygon(corners.map(|offset| center + offset).to_vec(), fill, stroke)
}

pub fn hexagon(center: Pos2, half: Vec2) -> Vec<Pos2> {
    [
        (-1.0, 0.0),
        (-0.52, -1.0),
        (0.52, -1.0),
        (1.0, 0.0),
        (0.52, 1.0),
        (-0.52, 1.0),
    ]
    .map(|(x, y)| center + vec2(x * half.x, y * half.y))
    .to_vec()
}

#[cfg(windows)]
const SPEAKER: [(f32, f32); 7] = [
    (2.0, 6.0),
    (4.5, 6.0),
    (8.0, 3.0),
    (8.0, 13.0),
    (4.5, 10.0),
    (2.0, 10.0),
    (2.0, 6.0),
];

#[cfg(windows)]
pub fn speaker(painter: &Painter, center: Pos2, color: Color32) {
    let near = arc((8.0, 8.0), 3.0, -45.0, 45.0);
    let far = arc((8.0, 8.0), 6.0, -45.0, 45.0);
    lines(painter, center, color, &[&SPEAKER, &near, &far]);
}

#[cfg(windows)]
pub fn silence(painter: &Painter, center: Pos2, color: Color32) {
    let cross: [&[_]; 2] = [&[(10.5, 6.0), (14.5, 10.0)], &[(14.5, 6.0), (10.5, 10.0)]];
    lines(painter, center, color, &[&SPEAKER, cross[0], cross[1]]);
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

/// An "i" in a circle.
pub fn info(painter: &Painter, center: Pos2, color: Color32) {
    let circle = arc((8.0, 8.0), 7.0, 0.0, 360.0);
    let letter: [&[(f32, f32)]; 2] = [&[(8.0, 7.0), (8.0, 12.0)], &[(8.0, 4.0), (8.0, 5.0)]];
    lines(painter, center, color, &[&circle, letter[0], letter[1]]);
}

/// Three dots, for a menu with more.
pub fn more(painter: &Painter, center: Pos2, color: Color32) {
    for side in [-4.5, 0.0, 4.5] {
        painter.circle_filled(center + vec2(side, 0.0), 1.4, color);
    }
}

/// Six dots, for what can be dragged.
pub fn grip(painter: &Painter, center: Pos2, color: Color32) {
    for (x, y) in [-2.5, 2.5]
        .into_iter()
        .flat_map(|x| [-5.0, 0.0, 5.0].map(|y| (x, y)))
    {
        painter.circle_filled(center + vec2(x, y), 1.4, color);
    }
}

/// Three lines, for all menus in one.
pub fn menu(painter: &Painter, center: Pos2, color: Color32) {
    for y in [4.0, 8.0, 12.0] {
        lines(painter, center, color, &[&[(2.0, y), (14.0, y)]]);
    }
}

/// Lines of different lengths.
pub fn log(painter: &Painter, center: Pos2, color: Color32) {
    for (y, end) in [(3.0, 14.0), (6.3, 9.0), (9.7, 12.0), (13.0, 7.0)] {
        lines(painter, center, color, &[&[(2.0, y), (end, y)]]);
    }
}

/// A window with the log at its right, down to `end` of 16.
fn window_with_log(painter: &Painter, center: Pos2, color: Color32, end: f32) {
    let window: &[(f32, f32)] = &[
        (1.0, 2.0),
        (15.0, 2.0),
        (15.0, 14.0),
        (1.0, 14.0),
        (1.0, 2.0),
    ];
    lines(painter, center, color, &[window]);
    let scale = 14.0 / 16.0;
    let log = Rect::from_min_max(
        center + vec2(1.0, -6.0) * scale,
        center + vec2(7.0, end - 8.0) * scale,
    );
    painter.rect_filled(log, 0, color);
}

pub fn log_beside_gauges(painter: &Painter, center: Pos2, color: Color32) {
    window_with_log(painter, center, color, 5.5);
}

pub fn log_beside_chart(painter: &Painter, center: Pos2, color: Color32) {
    window_with_log(painter, center, color, 9.5);
}

pub fn log_beside_all(painter: &Painter, center: Pos2, color: Color32) {
    window_with_log(painter, center, color, 14.0);
}

/// The signs of two events before their texts.
pub fn events(painter: &Painter, center: Pos2, color: Color32) {
    for y in [5.0, 11.0] {
        let sign = &[(2.0, y + 1.5), (4.0, y - 1.5), (6.0, y + 1.5)];
        lines(painter, center, color, &[sign, &[(8.5, y), (14.0, y)]]);
    }
}

/// Three sliders.
pub fn general(painter: &Painter, center: Pos2, color: Color32) {
    for (y, knob) in [(4.0, 10.0), (8.0, 5.0), (12.0, 11.0)] {
        lines(painter, center, color, &[&[(2.0, y), (14.0, y)]]);
        let at = center + vec2(knob - 8.0, y - 8.0) * 0.875;
        painter.circle_filled(at, 2.0, color);
    }
}

/// The palette of a painter.
pub fn palette(painter: &Painter, center: Pos2, color: Color32) {
    let mut edge = arc((8.0, 8.0), 6.5, 60.0, 360.0);
    // Where the thumb goes.
    edge.extend([(13.3, 10.0), (10.2, 10.0), (9.6, 11.4), (11.25, 13.63)]);
    lines(painter, center, color, &[&edge]);
    for (x, y) in [(4.8, 9.0), (6.3, 5.2), (10.3, 5.2)] {
        let at = center + vec2(x - 8.0, y - 8.0) * 0.875;
        painter.circle_filled(at, 1.2, color);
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

/// A memory module.
pub fn module(painter: &Painter, center: Pos2, color: Color32) {
    lines(
        painter,
        center,
        color,
        &[
            &[
                (1.0, 4.0),
                (15.0, 4.0),
                (15.0, 11.0),
                (1.0, 11.0),
                (1.0, 4.0),
            ],
            &[(4.0, 7.0), (4.0, 9.0)],
            &[(4.0, 11.0), (4.0, 14.0)],
            &[(8.0, 7.0), (8.0, 9.0)],
            &[(8.0, 11.0), (8.0, 14.0)],
            &[(12.0, 7.0), (12.0, 9.0)],
            &[(12.0, 11.0), (12.0, 14.0)],
        ],
    );
}

/// A drive.
pub fn drive(painter: &Painter, center: Pos2, color: Color32) {
    lines(
        painter,
        center,
        color,
        &[
            &[
                (1.0, 3.0),
                (15.0, 3.0),
                (15.0, 13.0),
                (1.0, 13.0),
                (1.0, 3.0),
            ],
            &[(1.0, 9.0), (15.0, 9.0)],
            &[(11.0, 11.0), (13.0, 11.0)],
        ],
    );
}

/// Bars that rise, for the network.
pub fn bars(painter: &Painter, center: Pos2, color: Color32) {
    lines(
        painter,
        center,
        color,
        &[
            &[(2.0, 12.0), (2.0, 14.0)],
            &[(6.0, 9.0), (6.0, 14.0)],
            &[(10.0, 6.0), (10.0, 14.0)],
            &[(14.0, 3.0), (14.0, 14.0)],
        ],
    );
}

/// A pulse: work that goes on behind, or that a test makes.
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
