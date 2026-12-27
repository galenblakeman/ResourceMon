//! The tour that points at the parts of the window, one after another. The window stays usable meanwhile.

use std::time::Duration;

use eframe::egui::{
    Align, Area, Context, Event, Frame, Id, Key, LayerId, Layout, Modifiers, Order, Pos2, Rect,
    RichText, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

use resourcemon_core::{Metric, Rule, SystemSample};
use resourcemon_monitor::Resource;

use crate::{
    activity::Tab,
    ask, captures,
    chart::ChartKind,
    history,
    lang::{mark, tr},
    pictures, preferences,
    resources::Devices,
    settings::{Gauges, Settings},
    tf, theme,
    widgets::{Draw, announced, drawn_button, picture_button},
};

/// What a step points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Place {
    Gauges,
    ChartType,
    Range,
    History,
    Captures,
    Lists,
    /// The list that is chosen.
    Tab,
    Sort,
    Search,
    Rows,
    Menus,
    /// What the shown tab of the History window is about.
    InHistory,
}

/// The tours in the order of the Help menu, as in WinMon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Topic {
    Basics,
    Gauges,
    Charts,
    History,
    Captures,
    Activity,
}

impl Topic {
    pub const ALL: [(Self, &str); 6] = [
        (Self::Basics, mark("Start with the basics")),
        (Self::Gauges, mark("Gauges")),
        (Self::Charts, mark("Charts")),
        (Self::History, mark("History")),
        (Self::Captures, mark("Automatic captures")),
        (Self::Activity, mark("Activity tables")),
    ];
}

/// What can be tried on the card of a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trial {
    GaugeStyle,
    Peak,
    /// A rule that is only for practice.
    Rule,
}

pub struct Step {
    pub place: Place,
    title: &'static str,
    /// Empty where the list explains itself.
    text: &'static str,
    /// The chart to show meanwhile.
    pub chart: Option<ChartKind>,
    /// The list to show meanwhile.
    pub tab: Option<Tab>,
    /// The tab of the History window that it is about.
    pub history: Option<history::Tab>,
    trial: Option<Trial>,
}

impl Step {
    fn new(place: Place, title: &'static str, text: &'static str) -> Self {
        Self {
            place,
            title,
            text,
            chart: None,
            tab: None,
            history: None,
            trial: None,
        }
    }

    fn trying(self, trial: Trial) -> Self {
        Self {
            trial: Some(trial),
            ..self
        }
    }

    fn in_history(tab: history::Tab, title: &'static str, text: &'static str) -> Self {
        Self {
            history: Some(tab),
            ..Self::new(Place::InHistory, title, text)
        }
    }

    fn chart(kind: ChartKind, text: &'static str) -> Self {
        Self {
            chart: Some(kind),
            ..Self::new(Place::ChartType, kind.name(), text)
        }
    }

    fn within(self, tab: Tab) -> Self {
        Self {
            tab: Some(tab),
            ..self
        }
    }
}

