//! The window that lists the keyboard shortcuts.

use eframe::egui::{
    Align, CentralPanel, Context, Frame, Key, KeyboardShortcut, Label, Layout, Margin, Panel,
    RichText, ScrollArea, Stroke, Ui, ViewportId,
};

use crate::{
    app::{ASK, EXPORT, GUIDE, HARDWARE, HISTORY, LOG, OPEN, PAUSE, PREFERENCES, SEARCH},
    dashboard::{NEXT_LIST, PREVIOUS_LIST},
    dialog, history,
    lang::tr,
    layouts, pictures, theme,
    widgets::{MENU, drawn_button, told_to_close},
};

pub fn id() -> ViewportId {
    ViewportId::from_hash_of("shortcuts")
}

/// Shows the window. `global` is the shortcut that works everywhere. Returns whether the window stays open.
pub fn show(ctx: &Context, global: &str) -> bool {
    let title = tr("Keyboard shortcuts");
    dialog::show(ctx, id(), title, [640.0, 680.0], [420.0, 320.0], |ui| {
        content(ui, global)
    })
}

fn content(ui: &mut Ui, global: &str) -> bool {
    let fill = theme::palette(ui).surface;
    let mut open = !ui.input(|input| input.key_pressed(Key::Escape) || told_to_close(input));
    let frame = Frame::new().fill(fill);
    Panel::bottom("shortcut actions")
        .resizable(false)
        .frame(frame.inner_margin(Margin::symmetric(20, 12)))
        .show(ui, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                open &= !drawn_button(ui, true, tr("Close"), pictures::cancel).clicked();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let hint = tr("Change the global shortcut in Preferences → General.");
                    ui.add(Label::new(RichText::new(hint).weak()).wrap());
                });
            });
        });
    let frame = frame.inner_margin(Margin::symmetric(20, 12));
    CentralPanel::default().frame(frame).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| list(ui, global));
    });
    open
}

fn list(ui: &mut Ui, global: &str) {
    let ctx = ui.ctx().clone();
    let key = |shortcut: KeyboardShortcut| ctx.format_shortcut(&shortcut);
    let groups = [
        (
            tr("Global"),
            vec![(
                tr("Show or hide the window from anywhere"),
                global.to_owned(),
            )],
        ),
        (
            tr("Main window"),
            vec![
                (tr("Open the guide"), key(GUIDE)),
                (tr("Open Preferences"), key(PREFERENCES)),
                (tr("Open the History window"), key(HISTORY)),
                (tr("Export readings as CSV"), key(EXPORT)),
                (tr("Open incident…"), key(OPEN)),
                (tr("Show what the computer is built from"), key(HARDWARE)),
                (tr("Open or close Ask AI"), key(ASK)),
                (tr("Open or close the log"), key(LOG)),
                (
                    tr("Apply one of the saved layouts"),
                    format!(
                        "{} … {}",
                        key(layouts::shortcut(0)),
                        key(layouts::shortcut(layouts::MAX_LAYOUTS - 1))
                    ),
                ),
                (tr("Search the list"), key(SEARCH)),
                (tr("Go to the next activity panel tab"), key(NEXT_LIST)),
                (
                    tr("Go to the previous activity panel tab"),
                    key(PREVIOUS_LIST),
                ),
                (
                    tr("Pause the chart, or return to live readings"),
                    key(PAUSE),
                ),
            ],
        ),
        (
            tr("Lists"),
            vec![
                (tr("Choose another row"), tr("Up, Down").to_owned()),
                (tr("Open Properties"), tr("Enter").to_owned()),
                (
                    tr("End the selected process, after a question"),
                    tr("Del").to_owned(),
                ),
                (tr("Open the menu of the selected row"), key(MENU)),
                (tr("Close or open a branch"), tr("Left, Right").to_owned()),
                (
                    tr("Clear the activity panel search when focused"),
                    tr("Esc").to_owned(),
                ),
            ],
        ),
        (
            tr("When the main chart has focus"),
            vec![
                (
                    tr("Select the previous or next sample"),
                    tr("Left, Right").to_owned(),
                ),
                (
                    tr("Jump to the previous or next marker"),
                    tr("Ctrl+Left, Ctrl+Right").to_owned(),
                ),
                (
                    tr("Jump to the earliest visible sample"),
                    tr("Home").to_owned(),
                ),
                (
                    tr("Return the chart to live readings"),
                    tr("Esc, End").to_owned(),
                ),
            ],
        ),
        (
            tr("History"),
            vec![
                (tr("Open incident…"), key(OPEN)),
                (
                    tr("Save 30 seconds on each side of the moment"),
                    key(history::SAVE),
                ),
                (
                    tr("Jump to the previous or next event on the focused timeline"),
                    tr("Ctrl+Left, Ctrl+Right").to_owned(),
                ),
                (
                    tr("Go to the first or the last reading"),
                    tr("Home, End").to_owned(),
                ),
            ],
        ),
        (
            tr("Preferences"),
            vec![
                (tr("Go to the next section"), key(NEXT_LIST)),
                (tr("Go to the previous section"), key(PREVIOUS_LIST)),
                (tr("Save"), tr("Enter").to_owned()),
            ],
        ),
    ];
    let palette = theme::palette(ui);
    let line = Stroke::new(1.0, palette.border);
    let margin = Margin::symmetric(8, 4);
    for (name, rows) in groups {
        let heading = Frame::new().fill(palette.header).inner_margin(margin);
        let heading = heading.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(name).font(theme::semibold(14.0)));
        });
        let area = heading.response.rect;
        ui.painter().hline(area.x_range(), area.bottom(), line);
        for (action, keys) in rows {
            let row = Frame::new().inner_margin(margin).show(ui, |ui| {
                ui.columns_const(|[left, right]| {
                    // In line with the text inside the border at the right.
                    left.add_space(1.0);
                    left.add(Label::new(action).wrap());
                    right.with_layout(Layout::right_to_left(Align::Min), |ui| {
                        Frame::new()
                            .fill(palette.control)
                            .stroke(line)
                            .corner_radius(palette.corners(4))
                            .inner_margin(Margin::symmetric(7, 1))
                            .show(ui, |ui| {
                                let keys = RichText::new(keys).font(theme::semibold(14.0));
                                ui.label(keys);
                            });
                    });
                });
            });
            let area = row.response.rect;
            ui.painter().hline(area.x_range(), area.bottom(), line);
        }
        ui.add_space(10.0);
    }
}
