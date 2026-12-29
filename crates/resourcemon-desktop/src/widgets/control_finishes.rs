//! The finishes of dashboard buttons and their selection marks.

use eframe::egui::{
    Color32, CornerRadius, Painter, Pos2, Rect, Response, Shape, Stroke, StrokeKind, Vec2, pos2,
    vec2,
};

use crate::{
    settings::Theme,
    theme::{self, Palette},
};

pub(super) fn label_insets(finish: Theme) -> [f32; 2] {
    match finish {
        Theme::Airlock | Theme::Dark | Theme::PolarVector => [0.0, 12.0],
        Theme::Phosphor => [12.0, 0.0],
        Theme::EventHorizon => [8.0, 8.0],
        _ => [0.0, 0.0],
    }
}

fn color(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn selected_face(finish: Theme, palette: &Palette) -> Color32 {
    match finish {
        Theme::Copper => color(52, 33, 25),
        Theme::Dark => palette.segment,
        Theme::Evergreen => color(237, 190, 109),
        Theme::Lcars => color(25, 17, 32),
        Theme::PhosphorAmber => color(45, 25, 7),
        Theme::Photon => color(12, 42, 49),
        Theme::Porcelain => color(100, 63, 110),
        Theme::Wildberry => color(125, 42, 89),
        _ => palette.selected,
    }
}

pub(super) fn selected_ink(finish: Theme, palette: &Palette) -> Color32 {
    if finish == Theme::PhosphorAmber {
        palette.accent
    } else {
        theme::on(selected_face(finish, palette))
    }
}

fn resting_face(finish: Theme, palette: &Palette) -> Color32 {
    match finish {
        Theme::Lcars => palette
            .design
            .blocks
            .map_or(palette.control, |[face, ..]| face),
        Theme::Copper => color(198, 143, 110),
        _ => palette.control,
    }
}

pub(super) fn resting_ink(finish: Theme, palette: &Palette) -> Color32 {
    if matches!(finish, Theme::Lcars | Theme::Copper) {
        theme::on(resting_face(finish, palette))
    } else {
        palette.text
    }
}

fn corners(finish: Theme, palette: &Palette) -> CornerRadius {
    match finish {
        Theme::Airlock => theme::cut(5),
        Theme::Crystal | Theme::Prism => theme::cut(4),
        Theme::Dark | Theme::Gunmetal | Theme::Slate => CornerRadius::same(3),
        _ => palette.corners(4),
    }
}

pub(super) fn choice(
    painter: &Painter,
    rect: Rect,
    palette: &Palette,
    finish: Theme,
    response: &Response,
    selected: bool,
) {
    let rest = resting_face(finish, palette);
    let fill = if selected {
        selected_face(finish, palette)
    } else if response.hovered() || response.is_pointer_button_down_on() {
        if matches!(finish, Theme::Lcars | Theme::Copper) {
            rest.lerp_to_gamma(Color32::WHITE, 0.15)
        } else {
            palette.hover
        }
    } else {
        rest
    };
    let ink = if selected {
        selected_ink(finish, palette)
    } else {
        resting_ink(finish, palette)
    };
    let radius = corners(finish, palette);
    let edge = if selected {
        match finish {
            Theme::Copper | Theme::Lcars => palette.accent,
            Theme::Porcelain => color(228, 216, 201),
            Theme::Wildberry => color(70, 28, 57),
            _ => palette.edge,
        }
    } else if finish == Theme::Copper {
        color(120, 77, 57)
    } else {
        palette.edge
    };
    painter.rect(
        rect,
        radius,
        fill,
        Stroke::new(1.0, edge),
        StrokeKind::Inside,
    );
    if selected {
        selection_mark(painter, rect, finish, palette);
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect.shrink(0.75),
            radius,
            Stroke::new(1.4, ink),
            StrokeKind::Inside,
        );
    }
}

