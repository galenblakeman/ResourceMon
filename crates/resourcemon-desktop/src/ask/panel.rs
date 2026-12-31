//! The panel beside the dashboard: the chat, what is about to be sent, and earlier chats.

use std::{
    path::{Path, PathBuf},
    time::SystemTime,
};

use eframe::egui::{
    self, Align, Button, Color32, Frame, Key, KeyboardShortcut, Label, Layout, Modifiers, Panel,
    RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, vec2,
};
use resourcemon_core::{History, ProcessKey, ProcessSample, Rule, milliseconds};
use resourcemon_monitor::{Monitoring, dates, format, measures};
use serde_json::{Value, json};

use super::{
    Ask, Connection, Data, Provider,
    chats::{self, Chat, MAX_TURNS, Saving, Turn},
    evidence::Evidence,
    provider::Tokens,
    seen::{self, Seen},
    suggestions,
    talk::{Event, Question, RECORD, REFUSED, Reading, Talk},
    text,
};
use crate::{
    captures, pictures, preferences,
    resources::Devices,
    theme,
    trends::TREND_DAYS,
    widgets::{
        Draw, announced, button_width, chosen, drawn_button, expander, icon_button, menu_button,
        picture_button,
    },
};
use crate::{
    lang::{mark, tr},
    tf,
};

pub const MIN_WIDTH: f32 = 280.0;
pub const MAX_WIDTH: f32 = 900.0;
const MAX_QUESTION: usize = 4_000;
/// A longer conversation goes on from its plain text, without the readings.
const MAX_SENT: usize = 400_000;
/// Earlier local turns are summarized as questions and answers without their raw tool exchanges.
pub(super) const LOCAL_TRANSCRIPT: usize = 4_800;
const SEND: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::Enter);
/// As far back as the tools look into the readings of the last minutes.
const EARLIER: f64 = resourcemon_monitor::recent::REMEMBERED.as_secs() as f64;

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
    /// A moment in milliseconds since 1970, and what was measured.
    History(i64, usize),
    Processes(String),
    Process(ProcessKey),
    /// The file name of a recording.
    Incident(String),
}

/// What was pressed below an answer.
enum Pressed {
    Retry,
    Show(Asked),
}

