//! Tells at the first start what is recorded, as nobody looks for that before it is missing.

use eframe::egui::{Context, Id, RichText, ScrollArea, Ui};
#[cfg(windows)]
use resourcemon_core::Events;

#[cfg(windows)]
use crate::{background::Task, preferences::NAME, reliability::summary};
use crate::{
    dialog,
    lang::tr,
    pictures,
    settings::Monitoring,
    theme,
    widgets::{Check, drawn_button},
};

/// Whether the background service records now. Tests must not depend on that of this computer.
fn service_records() -> bool {
    #[cfg(all(windows, not(test)))]
    {
        use resourcemon_collectors::background::{State, options, state};
        state() == Some(State::Running) && options().is_some_and(|options| options.record)
    }
    #[cfg(not(all(windows, not(test))))]
    false
}

/// What the user chose.
pub struct Answer {
    pub spikes: bool,
    /// Whether the programs of each minute are kept.
    pub minutes: bool,
    /// Whether to go on with the background service.
    #[cfg(windows)]
    pub service: bool,
}

/// Problems that Windows wrote down before there was a ResourceMon.
#[cfg(windows)]
#[derive(Default)]
struct Before {
    asked: bool,
    reading: Task<Events>,
    lines: Vec<String>,
}

#[cfg(windows)]
impl Before {
    /// How many days back, and how many lines.
    const DAYS: u32 = 30;
    const LINES: usize = 3;

    fn show(&mut self, ui: &mut Ui) {
        // Tests must not depend on the logs of this computer.
        if !std::mem::replace(&mut self.asked, true) && !cfg!(test) {
            self.reading.start(ui.ctx(), || {
                let days = Self::DAYS * resourcemon_monitor::dates::DAY;
                let events = resourcemon_collectors::events(days, std::time::Duration::ZERO);
                Ok(events.unwrap_or_default())
            });
        }
        if let Some(Ok(events)) = self.reading.take() {
            self.lines = summary(&events, Self::LINES);
        }
        if self.lines.is_empty() {
            return;
        }
        ui.add_space(12.0);
        ui.label(tr("Windows wrote down these problems in the last 30 days:"));
        for line in &self.lines {
            ui.add(eframe::egui::Label::new(RichText::new(line).strong()).truncate());
        }
        let more = tr("History has all of them, under Reliability.");
        ui.label(RichText::new(more).small().weak());
    }
}

pub struct Welcome {
    #[cfg(windows)]
    before: Before,
    spikes: bool,
    minutes: bool,
    /// Whether the background service records too.
    service: bool,
    /// Whether the app starts at sign-in, now and as chosen.
    #[cfg(windows)]
    sign_in: [bool; 2],
    #[cfg(windows)]
    problem: Option<String>,
}

impl Welcome {
    pub fn new(settings: &Monitoring) -> Self {
        Self {
            #[cfg(windows)]
            before: Before::default(),
            spikes: settings.keep_spikes,
            minutes: settings.keep_minutes,
            service: service_records(),
            #[cfg(windows)]
            sign_in: [resourcemon_collectors::starts_itself(NAME); 2],
            #[cfg(windows)]
            problem: None,
        }
    }

    /// Stays until a button is chosen: closing it some other way would not be an answer.
    pub fn show(&mut self, ctx: &Context) -> Option<Answer> {
        let modal = dialog::modal(ctx, Id::unique("what is recorded"));
        modal.show(ctx, |ui| self.ask(ui)).inner
    }

    fn ask(&mut self, ui: &mut Ui) -> Option<Answer> {
        ui.set_width(440.0);
        // The button below must stay in reach in the smallest window, because nothing else closes this.
        let most = (ui.ctx().content_rect().height() - 120.0).max(120.0);
        ScrollArea::vertical()
            .max_height(most)
            .show(ui, |ui| self.choices(ui));
        ui.add_space(8.0);
        self.buttons(ui)
    }

    fn choices(&mut self, ui: &mut Ui) {
        let title = tr("What ResourceMon remembers");
        ui.label(RichText::new(title).font(theme::semibold(18.0)));
        ui.add_space(8.0);
        ui.label(if self.service {
            tr("ResourceMon records while it is open, and the background service while it is closed.")
        } else {
            tr("ResourceMon records only while it is open. It cannot tell you later what happened while it was closed.")
        });
        #[cfg(windows)]
        self.before.show(ui);
        let small = |ui: &mut Ui, text: &str| ui.label(RichText::new(text).small().weak());
        ui.add_space(12.0);
        ui.add(Check::new(&mut self.spikes, tr("Keep programs of spikes")));
        small(
            ui,
            tr(
                "Saves the names of the busiest programs around each peak and freeze on this computer, so that you can still see tomorrow what was busy. They are not sent anywhere.",
            ),
        );
        ui.add_space(8.0);
        ui.add(Check::new(&mut self.minutes, tr("Keep programs by minute")));
        small(
            ui,
            tr(
                "Saves the names of the busiest programs of every minute on this computer, for up to 7 days. This also shows when you used each of them. They are not sent anywhere.",
            ),
        );
        #[cfg(windows)]
        {
            ui.add_space(8.0);
            let name = tr("Start when I sign in to Windows");
            ui.add(Check::new(&mut self.sign_in[1], name));
            small(
                ui,
                tr("Only for you, and visible in the settings of Windows."),
            );
            if let Some(problem) = &self.problem {
                ui.label(RichText::new(problem).color(theme::palette(ui).critical));
            }
        }
        ui.add_space(12.0);
        small(ui, tr("You can change this later in Preferences."));
    }

