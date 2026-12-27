//! The page of Preferences about the optional background service.

use std::time::{Duration, Instant};

use eframe::egui::{Context, Id, RichText, Ui};
use resourcemon_collectors::background::{Change, Live, State, ask, beside, read, state};
use resourcemon_monitor::{format, update::Version};

use crate::{
    background::Task,
    dialog, pictures, theme,
    widgets::{drawn_button, tinted},
};
use crate::{lang::tr, tf};

const READ_EVERY: Duration = Duration::from_secs(2);
/// The service starts some minutes after Windows, and then can be asked for its version.
const LOOK_EVERY: Duration = Duration::from_secs(120);

/// Whether the service is of an older version than the app. It works then, but may not know everything.
fn is_older(live: &Live) -> bool {
    let version = live.version.as_deref().and_then(Version::parse);
    version.is_none_or(|version| version < Version::current())
}

/// Offers once, after an update of the app, to update the service too.
#[derive(Default)]
pub struct Offer {
    look: Task<Option<Live>>,
    looked: Option<Instant>,
    /// Nothing is left to find out.
    done: bool,
    open: bool,
    changing: Task<()>,
    problem: Option<String>,
}

impl Offer {
    /// Runs with each reading. `offered` is the version of the app that asked last.
    pub fn follow(&mut self, ctx: &Context, offered: &str) {
        if let Some(Ok(Some(live))) = self.look.take() {
            self.found(&live);
        }
        let due = self.looked.is_none_or(|at| at.elapsed() >= LOOK_EVERY);
        if self.done || cfg!(test) || self.look.running() || !due {
            return;
        }
        self.looked = Some(Instant::now());
        if offered == env!("CARGO_PKG_VERSION") || beside().is_none() {
            self.done = true;
        } else {
            self.look.start(ctx, || Ok(read()));
        }
    }

    fn found(&mut self, live: &Live) {
        self.done = true;
        self.open = is_older(live);
    }

    /// Returns whether the user has answered.
    pub fn show(&mut self, ctx: &Context) -> bool {
        if !self.open {
            return false;
        }
        let was_changing = self.changing.running();
        match self.changing.take() {
            Some(Ok(())) => {
                self.open = false;
                return true;
            }
            Some(Err(problem)) => self.problem = Some(problem),
            None => {}
        }
        let modal = dialog::modal(ctx, Id::unique("service offer")).show(ctx, |ui| {
            ui.set_width(380.0);
            let title = tr("Update the background service?");
            ui.label(RichText::new(title).font(theme::semibold(18.0)));
            ui.add_space(8.0);
            ui.label(tr("It is from an older version of ResourceMon. It goes on working, but may not know everything that this version does. Windows asks for the permission of an administrator."));
            if let Some(problem) = &self.problem {
                let color = theme::palette(ui).critical;
                ui.label(RichText::new(tf!("That did not work: {problem}.", problem)).color(color));
            }
            ui.add_space(12.0);
            if self.changing.running() {
                ui.label(tr("Waiting for Windows…"));
                return false;
            }
            ui.horizontal(|ui| {
                if ui.button(tr("Update the service…")).clicked() {
                    self.problem = None;
                    self.changing.start(ui.ctx(), || ask(Change::Install));
                }
                ui.button(tr("Not now"))
                    .on_hover_text(tr("You can do it later in Preferences, under Background service."))
                    .clicked()
            })
            .inner
        });
        if !was_changing && (modal.inner || modal.should_close()) {
            self.open = false;
            return true;
        }
        false
    }
}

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
    /// Whether the service runs, once that is known.
    pub fn runs(&self) -> Option<bool> {
        let (state, _) = self.status.as_ref()?;
        state.map(|state| state == State::Running)
    }

    /// Runs while Preferences are open, as their list of pages shows it too.
    pub fn follow(&mut self, ctx: &Context) {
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
                    self.reading.start(ctx, || Ok((state(), read())));
                }
                ctx.request_repaint_after(READ_EVERY);
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        ui.label(
            tr("Some things only a Windows service can do. ResourceMon works without it, and everything else stays as it is."),
        );
        ui.add_space(8.0);
        for point in [
            tr(
                "Shows what each program receives and sends over the network, and saves it by the hour. It counts bytes and does not look at addresses or contents.",
            ),
            tr(
                "Reads the temperature and power of the processor, and the sensors of many MSI motherboards, if the PawnIO driver is installed.",
            ),
            tr(
                "Records resource trends and usage by program while ResourceMon is closed, and the last hour in detail.",
            ),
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
            if is_older(live) {
                facts.push(tr("From an older version of ResourceMon").to_owned());
            }
            facts.extend(counted.map(|count| tf!("Traffic of {count} processes counted", count)));
            if live.disks.is_some() {
                facts.push(tr("Disk use by program counted").to_owned());
            }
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
                        (tr("Keep the history"), Change::Remove),
                        (tr("Delete the history"), Change::RemoveWithHistory),
                    ] {
                        if tinted(ui, |ui| ui.button(name)).clicked() {
                            change = Some(choice);
                            self.asking = false;
                        }
                    }
                    if drawn_button(ui, true, tr("Cancel"), pictures::cancel).clicked() {
                        self.asking = false;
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
                    if tinted(ui, |ui| ui.button(name)).clicked() {
                        change = Some(Change::Install);
                    }
                    if !missing && tinted(ui, |ui| ui.button(tr("Remove the service…"))).clicked()
                    {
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
    fn what_the_service_says_of_itself_decides_about_the_offer() {
        let ctx = Context::default();
        let asked = |look| {
            let mut offer = Offer {
                look: Task::done(look),
                ..Offer::default()
            };
            offer.follow(&ctx, "");
            assert!(!offer.look.running());
            (offer.done, offer.open)
        };
        let live = |version: &str| {
            Some(Live {
                version: Some(version.into()),
                ..Live::default()
            })
        };
        assert_eq!(asked(Ok(live("0.0.1"))), (true, true));
        assert_eq!(asked(Ok(live("99.0.0"))), (true, false));
        assert_eq!(asked(Ok(None)), (false, false), "it may start later");
        assert_eq!(asked(Err("busy".into())), (false, false));
    }

    #[test]
    fn an_older_service_is_offered_an_update_once() {
        let live = |version: Option<&str>| Live {
            version: version.map(Into::into),
            ..Live::default()
        };
        for (version, older) in [
            (None, true),
            (Some("7.0.9"), true),
            (Some(env!("CARGO_PKG_VERSION")), false),
            (Some("99.0.0"), false),
        ] {
            assert_eq!(is_older(&live(version)), older, "{version:?}");
        }
        let mut offer = Offer::default();
        offer.found(&live(None));
        let state = (offer, false);
        let mut ready = false;
        let mut harness = Harness::new_ui_state(
            move |ui, (offer, answered): &mut (Offer, bool)| {
                if !std::mem::replace(&mut ready, true) {
                    theme::install_fonts(ui.ctx());
                    return;
                }
                *answered |= offer.show(ui.ctx());
            },
            state,
        );
        harness.run_steps(3);
        harness.get_by_label("Update the service…");
        assert!(!harness.state().1);
        harness.get_by_label("Not now").click();
        harness.run_steps(3);
        assert!(harness.state().1 && !harness.state().0.open);
        assert!(harness.query_by_label("Not now").is_none());
    }

    #[test]
    fn the_page_tells_what_the_service_does_and_asks_before_history_goes() {
        let live = Live {
            processor: Some(61.0),
            traffic: Some([(4, (1, 2))].into()),
            disks: Some(Default::default()),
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
        harness.get_by_label_contains("Disk use by program counted");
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