fn selection_mark(painter: &Painter, rect: Rect, finish: Theme, palette: &Palette) {
    let accent = palette.accent;
    let y = rect.bottom() - 3.5;
    let middle = rect.center().x;
    let ends = rect.left() + 7.0..=rect.right() - 7.0;
    let line = |points: [Pos2; 2], width, color| {
        painter.line_segment(points, Stroke::new(width, color));
    };
    match finish {
        Theme::Airlock | Theme::Dark => {
            let mark = if finish == Theme::Dark {
                color(32, 115, 64)
            } else {
                Color32::WHITE
            };
            let end = rect.right_center() - vec2(7.0, 0.0);
            line([end - vec2(0.0, 3.8), end + vec2(0.0, 3.8)], 2.5, mark);
        }
        Theme::Copper | Theme::Gunmetal => {
            let shine = if finish == Theme::Copper {
                color(247, 192, 141)
            } else {
                color(188, 218, 233)
            };
            painter.hline(ends, rect.top() + 2.5, Stroke::new(1.6, shine));
        }
        Theme::Crystal => {
            painter.add(Shape::convex_polygon(
                vec![
                    pos2(rect.left() + 6.0, rect.top() + 2.0),
                    pos2(middle, rect.top() + 2.0),
                    pos2(rect.left() + 8.0, rect.top() + 5.0),
                ],
                color(227, 248, 255),
                Stroke::NONE,
            ));
        }
        Theme::EventHorizon => {
            for side in [-1.0, 1.0] {
                let x = middle + side * (rect.width() * 0.5 - 4.0);
                for (offset, height, ink) in [(0.0, 3.0, color(179, 164, 235)), (3.0, 5.0, accent)]
                {
                    let at = pos2(x - offset * side, rect.center().y);
                    line(
                        [at - vec2(side, height), at + vec2(side, height)],
                        1.25,
                        ink,
                    );
                }
            }
        }
        Theme::Evergreen => {
            painter.hline(ends, y, Stroke::new(1.2, color(119, 83, 35)));
        }
        Theme::Lcars => {
            painter.hline(ends, y, Stroke::new(2.0, accent));
        }
        Theme::Light => {
            painter.hline(
                rect.left() + 5.0..=rect.right() - 5.0,
                y,
                Stroke::new(2.2, color(169, 222, 255)),
            );
        }
        Theme::Midnight => {
            let cyan = color(101, 226, 253);
            let top = rect.left_top() + vec2(3.0, 3.0);
            let bottom = rect.right_bottom() - vec2(3.0, 3.0);
            for (at, direction) in [(top, 1.0), (bottom, -1.0)] {
                let points = vec![
                    at + vec2(0.0, 4.0 * direction),
                    at,
                    at + vec2(8.0 * direction, 0.0),
                ];
                painter.add(Shape::line(points, Stroke::new(1.4, cyan)));
            }
        }
        Theme::Phosphor => {
            let cursor =
                Rect::from_center_size(rect.left_center() + vec2(7.0, 0.0), Vec2::splat(4.5));
            painter.rect_filled(cursor, 0, color(4, 33, 15));
        }
        Theme::PhosphorAmber => {
            for offset in [0.0, 2.0] {
                painter.hline(
                    middle - 6.0..=middle + 6.0,
                    y - offset,
                    Stroke::new(0.85, accent),
                );
            }
        }
        Theme::Photon => {
            let left = rect.left() + 4.0;
            let points = vec![
                pos2(left, y - 4.0),
                pos2(left + 5.0, y - 4.0),
                pos2(left + 5.0, y),
                pos2(rect.right() - 4.0, y),
            ];
            painter.add(Shape::line(points, Stroke::new(1.4, accent)));
        }
        Theme::PolarVector | Theme::Slate => {
            for key in 0..3_u8 {
                let (at, ink) = if finish == Theme::PolarVector {
                    (
                        pos2(
                            rect.right() - 6.0,
                            rect.center().y + 4.5 * (f32::from(key) - 1.0),
                        ),
                        color(196, 229, 255),
                    )
                } else {
                    (
                        pos2(middle + 6.0 * (f32::from(key) - 1.0), y),
                        color(226, 211, 255),
                    )
                };
                painter.rect_filled(Rect::from_center_size(at, vec2(4.0, 2.5)), 0.5, ink);
            }
        }
        Theme::Porcelain => {
            painter.rect_stroke(
                rect.shrink(2.0),
                corners(finish, palette),
                Stroke::new(0.85, color(228, 216, 201)),
                StrokeKind::Inside,
            );
        }
        Theme::Prism => {
            let right = rect.right() - 4.0;
            let top = rect.top() + 2.0;
            for (x, ink) in [
                (right - 10.0, color(172, 181, 255)),
                (right - 5.0, color(255, 224, 140)),
            ] {
                line([pos2(x - 4.0, top), pos2(x + 1.0, top + 4.0)], 1.65, ink);
            }
        }
        Theme::Sapphire => {
            let end = *ends.end();
            painter.hline(ends, y, Stroke::new(1.75, color(104, 222, 255)));
            line(
                [pos2(end, y - 2.3), pos2(end, y + 1.0)],
                1.0,
                Color32::WHITE,
            );
        }
        Theme::Singularity => {
            let radius = rect.width() * 0.5 - 4.0;
            for phase in [0.0, std::f32::consts::PI] {
                let points = (0..=8_u8)
                    .map(|step| {
                        let angle = phase + (f32::from(step) - 4.0) * 0.14;
                        let (sin, cos) = angle.sin_cos();
                        rect.center() + vec2(radius * cos, 6.0 * sin - 5.0 * cos)
                    })
                    .collect();
                painter.add(Shape::line(points, Stroke::new(1.4, accent)));
            }
        }
        Theme::Wildberry => {
            let count = ((rect.width() - 19.0) / 4.5) as usize;
            for tick in 0..=count {
                let x = middle + 4.5 * (tick as f32 - count as f32 * 0.5);
                for edge in [rect.top() + 3.5, y] {
                    painter.circle_filled(pos2(x, edge), 0.75, color(255, 183, 218));
                }
            }
        }
        _ => {}
    }
}

