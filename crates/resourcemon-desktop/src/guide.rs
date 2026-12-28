//! The window with the guide. Its text is a file that people can also read without the app.

use std::{collections::HashMap, sync::LazyLock};

use eframe::egui::{
    Align, CentralPanel, Color32, Context, FontId, Frame, Key, Label, Layout, Margin, Panel,
    RichText, ScrollArea, Sense, Stroke, Ui, ViewportId, text::LayoutJob, vec2,
};

use crate::{
    activity::Tab,
    dashboard, dialog,
    lang::{self, tr},
    pictures,
    preferences::Section,
    theme,
    widgets::{Draw, drawn_button, page_row, picture_button, told_to_close},
};

const TEXT: &str = include_str!("../../../docs/guide.md");

/// The paragraphs of the guide in another language, by their English wording without the marks around commands.
fn translated(language: &str) -> &'static str {
    match language {
        "de" => include_str!("guide/de.json"),
        "es" => include_str!("guide/es.json"),
        "fr" => include_str!("guide/fr.json"),
        "ja" => include_str!("guide/ja.json"),
        "ko" => include_str!("guide/ko.json"),
        "pl" => include_str!("guide/pl.json"),
        "pt-BR" => include_str!("guide/pt-BR.json"),
        "ru" => include_str!("guide/ru.json"),
        "zh-Hans" => include_str!("guide/zh-Hans.json"),
        _ => "{}",
    }
}

/// Below this width, the topics are above the text instead of beside it.
const BESIDE: f32 = 620.0;

static GROUPS: LazyLock<Vec<Group>> = LazyLock::new(|| groups(TEXT));

pub fn id() -> ViewportId {
    ViewportId::from_hash_of("guide")
}

/// Topics under one heading.
#[derive(Debug, PartialEq, Eq)]
struct Group {
    title: String,
    topics: Vec<Topic>,
}

#[derive(Debug, PartialEq, Eq)]
struct Topic {
    title: String,
    parts: Vec<Part>,
}

#[derive(Debug, PartialEq, Eq)]
enum Part {
    Text(String),
    Point(String),
    Step(String),
}

/// Where a topic leads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    List(Tab),
    History,
    Preferences(Section),
    Export,
    Shortcuts,
    Growth,
    Tests,
}

/// Where the topic with this title leads. The titles are those in the file.
fn place(topic: &str) -> Option<Place> {
    Some(match topic {
        "Find what caused a spike"
        | "Save an incident to share"
        | "Charts and history"
        | "History" => Place::History,
        "See which app is using resources"
        | "Find out why the computer is slow"
        | "Try it: investigate a CPU spike"
        | "Processes and pins"
        | "Changing a process" => Place::List(Tab::Processes),
        "Services and jobs" => Place::List(Tab::Services),
        "Usage" => Place::List(Tab::Usage),
        "Connections" => Place::List(Tab::Connections),
        "Startup apps" => Place::List(Tab::Startup),
        "Captures and export" => Place::Export,
        "Automatic captures" => Place::Preferences(Section::Captures),
        "Compact view and shortcuts" => Place::Shortcuts,
        "Slow memory growth" => Place::Growth,
        "What is recorded" => Place::Preferences(Section::History),
        "Performance tests" => Place::Tests,
        #[cfg(windows)]
        "Background service" => Place::Preferences(Section::Service),
        "Try it: ask what was busy" | "Ask AI" => Place::Preferences(Section::AskAi),
        "AI agents" => Place::Preferences(Section::Agents),
        "Themes and colors" => Place::Preferences(Section::Appearance),
        "Updates" => Place::Preferences(Section::Updates),
        "Language" => Place::Preferences(Section::General),
        _ => return None,
    })
}

impl Place {
    /// Whether this system has it.
    fn exists(self) -> bool {
        match self {
            Self::List(list) => Tab::available().any(|(tab, _)| tab == list),
            _ => true,
        }
    }

