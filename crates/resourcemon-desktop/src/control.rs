//! Changing how a process runs: the menu, its dialogs, and what happens to suspended processes when the window closes.

use std::{
    ffi::OsString,
    fs::{self, File},
    path::{Path, PathBuf},
    time::SystemTime,
};

use eframe::egui::{self, Button, Context, Grid, RichText, Ui, ViewportCommand};
use resourcemon_collectors::{Change, Priority, change};
use resourcemon_core::{ProcessKey, ProcessSample};

use crate::{
    background::Task,
    dialog, format, pictures, theme,
    widgets::{Check, default_button, drawn_button},
};
use crate::{lang::tr, tf};

/// What the menu can lead to.
pub enum Choice {
    Suspend,
    Change(Change),
    /// The logical processors that the process may use, and those that there are.
    Processors(u64, u64),
    Dump,
}

enum Dialog {
    Suspend(ProcessKey, String),
    Processors {
        process: ProcessKey,
        title: String,
        chosen: u64,
        present: u64,
    },
    Dump {
        process: ProcessKey,
        title: String,
        file: String,
        whole: bool,
    },
    /// Some processes are still suspended, and the window should close.
    Leave,
    Notice(String),
}

#[derive(Default)]
pub struct Controls {
    /// Processes that were suspended here, with their names.
    suspended: Vec<(ProcessKey, String)>,
    dialog: Option<Dialog>,
    problem: Option<String>,
    dumping: Task<Option<PathBuf>>,
    /// The window closes once nothing keeps it open.
    closing: bool,
}

impl Controls {
    /// As if this process had been suspended here.
    #[cfg(test)]
    pub fn holding(process: ProcessKey) -> Self {
        Self {
            suspended: vec![(process, "held".into())],
            ..Self::default()
        }
    }

    /// Forgets processes that have ended.
    pub fn observe(&mut self, processes: &[ProcessSample]) {
        self.suspended
            .retain(|(key, _)| processes.iter().any(|process| process.key == *key));
    }

    /// The entries of the menu for one process. They are read while the menu is open.
    pub fn menu(&self, ui: &mut Ui, process: ProcessKey) -> Option<Choice> {
        let now = match resourcemon_collectors::control(process) {
            Ok(now) => now,
            Err(reason) => {
                ui.label(tf!("Not available: {reason}.", reason));
                return None;
            }
        };
        let mut choice = None;
        if self.suspended.iter().any(|(key, _)| *key == process) {
            if ui.button(tr("Resume")).clicked() {
                choice = Some(Choice::Change(Change::Resume));
            }
        } else if ui.button(tr("Suspend…")).clicked() {
            choice = Some(Choice::Suspend);
        }
        ui.separator();
        for (priority, name) in [
            (Priority::AboveNormal, tr("Priority above normal")),
            (Priority::Normal, tr("Normal priority")),
            (Priority::BelowNormal, tr("Priority below normal")),
            (Priority::Low, tr("Low priority")),
        ] {
            if ui
                .radio(now.priority == Some(priority), name)
                .on_hover_text(tr("Until the process ends"))
                .clicked()
            {
                choice = Some(Choice::Change(Change::Priority(priority)));
            }
        }
        ui.separator();
        let mut efficiency = now.efficiency == Some(true);
        let mode = Check::new(&mut efficiency, tr("Efficiency mode"));
        if ui
            .add_enabled(now.efficiency.is_some(), mode)
            .on_hover_text(
                tr("Runs it slowly and with less power, at low priority. Has little effect on Windows 10."),
            )
            .clicked()
        {
            choice = Some(Choice::Change(Change::Efficiency(efficiency)));
        }
        let processors = Button::new(tr("Choose processors…"));
        if ui
            .add_enabled(now.processors.is_some(), processors)
            .clicked()
            && let Some((allowed, present)) = now.processors
        {
            choice = Some(Choice::Processors(allowed, present));
        }
        ui.separator();
        let dump = Button::new(tr("Save its memory to a file…"));
        if ui.add_enabled(!self.dumping.running(), dump).clicked() {
            choice = Some(Choice::Dump);
        }
        if choice.is_some() {
            ui.close();
        }
        choice
    }

