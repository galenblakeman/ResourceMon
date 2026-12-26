//! The panel beside the dashboard: the chat, what is about to be sent, and earlier chats.

use std::{
    path::{Path, PathBuf},
    time::SystemTime,
};

use eframe::egui::{
    self, Align, Button, Frame, Key, KeyboardShortcut, Label, Layout, Modifiers, Panel, RichText,
    ScrollArea, Stroke, TextEdit, Ui, vec2,
};
use resourcemon_core::{History, Rule, milliseconds};
use resourcemon_monitor::{format, measures};
use serde_json::{Value, json};

use super::{
    Ask, Connection, Data, Provider,
    chats::{self, Chat, MAX_TURNS, Turn},
    provider::Tokens,
    suggestions,
    talk::{Event, Question, REFUSED, Reading, Talk},
    text,
};
use crate::{captures, pictures, resources::Devices, theme, widgets::picture_button};
use crate::{
    lang::{mark, tr},
    tf,
};

pub const MIN_WIDTH: f32 = 280.0;
pub const MAX_WIDTH: f32 = 900.0;
const MAX_QUESTION: usize = 4_000;
/// A longer conversation goes on from its plain text, without the readings.
const MAX_SENT: usize = 400_000;
const SEND: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::Enter);
/// As far back as the tools look into the readings of the last minutes.
const EARLIER: f64 = 300.0;

const SUGGESTIONS: [&str; 4] = [
    mark("Why is my computer slow right now?"),
    mark("What uses the most memory?"),
    mark("What was busy in the last 5 minutes?"),
    mark("Is anything wrong with this computer?"),
];

/// What the main window has to do.
pub enum Asked {
    Preferences,
    Rule(Rule),
}

/// What the panel needs from the main window.
pub struct Around<'a> {
    pub ask: &'a mut Ask,
    pub settings: Option<&'a Path>,
    pub history: &'a History,
    pub devices: &'a Devices,
}

/// What has to stay the same for a conversation to go on as it was sent.
type Same = (Provider, Connection, bool);

#[derive(Default)]
pub struct AskPanel {
    pub open: bool,
    question: String,
    /// Whether the field takes the keyboard in the next frame.
    focus: bool,
    chat: Chat,
    /// The conversation in the form of the provider.
    sent: Option<(Same, Vec<Value>)>,
    talk: Option<(Same, Talk)>,
    /// What is being read.
    reads: Option<String>,
    review: Option<Vec<Reading>>,
    rule: Option<Rule>,
    /// Whether the user is asked if the earlier chat may go to another provider.
    asking: bool,
    problem: Option<String>,
    /// Earlier chats, once they are loaded.
    chats: Option<Vec<Chat>>,
    path: Option<PathBuf>,
    browsing: bool,
    clearing: bool,
}

impl AskPanel {
    pub fn new(settings: Option<&Path>) -> Self {
        Self {
            path: settings.map(|path| path.with_file_name("chats.json")),
            ..Default::default()
        }
    }

    /// Opens the panel with a question that the user can still change.
    pub fn suggest(&mut self, question: String) {
        self.open = true;
        self.browsing = false;
        self.focus = true;
        self.question = question;
    }

    fn chats(&mut self) -> &mut Vec<Chat> {
        if self.chats.is_none() {
            let loaded = self.path.as_deref().map(chats::load);
            let chats = loaded.unwrap_or_else(|| Ok(Vec::new()));
            self.chats = Some(chats.unwrap_or_else(|problem| {
                self.problem = Some(problem);
                // Saving would replace what could not be read.
                self.path = None;
                Vec::new()
            }));
        }
        self.chats.get_or_insert_default()
    }

    fn save(&mut self) {
        self.chats();
        if let (Some(path), Some(chats)) = (&self.path, &self.chats)
            && let Err(problem) = chats::save(path, chats)
        {
            self.problem = Some(problem);
        }
    }

    fn start_over(&mut self, chat: Chat) {
        self.stop();
        self.chat = chat;
        self.sent = None;
        self.rule = None;
        self.problem = None;
        self.asking = false;
        self.browsing = false;
        self.focus = true;
    }