    fn button(self) -> (&'static str, Draw) {
        match self {
            Self::List(tab) => {
                let name = match tab {
                    Tab::Processes => tr("Show Processes"),
                    Tab::Services if cfg!(windows) => tr("Show Services"),
                    Tab::Services => tr("Show Jobs"),
                    Tab::Connections => tr("Show Connections"),
                    Tab::Usage => tr("Show Usage"),
                    Tab::Startup => tr("Show Startup apps"),
                };
                (name, pictures::right)
            }
            Self::History => (tr("Open History"), pictures::clock),
            Self::Preferences(_) => (tr("Show Preferences"), pictures::general),
            Self::Export => (tr("Export CSV…"), pictures::save),
            Self::Shortcuts => (tr("Keyboard shortcuts"), pictures::info),
            Self::Growth => (tr("Memory growth"), pictures::bars),
            Self::Tests => (tr("Performance tests"), pictures::play),
        }
    }
}

/// What a step of the file calls something with a drawing in the app, and that drawing.
const DRAWN: [(&str, Draw); 14] = [
    ("Open History", pictures::clock),
    ("\"Find peak\"", pictures::peak),
    ("\"Properties\"", pictures::info),
    ("\"Save incident…\"", pictures::save),
    ("\"Open incident…\"", pictures::folder),
    ("\"Resume live\"", pictures::play),
    ("small gear", dashboard::gear),
    ("the pin", pictures::pin),
    ("Pin programs", pictures::pin),
    ("\"More\"", pictures::more),
    ("\"Copy readings\"", pictures::copy),
    ("\"Export CSV…\"", pictures::save),
    ("In Preferences, \"Automatic captures\"", pictures::general),
    ("button of the captures", pictures::capture),
];

/// The drawing of what a step names first.
fn drawing(step: &str) -> Option<Draw> {
    let named = DRAWN
        .iter()
        .filter_map(|(name, draw)| Some((step.find(name)?, *draw)));
    named.min_by_key(|(at, _)| *at).map(|(_, draw)| draw)
}

#[derive(Default)]
pub struct Guide {
    pub open: bool,
    /// The group and the topic in it that show. They stay while the app runs.
    chosen: (usize, usize),
    texts: Texts,
}

/// The guide in the language of the window.
#[derive(Default)]
struct Texts {
    language: &'static str,
    all: HashMap<String, String>,
}

impl Texts {
    fn of(language: &'static str) -> Self {
        let all = serde_json::from_str(translated(language)).unwrap_or_default();
        Self { language, all }
    }

    fn get<'a>(&'a self, text: &'a str) -> &'a str {
        self.all.get(text).map_or(text, |text| text)
    }
}

impl Guide {
    /// Shows the window. Returns where the user wants to go, which closes it.
    pub fn show(&mut self, ctx: &Context) -> Option<Place> {
        if !self.open {
            return None;
        }
        let title = tr("ResourceMon Guide");
        let (size, smallest) = ([780.0, 720.0], [420.0, 350.0]);
        let (open, place) = dialog::show(ctx, id(), title, size, smallest, |ui| self.contents(ui));
        self.open = open && place.is_none();
        place
    }

