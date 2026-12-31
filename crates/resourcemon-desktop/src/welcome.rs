//! Tells at the first start what is recorded, as nobody looks for that before it is missing.

use eframe::egui::{Context, Id, RichText, Ui};

#[cfg(windows)]
use crate::preferences::NAME;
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
    /// Whether to go on with the background service.
    #[cfg(windows)]
    pub service: bool,
}

pub struct Welcome {
    spikes: bool,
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
            spikes: settings.keep_spikes,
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
        let title = tr("What ResourceMon remembers");
        ui.label(RichText::new(title).font(theme::semibold(18.0)));
        ui.add_space(8.0);
        ui.label(if self.service {
            tr("ResourceMon records while it is open, and the background service while it is closed.")
        } else {
            tr("ResourceMon records only while it is open. It cannot tell you later what happened while it was closed.")
        });
        let small = |ui: &mut Ui, text: &str| ui.label(RichText::new(text).small().weak());
        ui.add_space(12.0);
        ui.add(Check::new(&mut self.spikes, tr("Keep programs of spikes")));
        small(
            ui,
            tr(
                "Saves the names of the busiest programs around each peak on this computer, so that you can still see tomorrow what was busy. They are not sent anywhere.",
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
        ui.add_space(8.0);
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
                    service,
                })
            }
            #[cfg(not(windows))]
            save.clicked().then_some(Answer {
                spikes: self.spikes,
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
