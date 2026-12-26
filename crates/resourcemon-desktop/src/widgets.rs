//! Pieces shared by several parts of the window.

use std::{collections::HashMap, sync::Arc};

use eframe::egui::{
    self, Align, Align2, Button, Color32, ColorImage, ComboBox, CornerRadius, Frame, Label, Layout,
    Rect, Response, RichText, Role, Sense, Shape, Stroke, TextureHandle, Ui, Vec2, WidgetInfo,
    pos2, vec2,
};
use resourcemon_core::Program;

pub use resourcemon_monitor::{Unit, round_up};

use crate::theme;
use crate::{lang::tr, tf};

const MAX_ICONS: usize = 512;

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

/// A small cross.
pub fn clear_button(ui: &mut Ui, label: &str) -> Response {
    icon_button(ui, label, |painter, center, color| {
        for y in [-3.5, 3.5] {
            let ends = [center + vec2(-3.5, y), center + vec2(3.5, -y)];
            painter.line_segment(ends, Stroke::new(1.5, color));
        }
    })
}

/// A magnifier.
pub fn search_button(ui: &mut Ui, label: &str) -> Response {
    icon_button(ui, label, |painter, center, color| {
        let stroke = Stroke::new(1.5, color);
        painter.circle_stroke(center - vec2(1.5, 1.5), 4.5, stroke);
        painter.line_segment([center + vec2(2.0, 2.0), center + vec2(6.0, 6.0)], stroke);
    })
}

/// Stands in for a list whose rows are all hidden by what the user chose.
pub fn nothing_matches(ui: &mut Ui) {
    ui.add_space(16.0);
    ui.vertical_centered(|ui| {
        ui.weak(tr("Nothing in this list matches the search or filter."));
    });
}

/// Whether a dialog covers the main window, which then leaves the keys to it.
pub fn dialog_open(ctx: &egui::Context) -> bool {
    ctx.memory(|memory| memory.top_modal_layer().is_some())
}

/// The harmless answer of a dialog. Enter gives it, unless another control has the focus.
pub fn default_button(ui: &mut Ui, text: &str) -> Response {
    let button = ui.button(text);
    if ui.memory(|memory| memory.focused().is_none()) {
        button.request_focus();
    }
    button
}

/// A button with a chevron that hides or shows a part of the window. The labels are for showing and hiding it.
pub fn collapse(ui: &mut Ui, [show, hide]: [&str; 2], collapsed: &mut bool) {
    let label = if *collapsed { show } else { hide };
    let response = icon_button(ui, label, |painter, center, color| {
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

/// The switch at the end of the bar below a list, or of the strip that stays when the bar is hidden. It has the same
/// identity in both, so the keyboard focus stays on it.
pub fn actions_switch(ui: &mut Ui, hidden: &mut bool) {
    let same = egui::UiBuilder::new().scope_id(egui::Id::unique("actions switch"));
    ui.scope_builder(same, |ui| {
        collapse(ui, [tr("Show actions"), tr("Hide actions")], hidden);
    });
}

/// What stays of the bar below a list when it is hidden: what is selected, and the way back.
pub fn actions_strip(ui: &mut Ui, title: &str, details: &str, hidden: &mut bool) {
    let palette = theme::palette(ui);
    ui.add_space(4.0);
    let strip = Frame::new()
        .fill(palette.card)
        .stroke(Stroke::new(1.0, palette.border))
        .corner_radius(4)
        .inner_margin(egui::Margin::symmetric(12, 0));
    let strip = strip.show(ui, |ui| {
        ui.set_height(28.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            actions_switch(ui, hidden);
            let text = RichText::new(format!("{title}  ·  {details}")).small();
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(Label::new(text).truncate());
            });
        });
    });
    let area = strip.response.rect;
    let edge = Rect::from_min_size(area.min, vec2(3.0, area.height()));
    ui.painter().rect_filled(edge, 1, palette.accent);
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

/// The title of a column that sorts when clicked. `sorted` tells whether it does now, and whether in descending order.
/// `help` says what the numbers mean, or is empty.
pub fn sort_heading(ui: &mut Ui, name: &str, sorted: Option<bool>, help: &str) -> bool {
    let mut text = RichText::new(name);
    if sorted.is_some() {
        text = text.strong();
    }
    let response = ui.add(Button::new(text).frame(false));
    if let Some(descending) = sorted {
        // Painted rather than written, because the bundled fonts have no arrows.
        let (rect, _) = ui.allocate_exact_size(vec2(8.0, 5.0), Sense::hover());
        let (base, tip) = if descending {
            (rect.top(), rect.bottom())
        } else {
            (rect.bottom(), rect.top())
        };
        ui.painter().add(Shape::convex_polygon(
            vec![
                pos2(rect.left(), base),
                pos2(rect.right(), base),
                pos2(rect.center().x, tip),
            ],
            theme::palette(ui).accent,
            Stroke::NONE,
        ));
    }
    let mut hint = match sorted {
        None => tf!("Sort by {name}", name),
        Some(true) => tr("Sorted in descending order").into(),
        Some(false) => tr("Sorted in ascending order").into(),
    };
    if !help.is_empty() {
        hint = format!("{help}\n{hint}");
    }
    response.on_hover_text(hint).clicked()
}

/// The icons of programs, loaded when they are first shown.
#[derive(Default)]
pub struct Icons(HashMap<Arc<str>, TextureHandle>);

impl Icons {
    pub fn show(&mut self, ui: &mut Ui, program: Option<&Program>, size: f32) {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
        let image = program.and_then(|program| Some((program, program.icon.as_ref()?)));
        let Some((program, icon)) = image else {
            // A window without contents.
            let color = ui.visuals().weak_text_color();
            let area = rect.shrink2(vec2(2.0, 3.0));
            let line = Stroke::new(1.0, color);
            ui.painter()
                .rect_stroke(area, 1, line, egui::StrokeKind::Inside);
            let bar = Rect::from_min_size(area.min, vec2(area.width(), 3.0));
            ui.painter().rect_filled(bar, 1, color);
            return;
        };
        if self.0.len() >= MAX_ICONS {
            self.0.clear();
        }
        let texture = self.0.entry(program.path.clone()).or_insert_with(|| {
            let image = ColorImage::from_rgba_unmultiplied([icon.size; 2], &icon.rgba);
            let options = egui::TextureOptions::LINEAR;
            ui.ctx().load_texture("program", image, options)
        });
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter()
            .image(texture.id(), rect, whole, Color32::WHITE);
    }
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
