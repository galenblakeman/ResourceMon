//! Ask AI in Preferences: the provider, its model and its key.

use eframe::egui::{Button, RichText, TextEdit, Ui, vec2};

use super::{
    Ask, Provider, keys,
    provider::{Client, NeedsKey},
};
use crate::{
    background::Task,
    fields::{choice, select},
    theme,
    widgets::{Check, tinted},
};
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
    /// Whether the name of the model is typed rather than chosen.
    by_hand: bool,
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
        ui.horizontal(|ui| {
            ui.add(Check::new(&mut ask.on, tr("Turn on Ask AI")));
            ui.add_space(24.0);
            ui.add(Check::new(&mut ask.show_tokens, tr("Show token usage")));
        });
        ui.add_space(8.0);
        let before = ask.provider;
        choice(ui, tr("Provider"), "", |ui| {
            select(ui, tr("Provider"), ask.provider.name().into(), |ui| {
                for (cloud, title) in [(true, tr("Cloud")), (false, tr("Local"))] {
                    ui.weak(title);
                    for provider in Provider::ALL {
                        if provider.is_cloud() == cloud {
                            ui.selectable_value(&mut ask.provider, provider, provider.name());
                        }
                    }
                }
            });
        });
        let provider = ask.provider;
        if provider != before {
            self.typed.clear();
            self.problem = None;
            self.by_hand = false;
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
            choice(ui, tr("Address"), "", |ui| {
                let field = TextEdit::singleline(&mut connection.address)
                    .hint_text(provider.address())
                    .char_limit(200)
                    .desired_width(ui.available_width() - 8.0);
                ui.add(field).accessible_name(tr("Address"));
            });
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
        let mut change = None;
        ui.weak(tr("API key"));
        // Keys are long, so the field has the whole width.
        let field = TextEdit::singleline(&mut self.typed)
            .password(true)
            .margin(vec2(8.0, 6.0))
            .desired_width(f32::INFINITY);
        ui.add(field).accessible_name(tr("API key"));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let ready = !self.typed.trim().is_empty() && !self.looking.running();
            let save = Button::new(tr("Save key")).min_size(vec2(0.0, 28.0));
            if tinted(ui, |ui| ui.add_enabled(ready, save)).clicked() {
                change = Some(Some(std::mem::take(&mut self.typed)));
            }
            let remove = Button::new(tr("Remove key")).min_size(vec2(0.0, 28.0));
            if saved && tinted(ui, |ui| ui.add(remove)).clicked() {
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
        let models = self.models.as_ref().filter(|(known, _)| *known == place);
        let models = models.map(|(_, models)| models.as_slice());
        let recommended = match models {
            Some(models) => provider.recommended(models),
            None => Some(provider.model()).filter(|model| !model.is_empty()),
        };
        let shown = |model: &str| {
            if Some(model) == recommended {
                tf!("{model} (Recommended)", model)
            } else {
                model.to_owned()
            }
        };
        // Without a choice, it is the usual one.
        let current = if connection.model.is_empty() {
            provider.model().to_owned()
        } else {
            connection.model.clone()
        };
        let by_hand = self.by_hand;
        choice(ui, tr("Model"), "", |ui| {
            if by_hand {
                let field = TextEdit::singleline(&mut connection.model)
                    .hint_text(provider.model())
                    .char_limit(256)
                    .desired_width(ui.available_width() - 8.0);
                ui.add(field).accessible_name(tr("Model"));
                return;
            }
            let selected = if current.is_empty() {
                tr("Load models to see them").into()
            } else {
                shown(&current)
            };
            select(ui, tr("Model"), selected, |ui| {
                let models = models.unwrap_or_default().iter().map(String::as_str);
                let others = models.filter(|model| Some(*model) != recommended);
                let mut all: Vec<&str> = recommended.into_iter().chain(others).collect();
                if !current.is_empty() && !all.contains(&&*current) {
                    all.insert(0, &current);
                }
                for model in all {
                    if ui
                        .selectable_label(*model == current, shown(model))
                        .clicked()
                    {
                        connection.model = model.into();
                    }
                }
            });
        });
        ui.horizontal(|ui| {
            let ready = !self.loading.running();
            if tinted(ui, |ui| {
                ui.add_enabled(ready, Button::new(tr("Load models")))
            })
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
            let other = if by_hand {
                tr("Choose from the list")
            } else {
                tr("Enter the name of a model")
            };
            if ui.link(other).clicked() {
                self.by_hand = !by_hand;
            }
        });
        if let Some(models) = models {
            if models.is_empty() {
                ui.label(tr(
                    "There are no models yet. Load one in the program first.",
                ));
            } else if !current.is_empty() && !models.contains(&current) {
                ui.label(tr("The chosen model is missing from the list."));
            }
        }
        let note = match provider {
            Provider::Claude if current == "claude-opus-5-6" => tr(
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

#[cfg(test)]
mod tests {
    use egui_kittest::{Harness, kittest::Queryable};

    use super::*;

    /// A provider without a key, so that no store of passwords is asked.
    #[test]
    fn a_model_comes_from_the_list_or_is_typed() {
        let mut ask = Ask {
            provider: Provider::Ollama,
            ..Default::default()
        };
        let address = Provider::Ollama.checked(&ask.connection().address).unwrap();
        let place = (Provider::Ollama, address);
        let model = |ask: &mut Ask, name: &str| {
            let connection = ask.connections.entry(Provider::Ollama).or_default();
            connection.model = name.into();
        };
        model(&mut ask, "mine");
        let page = AskPage {
            models: Some((place.clone(), vec!["other".into()])),
            ..Default::default()
        };
        let mut harness = Harness::builder()
            .with_size(vec2(600.0, 700.0))
            .build_ui_state(
                |ui, (page, ask): &mut (AskPage, Ask)| page.show(ui, ask),
                (page, ask),
            );
        harness.run();
        harness.get_by_label("The chosen model is missing from the list.");
        harness
            .get_by_role_and_label(eframe::egui::Role::ComboBox, "Model")
            .click();
        harness.run();
        harness.get_by_label("other").click();
        harness.run();
        assert_eq!(harness.state().1.connection().model, "other");
        assert!(harness.query_by_label_contains("is missing from").is_none());

        harness.get_by_label("Enter the name of a model").click();
        harness.run();
        assert!(harness.state().0.by_hand);
        harness.get_by_label("Choose from the list").click();
        harness.run();
        assert!(!harness.state().0.by_hand);

        let (page, ask) = harness.state_mut();
        page.models = Some((place, Vec::new()));
        model(ask, "");
        harness.run();
        harness.get_by_label("There are no models yet. Load one in the program first.");
        harness.state_mut().0.models = None;
        harness.run();
        assert!(
            harness
                .query_by_label_contains("There are no models")
                .is_none()
        );
    }
}
