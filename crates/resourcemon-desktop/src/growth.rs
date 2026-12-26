//! The window that lists processes whose memory keeps growing.

use eframe::egui::{
    Align, CentralPanel, Context, Frame, Key, Layout, Panel, RichText, ScrollArea, Ui,
    ViewportBuilder, ViewportId,
};
use resourcemon_core::{GROWTH_BYTES, GROWTH_HOURS, Growth, ProcessSample};
use resourcemon_monitor::format;

use crate::{lang::tr, tf};
use crate::{
    pictures, theme,
    widgets::{drawn_button, told_to_close},
};

pub fn id() -> ViewportId {
    ViewportId::from_hash_of("growth")
}

/// What the window says. `growing` is `None` when nothing is recorded.
pub fn text(growing: Option<&[(&ProcessSample, Growth)]>) -> String {
    let bytes = |bytes| format::bytes(Some(bytes));
    let Some(growing) = growing else {
        return tr("This needs “Keep 35 days of usage by program” in Preferences.").into();
    };
    if growing.is_empty() {
        return tf!(
            "No running process kept growing. ResourceMon must see a process for {hours} hours to tell, and tells only \
             of a rise of {bytes} or more that is a quarter of its memory.",
            hours = GROWTH_HOURS + 2,
            bytes = bytes(GROWTH_BYTES)
        );
    }
    let mut text = tr(
        "Running processes whose private memory kept rising over the recorded hours, largest first. A cache that is \
         still filling looks the same as a leak. Restarting the app frees the memory.",
    )
    .to_owned();
    for (process, growth) in growing {
        text += "\n\n";
        text += &tf!(
            "{name} (PID {pid}): {from} → {to}, +{growth} in {hours} h",
            name = process.title(),
            pid = process.key.pid,
            from = bytes(growth.from),
            to = bytes(growth.to),
            growth = bytes(growth.bytes()),
            hours = growth.hours
        );
    }
    text
}

/// Shows the window. Returns whether it stays open.
pub fn show(ctx: &Context, text: &str) -> bool {
    let builder = ViewportBuilder::default()
        .with_app_id("ResourceMon")
        .with_title(tr("Memory growth"))
        .with_inner_size([620.0, 580.0])
        .with_min_inner_size([380.0, 300.0]);
    ctx.show_viewport_immediate(id(), builder, |ui, _| content(ui, text))
}

fn content(ui: &mut Ui, text: &str) -> bool {
    let palette = theme::palette(ui);
    let mut open = !ui.input(|input| input.key_pressed(Key::Escape) || told_to_close(input));
    // Enter on a button presses that one.
    let free = ui.memory(|memory| memory.focused().is_none());
    open &= !(free && ui.input(|input| input.key_pressed(Key::Enter)));
    let frame = Frame::new().fill(palette.card).inner_margin(24);
    Panel::bottom("growth actions")
        .resizable(false)
        .show_separator_line(false)
        .frame(frame)
        .show(ui, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                open &= !drawn_button(ui, true, tr("Close"), pictures::cancel).clicked();
                if drawn_button(ui, true, tr("Copy details"), pictures::copy).clicked() {
                    ui.ctx().copy_text(text.into());
                }
            });
        });
    let mut inside = frame;
    inside.inner_margin.bottom = 0;
    CentralPanel::default().frame(inside).show(ui, |ui| {
        let heading = RichText::new(tr("Memory growth")).font(theme::semibold(18.0));
        ui.label(heading.color(palette.accent));
        ui.add_space(12.0);
        ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| ui.label(text));
    });
    open
}