pub fn steps(topic: Topic) -> Vec<Step> {
    let gauges = Step::new(
        Place::Gauges,
        mark("Gauges"),
        mark(
            "Each gauge shows what one part of the computer does now, and its highest reading of the last minutes. Point \
             at a gauge for details.",
        ),
    );
    let range = Step::new(
        Place::Range,
        mark("Time range"),
        mark(
            "Choose how far back the chart goes. Select a point in the chart to see what was busy then. “Resume live” \
             brings you back to now.",
        ),
    );
    let history = Step::new(
        Place::History,
        mark("History"),
        mark(
            "Find peaks and compare the time before and after them. Longer trends and saved incidents are here too.",
        ),
    );
    let saved = Step::in_history(
        history::Tab::Incidents,
        mark("Saved incidents"),
        mark(
            "Open a saved incident to review what was recorded. The list can be empty if you have no saved captures.",
        ),
    );
    match topic {
        Topic::Basics => vec![
            gauges,
            Step::new(
                Place::ChartType,
                mark("Chart type"),
                mark(
                    "Compare everything on one graph, enlarge one resource, or see the busiest programs over time. The button \
             beside it chooses what the chart shows.",
                ),
            ),
            range,
            history,
            Step::new(
                Place::Lists,
                mark("Lists"),
                mark(
                    "See what is behind the readings. Click a column to sort by it, and right-click a row for what you can do \
             with it.",
                ),
            ),
            Step::new(
                Place::Search,
                mark("Search"),
                mark(
                    "Type part of a name to shorten the list. Beside it, choose how many rows it has at most.",
                ),
            ),
            Step::new(
                Place::Menus,
                if cfg!(target_os = "macos") {
                    mark("Menus at the top of the screen")
                } else {
                    mark("Menus")
                },
                mark(
                    "Preferences has themes, automatic captures and what is monitored. The guide under Help explains the rest, and \
             this tour is there too.",
                ),
            ),
        ],
        Topic::Gauges => vec![
            gauges,
            Step::new(
                Place::Gauges,
                mark("Gauge style"),
                mark(
                    "Try another style here, or choose one later in Preferences, under Appearance. Some show the last minutes as a small graph.",
                ),
            )
            .trying(Trial::GaugeStyle),
            Step::new(
                Place::Gauges,
                mark("Gauge peak marker"),
                mark(
                    "The mark shows the highest reading in this time. History gauges cover the same time.",
                ),
            )
            .trying(Trial::Peak),
        ],
        Topic::Charts => vec![
            Step::chart(
                ChartKind::Overlay,
                mark(
                    "The resource lines share a timeline. Look for peaks at the same time to see which resources were busy together.",
                ),
            ),
            Step::chart(
                ChartKind::Heatmap,
                mark(
                    "Each resource has its own row. A stronger color means more activity. Compare rows at the same time to see what was busy.",
                ),
            ),
            Step::chart(
                ChartKind::Focus,
                mark(
                    "Enlarge one resource. Use the chart options to show others in smaller graphs below.",
                ),
            ),
            range,
            Step::new(
                Place::Range,
                mark("Pause and return to live"),
                mark(
                    "Select “Pause view” to hold the chart at one moment. Select “Resume live” to follow new readings again.",
                ),
            ),
        ],
        Topic::History => vec![
            history,
            Step::in_history(
                history::Tab::Detailed,
                mark("Find peak"),
                mark(
                    "Select Find peak to jump to the highest reading for the selected resource. Compare the readings before, during, and after that moment.",
                ),
            ),
            Step::in_history(
                history::Tab::Trends,
                mark("Longer trends"),
                mark(
                    "Choose 24 hours or 7 days to see the longer trends that ResourceMon has recorded.",
                ),
            ),
            saved,
        ],
        Topic::Captures => {
            let mut steps = vec![
                Step::new(
                    Place::Captures,
                    mark("Automatic captures"),
                    mark(
                        "A rule can save the readings around a problem as an incident, or only alert you. This button lists what the rules noticed last.",
                    ),
                ),
                Step::new(
                    Place::Captures,
                    mark("Set a rule"),
                    mark(
                        "“Choose what is captured…” in this menu opens the rules. Each has a limit, and how long it must be exceeded.",
                    ),
                )
                .trying(Trial::Rule),
                saved,
            ];
            // Only the service for Windows counts it.
            if cfg!(windows) {
                steps.push(Step::in_history(history::Tab::Incidents, mark("Disk use by program"), mark("A saved incident can tell which programs used a disk. This needs the optional background service.")));
            }
            steps
        }
        Topic::Activity => {
            let mut steps = vec![
                Step::new(Place::Sort, mark("Rank processes"), mark("In Processes, change Sort by to Memory to see which processes are using the most memory.")).within(Tab::Processes),
                Step::new(Place::Search, mark("Narrow the list"), mark("Enter part of an app name in Search, or use “Apps only” in Processes. Clear the search to see the rest of the list.")).within(Tab::Processes),
                Step::new(Place::Rows, mark("Inspect a row"), mark("Select a process to see its actions. Open Properties or Copy details to inspect it.")).within(Tab::Processes),
            ];
            let others = Tab::available().filter(|(tab, _)| *tab != Tab::Processes);
            steps.extend(others.map(|(tab, name)| Step::new(Place::Tab, name, "").within(tab)));
            steps
        }
    }
}

