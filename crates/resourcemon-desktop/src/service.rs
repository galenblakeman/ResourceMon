//! The page of Preferences about the optional background service.

use std::time::{Duration, Instant};

use eframe::egui::{Context, Id, RichText, Ui};
use resourcemon_collectors::background::{
    Change, Live, Options, State, ask, beside, options, read, state,
};
use resourcemon_core::{TREND_DAYS, USAGE_DAYS};
use resourcemon_monitor::{format, update::Version};
use resourcemon_storage::Kept;

use crate::{
    background::Task,
    dialog, fields, pictures, theme,
    widgets::{drawn_button, tinted},
};
use crate::{lang::tr, tf};

const READ_EVERY: Duration = Duration::from_secs(2);
/// The service starts some minutes after Windows, and then can be asked for its version.
const LOOK_EVERY: Duration = Duration::from_secs(120);

/// The app offers to update a service that is older than this. Raise it only for a change that is worth asking an
/// administrator for: see `docs/releasing.md`.
const WORTH_ASKING: &str = "8.7.0";

/// A version that is missing or cannot be read counts as older.
fn is_older(version: Option<&str>, than: &str) -> bool {
    version.and_then(Version::parse) < Version::parse(than)
}

/// Offers to update the service too, once for each [`WORTH_ASKING`].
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
        if !is_older(Some(offered), WORTH_ASKING) || beside().is_none() {
            self.done = true;
        } else {
            self.look.start(ctx, || Ok(read()));
        }
    }

    fn found(&mut self, live: &Live) {
        self.done = true;
        self.open = is_older(live.version.as_deref(), WORTH_ASKING);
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

/// What is known of the service.
#[derive(Default, Clone)]
struct Status {
    state: Option<State>,
    /// What it does. `None` without a service.
    options: Option<Options>,
    live: Option<Live>,
    /// How large its history is.
    size: Option<u64>,
}

impl Status {
    fn read() -> Self {
        Self {
            state: state(),
            options: options(),
            live: read(),
            size: resourcemon_storage::background()
                .and_then(|folder| resourcemon_storage::size(&folder)),
        }
    }
}

#[derive(Default)]
pub struct ServicePage {
    reading: Task<Status>,
    read_at: Option<Instant>,
    status: Option<Status>,
    /// What the user chose here and has not applied yet.
    draft: Option<Options>,
    changing: Task<Change>,
    /// The changes that keep and delete its history, while the user is asked which one.
    asking: Option<[Change; 2]>,
    problem: Option<String>,
}

impl ServicePage {
    /// Whether the service runs, once that is known.
    pub fn runs(&self) -> Option<bool> {
        let state = self.status.as_ref()?.state;
        state.map(|state| state == State::Running)
    }

    /// Whether closing Preferences would drop what the user chose for a service that is there.
    pub fn pending(&self) -> bool {
        let installed = self.status.as_ref().and_then(|status| status.options);
        installed.is_some() && self.draft.is_some_and(|draft| Some(draft) != installed)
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
                if let Ok(Change::Set { options, .. }) = done {
                    self.draft = None;
                    // Until it is read again, which takes a moment.
                    if let Some(status) = &mut self.status {
                        status.options = Some(options);
                    }
                }
                self.problem = done.err();
                // An answer from before the change must not count.
                self.reading = Task::default();
                self.read_at = None;
            }
            None if self.changing.running() => {}
            None => {
                let due = self.read_at.is_none_or(|at| at.elapsed() >= READ_EVERY);
                if due && !self.reading.running() && !cfg!(test) {
                    self.read_at = Some(Instant::now());
                    self.reading.start(ctx, || Ok(Status::read()));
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
        let status = self.status.clone().unwrap_or_default();
        let known = status.state.filter(|_| !self.changing.running());
        let mut change = None;
        ui.add_enabled_ui(known.is_some(), |ui| {
            self.state(ui, &status, &mut change);
            // Without them, applying would change what cannot be shown.
            if status.state == Some(State::Missing) || status.options.is_some() {
                // Another question is about them as they are.
                ui.add_enabled_ui(self.asking.is_none(), |ui| {
                    self.options(ui, &status, &mut change);
                });
            }
            ui.add_space(12.0);
            if let Some(changes) = self.asking {
                ui.label(tr(
                    "Also delete what the service recorded? This cannot be undone.",
                ));
                ui.horizontal(|ui| {
                    let names = [tr("Keep the history"), tr("Delete the history")];
                    for (name, choice) in names.into_iter().zip(changes) {
                        if tinted(ui, |ui| ui.button(name)).clicked() {
                            change = Some(choice);
                            self.asking = None;
                        }
                    }
                    if drawn_button(ui, true, tr("Cancel"), pictures::cancel).clicked() {
                        self.asking = None;
                    }
                });
            } else if status.state != Some(State::Missing) {
                ui.horizontal(|ui| {
                    if tinted(ui, |ui| ui.button(tr("Update or repair…"))).clicked() {
                        change = Some(Change::Install);
                    }
                    if tinted(ui, |ui| ui.button(tr("Remove the service…"))).clicked() {
                        self.asking = Some([Change::Remove, Change::RemoveWithHistory]);
                    }
                });
            }
        });
        if let Some(change) = change {
            self.problem = None;
            let work = move || ask(change).map(|()| change);
            self.changing.start(ui.ctx(), work);
        }
        ui.add_space(8.0);
        let note = tr(
            "Windows asks for the permission of an administrator. Only your Windows account can read what the \
            service records. Its files are in the folder ResourceMon Background below Program Files.",
        );
        ui.label(RichText::new(note).small().weak());
    }

    /// Whether it runs, what it says, and the button that starts or stops it.
    fn state(&self, ui: &mut Ui, status: &Status, change: &mut Option<Change>) {
        let text = match status.state {
            _ if self.changing.running() => tr("Waiting for Windows…"),
            Some(State::Running) => tr("The service runs."),
            Some(State::Stopped) => tr("The service is installed, but does not run."),
            Some(State::Missing) => tr("The service is not installed."),
            None => tr("Not known yet whether the service is installed."),
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(text).font(theme::semibold(14.0)));
            let (name, other) = match status.state {
                Some(State::Running) => (tr("Stop the service…"), Change::Stop),
                Some(State::Stopped) => (tr("Start the service…"), Change::Start),
                _ => return,
            };
            ui.add_space(6.0);
            if tinted(ui, |ui| ui.button(name)).clicked() {
                *change = Some(other);
            }
        });
        if status.state == Some(State::Stopped) {
            fields::note(
                ui,
                tr("Its readings are missing until you start it. What it recorded is kept."),
            );
        }
        if let Some(live) = &status.live {
            let counted = live.traffic.as_ref().map(std::collections::HashMap::len);
            let mut facts = Vec::new();
            if is_older(live.version.as_deref(), env!("CARGO_PKG_VERSION")) {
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
    }

    /// What it does, and the button that applies all of that at once, because Windows asks each time.
    fn options(&mut self, ui: &mut Ui, status: &Status, change: &mut Option<Change>) {
        let installed = status.options;
        let mut chosen = self.draft.or(installed).unwrap_or_default();
        fields::heading(ui, tr("What the service does"));
        for (label, about, on) in [
            (
                tr("Count network use by program"),
                tr(
                    "Shows what each program receives and sends over the network, and saves it by the hour. It counts bytes and does not look at addresses or contents.",
                ),
                &mut chosen.network,
            ),
            (
                tr("Count disk use by program"),
                tr(
                    "Tells in History which programs used a disk. It does not look at names of files.",
                ),
                &mut chosen.disks,
            ),
            (
                tr("Read temperatures, power and fans"),
                tr(
                    "Reads the temperature and power of the processor, and the sensors of many motherboards, if the PawnIO driver is installed.",
                ),
                &mut chosen.sensors,
            ),
            (
                tr("Record history while ResourceMon is closed"),
                tr(
                    "Records resource trends and usage by program while ResourceMon is closed, and the last hour in detail.",
                ),
                &mut chosen.record,
            ),
        ] {
            fields::toggle(ui, label, about, on);
        }
        if chosen.record {
            for (name, days, choices) in [
                (
                    tr("Keep resource trends for"),
                    &mut chosen.trend_days,
                    TREND_DAYS,
                ),
                (
                    tr("Keep usage by program for"),
                    &mut chosen.usage_days,
                    USAGE_DAYS,
                ),
            ] {
                fields::choice(ui, name, "", |ui| fields::days(ui, name, days, &choices));
            }
            fields::toggle(
                ui,
                tr("Keep programs of spikes"),
                tr(
                    "Saves the seconds around spikes and freezes for as long as the trends, with the names of the busiest programs of everyone who uses this computer. The service cannot see which apps do not respond. Turning this off deletes what was saved.",
                ),
                &mut chosen.spikes,
            );
            fields::toggle(
                ui,
                tr("Keep programs by minute"),
                tr(
                    "Saves the names of the busiest programs of every minute for as long as the trends, also those of everyone else who uses this computer. Turning this off deletes what was saved.",
                ),
                &mut chosen.minutes,
            );
            let kept = Kept {
                trends: chosen.trend_days,
                usage: chosen.usage_days,
                spikes: if chosen.spikes { chosen.trend_days } else { 0 },
                minutes: if chosen.minutes { chosen.trend_days } else { 0 },
                ..Default::default()
            };
            fields::size(ui, status.size, kept);
        }
        fields::toggle(
            ui,
            tr("Start the service with Windows"),
            tr(
                "When this is off, the service runs only after you start it here, until Windows restarts.",
            ),
            &mut chosen.automatic,
        );
        self.draft = Some(chosen).filter(|chosen| *chosen != installed.unwrap_or_default());
        if installed.is_some() && self.draft.is_none() {
            return;
        }
        ui.add_space(8.0);
        if !chosen.any() {
            ui.label(tr("Nothing is left for the service to do. Choose something, or do without the service."));
        } else if installed.is_some() {
            ui.label(tr(
                "These changes are not applied yet. The service starts anew with them if it runs.",
            ));
        }
        ui.horizontal(|ui| {
            let name = if installed.is_some() {
                tr("Apply…")
            } else {
                tr("Install the service…")
            };
            let apply = ui.add_enabled_ui(chosen.any(), |ui| tinted(ui, |ui| ui.button(name)));
            if apply.inner.clicked() {
                let set = |forget| Change::Set {
                    options: chosen,
                    forget,
                };
                if installed.is_some_and(|before| before.record) && !chosen.record {
                    self.asking = Some([set(false), set(true)]);
                } else {
                    *change = Some(set(false));
                }
            }
            if installed.is_some() && ui.button(tr("Undo")).clicked() {
                self.draft = None;
            }
        });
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
        for (version, older) in [
            (None, true),
            (Some(""), true),
            (Some("7.9.12"), true),
            (Some("7.10.0"), false),
            (Some("99.0.0"), false),
        ] {
            assert_eq!(is_older(version, "7.10.0"), older, "{version:?}");
        }
        // Otherwise an update would not help, and the app would ask at each start.
        assert!(Version::parse(WORTH_ASKING).is_some_and(|version| version <= Version::current()));
        let mut offer = Offer::default();
        offer.found(&Live::default());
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
            status: Some(Status {
                state: Some(State::Running),
                options: Some(Options::default()),
                live: Some(live),
                size: Some(13 << 20),
            }),
            ..Default::default()
        };
        let mut ready = false;
        let mut harness = Harness::builder()
            .with_size(eframe::egui::vec2(800.0, 900.0))
            .build_ui_state(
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
        harness.get_by_label_contains("Saved history uses 13.0 MiB now. About 42.0 MiB");
        assert!(harness.query_by_label("Delete the history").is_none());
        harness.get_by_label("Remove the service…").click();
        harness.run_steps(2);
        harness.get_by_label("Delete the history");
        harness.get_by_label("Cancel").click();
        harness.run_steps(2);
        assert!(harness.state().asking.is_none() && !harness.state().changing.running());
        harness.get_by_label("Stop the service…");
        assert!(harness.query_by_label("Apply…").is_none() && !harness.state().pending());

        // Changes wait until they are applied, and can be taken back.
        harness
            .get_by_label("Record history while ResourceMon is closed")
            .click();
        harness.run_steps(2);
        assert!(harness.state().pending());
        assert!(
            harness
                .query_by_label_contains("Saved history uses")
                .is_none()
        );
        harness.get_by_label("Undo").click();
        harness.run_steps(2);
        assert!(!harness.state().pending());
        harness
            .get_by_label("Record history while ResourceMon is closed")
            .click();
        harness.run_steps(2);
        harness.get_by_label("Apply…").click();
        harness.run_steps(2);
        harness.get_by_label("Delete the history");
        let chosen = Options {
            record: false,
            ..Options::default()
        };
        let set = |forget| Change::Set {
            options: chosen,
            forget,
        };
        assert_eq!(harness.state().asking, Some([set(false), set(true)]));
        // The question is about these, so they wait for its answer.
        harness.get_by_label("Count disk use by program").click();
        harness.run_steps(2);
        assert_eq!(harness.state().draft, Some(chosen));
        // It was applied.
        harness.state_mut().asking = None;
        harness.state_mut().changing = Task::done(Ok(set(false)));
        let ctx = harness.ctx.clone();
        harness.state_mut().follow(&ctx);
        harness.run_steps(2);
        let state = harness.state();
        assert_eq!(state.status.as_ref().unwrap().options, Some(chosen));
        assert!(!state.pending() && state.problem.is_none());

        // A service without anything to do makes no sense.
        for name in [
            "Count network use by program",
            "Count disk use by program",
            "Read temperatures, power and fans",
        ] {
            harness.get_by_label(name).click();
            harness.run_steps(2);
        }
        harness.get_by_label_contains("Nothing is left for the service to do.");
        harness.get_by_label("Apply…").click();
        harness.run_steps(2);
        assert!(!harness.state().changing.running());
        harness.get_by_label("Undo").click();
        harness.state_mut().status.as_mut().unwrap().state = Some(State::Stopped);
        harness.run_steps(2);
        harness.get_by_label("Start the service…");

        harness.state_mut().status = Some(Status {
            state: Some(State::Missing),
            ..Status::default()
        });
        harness.run_steps(2);
        harness.get_by_label("Install the service…");
        assert!(harness.query_by_label("Remove the service…").is_none());
    }
}