    fn buttons(&mut self, ui: &mut Ui) -> Option<Answer> {
        ui.horizontal(|ui| {
            let save = drawn_button(ui, true, tr("Save"), pictures::save);
            if ui.memory(|memory| memory.focused().is_none()) {
                save.request_focus();
            }
            #[cfg(windows)]
            {
                let offered =
                    !self.service && resourcemon_collectors::background::beside().is_some();
                let service = offered
                    && drawn_button(
                        ui,
                        true,
                        tr("Save and set up the service…"),
                        pictures::service,
                    )
                    .clicked();
                let answered = (save.clicked() || service) && self.save_sign_in();
                answered.then_some(Answer {
                    spikes: self.spikes,
                    minutes: self.minutes,
                    service,
                })
            }
            #[cfg(not(windows))]
            save.clicked().then_some(Answer {
                spikes: self.spikes,
                minutes: self.minutes,
            })
        })
        .inner
    }

    #[cfg(windows)]
    fn save_sign_in(&mut self) -> bool {
        let [before, now] = self.sign_in;
        if before == now {
            return true;
        }
        let Err(error) = resourcemon_collectors::start_itself(NAME, now) else {
            return true;
        };
        self.sign_in = [before; 2];
        self.problem = Some(crate::tf!("Windows did not allow this: {error}", error));
        false
    }
}

#[cfg(all(test, windows))]
mod tests {
    use egui_kittest::{Harness, kittest::Queryable};
    use resourcemon_core::{Event, EventKind};

    use super::*;

    #[test]
    fn problems_from_before_are_told_at_the_first_start() {
        let event = Event {
            time: std::time::SystemTime::now(),
            kind: EventKind::LostPower,
            source: String::new(),
            id: 0,
            failure: None,
        };
        let events = Events {
            list: vec![event],
            ..Default::default()
        };
        let mut welcome = Welcome::new(&Monitoring::default());
        let mut styled = false;
        let show = move |ui: &mut Ui, welcome: &mut Welcome| {
            if !std::mem::replace(&mut styled, true) {
                theme::install_fonts(ui.ctx());
                return;
            }
            welcome.ask(ui);
        };
        let mut harness = Harness::new_ui_state(show, {
            welcome.before.reading = Task::done(Ok(Events::default()));
            welcome
        });
        harness.run();
        let title = "Windows wrote down these problems in the last 30 days:";
        assert!(harness.query_by_label(title).is_none(), "there are none");
        harness.state_mut().before.reading = Task::done(Ok(events));
        harness.run();
        harness.get_by_label(title);
        harness.get_by_label_contains("Unexpected shutdown");
    }

    #[test]
    fn the_smallest_window_shows_the_button_in_every_language() {
        let ctx = Context::default();
        let size = crate::settings::MIN_WINDOW.into();
        let window = eframe::egui::Rect::from_min_size(Default::default(), size);
        let run = |draw: &mut dyn FnMut(&mut Ui)| {
            let input = eframe::egui::RawInput {
                screen_rect: Some(window),
                ..Default::default()
            };
            ctx.run_ui(input, draw).textures_delta.clear();
        };
        run(&mut |ui| theme::install_fonts(ui.ctx()));
        for (language, _) in crate::lang::LANGUAGES {
            let mut welcome = Welcome::new(&Monitoring::default());
            welcome.before.reading = Task::done(Ok(Events::default()));
            let mut shown = window;
            // It takes a few frames until it has its size and its place.
            for _ in 0..5 {
                run(&mut |ui| {
                    crate::lang::choose(language);
                    let modal = dialog::modal(ui.ctx(), Id::unique("what is recorded"));
                    shown = modal.show(ui.ctx(), |ui| welcome.ask(ui)).response.rect;
                });
            }
            assert!(window.contains_rect(shown), "{language}: {shown}");
            assert!(shown.height() > 300.0, "{language}: {shown}");
        }
    }
}