    pub fn choose(&mut self, process: &ProcessSample, choice: Choice) {
        let (key, title) = (process.key, process.title().to_owned());
        self.problem = None;
        match choice {
            Choice::Suspend => self.dialog = Some(Dialog::Suspend(key, title)),
            Choice::Processors(chosen, present) => {
                self.dialog = Some(Dialog::Processors {
                    process: key,
                    title,
                    chosen,
                    present,
                });
            }
            Choice::Dump => {
                self.dialog = Some(Dialog::Dump {
                    process: key,
                    title,
                    file: process.name.to_string(),
                    whole: false,
                });
            }
            Choice::Change(asked) => match change(key, asked) {
                Ok(()) if asked == Change::Resume => {
                    self.suspended.retain(|(other, _)| *other != key);
                }
                Ok(()) => {}
                Err(reason) => {
                    let text = tf!("{title} could not be changed: {reason}.", title, reason);
                    self.dialog = Some(Dialog::Notice(text));
                }
            },
        }
    }

    /// Whether the window can close now. If not, this asks or waits, and closes it later.
    pub fn may_close(&mut self) -> bool {
        self.closing = true;
        if !self.suspended.is_empty() {
            if !matches!(self.dialog, Some(Dialog::Leave)) {
                self.problem = None;
            }
            self.dialog = Some(Dialog::Leave);
        } else if self.dumping.running() {
            let text = tr("ResourceMon closes once the memory of the process is saved.");
            self.dialog = Some(Dialog::Notice(text.into()));
        } else {
            return true;
        }
        false
    }

    pub fn show(&mut self, ctx: &Context) {
        if let Some(result) = self.dumping.take() {
            // Someone who waits to close should still learn of a failure.
            self.closing &= result.is_ok();
            let text = match result {
                Ok(Some(path)) => Some(tf!("Saved as {file}.", file = path.display())),
                Ok(None) => None,
                Err(problem) => Some(tf!("The memory was not saved: {problem}", problem)),
            };
            // Without a file nothing is told, and what is asked meanwhile stays.
            if let Some(text) = text {
                self.dialog = Some(Dialog::Notice(text));
            }
        }
        if self.closing && self.suspended.is_empty() && !self.dumping.running() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let modal = dialog::modal(ctx, egui::Id::unique("control dialog")).show(ctx, |ui| {
            ui.set_width(420.0);
            let open = self.content(ui, &mut dialog);
            if let Some(problem) = &self.problem {
                ui.add_space(6.0);
                ui.label(RichText::new(problem).color(theme::palette(ui).critical));
            }
            open
        });
        if modal.inner && !modal.should_close() {
            // A dialog that this one led to comes first.
            self.dialog.get_or_insert(dialog);
        } else if matches!(dialog, Dialog::Leave) || !self.suspended.is_empty() {
            self.closing = false;
        }
    }