/// Wide enough for the buttons in every language.
const WIDTH: f32 = 400.0;
const GAP: f32 = 10.0;
/// Seconds for a step while the tour plays, as in WinMon. Longer texts get the time to read them.
const READING: f64 = 8.0;
const LETTERS_PER_SECOND: f64 = 15.0;
/// Seconds between the end of a text that was read aloud and the next step.
const AFTER_READING: f64 = 1.0;

fn id(place: Place) -> Id {
    Id::unique(("tour", place))
}

/// Tells where a part of the window is drawn.
pub fn place(ctx: &Context, place: Place, rect: Rect) {
    ctx.data_mut(|data| data.insert_temp(id(place), rect));
}

/// Whether a part of the window was drawn.
#[cfg(test)]
pub fn found(ctx: &Context, place: Place) -> bool {
    ctx.data(|data| data.get_temp::<Rect>(id(place)))
        .is_some_and(|rect| rect.is_positive())
}

pub struct Tour {
    steps: Vec<Step>,
    pub step: usize,
    /// The chart and the list from before.
    before: (ChartKind, Resource, Tab),
    /// What this tour chose. Whatever the user chose since then stays.
    chart: Option<ChartKind>,
    tab: Option<Tab>,
    /// The gauge style and the time for its peak from before.
    gauges: (Gauges, u32),
    /// What was tried on the card.
    tried: Option<(Gauges, u32)>,
    rule: Rule,
    /// Whether the card asks if what was tried should stay.
    asking: bool,
    /// Whether the chart and the lists were hidden before.
    hidden: [bool; 2],
    /// Whether the step is new, so that its button gets the focus.
    fresh: bool,
    /// Whether it goes on by itself, as it does until the user does something.
    playing: bool,
    /// When the time of this step began.
    since: Option<f64>,
    /// Reads the card aloud, once the user asked for it.
    #[cfg(windows)]
    voice: Option<resourcemon_collectors::Voice>,
    /// The step that was read, and whether it was the question at the end.
    read: Option<(usize, bool)>,
    /// Whether another step was chosen that is not prepared yet.
    pub moved: bool,
    /// Whether the user has seen or closed it.
    pub over: bool,
    /// What the History window showed before a step was about it, or `Some(None)` if it was closed.
    pub history: Option<Option<history::Tab>>,
    /// Whether the card is in the History window.
    pub in_history: bool,
}

impl Tour {
    /// Shows what the tour points at.
    pub fn new(topic: Topic, settings: &mut Settings) -> Self {
        let hidden = [
            std::mem::take(&mut settings.chart_collapsed),
            std::mem::take(&mut settings.activity_collapsed),
        ];
        let mut tour = Self {
            steps: steps(topic),
            step: 0,
            before: (settings.chart, settings.chart_focus, settings.activity),
            chart: None,
            tab: None,
            gauges: gauges(settings),
            tried: None,
            rule: Rule::new(Metric::Cpu, 90.0, 10),
            asking: false,
            hidden,
            fresh: true,
            playing: true,
            since: None,
            #[cfg(windows)]
            voice: None,
            read: None,
            moved: false,
            over: false,
            history: None,
            in_history: false,
        };
        tour.prepare(settings);
        tour
    }

    pub fn step(&self) -> &Step {
        &self.steps[self.step]
    }

    /// Shows the chart and the list that the step is about.
    pub fn prepare(&mut self, settings: &mut Settings) {
        let step = &self.steps[self.step];
        if let Some(kind) = step.chart {
            settings.show_chart(kind, Resource::Cpu);
            self.chart = step.chart;
        }
        if let Some(tab) = step.tab {
            settings.activity = tab;
            self.tab = step.tab;
        }
    }

    /// Whether to ask first if what was tried should stay. It asks only once.
    pub fn asks(&mut self, settings: &Settings) -> bool {
        let now = gauges(settings);
        let changed = self.tried == Some(now) && now != self.gauges;
        if self.asking || !changed {
            return false;
        }
        (self.asking, self.over, self.fresh) = (true, false, true);
        true
    }

