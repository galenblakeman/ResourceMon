//! The process table.

use eframe::egui::{
    self, Align, Button, Key, Label, Layout, RichText, Sense, Shape, Stroke, TextEdit, Ui, Vec2,
    pos2,
};
use egui_extras::{Column, TableBuilder};
use resourcemon_core::{ProcessKey, ProcessQuery, ProcessSample, SortKey, arrange};

use crate::{format, theme, widgets};

const ROW: f32 = 28.0;

#[derive(Default)]
pub struct ProcessPage {
    query: ProcessQuery,
    /// Indexes into the process list in display order. `None` after the list or query changes, so that they are
    /// worked out only when shown.
    rows: Option<Vec<usize>>,
    selected: Option<ProcessSample>,
}

impl ProcessPage {
    pub fn invalidate(&mut self) {
        self.rows = None;
    }

    #[cfg(test)]
    pub fn selected_key(&self) -> Option<ProcessKey> {
        self.selected.as_ref().map(|process| process.key)
    }

    #[cfg(test)]
    pub fn search(&mut self, filter: &str) {
        self.query.filter = filter.into();
        self.invalidate();
    }

    pub fn show(&mut self, ui: &mut Ui, processes: Option<&[ProcessSample]>) {
        let Some(processes) = processes else {
            ui.label("The process list is not available right now.");
            return;
        };
        ui.horizontal(|ui| {
            let search = TextEdit::singleline(&mut self.query.filter)
                .hint_text("Search by name or process ID")
                .desired_width(280.0)
                .margin(egui::Margin::symmetric(10, 7));
            if ui.add(search).changed() {
                self.rows = None;
            }
        });
        let query = &self.query;
        let rows = self.rows.get_or_insert_with(|| arrange(processes, query));
        let count = if rows.len() == processes.len() {
            format!("{} processes", processes.len())
        } else {
            format!("{} of {} processes", rows.len(), processes.len())
        };
        ui.label(RichText::new(count).small().weak());

        let moved = keyboard(ui, rows, processes, &mut self.selected);
        // Follow the selected process with its newest readings while it runs.
        let running = self.selected.as_mut().is_some_and(|selected| {
            let latest = processes.iter().find(|process| process.key == selected.key);
            if let Some(latest) = latest {
                *selected = latest.clone();
            }
            latest.is_some()
        });
        if let Some(selected) = &self.selected {
            let clear = egui::Panel::bottom("selected-process")
                .resizable(false)
                .show_separator_line(false)
                .frame(egui::Frame::new().inner_margin(egui::Margin::ZERO))
                .show(ui, |ui| details(ui, selected, running))
                .inner;
            if clear {
                self.selected = None;
            }
        }
        if let Some(sort) = table(ui, &self.query, rows, processes, &mut self.selected, moved) {
            self.query.sort_by(sort);
            self.rows = None;
        }
    }
}

/// Moves the selection with the arrow keys. Returns the row to bring into view.
fn keyboard(
    ui: &Ui,
    rows: &[usize],
    processes: &[ProcessSample],
    selected: &mut Option<ProcessSample>,
) -> Option<usize> {
    if ui.memory(|memory| memory.focused().is_some()) || rows.is_empty() {
        return None;
    }
    let (up, down) = ui.input(|input| {
        (
            input.key_pressed(Key::ArrowUp),
            input.key_pressed(Key::ArrowDown),
        )
    });
    if up == down {
        return None;
    }
    let key: Option<ProcessKey> = selected.as_ref().map(|process| process.key);
    let current = rows.iter().position(|row| Some(processes[*row].key) == key);
    let next = match current {
        Some(row) if up => row.saturating_sub(1),
        Some(row) => (row + 1).min(rows.len() - 1),
        None => 0,
    };
    *selected = Some(processes[rows[next]].clone());
    Some(next)
}

/// Returns the column whose header was clicked.
fn table(
    ui: &mut Ui,
    query: &ProcessQuery,
    rows: &[usize],
    processes: &[ProcessSample],
    selected: &mut Option<ProcessSample>,
    scroll_to: Option<usize>,
) -> Option<SortKey> {
    let mut sort = None;
    widgets::card(ui, |ui| {
        let right = Layout::right_to_left(Align::Center);
        let mut table = TableBuilder::new(ui)
            .id_salt("processes")
            .sense(Sense::click())
            .cell_layout(Layout::left_to_right(Align::Center))
            .auto_shrink(false)
            .column(Column::remainder().at_least(180.0).clip(true))
            .column(Column::exact(100.0))
            .column(Column::exact(100.0))
            .column(Column::exact(120.0));
        if let Some(row) = scroll_to {
            table = table.scroll_to_row(row, None);
        }
        table
            .header(32.0, |mut header| {
                for (key, name) in [
                    (SortKey::Name, "Name"),
                    (SortKey::Pid, "PID"),
                    (SortKey::Cpu, "CPU"),
                    (SortKey::Memory, "Memory"),
                ] {
                    header.col(|ui| {
                        let mut add = |ui: &mut Ui| {
                            if heading(ui, query, key, name) {
                                sort = Some(key);
                            }
                        };
                        if key == SortKey::Name {
                            add(ui);
                        } else {
                            ui.with_layout(right, add);
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(ROW, rows.len(), |mut row| {
                    let process = &processes[rows[row.index()]];
                    row.set_selected(
                        selected
                            .as_ref()
                            .is_some_and(|selected| selected.key == process.key),
                    );
                    row.col(|ui| {
                        // Selecting text would swallow clicks on the row.
                        ui.add(Label::new(&*process.name).selectable(false).truncate());
                    });
                    for text in [
                        process.key.pid.to_string(),
                        format::percent_exact(process.cpu),
                        format::bytes(process.memory),
                    ] {
                        row.col(|ui| {
                            ui.with_layout(right, |ui| {
                                ui.add(Label::new(text).selectable(false));
                            });
                        });
                    }
                    if row.response().clicked() {
                        *selected = Some(process.clone());
                    }
                });
            });
    });
    sort
}

fn heading(ui: &mut Ui, query: &ProcessQuery, key: SortKey, name: &str) -> bool {
    let sorted = query.sort == key;
    let text = RichText::new(name).strong();
    let response = ui.add(Button::new(text).frame(false));
    if sorted {
        // Painted rather than written, because the bundled fonts have no arrows.
        let (rect, _) = ui.allocate_exact_size(Vec2::new(8.0, 5.0), Sense::hover());
        let (base, tip) = if query.descending {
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
    let hint = match (sorted, query.descending) {
        (false, _) => format!("Sort by {name}"),
        (true, true) => "Sorted in descending order".into(),
        (true, false) => "Sorted in ascending order".into(),
    };
    response.on_hover_text(hint).clicked()
}

/// Shows the selected process. Returns whether the selection was cleared.
fn details(ui: &mut Ui, process: &ProcessSample, running: bool) -> bool {
    ui.add_space(widgets::GAP);
    widgets::card(ui, |ui| {
        ui.horizontal(|ui| {
            let mut clear = false;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                clear = ui.button("Clear selection").clicked();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let text = if running {
                        format!(
                            "PID {}   CPU {}   Memory {}",
                            process.key.pid,
                            format::percent_exact(process.cpu),
                            format::bytes(process.memory)
                        )
                    } else {
                        format!("PID {} has ended", process.key.pid)
                    };
                    ui.label(RichText::new(text).color(theme::palette(ui).weak));
                    ui.add(Label::new(RichText::new(&*process.name).strong()).truncate());
                });
            });
            clear
        })
        .inner
    })
}