    /// Whether the window stays open, and where to go.
    fn contents(&mut self, ui: &mut Ui) -> (bool, Option<Place>) {
        if self.texts.language != lang::chosen() {
            self.texts = Texts::of(lang::chosen());
        }
        let palette = theme::palette(ui);
        let mut open = !ui.input(|input| input.key_pressed(Key::Escape) || told_to_close(input));
        let plain = Frame::new().fill(palette.surface);
        Panel::bottom("guide actions")
            .resizable(false)
            .frame(plain.inner_margin(Margin::symmetric(20, 12)))
            .show(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    open &= !drawn_button(ui, true, tr("Close"), pictures::cancel).clicked();
                });
            });
        let side = Frame::new().fill(palette.solid_header()).inner_margin(8);
        if ui.available_width() < BESIDE {
            Panel::top("guide topics")
                .exact_size(120.0)
                .resizable(false)
                .frame(side)
                .show(ui, |ui| self.topics(ui));
        } else {
            Panel::left("guide topics")
                .exact_size(236.0)
                .resizable(false)
                .frame(side)
                .show(ui, |ui| self.topics(ui));
        }
        let text = CentralPanel::default().frame(plain.inner_margin(24));
        let text = text.show(ui, |ui| {
            let topic = &GROUPS[self.chosen.0].topics[self.chosen.1];
            // Each topic begins at its top.
            let scroll = ScrollArea::vertical().id_salt(self.chosen);
            let scroll = scroll.auto_shrink(false);
            scroll.show(ui, |ui| topic.show(ui, &self.texts)).inner
        });
        (open, text.inner)
    }

    fn topics(&mut self, ui: &mut Ui) {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let text = theme::palette(ui).text;
            for (group, Group { title, topics }) in GROUPS.iter().enumerate() {
                ui.add_space(if group > 0 { 12.0 } else { 4.0 });
                ui.horizontal(|ui| {
                    ui.add_space(4.0);
                    let title = RichText::new(self.texts.get(title));
                    let title = title.font(theme::semibold(13.0));
                    ui.add(Label::new(title.color(text)).selectable(false));
                });
                for (index, topic) in topics.iter().enumerate() {
                    let selected = self.chosen == (group, index);
                    let title = self.texts.get(&topic.title);
                    let font = if selected {
                        theme::semibold(13.0)
                    } else {
                        FontId::proportional(13.0)
                    };
                    // In some languages a name needs two lines.
                    let room = ui.available_width() - 20.0;
                    let color = Color32::PLACEHOLDER;
                    let name = LayoutJob::simple(title.to_owned(), font, color, room);
                    let name = ui.painter().layout_job(name);
                    let height = name.size().y.max(17.0) + 17.0;
                    let (row, color) = page_row(ui, height, title, |_, _, _| (), selected);
                    let at = row.rect.left_center() + vec2(12.0, -name.size().y / 2.0);
                    ui.painter().galley(at, name, color);
                    if row.clicked() {
                        self.chosen = (group, index);
                    }
                }
            }
        });
    }
}

impl Topic {
    /// Returns where to go, if the user chose that.
    fn show(&self, ui: &mut Ui, texts: &Texts) -> Option<Place> {
        ui.spacing_mut().item_spacing.y = 0.0;
        let title = RichText::new(texts.get(&self.title)).font(theme::semibold(21.0));
        ui.add(Label::new(title).wrap());
        ui.add_space(8.0);
        let mut steps = 0;
        for part in &self.parts {
            match part {
                Part::Text(text) => {
                    ui.add(Label::new(texts.get(text)).wrap());
                }
                Part::Point(text) => marked(ui, |ui| {
                    let (dot, _) = ui.allocate_exact_size(vec2(14.0, 18.0), Sense::hover());
                    let color = theme::palette(ui).accent;
                    ui.painter().circle_filled(dot.center(), 2.0, color);
                    ui.add(Label::new(texts.get(text)).wrap());
                }),
                Part::Step(text) => {
                    steps += 1;
                    marked(ui, |ui| {
                        number(ui, steps);
                        if let Some(draw) = drawing(text) {
                            let (place, _) =
                                ui.allocate_exact_size(vec2(16.0, 22.0), Sense::hover());
                            draw(ui.painter(), place.center(), theme::palette(ui).text);
                        }
                        // In the middle of the circle beside it.
                        ui.vertical(|ui| {
                            ui.add_space(2.0);
                            ui.add(Label::new(texts.get(text)).wrap());
                        });
                    });
                }
            }
            ui.add_space(10.0);
        }
        let place = place(&self.title).filter(|place| place.exists())?;
        ui.add_space(6.0);
        let (name, draw) = place.button();
        let button = picture_button(ui, name, draw, [false; 3]);
        button.clicked().then_some(place)
    }
}

/// A paragraph with something before it.
fn marked(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        contents(ui);
    });
}