    pub fn end(self, settings: &mut Settings) {
        let (kind, focus, tab) = self.before;
        if self.chart == Some(settings.chart) {
            settings.show_chart(kind, focus);
        }
        if self.tab == Some(settings.activity) {
            settings.activity = tab;
        }
        if self.tried == Some(gauges(settings)) {
            (settings.gauges, settings.peak_minutes) = self.gauges;
        }
        let [chart, activity] = self.hidden;
        settings.chart_collapsed |= chart;
        settings.activity_collapsed |= activity;
    }

    /// Lets the key end it, in the window that has the card.
    pub fn escape(&mut self, ctx: &Context) {
        let free = !eframe::egui::Popup::is_any_open(ctx);
        self.over |= free && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
    }

    /// Shows the card beside what it is about. Only the main window lets one try its settings.
    pub fn show(&mut self, ui: &Ui, settings: Option<&mut Settings>) {
        let count = self.steps.len();
        let step = &self.steps[self.step];
        let (place, mut title, trial) = (step.place, step.title, step.trial);
        let mut text = match step.tab {
            Some(tab) if step.text.is_empty() => tab.help(),
            _ => tr(step.text),
        };
        if self.asking {
            title = mark("Keep the changes?");
            text = tr(
                "You tried other settings for the gauges. Keep them, or restore the ones from before.",
            );
        }
        let (ctx, palette) = (ui.ctx(), theme::palette(ui));
        let screen = ctx.content_rect().shrink(4.0);
        let target = ctx.data(|data| data.get_temp::<Rect>(id(place)));
        let target = target.unwrap_or(Rect::from_center_size(screen.center(), Vec2::ZERO));
        let layer = LayerId::new(Order::Foreground, Id::unique("tour mark"));
        let line = Stroke::new(2.0, palette.accent);
        ctx.layer_painter(layer).rect_stroke(
            target.intersect(screen),
            4.0,
            line,
            StrokeKind::Outside,
        );

        let card = Id::unique("tour");
        // As it was in the last frame.
        let size = ctx.memory(|memory| memory.area_rect(card));
        let size = size.map_or(vec2(WIDTH, 140.0), |rect| rect.size());
        let mut go = 0;
        let last = self.step + 1 == count;
        // Nobody can practice while it goes on.
        let plays = !last && !self.asking && trial != Some(Trial::Rule);
        self.playing &= plays;
        if self.playing && self.since.is_some() && used(ctx, card) {
            self.playing = false;
        }
        Area::new(card)
            .order(Order::Foreground)
            .fixed_pos(beside(screen, target, size))
            .show(ctx, |ui| {
                Frame::popup(ui.style()).inner_margin(12).show(ui, |ui| {
                    ui.set_width(WIDTH - 24.0);
                    ui.horizontal(|ui| {
                        let title = RichText::new(tr(title)).font(theme::semibold(16.0));
                        ui.label(title);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            #[cfg(windows)]
                            self.voice_button(ui);
                            if !plays {
                                return;
                            }
                            let (name, draw): (_, Draw) = if self.playing {
                                (tr("Pause tour"), pictures::pause)
                            } else {
                                (tr("Play tour"), pictures::play)
                            };
                            let play = picture_button(ui, name, draw, [true, false, false]);
                            if play.clicked() {
                                self.playing = !self.playing;
                                self.since = None;
                            }
                        });
                    });
                    ui.add_space(4.0);
                    let text = ui.label(text);
                    // Two voices at once would be hard to follow.
                    if (self.playing || self.asking) && self.read.is_none() {
                        announced(&text);
                    }
                    #[cfg(windows)]
                    if self.voice.as_ref().is_some_and(|voice| voice.has_failed()) {
                        announced(&ui.weak(tr("Windows has no voice to read this aloud.")));
                    }
                    ui.add_space(8.0);
                    if self.asking {
                        ui.horizontal(|ui| {
                            let keep = ui.button(tr("Keep changes"));
                            if std::mem::take(&mut self.fresh) {
                                keep.request_focus();
                            }
                            if keep.clicked() {
                                self.tried = None;
                                self.over = true;
                            }
                            self.over |= ui.button(tr("Restore settings")).clicked();
                        });
                        return;
                    }
                    if let Some((trial, settings)) = trial.zip(settings) {
                        self.trial(ui, trial, settings);
                        ui.add_space(8.0);
                    }
                    ui.horizontal(|ui| {
                        let step = tf!("{step} of {count}", step = self.step + 1, count);
                        ui.label(RichText::new(step).weak());
                        let some = self.step > 0;
                        let back = drawn_button(ui, some, tr("Previous"), pictures::left);
                        if back.clicked() {
                            go = -1;
                        }
                        let next = if last {
                            ui.button(tr("Finish"))
                        } else {
                            drawn_button(ui, true, tr("Next"), pictures::right)
                        };
                        if std::mem::take(&mut self.fresh) {
                            next.request_focus();
                        }
                        if next.clicked() {
                            go = 1;
                        }
                        if !last && drawn_button(ui, true, tr("Close"), pictures::cancel).clicked()
                        {
                            self.over = true;
                        }
                    });
                });
            });
        if go != 0 {
            self.playing = false;
            self.fresh = true;
        } else if self.reads(ctx, tr(title), text) {
            self.since = None;
        } else if self.playing {
            let now = ctx.input(|input| input.time);
            let time = if self.read.is_some() {
                AFTER_READING
            } else {
                READING.max(text.chars().count() as f64 / LETTERS_PER_SECOND)
            };
            let left = *self.since.get_or_insert(now) + time - now;
            if left <= 0.0 {
                go = 1;
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(left));
            }
        }
        if go != 0 {
            let step = self.step.saturating_add_signed(go);
            if step < count {
                self.step = step;
                self.moved = true;
            } else {
                self.over = true;
            }
            self.since = None;
        }
        if go != 0 || self.over {
            ctx.request_repaint();
        }
    }

    #[cfg(windows)]
    fn voice_button(&mut self, ui: &mut Ui) {
        let (name, draw): (_, Draw) = if self.voice.is_some() {
            (tr("Stop reading aloud"), pictures::silence)
        } else {
            (tr("Read aloud"), pictures::speaker)
        };
        if picture_button(ui, name, draw, [true, false, false]).clicked() {
            self.voice = match self.voice {
                Some(_) => None,
                None => Some(resourcemon_collectors::Voice::new()),
            };
            (self.read, self.since) = (None, None);
        }
    }

    /// Reads the card aloud if the user asked for it. Whether it still does.
    #[cfg(windows)]
    fn reads(&mut self, ctx: &Context, title: &str, text: &str) -> bool {
        let Some(voice) = &self.voice else {
            return false;
        };
        if voice.has_failed() {
            // The card tells it, and goes on in the time to read it.
            self.read = None;
            return false;
        }
        let now = Some((self.step, self.asking));
        if self.read != now {
            self.read = now;
            voice.read(
                &format!("{title}. {text}"),
                resourcemon_monitor::lang::chosen(),
            );
        }
        let speaking = voice.is_speaking();
        if speaking {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        speaking
    }

    #[cfg(not(windows))]
    fn reads(&mut self, _: &Context, _: &str, _: &str) -> bool {
        false
    }

    fn trial(&mut self, ui: &mut Ui, trial: Trial, settings: &mut Settings) {
        let before = gauges(settings);
        match trial {
            Trial::GaugeStyle => preferences::select_gauges(ui, settings),
            Trial::Peak => preferences::select_peak(ui, &mut settings.peak_minutes),
            Trial::Rule => {
                let devices = Devices::new(&settings.monitoring, &SystemSample::default());
                let name = captures::name(self.rule.metric, &devices);
                ui.horizontal(|ui| {
                    ui.label(&name);
                    preferences::rule_limit(ui, &mut self.rule, &name);
                    preferences::rule_seconds(ui, &mut self.rule, &name);
                });
                ui.label(ask::describe(&self.rule, &devices));
                ui.weak(tr("Only for practice. Your rules stay as they are."));
            }
        }
        let now = gauges(settings);
        if now != before {
            self.tried = Some(now);
            self.playing = false;
        }
    }
}