    fn stop(&mut self) {
        if self.talk.is_some() {
            self.finish(tr("Stopped."));
        }
    }

    /// Ends the current question without a whole answer.
    fn finish(&mut self, note: &str) {
        self.talk = None;
        self.reads = None;
        self.review = None;
        self.sent = None;
        if self
            .chat
            .turns
            .last()
            .is_some_and(|turn| turn.answer.is_empty())
        {
            // Nothing to keep, so the question can be asked again.
            if let Some(turn) = self.chat.turns.pop()
                && self.question.is_empty()
            {
                self.question = turn.question;
            }
            self.problem = Some(note.into());
        } else if let Some(turn) = self.chat.turns.last_mut() {
            turn.note = note.into();
            self.keep();
        }
    }

    fn keep(&mut self) {
        let chat = self.chat.clone();
        chats::keep(self.chats(), &chat);
        self.save();
    }

    /// Takes in what came since the last frame.
    fn receive(&mut self) {
        while let Some((same, talk)) = &self.talk {
            let event = match talk.events.try_recv() {
                Ok(event) => event,
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(_) => Event::Failed(tr("The answer ended unexpectedly.").into()),
            };
            let same = same.clone();
            let Some(turn) = self.chat.turns.last_mut() else {
                return;
            };
            match event {
                Event::Text(text) => {
                    self.reads = None;
                    turn.answer += &text;
                }
                Event::Reads(tool) => self.reads = Some(tool),
                Event::Review(readings) => self.review = Some(readings),
                Event::Proposed(rule) => self.rule = Some(*rule),
                Event::Failed(problem) => self.finish(&problem),
                Event::Done(answer) => {
                    self.talk = None;
                    self.reads = None;
                    turn.note = answer.note.unwrap_or_default().into();
                    if answer.note == Some(REFUSED) {
                        turn.answer.clear();
                    }
                    turn.tokens = answer.tokens;
                    turn.requests = answer.requests;
                    turn.read = answer.readings.iter().map(|r| r.tool.clone()).collect();
                    turn.readings = answer.readings;
                    self.sent = answer.messages.map(|messages| (same, messages));
                    self.keep();
                }
            }
        }
    }

    /// Whether the chat has text that the provider has not seen, and that would leave the computer.
    fn is_news(&self, provider: Provider) -> bool {
        let seen = |turn: &Turn| turn.by.starts_with(provider.name());
        provider.is_cloud() && !self.chat.turns.iter().all(seen)
    }

    fn send(&mut self, ui: &Ui, around: &Around<'_>) {
        let question = self.question.trim().to_owned();
        let connection = around.ask.connection();
        let provider = around.ask.provider;
        let data = around.ask.data();
        let same = (provider, connection.clone(), data != Data::Off);
        let now = SystemTime::now();
        let mut messages = match self.sent.take() {
            Some((before, messages))
                if before == same && json!(messages).to_string().len() < MAX_SENT =>
            {
                messages
            }
            _ => self.chat.retold(),
        };
        // Not in the instructions, which must stay as they are.
        let (local, universal) = (format::date_and_time(now), format::utc(now));
        let text = format!("[Local time {local}, universal time {universal}]\n\n{question}");
        messages.push(json!({ "role": "user", "content": text }));
        if self.chat.turns.is_empty() {
            self.chat = Chat::new();
        }
        self.chat.turns.push(Turn {
            asked: milliseconds(now),
            question,
            by: format!("{} · {}", provider.name(), connection.model),
            ..Default::default()
        });
        self.question.clear();
        self.problem = None;
        self.asking = false;
        self.rule = None;
        let latest = around.history.latest().map_or(0.0, |sample| sample.elapsed);
        let earlier = around.history.between(latest - EARLIER, latest);
        let question = Question {
            provider,
            connection,
            data,
            messages,
            settings: around.settings.map(Into::into),
            earlier: earlier.cloned().collect(),
        };
        self.talk = Some((same, Talk::start(ui.ctx(), question)));
    }