/// What the panel needs from the main window.
pub struct Around<'a> {
    pub ask: &'a mut Ask,
    pub settings: Option<&'a Path>,
    pub history: &'a History,
    pub devices: &'a Devices,
    /// Those that run now.
    pub processes: &'a [ProcessSample],
    /// Selection in the currently visible tab, captured before the question is sent.
    pub desktop: Value,
    /// With the rules that there are.
    pub monitoring: &'a Monitoring,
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
    /// Compact readings from completed turns for this provider and connection.
    evidence: Option<(Same, Evidence)>,
    talk: Option<(Same, Talk)>,
    /// The answer that a new one is to replace. It comes back if there is none.
    before: Option<Turn>,
    /// What is being read.
    reads: Option<String>,
    review: Option<Vec<Reading>>,
    /// Seconds that the model wants to record.
    record: Option<u64>,
    rule: Option<Rule>,
    /// Whether the user is asked if the earlier chat may go to another provider.
    asking: bool,
    problem: Option<String>,
    /// Earlier chats, once they are loaded.
    chats: Option<Vec<Chat>>,
    path: Option<PathBuf>,
    saving: Saving,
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
        if let (Some(path), Some(chats)) = (self.path.clone(), self.chats.clone()) {
            self.saving.start(move || chats::save(&path, chats));
        }
    }

    fn start_over(&mut self, chat: Chat) {
        self.stop();
        self.chat = chat;
        let mut problem = None;
        if let Some(path) = &self.path
            && !self.chat.turns.is_empty()
        {
            // Its readings may just be written.
            problem = self.saving.wait();
            chats::load_readings(path, &mut self.chat);
        }
        self.sent = None;
        self.evidence = None;
        self.rule = None;
        self.problem = problem;
        self.asking = false;
        self.browsing = false;
        self.focus = true;
    }

    /// Keeps what there is of an answer, and waits until it is saved.
    pub fn close(&mut self) {
        self.receive();
        self.stop();
        self.saving.wait();
    }

    pub fn stop(&mut self) {
        if self.talk.is_some() {
            self.finish(tr("Stopped."));
        }
    }

    /// Ends the current question without a whole answer.
    fn finish(&mut self, note: &str) {
        self.talk = None;
        self.reads = None;
        self.review = None;
        self.record = None;
        self.sent = None;
        if self.chat.turns.last().is_some_and(|turn| {
            turn.answer.is_empty() && turn.incident.is_none() && turn.readings.is_empty()
        }) {
            // Nothing to keep, so the question can be asked again.
            let turn = self.chat.turns.pop();
            if let Some(before) = self.before.take() {
                self.chat.turns.push(before);
            } else if let Some(turn) = turn
                && self.question.is_empty()
            {
                self.question = turn.question;
            }
            self.problem = Some(note.into());
        } else if let Some(turn) = self.chat.turns.last_mut() {
            turn.note = note.into();
            if turn.answer.trim().is_empty() && !turn.readings.is_empty() {
                turn.answer = super::direct::recorded_reply(&turn.readings);
                turn.local = true;
            }
            turn.seen = Seen::of(&turn.readings, &turn.answer);
            self.before = None;
            self.keep();
        }
    }

    fn keep(&mut self) {
        let chat = self.chat.clone();
        chats::keep(self.chats(), &chat);
        self.save();
        if let Some(path) = self.path.clone() {
            self.saving
                .start(move || chats::save_readings(&path, &chat));
        }
    }

    /// Takes in what came since the last time, also while the panel is closed.
    pub fn receive(&mut self) {
        if let Some(problem) = self.saving.problem() {
            self.problem = Some(problem);
        }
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
                Event::Corrected(text) => turn.answer = text,
                Event::Reads(tool) => self.reads = Some(tool),
                Event::Review(readings) => self.review = Some(readings),
                Event::Proposed(rule) => self.rule = Some(*rule),
                Event::Record(seconds) => self.record = Some(seconds),
                Event::Recorded(file) => turn.incident = Some(file),
                Event::Used(readings, tokens, requests) => {
                    used(turn, readings, tokens, requests);
                }
                Event::Failed(problem) => self.finish(&problem),
                Event::Problem(problem) => self.problem = Some(problem),
                Event::Done(answer) => {
                    self.talk = None;
                    self.reads = None;
                    let refused = answer.note == Some(REFUSED);
                    if (turn.answer.trim().is_empty() || refused)
                        && answer.readings.is_empty()
                        && turn.incident.is_none()
                        && let Some(before) = self.before.take()
                    {
                        *turn = before;
                        if self.problem.is_none() {
                            self.problem = answer.note.map(Into::into);
                        }
                        return;
                    }
                    self.before = None;
                    turn.note = answer.note.unwrap_or_default().into();
                    turn.diagnostics = answer.diagnostics;
                    if answer.local {
                        turn.by = "ResourceMon".into();
                    }
                    turn.local = answer.local;
                    if refused {
                        turn.answer.clear();
                    }
                    if turn.answer.trim().is_empty() && !answer.readings.is_empty() {
                        turn.answer = super::direct::recorded_reply(&answer.readings);
                        turn.local = true;
                    }
                    turn.seen = Seen::of(&answer.readings, &turn.answer);
                    if !answer.readings.is_empty() && same.2 {
                        let (_, evidence) = self
                            .evidence
                            .get_or_insert_with(|| (same.clone(), Evidence::default()));
                        evidence.observe(&answer.readings);
                    }
                    used(turn, answer.readings, answer.tokens, answer.requests);
                    self.sent = answer
                        .messages
                        .filter(|_| same.0.is_cloud())
                        .map(|messages| (same, messages));
                    self.keep();
                }
            }
        }
    }

    /// Whether the chat has text that the provider has not seen, and that would leave the computer. The one that was asked
    /// last got everything before that too.
    fn is_news(&self, provider: Provider) -> bool {
        let seen = |turn: &Turn| turn.by.starts_with(provider.name());
        provider.is_cloud() && !self.chat.turns.last().is_none_or(seen)
    }

    fn send(&mut self, ui: &Ui, around: &Around<'_>) {
        let question = std::mem::take(&mut self.question).trim().to_owned();
        self.ask(ui, around, question);
    }

    /// Asks the last question again. What is in the field stays there.
    fn retry(&mut self, ui: &Ui, around: &Around<'_>) {
        if let Some(turn) = self.chat.turns.pop() {
            // The provider has seen the answer that is replaced.
            self.sent = None;
            let question = turn.question.clone();
            self.before = Some(turn);
            self.ask(ui, around, question);
        }
    }

    fn ask(&mut self, ui: &Ui, around: &Around<'_>, question: String) {
        let connection = around.ask.connection();
        let provider = around.ask.provider;
        let data = around.ask.data();
        let direct = (data != Data::Off)
            .then(|| super::direct::Request::from_text(&question))
            .flatten()
            .filter(|request| {
                !request.uses_earlier_selection()
                    || self.chat.turns.last().is_some_and(|turn| {
                        turn.local
                            && super::direct::Request::from_text(&turn.question)
                                .is_some_and(|prior| prior.asks_for_selection())
                    })
            });
        let same = (provider, connection.clone(), data != Data::Off);
        let evidence = if let Some((before, evidence)) = &self.evidence
            && before == &same
        {
            evidence.clone()
        } else {
            self.evidence = None;
            Evidence::default()
        };
        let now = SystemTime::now();
        // The other half is for what this question reads.
        let room = if provider.is_cloud() {
            provider.room() / 2
        } else {
            LOCAL_TRANSCRIPT
        };
        let mut messages = match self.sent.take() {
            Some((before, messages))
                if provider.is_cloud()
                    && before == same
                    && json!(messages).to_string().len() < room.min(MAX_SENT) =>
            {
                messages
            }
            _ => self.chat.retold(room, data == Data::Auto),
        };
        let known = (!provider.is_cloud() && data != Data::Off).then_some(&evidence);
        messages.push(super::talk::asked(&question, now, known));
        if self.chat.turns.is_empty() && self.before.is_none() {
            self.chat = Chat::new();
        }
        self.chat.turns.push(Turn {
            asked: milliseconds(now),
            question: question.clone(),
            by: format!("{} · {}", provider.name(), connection.model),
            ..Default::default()
        });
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
            desktop: around.desktop.clone(),
            evidence,
            prompt: question,
            direct,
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
                    let names = [tr("New chat"), tr("History")];
                    let widths = names.map(|name| button_width(ui, name) + 8.0);
                    let short = ui.available_width() < widths.iter().sum::<f32>() + 28.0;
                    let ui_ctx = ui.ctx().clone();
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // The window has buttons with the same names.
                        let tell = |button: &egui::Response, name: &str| {
                            let name = format!("{}: {name}", tr("Ask AI"));
                            ui_ctx.accesskit_node_builder(button.id, |node| node.set_label(name));
                        };
                        let close = icon_button(ui, tr("Close"), pictures::cancel);
                        tell(&close, tr("Close"));
                        if close.clicked() {
                            self.open = false;
                        }
                        let new = [short, false, false];
                        if picture_button(ui, names[0], pictures::new_chat, new).clicked() {
                            self.start_over(Chat::default());
                        }
                        let history = [short, false, self.browsing];
                        let button = picture_button(ui, names[1], pictures::history, history);
                        tell(&button, names[1]);
                        if button.clicked() {
                            self.browsing = !self.browsing;
                            self.clearing = false;
                        }
                    });
                });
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
            .show(ui, |ui| {
                if self.compose(ui, &mut around) {
                    asked = Some(Asked::Preferences);
                }
            });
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
                        let mut pressed = None;
                        // Another provider gets a chat only after a question about it.
                        let again = self.talk.is_none() && !self.is_news(around.ask.provider);
                        let last = self.chat.turns.len().saturating_sub(1);
                        for (index, turn) in self.chat.turns.iter().enumerate() {
                            let again = again && index == last;
                            let turn = |ui: &mut Ui| show_turn(ui, turn, &around, again);
                            pressed = ui.push_id(index, turn).inner.or(pressed);
                        }
                        match pressed {
                            Some(Pressed::Retry) => self.retry(ui, &around),
                            Some(Pressed::Show(place)) => asked = Some(place),
                            None => {}
                        }
                        self.review(ui);
                        self.ask_to_record(ui);
                        if let Some(rule) = self.show_rule(ui, &around) {
                            asked = Some(Asked::Rule(rule));
                        }
                        if self.talk.is_some() && self.review.is_none() && self.record.is_none() {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                let status = ui.label(match &self.reads {
                                    Some(tool) if tool == RECORD => {
                                        tr("Recording the incident…").into()
                                    }
                                    Some(tool) => {
                                        tf!("Reading: {tool}", tool = readable(tool))
                                    }
                                    None => tr("Waiting for the model…").into(),
                                });
                                announced(&status);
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

    /// Shows readings before they leave the computer. They go to the provider that was asked, whatever is chosen by now.
    fn review(&mut self, ui: &mut Ui) {
        let (Some(readings), Some(((provider, ..), _))) = (&self.review, &self.talk) else {
            return;
        };
        let mut decided = None;
        card(ui, |ui| {
            let name = provider.name();
            ui.strong(tf!("Send these readings to {name}?", name));
            for (index, reading) in readings.iter().enumerate() {
                let id = ui.scope_id().with(("reading", index));
                let title = tf!("Read: {list}", list = readable(&reading.tool));
                expander(ui, id, &title, |ui| show_reading(ui, reading));
            }
            ui.horizontal(|ui| {
                if drawn_button(ui, true, tr("Send readings"), pictures::send).clicked() {
                    decided = Some(true);
                }
                if drawn_button(ui, true, tr("Don't send"), pictures::cancel).clicked() {
                    decided = Some(false);
                }
            });
        });
        if let (Some(allowed), Some((_, talk))) = (decided, &self.talk) {
            talk.allow(allowed);
            self.review = None;
        }
    }

    /// Nothing is recorded before the user agrees.
    fn ask_to_record(&mut self, ui: &mut Ui) {
        let (Some(seconds), Some((_, talk))) = (self.record, &self.talk) else {
            return;
        };
        let mut decided = None;
        card(ui, |ui| {
            ui.strong(tf!("Record this computer for {seconds} s?", seconds));
            ui.label(tr("Saves the readings and the names of the busiest programs as an incident on this computer."));
            ui.horizontal_wrapped(|ui| {
                if drawn_button(ui, true, tr("Record"), pictures::capture).clicked() {
                    decided = Some(true);
                }
                if drawn_button(ui, true, tr("Don't record"), pictures::cancel).clicked() {
                    decided = Some(false);
                }
            });
        });
        if let Some(allowed) = decided {
            talk.allow(allowed);
            self.record = None;
        }
    }

    fn show_rule(&mut self, ui: &mut Ui, around: &Around<'_>) -> Option<Rule> {
        let rule = self.rule.as_mut()?;
        let mut decided = None;
        card(ui, |ui| {
            ui.strong(tr("Suggested capture rule"));
            let name = named(rule, around.devices);
            ui.label(&name);
            ui.horizontal_wrapped(|ui| {
                if rule.metric.has_limit() {
                    preferences::rule_limit(ui, rule, &name);
                }
                ui.label(tr("For"));
                preferences::rule_seconds(ui, rule, &name);
            });
            let monitoring = around.monitoring;
            if let Some(present) = monitoring.rule_like(rule).filter(|present| present.on) {
                let present = describe(present, around.devices);
                ui.weak(tf!("Replaces your rule: {present}", present));
            }
            if !monitoring.capture {
                ui.weak(tr("Automatic captures are off. This turns them on, with every rule that is on in Preferences."));
            }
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

    /// The question and what goes with it. Returns whether to open Preferences.
    fn compose(&mut self, ui: &mut Ui, around: &mut Around<'_>) -> bool {
        let used = self.chat.turns.iter().map(|turn| turn.tokens);
        let used: u64 = used.map(|tokens| tokens.input + tokens.output).sum();
        if around.ask.show_tokens && used > 0 {
            let text = tf!("Chat total · {count} tokens", count = format::count(used));
            ui.label(RichText::new(text).weak());
        }
        if let Some(problem) = &self.problem {
            announced(&ui.colored_label(theme::palette(ui).critical, problem));
        }
        if self.asking {
            let name = around.ask.provider.name();
            ui.label(tf!("This chat was with another provider. Its questions and answers would go to {name} too.", name));
            ui.horizontal_wrapped(|ui| {
                if drawn_button(ui, true, tr("Send the chat"), pictures::send).clicked() {
                    self.send(ui, around);
                }
                if drawn_button(ui, true, tr("Start a new chat"), pictures::new_chat).clicked() {
                    let question = std::mem::take(&mut self.question);
                    self.start_over(Chat::default());
                    self.question = question;
                    self.send(ui, around);
                }
                if drawn_button(ui, true, tr("Cancel"), pictures::cancel).clicked() {
                    self.asking = false;
                }
            });
            return false;
        }
        if self.chat.turns.len() >= MAX_TURNS && self.talk.is_none() {
            ui.label(tr("This chat is full. Start a new one."));
            return false;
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
        let (mut suggested, mut preferences) = (None, false);
        let before = around.ask.data();
        ui.horizontal(|ui| {
            preferences = data_mode(ui, around.ask);
            let suggestions = menu_button(ui, tr("Suggestions"), tr("Suggestions"));
            egui::Popup::menu(&suggestions)
                .align(egui::RectAlign::TOP_START)
                .show(|ui| suggested = suggestions::menu(ui));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let button = |ui: &mut Ui, name, draw| {
                    let short = ui.available_width() < button_width(ui, name);
                    picture_button(ui, name, draw, [short, false, true])
                };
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
        // The question that is being answered still has the earlier choice.
        if matches!(
            (before, around.ask.data()),
            (Data::Auto, Data::Review) | (Data::Auto | Data::Review, Data::Off)
        ) {
            self.stop();
        }
        if let Some(question) = suggested {
            self.propose(question);
        }
        preferences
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
        // Such as readings of a deleted chat that are still there.
        if let Some(problem) = &self.problem {
            announced(&ui.colored_label(theme::palette(ui).critical, problem));
        }
        let chats = self.chats.as_deref().unwrap_or_default();
        if chats.is_empty() {
            ui.label(tr("There are no earlier chats."));
            return;
        }
        let (mut open, mut delete, mut clear) = (None, None, false);
        let note = tr("Kept on this computer, with the readings that were used.");
        ui.label(RichText::new(note).small().weak());
        ui.horizontal_wrapped(|ui| {
            if !self.clearing {
                self.clearing = ui.button(tr("Delete all")).clicked();
                return;
            }
            ui.label(tr("Delete every chat?"));
            clear = ui.button(tr("Delete")).clicked();
            if clear || drawn_button(ui, true, tr("Cancel"), pictures::cancel).clicked() {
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
        match open {
            // It is open already, and its answer may still be coming.
            Some(chat) if chat.id == self.chat.id => self.browsing = false,
            Some(chat) => self.start_over(chat),
            None => {}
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

/// Chooses what the model may read. Returns whether to open Preferences.
fn data_mode(ui: &mut Ui, ask: &mut Ask) -> bool {
    let short = |data| match data {
        Data::Off => tr("Off"),
        Data::Review => tr("Review"),
        Data::Auto => tr("Auto"),
    };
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
    let (mut data, mut preferences) = (ask.data(), false);
    let button = menu_button(ui, short(data), name(data));
    let help =
        tr("Whether the model may read this computer, and whether you see the readings first.");
    let button = button.on_hover_text(help);
    egui::Popup::menu(&button)
        .align(egui::RectAlign::TOP_START)
        .show(|ui| {
            let connection = ask.connection();
            let model = match connection.model.as_str() {
                "" => tr("no model chosen"),
                model => model,
            };
            ui.weak(format!("{} · {model}", ask.provider.name()));
            for mode in modes {
                if chosen(ui, Button::selectable(data == *mode, name(*mode))) {
                    data = *mode;
                }
            }
            ui.separator();
            preferences = chosen(ui, Button::new(tr("Change this in Preferences")));
        });
    if data != ask.data() {
        ask.data.insert(ask.provider, data);
    }
    preferences
}

fn card(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    let palette = theme::palette(ui);
    Frame::new()
        .stroke(Stroke::new(1.0, palette.accent))
        .corner_radius(palette.corners(4))
        .inner_margin(8)
        .outer_margin(vec2(0.0, 6.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            contents(ui);
        });
}

/// What one side said, below its drawing and name. `text` is what can be copied.
fn said(
    ui: &mut Ui,
    (name, text): (&str, &str),
    draw: Draw,
    color: Color32,
    contents: impl FnOnce(&mut Ui),
) {
    let palette = theme::palette(ui);
    Frame::new()
        .fill(palette.header)
        .stroke(Stroke::new(1.0, palette.border))
        .corner_radius(palette.corners(4))
        .inner_margin(8)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
                draw(ui.painter(), rect.center(), color);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !text.is_empty() && icon_button(ui, tr("Copy"), pictures::copy).clicked() {
                        ui.ctx().copy_text(text.into());
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let name = RichText::new(name).font(theme::semibold(14.0));
                        ui.add(Label::new(name).truncate());
                    });
                });
            });
            ui.add_space(2.0);
            contents(ui);
        });
    ui.add_space(8.0);
}

/// `again` is whether its question can be asked again.
fn show_turn(ui: &mut Ui, turn: &Turn, around: &Around<'_>, again: bool) -> Option<Pressed> {
    let palette = theme::palette(ui);
    let mut pressed = None;
    let you = (tr("You"), &*turn.question);
    said(ui, you, pictures::person, palette.weak, |ui| {
        ui.label(&turn.question);
    });
    if turn.answer.is_empty() && turn.note.is_empty() {
        return None;
    }
    let model = (&*turn.by, &*turn.answer);
    said(ui, model, pictures::robot, palette.accent, |ui| {
        text::show(ui, &turn.answer);
        if !turn.note.is_empty() {
            ui.label(RichText::new(tr(&turn.note)).color(palette.critical));
            if again && drawn_button(ui, true, tr("Retry"), pictures::refresh).clicked() {
                pressed = Some(Pressed::Retry);
            }
        }
        let numbers = |numbers: &[String]| numbers.join(", ");
        if !turn.diagnostics.corrected.is_empty() {
            ui.weak(tf!(
                "Corrected by the model, because no reading explained: {numbers}",
                numbers = numbers(&turn.diagnostics.corrected)
            ));
        }
        if !turn.diagnostics.unchecked.is_empty() {
            ui.weak(tf!(
                "Could not be checked against the readings: {numbers}",
                numbers = numbers(&turn.diagnostics.unchecked)
            ));
        }
        if !turn.diagnostics.results.is_empty() {
            ui.weak(tf!(
                "Worked out from the readings: {results}",
                results = turn.diagnostics.results.join(" · ")
            ));
        }
        if turn.diagnostics.rejected > 0 {
            ui.weak(tf!(
                "Rejected tool calls: {count}",
                count = turn.diagnostics.rejected
            ));
        }
        if turn.diagnostics.unavailable > 0 {
            ui.weak(tf!(
                "Unavailable readings: {count}",
                count = turn.diagnostics.unavailable
            ));
        }
        for (index, chart) in turn.seen.charts.iter().enumerate() {
            ui.push_id(("chart", index), |ui| seen::show(ui, chart, around.devices));
        }
        if let Some(place) = places(ui, turn, around.processes) {
            pressed = Some(Pressed::Show(place));
        }
        if !turn.read.is_empty() {
            ui.add_space(4.0);
            let id = ui.scope_id().with("data");
            expander(ui, id, tr("ResourceMon data used"), |ui| {
                // Of the oldest answers in a long chat, only the names are kept.
                for tool in turn.read.iter().filter(|_| turn.readings.is_empty()) {
                    ui.label(readable(tool));
                }
                for (index, reading) in turn.readings.iter().enumerate() {
                    ui.label(RichText::new(readable(&reading.tool)).strong());
                    ui.push_id(index, |ui| show_reading(ui, reading));
                }
            });
        }
        let Tokens { input, output } = turn.tokens;
        if around.ask.show_tokens && input + output > 0 {
            let count = format::count(input + output);
            let id = ui.scope_id().with("tokens");
            expander(ui, id, &tf!("{count} tokens", count), |ui| {
                let (input, output) = (format::count(input), format::count(output));
                ui.weak(tf!("{input} input · {output} output", input, output));
                match turn.requests {
                    0 => {}
                    1 => {
                        ui.weak(tr("1 model request"));
                    }
                    count => {
                        ui.weak(tf!("{count} model requests", count));
                    }
                }
            });
        }
    });
    pressed
}

/// Notes what an answer has read and used so far.
fn used(turn: &mut Turn, readings: Vec<Reading>, tokens: Tokens, requests: u32) {
    turn.tokens = tokens;
    turn.requests = requests;
    turn.read = readings.iter().map(|r| r.tool.clone()).collect();
    turn.readings = readings;
}

/// The way to what an answer is about, as long as it is there.
fn places(ui: &mut Ui, turn: &Turn, processes: &[ProcessSample]) -> Option<Asked> {
    let (seen, incident) = (&turn.seen, turn.incident.as_deref());
    let mut asked = None;
    let mut button = |ui: &mut Ui, text: String, place: Asked| {
        if ui.add(Button::new(text).wrap()).clicked() {
            asked = Some(place);
        }
    };
    ui.add_space(4.0);
    let oldest = milliseconds(SystemTime::now()) - TREND_DAYS * 86_400_000;
    if let Some((at, measure)) = seen.moment.filter(|(at, _)| *at > oldest) {
        let time = measures::time(at);
        let time = if dates::is_today(time) {
            format::time(time)
        } else {
            format::date_and_time(time)
        };
        let text = tf!("Show {time} in History", time);
        button(ui, text, Asked::History(at, measure));
    }
    if let Some(file) = incident {
        button(ui, tr("Open incident").into(), Asked::Incident(file.into()));
    }
    if let Some((name, key)) = &seen.process {
        if processes.iter().any(|process| process.key == *key) {
            let name = format!("{name} ({})", key.pid);
            let text = tf!("Show {name} in Processes", name);
            button(ui, text, Asked::Process(*key));
        }
        return asked;
    }
    let runs = |name: &&String| processes.iter().any(|process| *process.name == ***name);
    if let Some(name) = seen.programs.iter().find(runs) {
        let text = tf!("Show {name} in Processes", name);
        button(ui, text, Asked::Processes(name.clone()));
    }
    asked
}

fn show_reading(ui: &mut Ui, reading: &Reading) {
    let text = |text: &str| RichText::new(text).monospace().small();
    if reading.arguments != "{}" {
        ui.label(text(&reading.arguments));
    }
    ScrollArea::vertical()
        .max_height(220.0)
        .show(ui, |ui| ui.add(Label::new(text(&reading.result)).wrap()));
}

/// `list_processes` as `list processes`.
fn readable(tool: &str) -> String {
    tool.trim_start_matches("get_").replace('_', " ")
}

/// What a rule watches.
fn named(rule: &Rule, devices: &Devices) -> String {
    let name = captures::name(rule.metric, devices);
    if rule.program.is_empty() {
        name
    } else {
        name + &tf!(" of {program}", program = rule.program)
    }
}

/// What a rule does, in one sentence.
pub fn describe(rule: &Rule, devices: &Devices) -> String {
    let name = named(rule, devices);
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
        "{name}{limit}, for {seconds} s. {result}.",
        name,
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
        monitoring: Monitoring,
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
            monitoring: Monitoring::default(),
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
                        processes: &[ProcessSample {
                            name: "busy.exe".into(),
                            ..Default::default()
                        }],
                        desktop: Value::Null,
                        monitoring: &state.monitoring,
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
        // Once the user agreed, it is not asked again before each question.
        let mut agreed = AskPanel::default();
        agreed.chat.turns = vec![turn("OpenAI · x"), turn("Claude · x")];
        assert!(!agreed.is_news(Provider::Claude) && agreed.is_news(Provider::OpenAi));
        let mut harness = harness(panel, Provider::Claude);
        harness.run_steps(3);
        harness.get_by_label("OpenAI · x");
        assert!(harness.query_by_label("list processes").is_none());
        harness.get_by_label("ResourceMon data used").click();
        harness.run_steps(30);
        harness.get_by_label("list processes");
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
    fn history_tells_when_readings_of_a_deleted_chat_stay() {
        let folder = tempfile::tempdir().unwrap();
        let chat = Chat {
            id: 1,
            turns: vec![turn("Claude · x")],
        };
        // A folder cannot be deleted as a file.
        let stuck = folder.path().join("chat-readings").join("1.json");
        std::fs::create_dir_all(stuck).unwrap();
        let panel = AskPanel {
            path: Some(folder.path().join("chats.json")),
            chats: Some(vec![chat]),
            browsing: true,
            ..Default::default()
        };
        let mut harness = harness(panel, Provider::Claude);
        harness.run_steps(3);
        harness.get_by_label("Delete").click();
        harness.run_steps(3);
        let panel = &mut harness.state_mut().panel;
        panel.problem = panel.problem.take().or(panel.saving.wait());
        harness.run_steps(1);
        harness.get_by_label("There are no earlier chats.");
        harness.get_by_label_contains("still on this computer");
    }

    #[test]
    fn tokens_show_only_when_wanted() {
        let mut panel = AskPanel::default();
        let tokens = Tokens {
            input: 1_200,
            output: 34,
        };
        let one = Turn {
            tokens,
            requests: 2,
            ..turn("Claude · x")
        };
        panel.chat.turns = vec![one.clone(), one];
        let mut harness = harness(panel, Provider::Claude);
        harness.state_mut().ask.show_tokens = false;
        harness.run_steps(3);
        assert!(harness.query_by_label_contains("tokens").is_none());
        harness.state_mut().ask.show_tokens = true;
        harness.run_steps(3);
        harness.get_by_label("Chat total · 2,468 tokens");
        let turns = harness.get_all_by_label("1,234 tokens");
        turns.last().unwrap().click();
        harness.run_steps(30);
        harness.get_by_label("1,200 input · 34 output");
        harness.get_by_label("2 model requests");
    }

    #[test]
    fn the_menu_of_the_readings_names_the_model_and_leads_to_preferences() {
        let mut harness = harness(AskPanel::default(), Provider::Claude);
        harness.run_steps(3);
        harness.get_by_label("Review every time").click();
        harness.run_steps(3);
        harness.get_by_label_contains("Claude · ");
        harness.get_by_label("Change this in Preferences").click();
        harness.run_steps(3);
        assert!(matches!(harness.state().asked, Some(Asked::Preferences)));
    }

    #[test]
    fn a_suggested_rule_waits_for_the_user() {
        let panel = AskPanel {
            rule: Some(Rule::new(Metric::Cpu, 90.0, 30)),
            ..Default::default()
        };
        let mut harness = harness(panel, Provider::Claude);
        let mut present = Rule::new(Metric::Cpu, 80.0, 10);
        present.on = true;
        harness.state_mut().monitoring.rules = vec![present];
        harness.run_steps(3);
        harness.get_by_label("Replaces your rule: CPU: 80%, for 10 s. Saves an incident.");
        harness.get_by_label_contains("This turns them on");
        harness.state_mut().monitoring = Monitoring {
            capture: true,
            rules: Vec::new(),
            ..Default::default()
        };
        // Both numbers can be changed first.
        for (label, key) in [
            ("Limit of CPU", Key::ArrowUp),
            ("Duration of CPU", Key::ArrowUp),
        ] {
            harness.get_by_label(label).focus();
            harness.run_steps(2);
            harness.key_press(key);
            harness.run_steps(2);
        }
        assert!(harness.query_by_label_contains("Replaces").is_none());
        assert!(harness.query_by_label_contains("turns them on").is_none());
        assert!(harness.state().asked.is_none());
        harness.get_by_label("Turn on").click();
        harness.run_steps(3);
        let Some(Asked::Rule(rule)) = &harness.state().asked else {
            panic!("no rule");
        };
        assert!(rule.on && harness.state().panel.rule.is_none());
        assert_eq!((rule.limit, rule.seconds), (91.0, 31));
    }

    #[test]
    fn a_recording_waits_for_the_user_and_can_then_be_opened() {
        let panel = AskPanel {
            chat: Chat {
                id: 5,
                turns: vec![Turn {
                    incident: Some("recording-1.rmincident".into()),
                    ..turn("Claude · x")
                }],
            },
            talk: Some((
                (Provider::Claude, Connection::default(), true),
                Talk::waiting(),
            )),
            record: Some(20),
            ..Default::default()
        };
        let mut harness = harness(panel, Provider::Claude);
        harness.run_steps(3);
        harness.get_by_label("Record this computer for 20 s?");
        harness.get_by_label("Open incident").click();
        harness.run_steps(3);
        assert!(
            matches!(&harness.state().asked, Some(Asked::Incident(file)) if file == "recording-1.rmincident")
        );
        harness.get_by_label("Don't record").click();
        harness.run_steps(3);
        assert!(harness.state().panel.record.is_none());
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
                local: false,
                diagnostics: Default::default(),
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

        let corrected = Event::Corrected("It is not.".into());
        let panel = asking(vec![text("It is busy."), corrected, answer(None)]);
        assert_eq!(panel.chat.turns[0].answer, "It is not.");

        let panel = asking(vec![text("Half"), answer(Some(REFUSED))]);
        let turn = &panel.chat.turns[0];
        assert_eq!(
            (&*turn.answer, &*turn.note),
            ("Readings collected for this question", REFUSED)
        );
        assert!(turn.local);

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
    fn an_empty_reply_keeps_the_peak_chart_and_history_action() {
        use super::super::diagnostics::{Completion, Diagnostics};

        let at = "2026-12-30T20:32:00Z";
        let reading = Reading {
            tool: "get_performance_history".into(),
            arguments: "{}".into(),
            result: json!({
                "metric":"cpu_percent", "peak_utc":at, "observations":2,
                "peak_sample": { "metric":"cpu_percent", "at_utc":at, "cpu_percent":90 },
                "points":[{"timestamp_utc":"2026-12-30T20:31:59Z","value":8},
                          {"timestamp_utc":at,"value":90}]
            })
            .to_string(),
        };
        let answer = Answer {
            messages: None,
            readings: vec![reading],
            tokens: Tokens::default(),
            requests: 2,
            note: Completion::Empty.note(),
            local: false,
            diagnostics: Diagnostics {
                completion: Completion::Empty,
                rejected: 1,
                ..Default::default()
            },
        };
        let mut panel = AskPanel::default();
        panel.chat.turns.push(Turn {
            answer: String::new(),
            ..turn("llama.cpp · test")
        });
        panel.talk = Some((
            (Provider::LlamaCpp, Connection::default(), true),
            Talk::scripted(vec![Event::Done(Box::new(answer))]),
        ));
        panel.receive();
        let turn = &panel.chat.turns[0];
        assert!(turn.answer.contains("90%"));
        assert_eq!(turn.diagnostics.completion, Completion::Empty);
        assert_eq!(turn.diagnostics.rejected, 1);
        assert_eq!(turn.seen.charts.len(), 1);
        assert!(turn.seen.moment.is_some() && turn.local);
        assert!(panel.evidence.is_some());
    }

    #[test]
    fn a_review_names_who_was_asked_and_a_stricter_choice_ends_the_question() {
        let panel = AskPanel {
            chat: Chat {
                id: 5,
                turns: vec![turn("Claude · x")],
            },
            talk: Some((
                (Provider::Claude, Connection::default(), true),
                Talk::waiting(),
            )),
            review: Some(Vec::new()),
            ..Default::default()
        };
        // Preferences were changed while the review waited.
        let mut harness = harness(panel, Provider::OpenAi);
        harness.run_steps(3);
        harness.get_by_label("Send these readings to Claude?");
        harness.get_by_label("Review every time").click();
        harness.run_steps(3);
        assert!(harness.state().panel.talk.is_some());
        harness.get_by_label("No readings").click();
        harness.run_steps(3);
        let panel = &harness.state().panel;
        assert!(panel.talk.is_none() && panel.review.is_none());
        assert_eq!(panel.chat.turns[0].note, "Stopped.");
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
        // A recording was saved, so its button stays.
        panel.chat.turns.push(Turn {
            answer: String::new(),
            incident: Some("recording-1.rmincident".into()),
            ..turn("Claude · x")
        });
        panel.finish("No connection.");
        assert_eq!(panel.chat.turns.len(), 2);
        assert_eq!(panel.chat.turns[1].note, "No connection.");
    }

    #[test]
    fn an_answer_that_breaks_off_tells_what_it_has_read() {
        let mut panel = AskPanel::default();
        panel.chat.turns = vec![Turn {
            answer: "Let me check.".into(),
            ..turn("Claude · x")
        }];
        let reading = Reading {
            tool: "list_services".into(),
            arguments: "{}".into(),
            result: "{}".into(),
        };
        let tokens = Tokens {
            input: 7,
            output: 2,
        };
        let same = (Provider::Claude, Default::default(), true);
        let said = vec![
            Event::Used(vec![reading], tokens, 1),
            Event::Failed("No connection.".into()),
        ];
        panel.talk = Some((same, Talk::scripted(said)));
        panel.receive();
        let turn = &panel.chat.turns[0];
        assert_eq!(turn.read, ["list_services"]);
        assert_eq!((turn.tokens.input, turn.requests), (7, 1));
        assert_eq!(turn.note, "No connection.");
    }

    #[test]
    fn an_answer_leads_to_its_moment_and_program_and_shows_a_chart() {
        let now = SystemTime::now();
        let point = |ago: u64, value: f64| {
            let time = now - std::time::Duration::from_secs(ago);
            json!({ "timestamp_utc": format::utc(time), "value": value, "programs": [{ "name": "busy.exe" }] })
        };
        let result = json!({
            "metric": "cpu_percent",
            "peak_utc": format::utc(now),
            "points": [point(1, 20.0), point(0, 90.0)],
        });
        let reading = Reading {
            tool: "get_performance_history".into(),
            arguments: "{}".into(),
            result: result.to_string(),
        };
        let one = Turn {
            seen: Seen::of(&[reading], "It was busy."),
            ..turn("Claude · x")
        };
        let mut panel = AskPanel::default();
        panel.chat.turns = vec![one];
        let mut harness = harness(panel, Provider::Claude);
        harness.run_steps(3);
        harness.get_by_label("CPU chart");
        harness.get_by_label("View data").click();
        harness.run_steps(30);
        let first = format::date_and_time(now - std::time::Duration::from_secs(1));
        harness.get_by_label(&format!("{first} · 20.0%"));
        harness.get_by_label_contains(" in History").click();
        harness.run_steps(3);
        let asked = harness.state_mut().asked.take();
        let Some(Asked::History(at, 0)) = asked else {
            panic!("no moment");
        };
        assert!((milliseconds(now) - at).abs() < 1_000);
        harness.get_by_label("Show busy.exe in Processes").click();
        harness.run_steps(3);
        assert!(
            matches!(&harness.state().asked, Some(Asked::Processes(name)) if name == "busy.exe")
        );
        harness.get_all_by_label("Copy").last().unwrap().click();
        harness.step();
        let copied = harness.output().platform_output.commands.iter();
        let answer = turn("").answer;
        let mut copied = copied.filter(
            |command| matches!(command, egui::OutputCommand::CopyText(text) if *text == answer),
        );
        assert!(copied.next().is_some());
    }

    #[test]
    fn a_stopped_answer_can_be_asked_again_and_stays_until_there_is_another() {
        let stopped = || Turn {
            note: "Stopped.".into(),
            ..turn("Claude · x")
        };
        let mut panel = AskPanel::default();
        panel.chat.turns = vec![stopped()];
        assert!(panel.is_news(Provider::OpenAi));
        let mut other = harness(panel, Provider::OpenAi);
        other.run_steps(3);
        assert!(
            other.query_by_label("Retry").is_none(),
            "it has not seen the chat"
        );

        let mut panel = AskPanel::default();
        panel.chat.turns = vec![stopped()];
        panel.question = "A draft".into();
        let mut harness = harness(panel, Provider::Claude);
        harness.run_steps(3);
        harness.get_by_label("Retry");

        // As after a click, but without a provider.
        let panel = &mut harness.state_mut().panel;
        let again = |panel: &mut AskPanel, said| {
            panel.before = panel.chat.turns.pop();
            panel.chat.turns.push(Turn {
                answer: String::new(),
                ..turn("Claude · x")
            });
            let same = (Provider::Claude, Connection::default(), true);
            panel.talk = Some((same, Talk::scripted(said)));
            panel.receive();
        };
        again(panel, vec![Event::Failed("No connection.".into())]);
        assert!(panel.chat.turns == [stopped()] && panel.before.is_none());
        assert_eq!(panel.problem.as_deref(), Some("No connection."));
        assert_eq!(panel.question, "A draft");

        let done = |note| {
            Event::Done(Box::new(Answer {
                messages: None,
                readings: Vec::new(),
                tokens: Tokens::default(),
                requests: 1,
                note,
                local: false,
                diagnostics: Default::default(),
            }))
        };
        // The provider answered with an error.
        let failed = vec![Event::Problem("Overloaded".into()), done(Some("Ended."))];
        again(panel, failed);
        assert!(panel.chat.turns == [stopped()] && panel.before.is_none());
        assert_eq!(panel.problem.as_deref(), Some("Overloaded"));

        again(panel, vec![Event::Text("Whole".into()), done(None)]);
        let [turn] = &*panel.chat.turns else {
            panic!("one answer replaces the other");
        };
        assert!(turn.answer == "Whole" && turn.note.is_empty() && panel.before.is_none());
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
        // The open one goes on, with what is not saved yet.
        let panel = &mut harness.state_mut().panel;
        panel.chat.turns.push(Turn {
            answer: "Half".into(),
            ..turn("Claude · x")
        });
        let same = (Provider::Claude, Connection::default(), true);
        panel.talk = Some((same, Talk::waiting()));
        panel.browsing = true;
        harness.run_steps(3);
        harness.get_by_label("Is it busy?").click();
        harness.run_steps(3);
        let panel = &mut harness.state_mut().panel;
        assert!(panel.talk.is_some() && !panel.browsing);
        assert_eq!(panel.chat.turns.len(), 2);
        panel.stop();
        panel.browsing = true;
        harness.run_steps(3);
        harness.get_by_label("Delete").click();
        harness.run_steps(3);
        let panel = &mut harness.state_mut().panel;
        assert!(panel.chats().is_empty() && panel.chat.turns.is_empty());
    }

    #[test]
    fn a_question_that_cannot_be_asked_comes_back() {
        // Without a model, nothing is sent.
        let mut harness = harness(AskPanel::default(), Provider::Ollama);
        assert_eq!(harness.state().ask.connection().model, "");
        let fails = |harness: &mut Harness<'static, State>| {
            for _ in 0..500 {
                harness.run_steps(1);
                if harness.state().panel.problem.is_some() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let problem = harness.state().panel.problem.as_deref();
            assert_eq!(problem, Some("Choose a model in Preferences first."));
        };
        harness.run_steps(3);
        harness.state_mut().panel.question = "  Is it busy?  ".into();
        harness.run_steps(3);
        harness
            .get_by_role_and_label(egui::Role::Button, "Ask AI")
            .click();
        fails(&mut harness);
        let panel = &mut harness.state_mut().panel;
        assert_eq!(panel.question, "Is it busy?");
        assert!(panel.chat.turns.is_empty() && panel.talk.is_none());

        // An answer that could not be replaced stays, and so does what is in the field.
        panel.chat.turns = vec![Turn {
            note: "Stopped.".into(),
            ..turn("Ollama · x")
        }];
        (panel.problem, panel.question) = (None, "Next".into());
        harness.run_steps(3);
        harness.get_by_label("Retry").click();
        fails(&mut harness);
        let panel = &harness.state().panel;
        assert_eq!(panel.question, "Next");
        assert_eq!(panel.chat.turns.len(), 1);
        assert_eq!(panel.chat.turns[0].by, "Ollama · x");
    }
}
