//! Ask AI in Preferences: the provider, its model and its key.

use eframe::egui::{Button, RichText, TextEdit, Ui};

use super::{
    Ask, Provider, keys,
    provider::{Client, NeedsKey},
};
use crate::{background::Task, theme, widgets::select};
use crate::{lang::tr, tf};

/// A provider and its address, which a key belongs to.
type Place = (Provider, String);

#[derive(Default)]
pub struct AskPage {
    /// Only until it is saved in the store of the system.
    typed: String,
    /// Whether there is a key, once known.
    stored: Option<(Place, Result<bool, String>)>,
    looking: Task<(Place, Result<bool, String>)>,
    loading: Task<(Place, Vec<String>)>,
    models: Option<(Place, Vec<String>)>,
    problem: Option<String>,
}

impl AskPage {
    /// Whether a key was typed and not saved.
    pub fn typing(&self) -> bool {
        !self.typed.trim().is_empty()
    }

    pub fn show(&mut self, ui: &mut Ui, ask: &mut Ask) {
        if let Some(Ok(found)) = self.looking.take() {
            self.stored = Some(found);
        }
        match self.loading.take() {
            Some(Ok(found)) => self.models = Some(found),
            Some(Err(problem)) => self.problem = Some(problem),
            None => {}
        }
        ui.label(
            tr("Ask questions about this computer in a panel beside the dashboard. Answers come from the provider you choose here."),
        );
        ui.add_space(8.0);
        ui.checkbox(&mut ask.on, tr("Turn on Ask AI"));
        ui.add_space(8.0);
        let before = ask.provider;
        ui.horizontal(|ui| {
            ui.label(tr("Provider"));
            select(ui, tr("Provider"), ask.provider.name().into(), |ui| {
                for provider in Provider::ALL {
                    ui.selectable_value(&mut ask.provider, provider, provider.name());
                }
            });
        });
        let provider = ask.provider;
        if provider != before {
            self.typed.clear();
            self.problem = None;
        }
        let note = if provider.is_cloud() {
            tf!(
                "Your questions, the chat and the readings you allow go to {name}, which bills them to your API key. Readings can contain names of programs, devices and addresses, but never command lines or user names.",
                name = provider.name()
            )
        } else {
            tf!(
                "{name} runs on this computer. ResourceMon sends nothing to the internet for it.",
                name = provider.name()
            )
        };
        ui.label(RichText::new(note).small().weak());
        ui.hyperlink_to(
            if provider.is_cloud() {
                tr("Get an API key")
            } else {
                tr("Get the program")
            },
            provider.site(),
        );
        ui.add_space(12.0);
        if !provider.is_cloud() {
            let connection = ask.connections.entry(provider).or_default();
            ui.label(tr("Address"));
            let field = TextEdit::singleline(&mut connection.address)
                .hint_text(provider.address())
                .char_limit(200)
                .desired_width(360.0);
            ui.add(field).accessible_name(tr("Address"));
            ui.add_space(8.0);
        }
        let connection = ask.connection();
        match provider.checked(&connection.address) {
            Ok(address) => {
                let place = (provider, address);
                if provider.needs_key() != NeedsKey::No {
                    self.key(ui, &place);
                }
                self.model(ui, ask, place);
            }
            Err(problem) => {
                ui.colored_label(theme::palette(ui).critical, problem);
            }
        }
        if let Some(problem) = &self.problem {
            ui.add_space(8.0);
            ui.colored_label(theme::palette(ui).critical, problem);
        }
    }

