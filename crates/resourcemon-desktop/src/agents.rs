//! The page of Preferences that lets AI agents use the MCP server.

use eframe::egui::{Align, Layout, RichText, Ui};
use resourcemon_collectors::agents::{self, Agent, Entry, Found};

use crate::{background::Task, fields::note, theme, widgets::tinted};
use crate::{lang::tr, tf};

type All = [Found; Agent::ALL.len()];

fn look() -> All {
    Agent::ALL.map(Agent::look)
}

/// The name of an app and what is known of it, with what can be done on the right.
fn row(ui: &mut Ui, name: &str, about: &str, control: impl FnOnce(&mut Ui)) {
    ui.separator();
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            control(ui);
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let color = theme::palette(ui).accent;
                ui.label(RichText::new(name).font(theme::semibold(14.0)).color(color));
                ui.label(about);
            });
        });
    });
}

#[derive(Default)]
pub struct AgentsPage {
    found: Option<All>,
    /// Looking at first, and then changes, each with what is there after it.
    work: Task<(All, Result<(), String>)>,
    problem: Option<String>,
    copied: bool,
}

impl AgentsPage {
    pub fn show(&mut self, ui: &mut Ui) {
        match self.work.take() {
            Some(Ok((found, done))) => {
                self.found = Some(found);
                self.problem = done.err();
            }
            Some(Err(problem)) => self.problem = Some(problem),
            None => {}
        }
        let idle = !self.work.running();
        if self.found.is_none() && idle && self.problem.is_none() && !cfg!(test) {
            self.work.start(ui.ctx(), || Ok((look(), Ok(()))));
        }
        ui.label(tr(
            "Let an AI agent find out why this computer is slow. It starts the MCP server of ResourceMon by itself when it needs readings.",
        ));
        ui.add_space(4.0);
        let mut change = None;
        for (index, agent) in Agent::ALL.into_iter().enumerate() {
            let name = agent.name();
            let Some(found) = self.found.as_ref().map(|all| &all[index]) else {
                row(ui, name, tr("Looking for it…"), |_| ());
                continue;
            };
            let text = match &found.entry {
                Ok(Entry::Ours) => tf!("{name} can use ResourceMon.", name),
                Ok(Entry::Off) => tf!("ResourceMon is switched off in {name}.", name),
                Ok(Entry::Other(path)) => match agent.file() {
                    Some(file) => tf!(
                        "{name} uses another copy of the server: {path}. To use this one, first remove \"resourcemon\" from this file: {file}",
                        name,
                        path,
                        file = file.display()
                    ),
                    None => tf!(
                        "{name} uses another copy of the server: {path}. To use this one, first remove that in a terminal: {command}",
                        name,
                        path,
                        command = agent.removal(found.program.as_deref())
                    ),
                },
                Err(problem) => tf!("That did not work: {problem}.", problem),
                Ok(Entry::Missing) if found.program.is_none() => {
                    tf!("{name} was not found on this computer.", name)
                }
                Ok(Entry::Missing) => tf!("{name} does not use ResourceMon yet.", name),
            };
            let button = match &found.entry {
                Ok(Entry::Ours | Entry::Off) => Some((tf!("Remove from {name}", name), false)),
                Ok(Entry::Missing) => Some((tf!("Add to {name}", name), true)),
                _ => None,
            };
            let ready = idle && found.program.is_some();
            row(ui, name, &text, |ui| {
                let Some((button, adds)) = button else { return };
                ui.add_enabled_ui(ready, |ui| {
                    if tinted(ui, |ui| ui.button(button)).clicked() {
                        change = Some((agent, adds));
                    }
                });
            });
        }
        let about = tr(
            "Unsloth lets only its own window add a server. Copy the setup, then paste it there: Settings, \"Apps, MCP & Skills\", \"MCP servers\".",
        );
        row(ui, "Unsloth", about, |ui| {
            let name = if self.copied {
                tr("Copied")
            } else {
                tr("Copy setup")
            };
            if tinted(ui, |ui| ui.button(name)).clicked() {
                match agents::setup() {
                    Ok(setup) => {
                        ui.ctx().copy_text(setup);
                        self.copied = true;
                    }
                    Err(problem) => self.problem = Some(problem),
                }
            }
        });
        ui.separator();
        if let Some((agent, adds)) = change {
            self.problem = None;
            self.work.start(ui.ctx(), move || {
                let done = if adds { agent.add() } else { agent.remove() };
                Ok((look(), done))
            });
        }
        if let Some(problem) = &self.problem {
            ui.add_space(8.0);
            let color = theme::palette(ui).critical;
            ui.label(RichText::new(tf!("That did not work: {problem}.", problem)).color(color));
        }
        ui.add_space(12.0);
        note(
            ui,
            tr(
                "An agent sees a change in its next session. Restart LM Studio or Jan if it is open. The server never tells command lines, user names or paths, but it does tell the names of running programs, and the agent passes them to its AI model.",
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };

    use super::*;

    #[test]
    fn each_agent_has_the_button_that_fits() {
        let found = |program: bool, entry| Found {
            program: program.then(|| "agent".into()),
            entry,
        };
        let page = AgentsPage {
            work: Task::done(Ok((
                [
                    found(true, Ok(Entry::Missing)),
                    found(true, Ok(Entry::Ours)),
                    found(true, Ok(Entry::Missing)),
                    found(false, Ok(Entry::Missing)),
                ],
                Err("it is busy".into()),
            ))),
            ..Default::default()
        };
        let mut ready = false;
        let mut harness = Harness::new_ui_state(
            move |ui, page: &mut AgentsPage| {
                if !std::mem::replace(&mut ready, true) {
                    theme::install_fonts(ui.ctx());
                    return;
                }
                page.show(ui);
            },
            page,
        );
        harness.run_steps(3);
        harness.get_by_label("Add to Claude Code");
        harness.get_by_label("Remove from Codex");
        harness.get_by_label("Add to LM Studio");
        harness.get_by_label("Jan was not found on this computer.");
        harness.get_by_label("That did not work: it is busy.");
        harness.get_by_label("Copy setup").click();
        harness.run_steps(2);
        harness.get_by_label("Copied");
        harness.state_mut().found = Some([
            found(false, Ok(Entry::Missing)),
            found(true, Ok(Entry::Other("elsewhere".into()))),
            found(true, Ok(Entry::Other("elsewhere".into()))),
            found(true, Err("it is broken".into())),
        ]);
        harness.run_steps(2);
        harness.get_by_label("Claude Code was not found on this computer.");
        assert!(
            harness
                .get_by_label("Add to Claude Code")
                .accesskit_node()
                .is_disabled()
        );
        harness.get_by_label_contains("Codex uses another copy of the server: elsewhere.");
        harness.get_by_label_contains("mcp remove resourcemon");
        harness.get_by_label_contains("mcp.json");
        assert!(harness.query_by_label_contains("Remove from").is_none());
        harness.state_mut().found = Some([
            found(true, Ok(Entry::Missing)),
            found(true, Ok(Entry::Off)),
            found(true, Ok(Entry::Missing)),
            found(true, Ok(Entry::Missing)),
        ]);
        harness.run_steps(2);
        harness.get_by_label("ResourceMon is switched off in Codex.");
        harness.get_by_label("Remove from Codex");
    }
}
