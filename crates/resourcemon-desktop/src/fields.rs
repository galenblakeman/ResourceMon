//! How Preferences lays out its settings, as WinMon does: a name on the left with its control on the right half, a box
//! to tick before its text, and what they mean below.

use eframe::egui::{Align, ComboBox, Layout, RichText, Ui, vec2};

use crate::{
    theme,
    widgets::{Check, as_block, named_list},
};

/// The title of a group of settings.
pub fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(10.0);
    let color = theme::palette(ui).accent;
    let text = RichText::new(text).font(theme::semibold(14.0));
    ui.label(text.color(color));
}

pub fn note(ui: &mut Ui, text: &str) {
    if !text.is_empty() {
        ui.label(RichText::new(text).small().weak());
    }
}

/// One setting. Its controls are added from right to left.
pub fn choice(ui: &mut Ui, label: &str, about: &str, control: impl FnOnce(&mut Ui)) {
    let half = ui.available_width() / 2.0;
    ui.horizontal(|ui| {
        ui.set_min_height(32.0);
        ui.allocate_ui_with_layout(
            vec2(half - 8.0, 32.0),
            Layout::left_to_right(Align::Center).with_main_wrap(true),
            |ui| {
                ui.set_min_width(half - 8.0);
                ui.weak(label);
            },
        );
        ui.with_layout(Layout::right_to_left(Align::Center), control);
    });
    note(ui, about);
}

/// One setting that is on or off.
pub fn toggle(ui: &mut Ui, label: &str, about: &str, on: &mut bool) {
    ui.add(Check::new(on, label));
    note(ui, about);
}

/// A drop-down list as wide as the room for it. Screen readers read its name.
pub fn select(ui: &mut Ui, name: &str, selected: String, options: impl FnOnce(&mut Ui)) {
    let list = ComboBox::from_id_salt(name)
        .selected_text(selected)
        .width(ui.available_width())
        // Short lists show without scrolling.
        .height(400.0)
        .truncate();
    let list = as_block(ui, |ui| list.show_ui(ui, options));
    named_list(list.response, name);
}
