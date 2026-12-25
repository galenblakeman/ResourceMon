//! The page of Preferences about the optional background service.

use std::time::{Duration, Instant};

use eframe::egui::{RichText, Ui};
use resourcemon_collectors::background::{Change, Live, State, ask, read, state};
use resourcemon_monitor::format;

use crate::{background::Task, theme};
use crate::{lang::tr, tf};

const READ_EVERY: Duration = Duration::from_secs(2);

/// Whether the service is there, and what it says.
type Status = (Option<State>, Option<Live>);

#[derive(Default)]
pub struct ServicePage {
    reading: Task<Status>,
    read_at: Option<Instant>,
    status: Option<Status>,
    changing: Task<()>,
    /// Whether the user is asked about removing its history too.
    asking: bool,
    problem: Option<String>,
}

impl ServicePage {
    pub fn show(&mut self, ui: &mut Ui) {
        match self.reading.take() {
            Some(Ok(status)) => self.status = Some(status),
            Some(Err(_)) => self.status = None,
            None => {}
        }
        match self.changing.take() {
            Some(done) => {
                self.problem = done.err();
                self.read_at = None;
            }
            None if self.changing.running() => {}
            None => {
                let due = self.read_at.is_none_or(|at| at.elapsed() >= READ_EVERY);
                if due && !self.reading.running() && !cfg!(test) {
                    self.read_at = Some(Instant::now());
                    self.reading.start(ui.ctx(), || Ok((state(), read())));
                }
                ui.ctx().request_repaint_after(READ_EVERY);
            }
        }
        self.draw(ui);
    }

    fn draw(&mut self, ui: &mut Ui) {
        ui.label(
            tr("Some things only a Windows service can do. ResourceMon works without it, and everything else stays as it is."),
        );
        ui.add_space(8.0);
        for point in [
            tr(
                "Shows what each program receives and sends over the network, and saves it by the hour. It counts bytes and does not look at addresses or contents.",
            ),
            tr("Reads the temperature of the processor, if the PawnIO driver is installed."),
            tr("Records resource trends and usage by program while ResourceMon is closed."),
        ] {
            ui.horizontal(|ui| {
                ui.label("•");
                ui.add(eframe::egui::Label::new(point).wrap());
            });
        }
        ui.add_space(12.0);
        let (state, live) = self.status.clone().unwrap_or_default();
        let text = match state {
            _ if self.changing.running() => tr("Waiting for Windows…"),
            Some(State::Running) => tr("The service runs."),
            Some(State::Stopped) => tr("The service is installed, but does not run."),
            Some(State::Missing) => tr("The service is not installed."),
            None => tr("Not known yet whether the service is installed."),
        };
        ui.label(RichText::new(text).font(theme::semibold(14.0)));
        if let Some(live) = &live {
            let counted = live.traffic.as_ref().map(std::collections::HashMap::len);
            let mut facts = Vec::new();
            facts.extend(counted.map(|count| tf!("Traffic of {count} processes counted", count)));
            let degrees = live.processor;
            facts.extend(degrees.map(|degrees| {
                tf!(
                    "Processor {temperature}",
                    temperature = format::temperature(Some(degrees))
                )
            }));
            ui.label(RichText::new(facts.join("  ·  ")).weak());
            for note in &live.notes {
                ui.label(format!("{note}."));
            }
        }
        if let Some(problem) = &self.problem {
            let color = theme::palette(ui).critical;
            ui.label(RichText::new(tf!("That did not work: {problem}.", problem)).color(color));
        }
        ui.add_space(12.0);
        let known = state.filter(|_| !self.changing.running());
        ui.add_enabled_ui(known.is_some(), |ui| {
            let mut change = None;
            if self.asking {
                ui.label(tr(
                    "Also delete what the service recorded? This cannot be undone.",
                ));
                ui.horizontal(|ui| {
                    for (name, choice) in [
                        (tr("Keep the history"), Some(Change::Remove)),
                        (tr("Delete the history"), Some(Change::RemoveWithHistory)),
                        (tr("Cancel"), None),
                    ] {
                        if ui.button(name).clicked() {
                            change = choice;
                            self.asking = false;
                        }
                    }
                });
            } else {
                ui.horizontal(|ui| {
                    let missing = state == Some(State::Missing);
                    let name = if missing {
                        tr("Install the service…")
                    } else {
                        tr("Update or repair…")
                    };
                    if ui.button(name).clicked() {
                        change = Some(Change::Install);
                    }
                    if !missing && ui.button(tr("Remove the service…")).clicked() {
                        self.asking = true;
                    }
                });
            }
            if let Some(change) = change {
                self.problem = None;
                self.changing.start(ui.ctx(), move || ask(change));
            }
        });
        ui.add_space(8.0);
        let note = tr(
            "Windows asks for the permission of an administrator. Only your Windows account can read what the \
            service records. Its files are in the folder ResourceMon Background below Program Files.",
        );
        ui.label(RichText::new(note).small().weak());
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::{Harness, kittest::Queryable};

    use super::*;

    #[test]
    fn the_page_tells_what_the_service_does_and_asks_before_history_goes() {
        let live = Live {
            processor: Some(61.0),
            traffic: Some([(4, (1, 2))].into()),
            notes: vec!["Something is missing".into()],
            ..Default::default()
        };
        let page = ServicePage {
            status: Some((Some(State::Running), Some(live))),
            ..Default::default()
        };
        let mut ready = false;
        let mut harness = Harness::new_ui_state(
            move |ui, page: &mut ServicePage| {
                if !std::mem::replace(&mut ready, true) {
                    theme::install_fonts(ui.ctx());
                    return;
                }
                page.show(ui);
            },
            page,
        );
        harness.run_steps(3);
        harness.get_by_label("The service runs.");
        harness.get_by_label("Something is missing.");
        harness.get_by_label_contains("Traffic of 1 processes counted");
        assert!(harness.query_by_label("Delete the history").is_none());
        harness.get_by_label("Remove the service…").click();
        harness.run_steps(2);
        harness.get_by_label("Delete the history");
        harness.get_by_label("Cancel").click();
        harness.run_steps(2);
        assert!(!harness.state().asking && !harness.state().changing.running());
        harness.state_mut().status = Some((Some(State::Missing), None));
        harness.run_steps(2);
        harness.get_by_label("Install the service…");
        assert!(harness.query_by_label("Remove the service…").is_none());
    }
}