/// The number of a step in a circle.
fn number(ui: &mut Ui, number: usize) {
    let palette = theme::palette(ui);
    let (circle, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
    let painter = ui.painter();
    let line = Stroke::new(1.0, palette.accent);
    painter.circle(circle.center(), 10.5, Color32::TRANSPARENT, line);
    painter.text(
        circle.center(),
        eframe::egui::Align2::CENTER_CENTER,
        number,
        theme::semibold(12.0),
        palette.text,
    );
}

/// The groups, topics and paragraphs of the file. It uses no other marks than "## ", "### ", "- ", "1. " and those
/// around commands.
fn groups(text: &str) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    let mut goes_on = false;
    for line in text.lines().map(str::trim) {
        if let Some(title) = line.strip_prefix("## ") {
            let (title, topics) = (title.to_owned(), Vec::new());
            groups.push(Group { title, topics });
            continue;
        }
        let Some(group) = groups.last_mut() else {
            continue;
        };
        if let Some(title) = line.strip_prefix("### ") {
            let (title, parts) = (title.to_owned(), Vec::new());
            group.topics.push(Topic { title, parts });
            goes_on = false;
            continue;
        }
        let Some(topic) = group.topics.last_mut() else {
            continue;
        };
        let plain = line.replace('\u{60}', "");
        let numbered = plain.split_once(". ").filter(|(number, _)| {
            !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit())
        });
        if plain.is_empty() {
            goes_on = false;
            continue;
        } else if let Some(point) = plain.strip_prefix("- ") {
            topic.parts.push(Part::Point(point.to_owned()));
        } else if let Some((_, step)) = numbered {
            topic.parts.push(Part::Step(step.to_owned()));
        } else if let Some(Part::Text(last) | Part::Point(last) | Part::Step(last)) =
            topic.parts.last_mut().filter(|_| goes_on)
        {
            *last += " ";
            *last += &plain;
        } else {
            topic.parts.push(Part::Text(plain));
        }
        goes_on = true;
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_points_and_steps_are_told_apart() {
        let text = "# Title\n\nLeft out.\n\n## All\n\n### One\n\nA \u{60}b\u{60}\nc.\n\n- d\n  e\n- f\n\n1. g\n2. h\n   i\n\n### Two\n";
        let one = vec![
            Part::Text("A b c.".into()),
            Part::Point("d e".into()),
            Part::Point("f".into()),
            Part::Step("g".into()),
            Part::Step("h i".into()),
        ];
        let found = groups(text);
        assert_eq!((found.len(), &*found[0].title), (1, "All"));
        assert_eq!(found[0].topics[0].parts, one);
        assert_eq!(found[0].topics[1].parts, []);
        assert_eq!(groups(&text.replace('\n', "\r\n")), found);
    }

    #[test]
    fn the_guide_has_no_marks_that_would_show() {
        assert_eq!(GROUPS.len(), 2);
        for topic in GROUPS.iter().flat_map(|group| &group.topics) {
            assert!(!topic.parts.is_empty(), "{}", topic.title);
            for Part::Text(text) | Part::Point(text) | Part::Step(text) in &topic.parts {
                assert!(!text.contains(['*', '#', '[', '|']), "{text}");
            }
        }
    }

    /// After a change of the guide this tells what to translate again, in `src/guide`.
    #[test]
    fn every_language_has_the_whole_guide() {
        let marked = TEXT.split_whitespace().collect::<Vec<_>>().join(" ");
        let commands: Vec<_> = marked.split('\u{60}').skip(1).step_by(2).collect();
        let commands = commands.iter().filter(|command| {
            let first = command.split([' ', '-']).next().unwrap();
            ["resourcemon", "claude", "codex", ""].contains(&first)
        });
        let commands: Vec<_> = commands.collect();
        assert!(commands.len() > 15);
        let topics = GROUPS.iter().flat_map(|group| &group.topics);
        let mut all: Vec<&str> = GROUPS.iter().map(|group| &*group.title).collect();
        for topic in topics {
            all.push(&topic.title);
            all.extend(topic.parts.iter().map(|part| match part {
                Part::Text(text) | Part::Point(text) | Part::Step(text) => &**text,
            }));
        }
        for (language, _) in &lang::LANGUAGES[1..] {
            let texts = Texts::of(language);
            lang::choose(language);
            for text in &all {
                let Some(translated) = texts.all.get(*text) else {
                    panic!("{language} has no translation of {text:?}");
                };
                assert!(!translated.trim().is_empty(), "{language}: {text:?}");
                for command in commands.iter().filter(|command| text.contains(**command)) {
                    assert!(translated.contains(**command), "{language}: {command}");
                }
                // What the guide tells to choose must be called the same in the window.
                for name in text.split('"').skip(1).step_by(2) {
                    // A process of Windows, not the choice for the language.
                    if name == "System" {
                        continue;
                    }
                    let known = [
                        name.to_owned(),
                        format!("{name}…"),
                        format!("{name} ({{count}})"),
                    ];
                    let known = known.iter().find(|name| tr(name) != **name);
                    if let Some(called) = known.map(|name| tr(name)) {
                        let called = called.split('(').next().unwrap().trim_end_matches('…');
                        let called = called.trim().to_lowercase();
                        let found = translated.to_lowercase().contains(&called);
                        assert!(found, "{language}: {name:?} is {called:?} in the window");
                    }
                }
            }
            let unused = texts.all.keys().find(|text| !all.contains(&&***text));
            assert_eq!(
                unused, None,
                "{language} has a text that is not in the guide"
            );
        }
        lang::choose("en");
    }

    #[test]
    fn a_step_has_the_drawing_of_what_it_names_first() {
        let topics = GROUPS.iter().flat_map(|group| &group.topics);
        let steps: Vec<_> = topics
            .flat_map(|topic| &topic.parts)
            .filter_map(|part| match part {
                Part::Step(text) => Some(text),
                _ => None,
            })
            .collect();
        for (name, _) in DRAWN {
            assert!(steps.iter().any(|step| step.contains(name)), "{name}");
        }
        let first = drawing("Open \"More\", or the pin.").unwrap();
        assert!(std::ptr::fn_addr_eq(first, pictures::more as Draw));
        assert!(drawing("Look at the gauges.").is_none());
    }

    #[test]
    fn each_place_belongs_to_a_topic_of_the_file() {
        // The titles in `place` are those of this source, up to its first other function.
        let source = include_str!("guide.rs");
        let (_, source) = source.split_once("fn place(").unwrap();
        let (source, _) = source.split_once("impl Place").unwrap();
        let titles: Vec<_> = source.split('"').skip(1).step_by(2).collect();
        assert!(titles.len() > 15);
        for title in titles {
            let mut topics = GROUPS.iter().flat_map(|group| &group.topics);
            assert!(topics.any(|topic| topic.title == title), "{title}");
        }
    }

    #[test]
    fn a_topic_leads_to_what_its_button_names() {
        let services = if cfg!(windows) {
            "Show Services"
        } else {
            "Show Jobs"
        };
        for (topic, name) in [
            ("Charts and history", "Open History"),
            ("Changing a process", "Show Processes"),
            ("Services and jobs", services),
            ("Usage", "Show Usage"),
            ("Connections", "Show Connections"),
            ("Startup apps", "Show Startup apps"),
            ("Captures and export", "Export CSV…"),
            ("Compact view and shortcuts", "Keyboard shortcuts"),
            ("Slow memory growth", "Memory growth"),
            ("Performance tests", "Performance tests"),
        ] {
            assert_eq!(place(topic).unwrap().button().0, name, "{topic}");
        }
        for (topic, section) in [
            ("Automatic captures", Section::Captures),
            ("What is recorded", Section::History),
            #[cfg(windows)]
            ("Background service", Section::Service),
            ("Ask AI", Section::AskAi),
            ("AI agents", Section::Agents),
            ("Themes and colors", Section::Appearance),
            ("Updates", Section::Updates),
            ("Language", Section::General),
        ] {
            let place = place(topic).unwrap();
            assert_eq!(place, Place::Preferences(section), "{topic}");
            assert_eq!(place.button().0, "Show Preferences");
        }
        assert_eq!(place("Another topic"), None);
    }
}