    pub fn show(&mut self, ui: &mut Ui, mut around: Around<'_>) -> Option<Asked> {
        self.receive();
        let palette = theme::palette(ui);
        let mut asked = None;
        Panel::top("ask-head")
            .frame(Frame::new().fill(palette.header).inner_margin(8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("Ask AI")).font(theme::semibold(15.0)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(tr("Close")).clicked() {
                            self.open = false;
                        }
                        if ui.selectable_label(self.browsing, tr("Chats")).clicked() {
                            self.browsing = !self.browsing;
                            self.clearing = false;
                        }
                        if ui.button(tr("New chat")).clicked() {
                            self.start_over(Chat::default());
                        }
                    });
                });
                let connection = around.ask.connection();
                let model = match connection.model.as_str() {
                    "" => tr("no model chosen"),
                    model => model,
                };
                let name = format!("{} · {model}", around.ask.provider.name());
                let link = ui.add(
                    Label::new(RichText::new(name).small().weak())
                        .truncate()
                        .sense(egui::Sense::click()),
                );
                if link
                    .on_hover_text(tr("Change this in Preferences"))
                    .clicked()
                {
                    asked = Some(Asked::Preferences);
                }
            });
        if self.browsing {
            let frame = Frame::new().fill(palette.card).inner_margin(10);
            egui::CentralPanel::default()
                .frame(frame)
                .show(ui, |ui| self.browse(ui));
            return asked;
        }
        Panel::bottom("ask-question")
            .show_separator_line(false)
            .frame(Frame::new().fill(palette.header).inner_margin(8))
            .show(ui, |ui| self.compose(ui, &mut around));
        egui::CentralPanel::default()
            .frame(Frame::new().fill(palette.card).inner_margin(10))
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .id_salt(self.chat.id)
                    .auto_shrink(false)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        if self.chat.turns.is_empty() {
                            self.suggestions(ui);
                        }
                        for (index, turn) in self.chat.turns.iter().enumerate() {
                            let tokens = around.ask.show_tokens;
                            ui.push_id(index, |ui| show_turn(ui, turn, tokens));
                        }
                        self.review(ui, around.ask.provider);
                        if let Some(rule) = self.show_rule(ui, around.devices) {
                            asked = Some(Asked::Rule(rule));
                        }
                        if self.talk.is_some() && self.review.is_none() {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(match &self.reads {
                                    Some(tool) => {
                                        tf!("Reading: {tool}", tool = readable(tool))
                                    }
                                    None => tr("Waiting for the model…").into(),
                                });
                            });
                        }
                    });
            });
        asked
    }

    fn suggestions(&mut self, ui: &mut Ui) {
        ui.label(tr("Ask about this computer, now or earlier."));
        ui.add_space(6.0);
        for suggestion in SUGGESTIONS.map(tr) {
            if ui.add(Button::new(suggestion).wrap()).clicked() {
                self.propose(suggestion);
            }
        }
    }

    /// Shows readings before they leave the computer.
    fn review(&mut self, ui: &mut Ui, provider: Provider) {
        let Some(readings) = &self.review else { return };
        let mut decided = None;
        card(ui, |ui| {
            let name = provider.name();
            ui.strong(tf!("Send these readings to {name}?", name));
            show_readings(ui, false, readings);
            ui.horizontal(|ui| {
                if ui.button(tr("Send readings")).clicked() {
                    decided = Some(true);
                }
                if ui.button(tr("Don't send")).clicked() {
                    decided = Some(false);
                }
            });
        });
        if let (Some(allowed), Some((_, talk))) = (decided, &self.talk) {
            talk.allow(allowed);
            self.review = None;
        }
    }

    fn show_rule(&mut self, ui: &mut Ui, devices: &Devices) -> Option<Rule> {
        let rule = self.rule.as_ref()?;
        let mut decided = None;
        card(ui, |ui| {
            ui.strong(tr("Suggested capture rule"));
            ui.label(describe(rule, devices));
            ui.horizontal(|ui| {
                if ui.button(tr("Turn on")).clicked() {
                    decided = Some(true);
                }
                if ui.button(tr("Discard")).clicked() {
                    decided = Some(false);
                }
            });
        });
        let on = decided?;
        self.rule
            .take()
            .filter(|_| on)
            .map(|rule| Rule { on, ..rule })
    }

    fn compose(&mut self, ui: &mut Ui, around: &mut Around<'_>) {
        if let Some(problem) = &self.problem {
            ui.colored_label(theme::palette(ui).critical, problem);
        }
        if self.asking {
            let name = around.ask.provider.name();
            ui.label(tf!("This chat was with another provider. Its questions and answers would go to {name} too.", name));
            ui.horizontal(|ui| {
                if ui.button(tr("Send the chat")).clicked() {
                    self.send(ui, around);
                }
                if ui.button(tr("Start a new chat")).clicked() {
                    let question = std::mem::take(&mut self.question);
                    self.start_over(Chat::default());
                    self.question = question;
                    self.send(ui, around);
                }
                if ui.button(tr("Cancel")).clicked() {
                    self.asking = false;
                }
            });
            return;
        }
        if self.chat.turns.len() >= MAX_TURNS && self.talk.is_none() {
            ui.label(tr("This chat is full. Start a new one."));
            return;
        }
        let id = egui::Id::unique("ask-field");
        // Before the field, which would otherwise begin a new line. Shift+Enter still does.
        let enter = ui.memory(|memory| memory.has_focus(id))
            && ui.input_mut(|input| input.consume_shortcut(&SEND));
        let field = TextEdit::multiline(&mut self.question)
            .id(id)
            .hint_text(tr("Ask a question"))
            .char_limit(MAX_QUESTION)
            .desired_rows(2)
            .desired_width(f32::INFINITY);
        let response = ui.add(field);
        response.clone().accessible_name(tr("Question"));
        if std::mem::take(&mut self.focus) {
            response.request_focus();
        }
        let mut suggested = None;
        ui.horizontal(|ui| {
            data_mode(ui, around.ask);
            // The drawings, the chevron and what is between the two buttons.
            let room = [tr("Suggestions"), tr("Ask AI")]
                .map(|name| {
                    let font = egui::FontId::proportional(13.0);
                    let color = theme::palette(ui).text;
                    let text = ui.painter().layout_no_wrap(name.into(), font, color);
                    text.size().x + 38.0
                })
                .iter()
                .sum::<f32>()
                + 24.0;
            let short = ui.available_width() < room;
            let suggestions =
                picture_button(ui, tr("Suggestions"), pictures::bulb, [short, true, false]);
            egui::Popup::menu(&suggestions)
                .align(egui::RectAlign::TOP_START)
                .show(|ui| suggested = suggestions::menu(ui));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let button =
                    |ui: &mut Ui, name, draw| picture_button(ui, name, draw, [false, false, true]);
                if self.talk.is_some() {
                    if button(ui, tr("Stop"), pictures::stop).clicked() {
                        self.stop();
                    }
                    return;
                }
                let ready = !self.question.trim().is_empty();
                let ask = ui.add_enabled_ui(ready, |ui| button(ui, tr("Ask AI"), pictures::send));
                let clicked = ask.inner.clicked();
                if ready && (clicked || enter) {
                    if self.is_news(around.ask.provider) {
                        self.asking = true;
                    } else {
                        self.send(ui, around);
                    }
                }
            });
        });
        if let Some(question) = suggested {
            self.propose(question);
        }
    }

    /// Puts a suggestion into the field, after what the user wrote there.
    fn propose(&mut self, suggestion: &str) {
        let draft = self.question.trim();
        if draft.is_empty() || SUGGESTIONS.map(tr).contains(&draft) || suggestions::has(draft) {
            self.question = suggestion.into();
        } else {
            self.question = format!("{draft}\n{suggestion}");
        }
        self.focus = true;
    }

    fn browse(&mut self, ui: &mut Ui) {
        self.chats();
        let chats = self.chats.as_deref().unwrap_or_default();
        if chats.is_empty() {
            ui.label(tr("There are no earlier chats."));
            return;
        }
        let (mut open, mut delete, mut clear) = (None, None, false);
        let note = tr("Kept on this computer, without the readings that were used.");
        ui.label(RichText::new(note).small().weak());
        ui.horizontal(|ui| {
            if !self.clearing {
                self.clearing = ui.button(tr("Delete all")).clicked();
                return;
            }
            ui.label(tr("Delete every chat?"));
            clear = ui.button(tr("Delete")).clicked();
            if clear || ui.button(tr("Cancel")).clicked() {
                self.clearing = false;
            }
        });
        ui.separator();
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for chat in chats {
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button(tr("Delete")).clicked() {
                            delete = Some(chat.id);
                        }
                        let title = Button::selectable(chat.id == self.chat.id, chat.title());
                        let size = vec2(ui.available_width(), 0.0);
                        let title = title.truncate().min_size(size);
                        let time = format::date_and_time(measures::time(chat.updated()));
                        if ui.add(title).on_hover_text(time).clicked() {
                            open = Some(chat.clone());
                        }
                    });
                });
            }
        });
        if let Some(chat) = open {
            self.start_over(chat);
        }
        if clear || delete.is_some() {
            let gone = |id: i64| clear || delete == Some(id);
            self.chats().retain(|chat| !gone(chat.id));
            if gone(self.chat.id) {
                self.start_over(Chat::default());
                self.browsing = true;
                // A question that was stopped just now was kept again.
                self.chats().retain(|chat| !gone(chat.id));
            }
            self.save();
        }
    }
}

