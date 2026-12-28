//! How Preferences lays out its settings, as WinMon does: a name on the left with its control on the right half, a box
//! to tick before its text, and what they mean below.

use eframe::egui::{Align, ComboBox, Layout, RichText, Ui, vec2};

use resourcemon_monitor::format;
use resourcemon_storage::Kept;

use crate::{
    lang::tr,
    resources::{Devices, Resource},
    tf, theme,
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

/// A drop-down list of days, for how long something is kept.
pub fn days(ui: &mut Ui, name: &str, value: &mut u32, choices: &[u32]) {
    let text = |days: u32| match days {
        1 => tr("1 day"),
        3 => tr("3 days"),
        7 => tr("7 days"),
        14 => tr("14 days"),
        _ => tr("35 days"),
    };
    let list = ComboBox::from_id_salt(name)
        .selected_text(text(*value))
        .width(90.0);
    let list = as_block(ui, |ui| {
        list.show_ui(ui, |ui| {
            for days in choices {
                ui.selectable_value(value, *days, text(*days));
            }
        })
    });
    named_list(list.response, name);
}

/// How large saved history is now, and about how large it becomes.
pub fn size(ui: &mut Ui, now: Option<u64>, kept: Kept) {
    let usual = format::bytes(Some(kept.usual_size()));
    let now = format::bytes(now);
    let text = tf!(
        "Saved history uses {now} now. About {usual} is usual with these choices.",
        now,
        usual
    );
    note(ui, &text);
    note(
        ui,
        tr("When you save a shorter time, what is older is deleted."),
    );
}

/// The choices of a long list, with those of each device together below its name.
pub fn by_device<T>(
    ui: &mut Ui,
    devices: &Devices,
    choices: impl Iterator<Item = (Resource, T)>,
    mut show: impl FnMut(&mut Ui, T),
) {
    // Closer rows, so that more of them show without scrolling.
    ui.spacing_mut().item_spacing.y = 1.0;
    ui.spacing_mut().button_padding.y = 3.0;
    ui.spacing_mut().interact_size.y = 26.0;
    let mut choices: Vec<_> = choices.collect();
    choices.sort_by_key(|(resource, _)| Resource::ALL.iter().position(|one| one == resource));
    let mut group = None;
    for (resource, choice) in choices {
        if group.replace(resource) != Some(resource) {
            heading(ui, &devices.name(resource));
        }
        show(ui, choice);
    }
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
