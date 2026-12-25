//! Pieces shared by several parts of the window.

use eframe::egui::{
    self, Align2, Color32, ComboBox, CornerRadius, Rect, Response, Role, Sense, Shape, Stroke, Ui,
    Vec2, WidgetInfo, pos2, vec2,
};

use crate::{format, theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Percent,
    /// A percentage that is usually small, so its scale follows it.
    Share,
    Rate,
}

impl Unit {
    pub fn text(self, value: f64) -> String {
        match self {
            Self::Percent | Self::Share => format::percent(Some(value as f32)),
            Self::Rate => format::rate(Some(value)),
        }
    }

    /// A scale from zero as text.
    pub fn scale(self, top: f64) -> String {
        format!("0–{}", format::short(self.text(top)))
    }

    /// The top of the scale for values up to `peak`.
    pub fn axis_top(self, peak: f64) -> f64 {
        match self {
            Self::Percent => 100.0,
            Self::Share => round_up(peak.max(1.0)).min(100.0),
            // Quiet devices still show a scale instead of magnifying noise.
            Self::Rate => round_up(peak.max(100_000.0)),
        }
    }
}

/// The next of 1, 2, 5 or 10 times a power of ten.
pub fn round_up(value: f64) -> f64 {
    let magnitude = 10_f64.powf(value.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|step| step * magnitude)
        .find(|rounded| *rounded >= value)
        .unwrap_or(value)
}

/// A drop-down list. Screen readers read its name.
pub fn select(ui: &mut Ui, name: &str, selected: String, options: impl FnOnce(&mut Ui)) {
    ComboBox::from_id_salt(name)
        .selected_text(selected)
        .width(200.0)
        .show_ui(ui, options)
        .response
        .accessible_name(name);
}

/// A tab, underlined while it is selected.
pub fn tab(ui: &mut Ui, name: &str, selected: bool, size: f32) -> Response {
    let palette = theme::palette(ui);
    let color = if selected { palette.text } else { palette.weak };
    let text = ui
        .painter()
        .layout_no_wrap(name.to_owned(), theme::semibold(size), color);
    let padding = vec2(8.0, 8.0);
    let (rect, response) = ui.allocate_exact_size(text.size() + 2.0 * padding, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, selected, name));
    if response.hovered() && !selected {
        let fill = palette.text.gamma_multiply(0.06);
        ui.painter().rect_filled(rect, 4, fill);
    }
    let corner = Align2::CENTER_CENTER.align_size_within_rect(text.size(), rect);
    ui.painter().galley(corner.min, text, color);
    if selected {
        let line = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 3.0), rect.max);
        ui.painter().rect_filled(line, 1.5, palette.readout.cpu);
    }
    if response.has_focus() {
        let line = Stroke::new(1.0, palette.accent);
        let inside = egui::StrokeKind::Inside;
        ui.painter().rect_stroke(rect, 4, line, inside);
    }
    response
}

/// A button with a chevron that hides or shows the part named by `name`.
pub fn collapse(ui: &mut Ui, name: &str, collapsed: &mut bool) {
    let label = format!("{} {name}", if *collapsed { "Show" } else { "Hide" });
    let response = icon_button(ui, &label, |painter, center, color| {
        let up = if *collapsed { 1.0 } else { -1.0 };
        let points = [-4.0, 0.0, 4.0]
            .map(|x| center + vec2(x, if x == 0.0 { -2.0 } else { 2.0 } * up))
            .to_vec();
        painter.add(Shape::line(points, Stroke::new(1.5, color)));
    });
    if response.clicked() {
        *collapsed = !*collapsed;
    }
}

/// A square button with a drawing. Its label is shown as a hint and read by screen readers.
pub fn icon_button(
    ui: &mut Ui,
    label: &str,
    draw: impl FnOnce(&egui::Painter, egui::Pos2, Color32),
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    let look = ui.style().interact(&response);
    ui.painter().rect(
        rect,
        CornerRadius::same(4),
        look.weak_bg_fill,
        look.bg_stroke,
        egui::StrokeKind::Inside,
    );
    draw(ui.painter(), rect.center(), look.fg_stroke.color);
    response.on_hover_text(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_are_round_and_cover_the_peak() {
        assert_eq!(round_up(1.0), 1.0);
        assert_eq!(round_up(1.1), 2.0);
        assert_eq!(round_up(2.1e6), 5e6);
        assert_eq!(round_up(51_000.0), 100_000.0);
        for peak in [0.0, 1.0, 9_999.0, 123_456.0, 7.5e9] {
            assert!(Unit::Rate.axis_top(peak) >= peak);
        }
        assert_eq!(Unit::Percent.axis_top(3.0), 100.0);
    }
}
