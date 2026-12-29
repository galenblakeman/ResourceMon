//! Looks for a new version once a day, or after an hour if that failed, and installs one when asked to.

use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{self, Button, Ui, ViewportCommand};
use resourcemon_monitor::update::{self, Version};

use crate::{
    background::Task,
    lang::tr,
    pictures, tf,
    widgets::{announced, drawn_button},
};

const FIRST: Duration = Duration::from_secs(10);
const AGAIN: Duration = Duration::from_secs(24 * 3_600);
const RETRY: Duration = Duration::from_secs(3_600);

pub struct Updates {
    check: Task<Option<Version>>,
    install: Task<()>,
    next: Instant,
    /// When the last check that got an answer ended.
    pub checked: Option<SystemTime>,
    /// Whether the user started the check. Only then a failure is worth a word.
    asked: bool,
    note: String,
    offer: Option<Version>,
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            check: Task::default(),
            install: Task::default(),
            next: Instant::now() + FIRST,
            checked: None,
            asked: false,
            note: String::new(),
            offer: None,
        }
    }
}

impl Updates {
    pub fn offer(&self) -> Option<Version> {
        self.offer
    }

    /// Runs with each reading.
    pub fn follow(&mut self, ctx: &egui::Context, automatic: bool) {
        let due = automatic && update::is_release() && Instant::now() >= self.next;
        if due && !self.check.running() {
            self.start(ctx, false);
        }
        match self.check.take() {
            Some(Ok(offer)) => {
                self.checked = Some(SystemTime::now());
                self.offer = offer;
                self.note = match offer {
                    Some(_) => String::new(),
                    None => tr("You have the newest version.").into(),
                };
            }
            Some(Err(error)) => {
                self.next = Instant::now() + RETRY;
                if self.asked {
                    self.note = error;
                } else {
                    tracing::warn!("{error}");
                }
            }
            None => {}
        }
        match self.install.take() {
            // The installer for Windows waits for this file. On a Mac the new app is in place, and opens after this one.
            Some(Ok(())) => ctx.send_viewport_cmd(ViewportCommand::Close),
            Some(Err(error)) => self.note = error,
            None => {}
        }
    }

    /// Checks because the user wants to know.
    #[cfg(target_os = "macos")]
    pub fn ask(&mut self, ctx: &egui::Context) {
        if !self.check.running() && !self.install.running() {
            self.start(ctx, true);
        }
    }

    fn start(&mut self, ctx: &egui::Context, asked: bool) {
        self.next = Instant::now() + AGAIN;
        self.asked = asked;
        self.note.clear();
        self.check.start(ctx, update::check);
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let busy = self.check.running() || self.install.running();
        ui.add_space(8.0);
        if let Some(version) = self.offer {
            ui.label(tf!("Version {version} is available.", version));
            if !update::installs_itself() {
                if ui.button(tr("Open the download page")).clicked() {
                    crate::processes::open(update::PAGE);
                }
            } else if ui
                .add_enabled(!busy, Button::new(tr("Install and restart")))
                .clicked()
            {
                self.note.clear();
                self.install
                    .start(ui.ctx(), move || update::install(version, true));
            }
        } else if drawn_button(ui, !busy, tr("Check for updates"), pictures::refresh).clicked() {
            self.start(ui.ctx(), true);
        }
        if busy {
            ui.horizontal(|ui| {
                ui.spinner();
                let installing = self.install.running();
                ui.label(if installing {
                    tr("Downloading the update")
                } else {
                    tr("Checking for updates")
                });
            });
        } else if !self.note.is_empty() {
            announced(&ui.label(&self.note));
        }
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::{Harness, kittest::Queryable};

    use super::*;

    #[test]
    fn a_check_tells_what_it_found_and_only_the_user_hears_of_failures() {
        let ctx = egui::Context::default();
        let found = |check: Result<_, String>, asked| {
            let worked = check.is_ok();
            let mut updates = Updates {
                check: Task::done(check),
                asked,
                next: Instant::now() + AGAIN,
                ..Updates::default()
            };
            updates.follow(&ctx, false);
            let soon = updates.next <= Instant::now() + RETRY;
            assert_eq!(soon, !worked, "a failed check is tried again sooner");
            assert!(!updates.check.running());
            assert_eq!(updates.checked.is_some(), worked, "only an answer counts");
            (updates.offer, updates.note)
        };
        let newer = Some(Version::current());
        assert_eq!(found(Ok(newer), true), (newer, String::new()));
        assert_eq!(found(Ok(None), true).1, "You have the newest version.");
        assert_eq!(found(Err("offline".into()), true).1, "offline");
        assert_eq!(found(Err("offline".into()), false).1, "");
    }

    #[test]
    fn the_app_closes_only_for_an_installer_that_started() {
        for (result, closes) in [(Ok(()), true), (Err("refused".into()), false)] {
            let ctx = egui::Context::default();
            let mut updates = Updates {
                install: Task::done(result),
                ..Updates::default()
            };
            ctx.begin_pass(egui::RawInput::default());
            updates.follow(&ctx, false);
            let mut output = ctx.end_pass();
            output.textures_delta.clear();
            let commands = &output.viewport_output[&egui::ViewportId::ROOT].commands;
            assert_eq!(commands.contains(&ViewportCommand::Close), closes);
            assert_eq!(updates.note, if closes { "" } else { "refused" });
        }
    }

    #[test]
    fn a_new_version_is_offered_and_never_installed_by_itself() {
        let shown = |offer| {
            let updates = Updates {
                offer,
                ..Updates::default()
            };
            Harness::new_ui_state(|ui, updates: &mut Updates| updates.show(ui), updates)
        };
        let none = shown(None);
        none.get_by_label("Check for updates");
        assert!(none.query_by_label("Open the download page").is_none());

        let mut newer = shown(Some(Version::current()));
        let text = format!("Version {} is available.", Version::current());
        newer.get_by_label(&text);
        // The program of the tests was not installed, so it can only open the page.
        newer.get_by_label("Open the download page");
        assert!(newer.query_by_label("Install and restart").is_none());

        // Without being told to, a build from source never asks.
        let ctx = newer.ctx.clone();
        let updates = newer.state_mut();
        updates.next = Instant::now();
        updates.follow(&ctx, true);
        assert_eq!(updates.check.running(), update::is_release());
    }
}