fn data_mode(ui: &mut Ui, ask: &mut Ask) {
    let name = |data| match data {
        Data::Off => tr("No readings"),
        Data::Review => tr("Review every time"),
        Data::Auto => tr("Auto-approve"),
    };
    let modes: &[Data] = if ask.provider.is_cloud() {
        &[Data::Review, Data::Auto, Data::Off]
    } else {
        &[Data::Auto, Data::Off]
    };
    let mut data = ask.data();
    let button = picture_button(ui, name(data), pictures::shield, [false, true, false]);
    let help =
        tr("Whether the model may read this computer, and whether you see the readings first.");
    let button = button.on_hover_text(help);
    egui::Popup::menu(&button)
        .align(egui::RectAlign::TOP_START)
        .show(|ui| {
            ui.weak(ask.provider.name());
            for mode in modes {
                ui.selectable_value(&mut data, *mode, name(*mode));
            }
        });
    if data != ask.data() {
        ask.data.insert(ask.provider, data);
    }
}

fn card(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    let palette = theme::palette(ui);
    Frame::new()
        .stroke(Stroke::new(1.0, palette.accent))
        .corner_radius(4)
        .inner_margin(8)
        .outer_margin(vec2(0.0, 6.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            contents(ui);
        });
}

fn show_turn(ui: &mut Ui, turn: &Turn, show_tokens: bool) {
    let palette = theme::palette(ui);
    Frame::new()
        .fill(palette.background)
        .corner_radius(4)
        .inner_margin(8)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(&turn.question);
        });
    ui.add_space(4.0);
    text::show(ui, &turn.answer);
    if !turn.note.is_empty() {
        ui.label(RichText::new(tr(&turn.note)).color(palette.critical));
    }
    if !turn.readings.is_empty() {
        show_readings(ui, true, &turn.readings);
    } else if !turn.read.is_empty() {
        let read: Vec<_> = turn.read.iter().map(|tool| readable(tool)).collect();
        ui.label(
            RichText::new(tf!("Used: {list}", list = read.join(", ")))
                .small()
                .weak(),
        );
    }
    if show_tokens && turn.tokens != Tokens::default() {
        let Tokens { input, output } = turn.tokens;
        let (input, output) = (format::count(input), format::count(output));
        let used = tf!(
            "{by} · {input} tokens read, {output} written",
            by = turn.by,
            input,
            output
        );
        ui.label(RichText::new(used).small().weak());
    }
    ui.add_space(12.0);
}

