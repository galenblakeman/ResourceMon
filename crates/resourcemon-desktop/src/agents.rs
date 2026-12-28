//! The page of Preferences that lets Claude Code and Codex use the MCP server.

use eframe::egui::{RichText, Ui};
use resourcemon_collectors::agents::{Agent, Entry, Found};

use crate::{
    background::Task,
    fields::{heading, note},
    theme,
    widgets::tinted,
};
use crate::{lang::tr, tf};

type All = [Found; Agent::ALL.len()];

fn look() -> All {
    Agent::ALL.map(Agent::look)
}

#[derive(Default)]
pub struct AgentsPage {
    found: Option<All>,
    /// Looking at first, and then changes, each with what is there after it.
    work: Task<(All, Result<(), String>)>,
    problem: Option<String>,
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
        let mut change = None;
        for (index, agent) in Agent::ALL.into_iter().enumerate() {
            heading(ui, agent.name());
            let Some(found) = self.found.as_ref().map(|all| &all[index]) else {
                ui.label(tr("Looking for it…"));
                continue;
            };
            let name = agent.name();
            let text = match &found.entry {
                Ok(Entry::Ours) => tf!("{name} can use ResourceMon.", name),
                Ok(Entry::Off) => tf!("ResourceMon is switched off in {name}.", name),
                Ok(Entry::Other(path)) => {
                    tf!(
                        "{name} uses another copy of the server: {path}. To use this one, first remove that in a terminal: {command}",
                        name,
                        path,
                        command = agent.removal(found.program.as_deref())
                    )
                }
                Err(problem) => tf!("That did not work: {problem}.", problem),
                Ok(Entry::Missing) if found.program.is_none() => {
                    tf!("{name} was not found on this computer.", name)
                }
                Ok(Entry::Missing) => tf!("{name} does not use ResourceMon yet.", name),
            };
            ui.label(text);
            let (button, adds) = match &found.entry {
                Ok(Entry::Ours | Entry::Off) => (tf!("Remove from {name}", name), false),
                Ok(Entry::Missing) => (tf!("Add to {name}", name), true),
                _ => continue,
            };
            let ready = idle && found.program.is_some();
            ui.add_enabled_ui(ready, |ui| {
                if tinted(ui, |ui| ui.button(button)).clicked() {
                    change = Some((agent, adds));
                }
            });
        }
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
                "Changes work at once, and an agent sees them in its next session. The server never tells command lines, user names or paths, but it does tell the names of running programs, and the agent passes them to its AI model.",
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
        harness.get_by_label("That did not work: it is busy.");
        harness.state_mut().found = Some([
            found(false, Ok(Entry::Missing)),
            found(true, Ok(Entry::Other("elsewhere".into()))),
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
        assert!(harness.query_by_label_contains("Remove from").is_none());
        harness.state_mut().found =
            Some([found(true, Ok(Entry::Missing)), found(true, Ok(Entry::Off))]);
        harness.run_steps(2);
        harness.get_by_label("ResourceMon is switched off in Codex.");
        harness.get_by_label("Remove from Codex");
    }
}