fn gauges(settings: &Settings) -> (Gauges, u32) {
    (settings.gauges, settings.peak_minutes)
}

/// Whether the user did something in the window, other than on the card.
fn used(ctx: &Context, card: Id) -> bool {
    let card = ctx.memory(|memory| memory.area_rect(card));
    let on_card = |at: Option<Pos2>| at.zip(card).is_some_and(|(at, card)| card.contains(at));
    let focus = ctx.memory(|memory| memory.focused());
    let focus = focus.and_then(|focus| ctx.read_response(focus));
    let focus = focus.map(|response| response.rect.center());
    ctx.input(|input| {
        input.events.iter().any(|event| match event {
            Event::PointerButton {
                pos, pressed: true, ..
            } => !on_card(Some(*pos)),
            Event::MouseWheel { .. } => !on_card(input.pointer.latest_pos()),
            Event::Key { pressed: true, .. } => !on_card(focus),
            _ => false,
        })
    })
}

/// Where a card goes: below what it is about, or above it, or over it if neither has room.
fn beside(screen: Rect, target: Rect, size: Vec2) -> Pos2 {
    let below = target.bottom() + GAP;
    let above = target.top() - GAP - size.y;
    let y = if below + size.y <= screen.bottom() {
        below
    } else if above >= screen.top() {
        above
    } else {
        target.top() + GAP
    };
    let most = (screen.max - size).max(screen.min);
    pos2(target.left(), y).clamp(screen.min, most)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang;

    #[test]
    fn the_buttons_fit_in_the_card_in_every_language() {
        let ctx = Context::default();
        let run = |draw: &mut dyn FnMut(&mut Ui)| {
            let mut output = ctx.run_ui(Default::default(), draw);
            output.textures_delta.clear();
        };
        run(&mut |ui| theme::install_fonts(ui.ctx()));
        for (id, _) in lang::LANGUAGES {
            run(&mut |ui| {
                lang::choose(id);
                let row = ui.horizontal(|ui| {
                    ui.label(tf!("{step} of {count}", step = 10, count = 10));
                    for name in ["Previous", "Next", "Close"] {
                        drawn_button(ui, true, tr(name), pictures::left);
                    }
                });
                let width = row.response.rect.width();
                assert!(width <= WIDTH - 24.0, "{id}: {width}");
            });
        }
    }

    #[test]
    fn the_card_asks_once_about_what_was_tried_and_puts_back_only_that() {
        let mut settings = Settings::default();
        let before = gauges(&settings);
        let mut tour = Tour::new(Topic::Gauges, &mut settings);
        assert!(!tour.asks(&settings), "nothing was tried");
        settings.peak_minutes = 10;
        tour.tried = Some(gauges(&settings));
        assert!(tour.asks(&settings) && !tour.asks(&settings));
        tour.end(&mut settings);
        assert_eq!(gauges(&settings), before);

        let mut tour = Tour::new(Topic::Gauges, &mut settings);
        tour.tried = Some((Gauges::Theme, 5));
        settings.peak_minutes = 10;
        assert!(!tour.asks(&settings), "chosen in Preferences since then");
        tour.end(&mut settings);
        assert_eq!(settings.peak_minutes, 10);
    }

    #[test]
    fn a_card_never_leaves_the_window() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let size = vec2(320.0, 140.0);
        for (target, expected) in [
            // Below, above, and over something that fills the window.
            ([10.0, 40.0, 780.0, 100.0], [10.0, 110.0]),
            ([700.0, 500.0, 790.0, 590.0], [480.0, 350.0]),
            ([0.0, 0.0, 800.0, 600.0], [0.0, 10.0]),
        ] {
            let [left, top, right, bottom] = target;
            let target = Rect::from_min_max(pos2(left, top), pos2(right, bottom));
            let at = beside(screen, target, size);
            assert_eq!([at.x, at.y], expected);
            assert!(screen.contains_rect(Rect::from_min_size(at, size)));
        }
    }
}