    /// Returns whether the dialog stays open.
    fn content(&mut self, ui: &mut Ui, dialog: &mut Dialog) -> bool {
        let heading = |ui: &mut Ui, text: String| {
            ui.label(RichText::new(text).font(theme::semibold(18.0)));
            ui.add_space(8.0);
        };
        match dialog {
            Dialog::Suspend(process, title) => {
                heading(ui, tf!("Suspend {title}?", title));
                ui.label(
                    tr("It stands still until you choose Resume. Its windows do not answer, and programs that wait for \
                     it can hang too. If another tool suspends or resumes it as well, ResourceMon cannot restore \
                     exactly how it was."),
                );
                let (stay, go) = buttons(ui, tr("Suspend"), true);
                if go {
                    return !self.change(*process, title, Change::Suspend);
                }
                stay
            }
            Dialog::Processors {
                process,
                title,
                chosen,
                present,
            } => {
                heading(ui, tf!("Processors for {title}", title));
                ui.label(tr(
                    "It runs only on the chosen logical processors, until it ends.",
                ));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button(tr("All")).clicked() {
                        *chosen = *present;
                    }
                    if ui.button(tr("None")).clicked() {
                        *chosen = 0;
                    }
                });
                Grid::new("processors").show(ui, |ui| {
                    let present = (0..64).filter(|index| *present >> index & 1 == 1);
                    for (place, index) in present.enumerate() {
                        let mut on = *chosen >> index & 1 == 1;
                        if ui.add(Check::new(&mut on, index.to_string())).changed() {
                            *chosen ^= 1 << index;
                        }
                        if place % 8 == 7 {
                            ui.end_row();
                        }
                    }
                });
                let (stay, go) = buttons(ui, "OK", *chosen != 0);
                if go {
                    return !self.change(*process, title, Change::Processors(*chosen));
                }
                stay
            }
            Dialog::Dump {
                process,
                title,
                file,
                whole,
            } => {
                heading(ui, tf!("Save the memory of {title}", title));
                ui.label(
                    tr("This is for finding faults with a debugger. The file can contain anything that the program works \
                     with, such as documents and passwords. Share it only with people you trust."),
                );
                ui.add_space(6.0);
                ui.add(Check::new(whole, tr("All of its memory (a large file)")));
                let (stay, go) = buttons(ui, tr("Choose file…"), true);
                if go {
                    let (process, file, whole) = (*process, file.clone(), *whole);
                    self.dumping
                        .with_dialog(ui.ctx(), move || match ask(&file) {
                            Some(path) => dump(process, &path, whole).map(|()| Some(path)),
                            None => Ok(None),
                        });
                }
                stay && !go
            }
            Dialog::Leave => {
                heading(ui, tr("Some processes are suspended").into());
                ui.label(tr(
                    "They stand still after ResourceMon closes, unless they are resumed:",
                ));
                for (_, name) in &self.suspended {
                    ui.label(RichText::new(name).weak());
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button(tr("Resume and close")).clicked() {
                        self.problem = None;
                        for (key, name) in std::mem::take(&mut self.suspended) {
                            if let Err(reason) = change(key, Change::Resume)
                                && reason != resourcemon_collectors::ENDED
                            {
                                self.problem = Some(tf!(
                                    "{name} could not be resumed: {reason}.",
                                    name,
                                    reason
                                ));
                                self.suspended.push((key, name));
                            }
                        }
                    }
                    if ui.button(tr("Leave suspended and close")).clicked() {
                        self.suspended.clear();
                    }
                    !drawn_button(ui, true, tr("Cancel"), pictures::cancel).clicked()
                })
                .inner
            }
            Dialog::Notice(text) => {
                ui.label(&*text);
                ui.add_space(10.0);
                !drawn_button(ui, true, tr("Close"), pictures::cancel).clicked()
            }
        }
    }

    /// Returns whether it worked, and says why if not.
    fn change(&mut self, process: ProcessKey, title: &str, asked: Change) -> bool {
        match change(process, asked) {
            Ok(()) => {
                if asked == Change::Suspend {
                    let name = format!("{title} (PID {})", process.pid);
                    self.suspended.push((process, name));
                }
                true
            }
            Err(reason) => {
                self.problem = Some(tf!(
                    "{title} could not be changed: {reason}.",
                    title,
                    reason
                ));
                false
            }
        }
    }
}

/// Cancel and one other button. Returns whether the dialog stays open, and whether the other one was chosen.
fn buttons(ui: &mut Ui, name: &str, enabled: bool) -> (bool, bool) {
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        let stay = !default_button(ui, tr("Cancel")).clicked();
        (stay, ui.add_enabled(enabled, Button::new(name)).clicked())
    })
    .inner
}

fn ask(name: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(tr("Save memory"))
        .set_file_name(format!(
            "{name} {stamp}.dmp",
            stamp = format::stamp(SystemTime::now())
        ))
        .add_filter(tr("Memory dump"), &["dmp"])
        .save_file()
}

/// Leaves no half-written file.
fn dump(process: ProcessKey, path: &Path, whole: bool) -> Result<(), String> {
    let mut name = OsString::from(path);
    name.push(".tmp");
    let temporary = PathBuf::from(name);
    let text = |error: std::io::Error| error.to_string();
    let file = File::create(&temporary).map_err(text)?;
    let written = resourcemon_collectors::dump(process, &file, whole);
    drop(file);
    let written = written.and_then(|()| fs::rename(&temporary, path).map_err(text));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cancelled_dump_leaves_the_question_about_closing_open() {
        // No process has this ID, so nothing can be resumed by mistake.
        let nobody = ProcessKey { pid: 1, started: 1 };
        let mut controls = Controls::holding(nobody);
        controls.dumping = Task::done(Ok(None));
        assert!(!controls.may_close());
        let ctx = Context::default();
        let mut output = ctx.run_ui(Default::default(), |ui| controls.show(ui.ctx()));
        output.textures_delta.clear();
        assert!(matches!(controls.dialog, Some(Dialog::Leave)));
        assert!(controls.closing);
    }
}