pub(super) fn action(
    painter: &Painter,
    palette: &Palette,
    finish: Theme,
    response: &Response,
    fill: Color32,
    line: Stroke,
    icon_only: bool,
) {
    let rect = response.rect;
    if finish == Theme::Airlock && icon_only {
        let center = rect.center();
        let edge = if response.has_focus() {
            palette.text
        } else {
            palette.edge
        };
        painter.circle(center, 12.0, fill, Stroke::new(1.2, edge));
        for turn in [30.0_f32, 150.0, 270.0] {
            let (sin, cos) = turn.to_radians().sin_cos();
            let offset = vec2(cos, sin);
            painter.line_segment(
                [center + 9.1 * offset, center + 12.0 * offset],
                Stroke::new(1.45, palette.accent),
            );
        }
        return;
    }
    let edge = if response.has_focus() && finish != Theme::Lcars {
        Stroke::new(1.5, theme::on(fill))
    } else {
        line
    };
    painter.rect(
        rect,
        corners(finish, palette),
        fill,
        edge,
        StrokeKind::Inside,
    );
    if matches!(
        finish,
        Theme::Crystal | Theme::Copper | Theme::Gunmetal | Theme::Prism
    ) {
        let color = if finish == Theme::Gunmetal {
            palette.edge
        } else {
            palette.accent
        };
        painter.hline(
            rect.left() + 6.0..=rect.right() - 6.0,
            rect.top() + 2.5,
            Stroke::new(0.9, color),
        );
        if finish == Theme::Gunmetal {
            for x in [rect.left() + 4.0, rect.right() - 4.0] {
                painter.vline(
                    x,
                    rect.bottom() - 8.0..=rect.bottom() - 4.0,
                    Stroke::new(1.0, color),
                );
            }
        }
    }
}