    fn key(&mut self, ui: &mut Ui, place: &Place) {
        if self.stored.as_ref().is_none_or(|(known, _)| known != place)
            && !self.looking.running()
            && !cfg!(test)
        {
            let place = place.clone();
            self.looking.start(ui.ctx(), move || {
                let key = keys::read(place.0, &place.1);
                Ok((place, key.map(|key| key.is_some())))
            });
        }
        let known = self.stored.as_ref().filter(|(known, _)| known == place);
        let state = match known.map(|(_, state)| state) {
            None => tr("Looking for a saved key…").to_owned(),
            Some(Ok(true)) => tr("A key is saved.").into(),
            Some(Ok(false)) if place.0.needs_key() == NeedsKey::Maybe => {
                tr("No key is saved. It is only needed if the server asks for one.").into()
            }
            Some(Ok(false)) => tr("No key is saved.").into(),
            Some(Err(problem)) => problem.clone(),
        };
        let saved = known.is_some_and(|(_, state)| *state == Ok(true));
        ui.label(tr("API key"));
        let mut change = None;
        ui.horizontal(|ui| {
            let field = TextEdit::singleline(&mut self.typed)
                .password(true)
                .desired_width(280.0);
            ui.add(field).accessible_name(tr("API key"));
            let ready = !self.typed.trim().is_empty() && !self.looking.running();
            if ui.add_enabled(ready, Button::new(tr("Save key"))).clicked() {
                change = Some(Some(std::mem::take(&mut self.typed)));
            }
            if saved && ui.button(tr("Remove key")).clicked() {
                change = Some(None);
            }
        });
        let note = tr(
            "The key is kept in this system's store for passwords, not in the settings. Save key and Remove key work at once.",
        );
        ui.label(RichText::new(format!("{state} {note}")).small().weak());
        ui.add_space(8.0);
        if let Some(key) = change {
            self.problem = None;
            let place = place.clone();
            self.looking.start(ui.ctx(), move || {
                let (provider, address) = &place;
                let state = match key {
                    Some(key) => keys::save(*provider, address, &key).map(|()| true),
                    None => keys::remove(*provider, address).map(|()| false),
                };
                Ok((place, state))
            });
        }
    }

    fn model(&mut self, ui: &mut Ui, ask: &mut Ask, place: Place) {
        let provider = place.0;
        let connection = ask.connections.entry(provider).or_default();
        ui.label(tr("Model"));
        ui.horizontal(|ui| {
            let hint = match provider.model() {
                "" => tr("Load the list, or type a name"),
                model => model,
            };
            let field = TextEdit::singleline(&mut connection.model)
                .hint_text(hint)
                .char_limit(256)
                .desired_width(280.0);
            ui.add(field).accessible_name(tr("Model"));
            let ready = !self.loading.running();
            if ui
                .add_enabled(ready, Button::new(tr("Load models")))
                .clicked()
            {
                self.problem = None;
                let place = place.clone();
                let connection = super::Connection {
                    address: place.1.clone(),
                    model: String::new(),
                };
                self.loading.start(ui.ctx(), move || {
                    let key = match provider.needs_key() {
                        NeedsKey::No => None,
                        _ => keys::read(provider, &place.1)?,
                    };
                    let models = Client::new(provider, &connection, key)?.models()?;
                    Ok((place, models))
                });
            }
            if self.loading.running() {
                ui.spinner();
            }
        });
        if let Some((_, models)) = self.models.as_ref().filter(|(known, _)| *known == place) {
            if models.is_empty() {
                ui.label(tr(
                    "There are no models yet. Load one in the program first.",
                ));
            } else {
                let name = tr("Models found");
                select(
                    ui,
                    name,
                    tf!("{count} models found", count = models.len()),
                    |ui| {
                        for model in models {
                            ui.selectable_value(&mut connection.model, model.clone(), model);
                        }
                    },
                );
            }
        }
        let note = match provider {
            Provider::Claude => tr(
                "Claude Opus 5.6 only works for organizations that let Anthropic keep requests for 30 days. Others can choose claude-opus-5-5.",
            ),
            _ if !provider.is_cloud() => tr(
                "The model has to support tools to read this computer. Larger ones answer better.",
            ),
            _ => "",
        };
        ui.label(RichText::new(note).small().weak());
    }
}