fn show_readings(ui: &mut Ui, used: bool, readings: &[Reading]) {
    for (index, reading) in readings.iter().enumerate() {
        let list = readable(&reading.tool);
        let title = if used {
            tf!("Used: {list}", list)
        } else {
            tf!("Read: {list}", list)
        };
        egui::CollapsingHeader::new(RichText::new(title).small())
            .id_salt(("reading", index))
            .show(ui, |ui| {
                let text = |text: &str| RichText::new(text).monospace().small();
                if reading.arguments != "{}" {
                    ui.label(text(&reading.arguments));
                }
                ScrollArea::vertical()
                    .max_height(220.0)
                    .show(ui, |ui| ui.add(Label::new(text(&reading.result)).wrap()));
            });
    }
}

/// `list_processes` as `list processes`.
fn readable(tool: &str) -> String {
    tool.trim_start_matches("get_").replace('_', " ")
}

fn describe(rule: &Rule, devices: &Devices) -> String {
    let name = captures::name(rule.metric, devices);
    let of = if rule.program.is_empty() {
        String::new()
    } else {
        tf!(" of {program}", program = rule.program)
    };
    let limit = if rule.metric.has_limit() {
        format!(": {}{}", rule.limit, captures::unit(rule.metric))
    } else {
        String::new()
    };
    let result = if rule.alert_only {
        tr("Only notifies")
    } else {
        tr("Saves an incident")
    };
    tf!(
        "{name}{of}{limit}, for {seconds} s. {result}.",
        name,
        of,
        limit,
        seconds = rule.seconds,
        result
    )
}

#[cfg(test)]
mod tests {
    use egui_kittest::{Harness, kittest::Queryable};
    use resourcemon_core::Metric;

    use super::{super::talk::Answer, *};

    struct State {
        panel: AskPanel,
        ask: Ask,
        asked: Option<Asked>,
    }

    fn harness(panel: AskPanel, provider: Provider) -> Harness<'static, State> {
        let ask = Ask {
            on: true,
            provider,
            ..Default::default()
        };
        let state = State {
            panel,
            ask,
            asked: None,
        };
        let mut themed = false;
        Harness::builder()
            .with_size(vec2(360.0, 700.0))
            .build_ui_state(
                move |ui, state: &mut State| {
                    if !std::mem::replace(&mut themed, true) {
                        theme::install_fonts(ui.ctx());
                        return;
                    }
                    let around = Around {
                        ask: &mut state.ask,
                        settings: None,
                        history: &History::new(std::time::Duration::ZERO),
                        devices: &Devices::default(),
                    };
                    state.asked = state.panel.show(ui, around).or(state.asked.take());
                },
                state,
            )
    }

    fn turn(by: &str) -> Turn {
        Turn {
            question: "Is it busy?".into(),
            answer: "**Yes**, at `90%`.\n\n| a | b |\n|---|---|\n| 1 | 2 |".into(),
            by: by.into(),
            read: vec!["list_processes".into()],
            ..Default::default()
        }
    }

    #[test]
    fn a_suggestion_can_be_changed_before_it_is_asked() {
        let mut harness = harness(AskPanel::default(), Provider::Claude);
        harness.run_steps(3);
        harness.get_by_label(SUGGESTIONS[1]).click();
        harness.run_steps(3);
        assert_eq!(harness.state().panel.question, SUGGESTIONS[1]);
        assert!(harness.state().panel.talk.is_none());
    }

    #[test]
    fn a_chat_does_not_reach_another_provider_unasked() {
        let mut panel = AskPanel::default();
        panel.chat.turns = vec![turn("OpenAI · x")];
        panel.question = "And now?".into();
        assert!(!panel.is_news(Provider::OpenAi) && !panel.is_news(Provider::Ollama));
        let mut harness = harness(panel, Provider::Claude);
        harness.run_steps(3);
        harness.get_by_label("Used: list processes");
        harness
            .get_by_role_and_label(egui::Role::Button, "Ask AI")
            .click();
        harness.run_steps(3);
        harness.get_by_label_contains("would go to Claude too");
        assert!(harness.state().panel.talk.is_none());
        harness.get_by_label("Cancel").click();
        harness.run_steps(3);
        assert_eq!(harness.state().panel.question, "And now?");
    }

    #[test]
    fn a_suggested_rule_waits_for_the_user() {
        let panel = AskPanel {
            rule: Some(Rule::new(Metric::Cpu, 90.0, 30)),
            ..Default::default()
        };
        let mut harness = harness(panel, Provider::Claude);
        harness.run_steps(3);
        harness.get_by_label("CPU: 90%, for 30 s. Saves an incident.");
        assert!(harness.state().asked.is_none());
        harness.get_by_label("Turn on").click();
        harness.run_steps(3);
        let Some(Asked::Rule(rule)) = &harness.state().asked else {
            panic!("no rule");
        };
        assert!(rule.on && harness.state().panel.rule.is_none());
    }

    #[test]
    fn an_answer_arrives_in_parts() {
        let same = || (Provider::Claude, Connection::default(), true);
        let asking = |said| {
            let mut panel = AskPanel::default();
            panel.chat.turns = vec![Turn {
                answer: String::new(),
                ..turn("Claude · x")
            }];
            panel.talk = Some((same(), Talk::scripted(said)));
            panel.receive();
            panel
        };
        let reading = || Reading {
            tool: "list_processes".into(),
            arguments: "{}".into(),
            result: "busy.exe".into(),
        };
        let answer = |note| {
            Event::Done(Box::new(Answer {
                messages: Some(vec![json!("sent")]),
                readings: vec![reading()],
                tokens: Tokens::default(),
                requests: 2,
                note,
            }))
        };
        let text = |text: &str| Event::Text(text.into());
        let rule = Rule::new(Metric::Cpu, 90.0, 30);
        let panel = asking(vec![
            Event::Reads("list_processes".into()),
            Event::Proposed(Box::new(rule)),
            text("It is "),
            text("busy."),
            answer(None),
        ]);
        let turn = &panel.chat.turns[0];
        assert_eq!((&*turn.answer, turn.requests), ("It is busy.", 2));
        assert_eq!(turn.read, ["list_processes"]);
        assert!(panel.talk.is_none() && panel.reads.is_none() && panel.rule.is_some());
        assert!(panel.sent == Some((same(), vec![json!("sent")])));
        assert_eq!(panel.chats.map(|chats| chats.len()), Some(1), "it is kept");

        let panel = asking(vec![text("Half"), answer(Some(REFUSED))]);
        let turn = &panel.chat.turns[0];
        assert_eq!((&*turn.answer, &*turn.note), ("", REFUSED));

        // It ended without a last word.
        let panel = asking(vec![text("Half"), Event::Review(vec![reading()])]);
        assert_eq!(panel.chat.turns[0].answer, "Half");
        assert!(panel.chat.turns[0].note.contains("ended unexpectedly"));
        assert!(
            panel.review.is_none(),
            "nobody waits for the review any more"
        );

        let panel = asking(vec![Event::Failed("No connection.".into())]);
        assert!(panel.chat.turns.is_empty());
        assert_eq!(panel.problem.as_deref(), Some("No connection."));
    }

    #[test]
    fn a_question_without_an_answer_returns_to_the_field() {
        let mut panel = AskPanel::default();
        panel.chat.turns = vec![
            turn("Claude · x"),
            Turn {
                answer: String::new(),
                ..turn("Claude · x")
            },
        ];
        panel.finish("No connection.");
        assert_eq!(
            (panel.chat.turns.len(), panel.question.as_str()),
            (1, "Is it busy?")
        );
        assert_eq!(panel.problem.as_deref(), Some("No connection."));
    }

    #[test]
    fn earlier_chats_open_and_go() {
        let mut panel = AskPanel {
            chat: Chat {
                id: 5,
                turns: vec![turn("Claude · x")],
            },
            ..Default::default()
        };
        panel.keep();
        panel.start_over(Chat::default());
        panel.browsing = true;
        let mut harness = harness(panel, Provider::Claude);
        harness.run_steps(3);
        harness.get_by_label("Is it busy?").click();
        harness.run_steps(3);
        assert_eq!(harness.state().panel.chat.id, 5);
        harness.state_mut().panel.browsing = true;
        harness.run_steps(3);
        harness.get_by_label("Delete").click();
        harness.run_steps(3);
        let panel = &mut harness.state_mut().panel;
        assert!(panel.chats().is_empty() && panel.chat.turns.is_empty());
    }
}
