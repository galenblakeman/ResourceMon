//! The Preferences window. Changes apply when they are saved, as in WinMon.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use eframe::egui::{
    self, Align, Atom, Button, CentralPanel, Color32, Context, CursorIcon, DragValue, FontId,
    Frame, Grid, Id, Key, Layout, Margin, Panel, Rangef, Rect, RichText, Role, ScrollArea, Sense,
    Shape, Stroke, StrokeKind, TextEdit, TextureHandle, Ui, Vec2, ViewportId, WidgetInfo, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};
use resourcemon_core::{
    DiskSample, History, MAX_PROGRAMS, MAX_TARGETS, Metric, NetworkSample, Rule, SortKey,
    SystemSample, TREND_DAYS, USAGE_DAYS, is_target,
};

use resourcemon_storage::{Kept, Kinds};

use resourcemon_monitor::{reading::Reading, update};

use crate::{
    agents::AgentsPage,
    arranging::Layout as GaugeLayout,
    ask::AskPage,
    background::Task,
    captures,
    chart::{Chart, ChartKind, Review, Titles},
    dashboard::{NEXT_LIST, PREVIOUS_LIST, arrange, compact_room},
    dialog,
    fields::{self, choice, heading, note, select, toggle},
    finishes::Design,
    finishes::{Frames, PALETTES},
    format,
    gallery::{Gallery, Outcome},
    layouts::SavedLayout,
    log,
    palettes::{self, Colors, CustomPalette, MAX_PALETTES},
    picture, pictures, quick,
    resources::{Devices, Resource},
    settings::{
        self, ChartPalette, Entry, GaugeSide, Gauges, LogOptions, MAX_GAUGES, Monitoring, NO_DISK,
        Pace, Settings, ShownGauge, StartView, Theme,
    },
    styles::{Example, Styles},
    theme::{self, Palette},
    title, tray,
    updates::Updates,
    widgets::{
        self, Check, Draw, announced, drawn_button, page_row, picture_button, tab, tinted,
        told_to_close,
    },
};
use crate::{
    lang::{self, mark, tr},
    tf,
};

const SIZE: Vec2 = vec2(820.0, 768.0);

pub fn id() -> ViewportId {
    ViewportId::from_hash_of("preferences")
}

/// Under which Windows lists what starts at sign-in.
#[cfg(windows)]
pub const NAME: &str = "ResourceMon";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    General,
    Appearance,
    Devices,
    History,
    Log,
    #[cfg(windows)]
    Service,
    Captures,
    AskAi,
    Agents,
    Updates,
}

/// The parts of Appearance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    Charts,
    Gauges,
    Palettes,
}

/// The parts of Automatic captures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CaptureTab {
    BuiltIn,
    Named,
    Alerts,
    Report,
}

impl CaptureTab {
    /// Where the rules of a metric are.
    fn of(metric: Metric) -> Self {
        if metric.only_alerts() {
            Self::Alerts
        } else if metric.is_named() {
            Self::Named
        } else {
            Self::BuiltIn
        }
    }

    /// Whether it lists the rules of a metric. Those that this system cannot measure are in no list.
    fn lists(self, metric: Metric) -> bool {
        Self::of(metric) == self && captures::is_measured(metric)
    }
}

impl Section {
    /// In the order of WinMon.
    const ALL: &[(Self, &str, Draw)] = &[
        (Self::General, mark("General"), pictures::general),
        (Self::Appearance, mark("Appearance"), pictures::appearance),
        (Self::Devices, mark("Monitored devices"), pictures::devices),
        (Self::History, mark("History"), pictures::clock),
        (Self::Log, mark("Log"), pictures::log),
        #[cfg(windows)]
        (Self::Service, mark("Background service"), pictures::service),
        (
            Self::Captures,
            mark("Automatic captures"),
            pictures::capture,
        ),
        (Self::AskAi, mark("Ask AI"), pictures::chat),
        (Self::Agents, mark("AI agents"), pictures::send),
        (Self::Updates, mark("Updates"), pictures::update),
    ];
}

/// How the window was closed.
pub enum Closed {
    Saved(Box<Settings>),
    Cancelled,
}

pub struct Preferences {
    draft: Settings,
    /// Whether Windows starts ResourceMon at sign-in, before and now. Windows keeps this, not the settings file.
    #[cfg(windows)]
    sign_in: [bool; 2],
    #[cfg(windows)]
    sign_in_problem: Option<String>,
    #[cfg(windows)]
    service: crate::service::ServicePage,
    ask: AskPage,
    agents: AgentsPage,
    section: Section,
    look: Look,
    captures: CaptureTab,
    /// Made-up readings for the previews.
    example: History,
    /// The settings file.
    path: Option<PathBuf>,
    /// The copies of pictures made since the window opened, one of which may be in use.
    pub pictures: Vec<String>,
    /// Whether the next keys pressed are the new shortcut.
    pub recording: bool,
    /// Those keys, until the application says whether they are free.
    pub recorded: Option<String>,
    /// The shortcut in use and whether it works.
    shortcut: (String, tray::Status),
    /// The chosen picture, for the preview.
    picture: Option<TextureHandle>,
    /// The name of the one that was loaded last. A damaged one is not read again in every frame.
    loaded: String,
    /// What is being typed as the name of a palette, and which one it is.
    typed: Option<(usize, String)>,
    /// A file dialog, while it is open.
    files: Task<Done>,
    /// What the user wants gone. Taken by the application as soon as it is set, without waiting for Save.
    pub clear: Option<Kinds>,
    /// What the user is being asked about, with its name.
    asking: Option<(Kinds, &'static str)>,
    /// How large saved history was when its page opened.
    size: Option<u64>,
    /// What is wrong with saved history.
    notice: Option<String>,
    /// The rule being added.
    program: String,
    metric: Metric,
    /// Whether to bring it into view.
    show_rule: bool,
    problem: Option<String>,
    /// Whether saving also forgets what was chosen for each chart.
    pub reset_charts: bool,
    /// Why the settings were not saved.
    refused: Option<String>,
    /// The theme of the app until this is saved.
    theme: Theme,
    /// The pictures of the themes, while they are open.
    gallery: Option<Gallery>,
    /// The styles of the gauges, while they are open.
    styles: Option<Styles>,
    /// The gauges as they were before the one being dragged moved, for Escape.
    before_drag: Option<Vec<ShownGauge>>,
}

/// The name of a list of days, where the chosen one is kept, and the choices.
type Days = (
    &'static str,
    fn(&mut Monitoring) -> &mut u32,
    &'static [u32],
);

/// What came of a file dialog.
enum Done {
    Nothing,
    Picture(String),
    Palettes(Vec<CustomPalette>),
    Folder(PathBuf),
}

impl Preferences {
    pub fn new(settings: &Settings, path: Option<&Path>, shortcut: tray::Status) -> Self {
        Self {
            draft: settings.clone(),
            #[cfg(windows)]
            sign_in: [resourcemon_collectors::starts_itself(NAME); 2],
            #[cfg(windows)]
            sign_in_problem: None,
            #[cfg(windows)]
            service: Default::default(),
            ask: AskPage::default(),
            agents: Default::default(),
            section: Section::General,
            look: Look::Charts,
            captures: CaptureTab::BuiltIn,
            example: example(),
            path: path.map(Into::into),
            pictures: Vec::new(),
            recording: false,
            recorded: None,
            shortcut: (settings.shortcut.clone(), shortcut),
            picture: None,
            loaded: String::new(),
            typed: None,
            files: Task::default(),
            clear: None,
            asking: None,
            size: None,
            notice: None,
            program: String::new(),
            metric: Metric::ProgramExit,
            show_rule: false,
            problem: None,
            reset_charts: false,
            refused: None,
            theme: settings.theme,
            gallery: None,
            styles: None,
            before_drag: None,
        }
    }

    pub fn show_ask(&mut self) {
        self.go(Section::AskAi);
    }

    /// Begins a rule about a program or a service.
    pub fn watch(&mut self, metric: Metric, name: String) {
        self.go(Section::Captures);
        self.captures = CaptureTab::of(metric);
        self.metric = metric;
        self.program = name;
        // The form is off without it.
        self.draft.monitoring.capture = true;
        self.show_rule = true;
    }

    pub fn section_shown(&self) -> Section {
        self.section
    }

    pub fn go(&mut self, section: Section) {
        if section == Section::History {
            let folder = self.path.as_deref().and_then(Path::parent);
            self.size = folder.and_then(resourcemon_storage::size);
        }
        self.section = section;
        self.recording = false;
        self.problem = None;
        self.before_drag = None;
    }

    /// What saving would drop or could not use, and where that is. The rest is limited by its controls.
    fn check(&self, sample: Option<&SystemSample>) -> Option<(Section, &'static str)> {
        #[cfg(windows)]
        if self.service.pending() {
            return Some((
                Section::Service,
                tr(
                    "The changes to the background service are not applied yet. Choose Apply or Undo.",
                ),
            ));
        }
        let monitoring = &self.draft.monitoring;
        let mut targets = monitoring.probe_targets.iter().map(|target| target.trim());
        let some = targets.clone().any(|target| !target.is_empty());
        let bad = targets.any(|target| !target.is_empty() && !is_target(target));
        let ask = &self.draft.ask;
        let first = sample.and_then(|sample| Some(&*sample.disks.first()?.id));
        if monitoring.probe && bad {
            Some((Section::Devices, tr("Not a host name or an IP address.")))
        } else if monitoring.probe && !some {
            Some((
                Section::Devices,
                tr("Enter an address to ask, or turn off “Record network latency”."),
            ))
        } else if monitoring.has_a_disk_twice(first) {
            Some((Section::Devices, tr("Choose a different disk for each.")))
        } else if monitoring.capture && !self.metric.is_probe() && !self.program.trim().is_empty() {
            Some((
                Section::Captures,
                tr("The rule is not added yet. Choose Add, or empty the field."),
            ))
        } else if self.ask.typing() {
            Some((
                Section::AskAi,
                tr("The API key is not saved yet. Choose Save key, or empty the field."),
            ))
        } else if ask.on && ask.connection().model.trim().is_empty() {
            Some((
                Section::AskAi,
                tr("Ask AI needs a model. Choose one, or turn off Ask AI."),
            ))
        } else {
            None
        }
    }

    /// Adds a rule that the user turned on elsewhere, which saving would otherwise remove.
    pub fn add_rule(&mut self, rule: &Rule) {
        self.draft.monitoring.add_rule(rule);
    }

    fn receive_files(&mut self, ctx: &Context) {
        let Some(done) = self.files.take() else {
            return;
        };
        match done {
            Ok(Done::Nothing) => {}
            Ok(Done::Picture(name)) => {
                let folder = self.path.as_deref().and_then(Path::parent);
                self.picture = folder.and_then(|folder| picture::load(ctx, folder, &name));
                self.pictures.push(name.clone());
                self.draft.picture = name;
            }
            Ok(Done::Folder(folder)) => {
                self.draft.monitoring.capture_folder = folder.display().to_string();
            }
            Ok(Done::Palettes(palettes)) => {
                let room = MAX_PALETTES.saturating_sub(self.draft.palettes.len());
                if palettes.len() > room {
                    let count = MAX_PALETTES;
                    self.problem = Some(tf!(
                        "There is room for {count} palettes. The others were not added.",
                        count
                    ));
                }
                for palette in palettes.into_iter().take(room) {
                    self.add_palette(&palette.name, palette.colors);
                }
            }
            Err(problem) => self.problem = Some(problem),
        }
    }

    /// Adds a palette under a free name and chooses it.
    fn add_palette(&mut self, name: &str, colors: Colors) {
        let name = palettes::unique_name(name, &self.draft.palettes);
        self.draft.custom_palette = name.clone();
        self.draft.palettes.push(CustomPalette { name, colors });
    }

    /// Shows the window. `sample` has the devices to choose from.
    pub fn show(
        &mut self,
        ctx: &Context,
        sample: Option<&SystemSample>,
        notice: Option<String>,
        updates: &mut Updates,
    ) -> Option<Closed> {
        self.notice = notice;
        let title = tr("ResourceMon Preferences");
        self.receive_files(ctx);
        #[cfg(windows)]
        self.service.follow(ctx);
        let closed = dialog::show(ctx, id(), title, SIZE.into(), [560.0, 420.0], |ui| {
            let mut closed = None;
            // A list or the pictures of the themes or gauges take the key first.
            let pictures = self.shows_pictures();
            let open = egui::Popup::is_any_open(ui.ctx()) || pictures;
            let escape = !self.recording && ui.input(|input| input.key_pressed(Key::Escape));
            // So does a gauge that is being dragged, which returns to its place.
            let before = escape.then(|| self.before_drag.take()).flatten();
            let escape = escape && before.is_none();
            if let Some(before) = before {
                self.draft.shown_gauges = before;
            }
            if (escape && !open) || ui.input(told_to_close) {
                closed = Some(Closed::Cancelled);
            }
            let mut save = false;
            if !self.recording {
                let steps = ui.input_mut(|input| {
                    // With Shift first, as the other one also matches that.
                    let back = input.consume_shortcut(&PREVIOUS_LIST);
                    isize::from(input.consume_shortcut(&NEXT_LIST)) - isize::from(back)
                });
                if steps != 0 {
                    let mut all = Section::ALL.iter();
                    let at = all.position(|(section, ..)| *section == self.section);
                    let next = at.unwrap_or_default() as isize + steps;
                    self.go(Section::ALL[next.rem_euclid(Section::ALL.len() as isize) as usize].0);
                }
                let free = ui.memory(|memory| memory.focused().is_none());
                save = free
                    && !open
                    && self.asking.is_none()
                    && ui.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                    });
            }
            let palette = theme::palette(ui);
            Panel::bottom("save")
                .resizable(false)
                .frame(
                    Frame::new()
                        .fill(palette.surface)
                        .inner_margin(Margin::symmetric(20, 12)),
                )
                .show(ui, |ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // A picture or palettes may still be on their way.
                        let ready = !self.files.running();
                        let button =
                            |ui: &mut Ui, name, draw| picture_button(ui, name, draw, [false; 3]);
                        let enabled =
                            ui.add_enabled_ui(ready, |ui| button(ui, tr("Save"), pictures::save));
                        let line = Stroke::new(1.0, palette.accent);
                        let area = enabled.inner.rect;
                        let corners = palette.corners(4);
                        ui.painter()
                            .rect_stroke(area, corners, line, StrokeKind::Inside);
                        save |= enabled.inner.clicked();
                        if save && ready {
                            let refused = self.check(sample);
                            self.refused = refused.map(|(_, why)| why.into());
                            if let Some((section, _)) = refused {
                                if section == Section::Captures {
                                    self.captures = CaptureTab::of(self.metric);
                                }
                                self.go(section);
                            } else if self.save_sign_in() {
                                let settings = self.draft.clone().sanitized();
                                closed = Some(Closed::Saved(Box::new(settings)));
                            }
                        }
                        if button(ui, tr("Cancel"), pictures::cancel).clicked() {
                            closed = Some(Closed::Cancelled);
                        }
                        if let Some(refused) = &self.refused {
                            let text = RichText::new(refused).color(palette.critical);
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.add(egui::Label::new(text).wrap());
                            });
                        }
                    });
                });
            Panel::left("sections")
                .exact_size(216.0)
                .resizable(false)
                .frame(Frame::new().fill(palette.solid_header()).inner_margin(8))
                .show(ui, |ui| self.sections(ui));
            let frame = Frame::new().fill(palette.surface).inner_margin(24);
            CentralPanel::default().frame(frame).show(ui, |ui| {
                ScrollArea::vertical()
                    .id_salt(self.section as u8)
                    .auto_shrink(false)
                    .show(ui, |ui| self.section(ui, sample, updates));
            });
            closed
        });
        if closed.is_none()
            && let Some(gallery) = &mut self.gallery
            && let Some(outcome) = gallery.show(ctx)
        {
            let reset = gallery.reset;
            self.gallery = None;
            if let Outcome::Chosen(theme) = outcome {
                choose_theme(&mut self.draft, theme, ctx.global_style().visuals.dark_mode);
                if reset {
                    look_as_theme(&mut self.draft);
                }
            }
        }
        if closed.is_none()
            && let Some(mut styles) = self.styles.take()
        {
            match show_styles(ctx, &mut styles, &self.draft, &self.example) {
                Some(Outcome::Chosen(style)) => styles.apply(style, &mut self.draft),
                Some(Outcome::Cancelled) => {}
                None => self.styles = Some(styles),
            }
        }
        closed
    }

    /// Returns false, and says why, if Windows does not allow it.
    #[cfg(windows)]
    fn save_sign_in(&mut self) -> bool {
        let [before, now] = self.sign_in;
        if before != now
            && let Err(error) = resourcemon_collectors::start_itself(NAME, now)
        {
            self.section = Section::General;
            self.sign_in = [before; 2];
            self.sign_in_problem = Some(tf!("Windows did not allow this: {error}", error));
            return false;
        }
        true
    }

    #[cfg(not(windows))]
    fn save_sign_in(&mut self) -> bool {
        true
    }

    fn sections(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 2.0;
        let palette = theme::palette(ui);
        for &(section, name, draw) in Section::ALL {
            let selected = self.section == section;
            let name = tr(name);
            let (button, color) = page_row(ui, 40.0, name, draw, selected);
            let area = button.rect;
            let font = if selected {
                theme::semibold(13.0)
            } else {
                egui::FontId::proportional(13.0)
            };
            let on = match section {
                Section::Captures => Some(self.draft.monitoring.capture),
                Section::AskAi => Some(self.draft.ask.on),
                #[cfg(windows)]
                Section::Service => self.service.runs(),
                _ => None,
            };
            let mut job = egui::text::LayoutJob::simple(name.into(), font, color, 150.0);
            if on.is_some() {
                job.wrap.max_width = 122.0;
            }
            job.wrap.max_rows = 2;
            let text = ui.painter().layout_job(job);
            let at = area.left_center() + vec2(36.0, -text.size().y / 2.0);
            ui.painter().galley(at, text, color);
            if let Some(on) = on {
                let text = if on { tr("On") } else { tr("Off") };
                let at = area.right_center() - vec2(8.0, 0.0);
                let font = egui::FontId::proportional(11.0);
                let color = match (selected, on) {
                    (true, _) => color,
                    (false, true) => palette.accent,
                    (false, false) => palette.weak,
                };
                ui.painter()
                    .text(at, egui::Align2::RIGHT_CENTER, text, font, color);
            }
            if button.clicked() {
                self.go(section);
            }
        }
    }

    fn section(&mut self, ui: &mut Ui, sample: Option<&SystemSample>, updates: &mut Updates) {
        let name = Section::ALL
            .iter()
            .find(|(section, ..)| *section == self.section);
        let name = name.map_or("", |(_, name, _)| tr(name));
        ui.label(RichText::new(name).font(theme::semibold(20.0)));
        ui.add_space(10.0);
        match self.section {
            Section::General => self.general(ui),
            Section::Appearance => self.appearance(ui, sample),
            Section::Devices => self.devices(ui, sample),
            Section::History => self.history(ui),
            Section::Log => self.log(ui),
            Section::Captures => self.captures(ui, sample),
            Section::AskAi => self.ask.show(ui, &mut self.draft.ask),
            Section::Agents => self.agents.show(ui),
            #[cfg(windows)]
            Section::Service => self.service.show(ui),
            Section::Updates => {
                choice(ui, tr("Installed version"), "", |ui| {
                    ui.label(env!("CARGO_PKG_VERSION"));
                });
                choice(ui, tr("Last checked"), "", |ui| {
                    ui.label(match updates.checked {
                        Some(time) => format::date_and_time(time),
                        None => tr("Not checked since ResourceMon started").into(),
                    });
                });
                updates.show(ui);
                heading(ui, tr("Automatic checks"));
                toggle(
                    ui,
                    tr("Check for updates once a day"),
                    if update::is_release() {
                        tr("Asks GitHub. Nothing about this computer is sent.")
                    } else {
                        tr("This one was built from source, so it never checks by itself.")
                    },
                    &mut self.draft.check_updates,
                );
            }
        }
    }

    fn general(&mut self, ui: &mut Ui) {
        heading(ui, tr("Startup and notification area"));
        #[cfg(windows)]
        {
            let note = self.sign_in_problem.as_deref();
            let note = note.unwrap_or(tr("Only for you, and visible in the settings of Windows."));
            toggle(
                ui,
                tr("Start when I sign in to Windows"),
                note,
                &mut self.sign_in[1],
            );
        }
        choice(ui, tr("Startup view"), "", |ui| {
            let view = &mut self.draft.start_view;
            let selected = StartView::ALL.iter().find(|(choice, _)| choice == view);
            let selected = selected.map_or("", |(_, name)| tr(name));
            select(ui, tr("Startup view"), selected.into(), |ui| {
                for (choice, name) in StartView::ALL {
                    ui.selectable_value(view, choice, tr(name));
                }
            });
        });
        toggle(
            ui,
            tr("Minimize to the notification area"),
            "",
            &mut self.draft.to_tray,
        );
        heading(ui, tr("Keyboard shortcut"));
        self.show_shortcut(ui);
        ui.add_space(10.0);
        choice(ui, tr("Language"), "", |ui| {
            let system = tr("System default");
            // Speakers must find their language in every other one.
            let name = |language: &str| {
                let known = lang::LANGUAGES.iter().find(|(id, _)| *id == language);
                known.map_or(system, |(_, name)| name)
            };
            let language = &mut self.draft.language;
            select(ui, tr("Language"), name(language).into(), |ui| {
                let all = lang::LANGUAGES.iter().map(|(id, _)| *id);
                for id in std::iter::once(settings::SYSTEM_LANGUAGE).chain(all) {
                    ui.selectable_value(language, id.into(), name(id));
                }
            });
        });
        let note = tr("Shorter intervals use more processor time.");
        choice(ui, tr("Sampling interval"), note, |ui| {
            let name = |ms: u32| format!("{} s", f64::from(ms) / 1_000.0);
            let interval = &mut self.draft.monitoring.interval_ms;
            select(ui, tr("Sampling interval"), name(*interval), |ui| {
                for ms in settings::INTERVALS_MS {
                    ui.selectable_value(interval, ms, name(ms));
                }
            });
        });
        if let Some(path) = &self.path {
            ui.add_space(8.0);
            let text = tf!("Saved in {file}", file = path.display());
            ui.label(RichText::new(text).small().weak());
        }
    }

    fn show_shortcut(&mut self, ui: &mut Ui) {
        if self.recording {
            self.record(ui);
        }
        let shortcut = &mut self.draft.shortcut;
        let unavailable = self.shortcut == (shortcut.clone(), tray::Status::Unavailable);
        let problem = self.problem.clone();
        let note = match &problem {
            Some(problem) => problem,
            None if unavailable => tr("Not available now. Another program may use it."),
            None => tr("Works while another program has the focus."),
        };
        choice(ui, tr("Show or hide ResourceMon"), note, |ui| {
            if tinted(ui, |ui| ui.button(tr("Reset"))).clicked() {
                *shortcut = tray::DEFAULT.into();
                self.recording = false;
            }
            if tinted(ui, |ui| ui.button(tr("Off"))).clicked() {
                *shortcut = tray::OFF.into();
                self.recording = false;
            }
            let text = match shortcut.as_str() {
                _ if self.recording => tr("Press the keys…"),
                tray::OFF => tr("Off"),
                shortcut => shortcut,
            };
            let button = Button::selectable(self.recording, text).min_size(vec2(150.0, 28.0));
            let button = ui.add(button.stroke(ui.visuals().window_stroke));
            let button = button.on_hover_text(tr("Click, then press the new shortcut"));
            if button.accessible_name(tr("Shortcut")).clicked() {
                self.recording = !self.recording;
                self.problem = None;
            }
        });
    }

    /// Takes the next keys as the shortcut. Escape keeps the old one.
    fn record(&mut self, ui: &Ui) {
        let pressed = ui.input_mut(|input| {
            let place = input.events.iter().position(|event| {
                matches!(
                    event,
                    egui::Event::Key {
                        pressed: true,
                        repeat: false,
                        ..
                    }
                )
            })?;
            match input.events.remove(place) {
                egui::Event::Key { key, modifiers, .. } => Some((key, modifiers)),
                _ => None,
            }
        });
        let Some((key, modifiers)) = pressed else {
            return;
        };
        if key == egui::Key::Escape {
            self.recording = false;
            return;
        }
        let egui::Modifiers {
            ctrl, alt, shift, ..
        } = modifiers;
        let modifiers = egui::Modifiers {
            ctrl,
            alt,
            shift,
            ..Default::default()
        };
        let shortcut = egui::KeyboardShortcut::new(modifiers, key);
        self.problem = tray::problem(shortcut).map(Into::into);
        if self.problem.is_none() {
            self.recorded = Some(tray::text(shortcut));
        }
    }

    #[cfg(test)]
    pub fn choose_folder(&mut self, folder: &str) {
        self.draft.monitoring.capture_folder = folder.into();
    }

    /// Takes the recorded shortcut if it is free, and otherwise waits for another.
    pub fn accept(&mut self, free: bool) {
        let Some(shortcut) = self.recorded.take() else {
            return;
        };
        if free {
            self.draft.shortcut = shortcut;
            self.recording = false;
        } else {
            self.problem = Some(tf!(
                "Another app is using {shortcut}. Choose another.",
                shortcut
            ));
        }
    }

    fn appearance(&mut self, ui: &mut Ui, sample: Option<&SystemSample>) {
        ui.horizontal(|ui| {
            for (look, name) in [
                (Look::Charts, tr("Theme and charts")),
                (Look::Gauges, tr("Gauges")),
                (Look::Palettes, tr("Custom palettes")),
            ] {
                if tab(ui, name, self.look == look, 13.0).clicked() {
                    self.look = look;
                    self.problem = None;
                }
            }
        });
        below_tabs(ui);
        match self.look {
            Look::Gauges => self.gauge_style(ui, sample),
            Look::Palettes => {
                self.custom_palettes(ui);
                self.file_problem(ui);
                self.preview(ui);
            }
            Look::Charts => {
                self.theme(ui);
                toggle(
                    ui,
                    tr("Distinguish lines by pattern"),
                    tr("Dashes and dots tell the lines of the chart apart, not only their colors."),
                    &mut self.draft.line_patterns,
                );
                toggle(
                    ui,
                    tr("Animate instruments"),
                    tr("Animate active instruments while the dashboard is focused."),
                    &mut self.draft.instrument_motion,
                );
                let note = tr(
                    "Each chart view remembers its selected resources and time range. Reset takes effect when you save Preferences.",
                );
                ui.add_space(8.0);
                // It is off after a click, and the note goes on saying when it happens.
                let reset = Button::new(tr("Reset chart view settings"));
                let reset = tinted(ui, |ui| ui.add_enabled(!self.reset_charts, reset));
                self.reset_charts |= reset.clicked();
                fields::note(ui, note);
            }
        }
    }

    fn file_problem(&self, ui: &mut Ui) {
        if let Some(problem) = &self.problem {
            let color = theme::palette(ui).critical;
            ui.label(RichText::new(problem).color(color));
        }
    }

    fn theme(&mut self, ui: &mut Ui) {
        let draft = &mut self.draft;
        if cfg!(target_os = "linux") {
            let note = tr("The window then has no title of the desktop.");
            toggle(
                ui,
                tr("Menus in the title bar"),
                note,
                &mut draft.menu_in_title,
            );
        }
        choice(ui, tr("Theme"), "", |ui| {
            let browse = tinted(ui, |ui| ui.button(tr("Browse…")));
            if browse.on_hover_text(tr("Choose a theme")).clicked() {
                if self.gallery.is_some() {
                    dialog::raise(ui.ctx(), Gallery::id());
                } else {
                    let apart = !looks_as_theme(draft);
                    let gallery =
                        Gallery::new(ui.ctx(), self.theme, draft.theme, apart, tr("Choose"));
                    self.gallery = Some(gallery);
                }
            }
            let mut chosen = draft.theme;
            select(ui, tr("Theme"), chosen.name(), |ui| {
                egui::containers::menu::menu_style(ui.style_mut());
                theme::list(ui, |ui, theme| {
                    // At the left of the row.
                    let label = (theme.name(), Atom::grow());
                    let name = Button::selectable(chosen == theme, label).truncate();
                    if ui.add_sized(vec2(170.0, 24.0), name).clicked() {
                        chosen = theme;
                        ui.close();
                    }
                });
            });
            choose_theme(draft, chosen, ui.visuals().dark_mode);
        });
        let dark = ui.visuals().dark_mode;
        choice(ui, tr("Chart palette"), "", |ui| {
            let selected = match draft.custom() {
                Some(custom) => custom.name.clone(),
                None => palette_name(draft.palette, draft.theme, dark),
            };
            select(ui, tr("Chart palette"), selected, |ui| {
                let custom = draft.palettes.iter().map(|palette| Settings {
                    custom_palette: palette.name.clone(),
                    palettes: vec![palette.clone()],
                    ..Default::default()
                });
                let named = ChartPalette::ALL.map(|palette| Settings {
                    palette,
                    ..Default::default()
                });
                let mut chosen = None;
                for mut look in custom.chain(named) {
                    look.theme = draft.theme;
                    let selected = look.custom_palette == draft.custom_palette
                        && (look.custom().is_some() || look.palette == draft.palette);
                    let name = match look.custom() {
                        Some(custom) => custom.name.clone(),
                        None => palette_name(look.palette, look.theme, dark),
                    };
                    let name = palette_button(selected, name, &look);
                    if ui.add_sized(vec2(304.0, 24.0), name).clicked() {
                        chosen = Some((look.palette, look.custom_palette.clone()));
                        ui.close();
                    }
                }
                if let Some((palette, custom)) = chosen {
                    // The built-in one stays remembered, for when a custom one is deleted.
                    if custom.is_empty() {
                        draft.palette = palette;
                    }
                    draft.custom_palette = custom;
                }
            });
        });
        choice(ui, "", "", |ui| {
            let size = vec2(ui.available_width(), 12.0);
            let (area, _) = ui.allocate_exact_size(size, Sense::hover());
            swatches(ui, area.min, draft);
        });
        let note = tr("Files and the limits of automatic captures stay in Celsius.");
        choice(ui, tr("Temperature units"), note, |ui| {
            let units = [(false, tr("Celsius (°C)")), (true, tr("Fahrenheit (°F)"))];
            let chosen = units[usize::from(draft.fahrenheit)].1.to_owned();
            select(ui, tr("Temperature units"), chosen, |ui| {
                for (fahrenheit, name) in units {
                    ui.selectable_value(&mut draft.fahrenheit, fahrenheit, name);
                }
            });
        });
        self.background(ui);
        self.file_problem(ui);
        self.preview(ui);
    }

    /// The chart as it would be, with made-up readings.
    fn preview(&mut self, ui: &mut Ui) {
        ui.add_space(8.0);
        let draft = &self.draft;
        let finish = theme::finish(draft.theme, ui.visuals().dark_mode);
        let mut palette = Palette::new(finish, theme::chart_colors(finish, draft), false);
        if draft.line_patterns {
            palette = palette.with_patterns();
        }
        if let Some(picture) = self.picture.clone().filter(|_| !draft.picture.is_empty()) {
            palette = palette.with_picture(picture, draft.picture_opacity, finish.light);
        }
        let frame = Frame::new()
            .fill(palette.background)
            .stroke((1.0, palette.border))
            .corner_radius(palette.corners(4));
        frame.show(ui, |ui| {
            let devices = example_devices(&self.example);
            let shown: Vec<Resource> = devices.shown().collect();
            let chart = Chart {
                history: &self.example,
                devices: &devices,
                palette: &palette,
                seconds: EXAMPLE_SECONDS,
                marks: &[],
                titles: &Titles::new(),
                kind: ChartKind::Overlay,
                shown: &shown,
                focus: Resource::Cpu,
                sort: SortKey::Cpu,
            };
            let size = vec2(ui.available_width(), 220.0);
            chart.show(ui, size, &mut Review::default());
        });
        ui.label(RichText::new(tr("Example readings")).small().weak());
    }

    /// Making, changing and exchanging palettes.
    fn custom_palettes(&mut self, ui: &mut Ui) {
        let free = !self.files.running();
        choice(
            ui,
            tr("Chart palettes"),
            tr("Files work in WinMon too."),
            |ui| {
                let some = !self.draft.palettes.is_empty();
                if drawn_button(ui, free && some, tr("Export…"), pictures::save).clicked() {
                    let palettes = self.draft.palettes.clone();
                    self.problem = None;
                    self.files.with_dialog(ui.ctx(), move || {
                        let path = rfd::FileDialog::new()
                            .set_title(tr("Export chart palettes"))
                            .set_file_name(format!("ResourceMon.{}", palettes::EXTENSION))
                            .save_file();
                        path.map_or(Ok(()), |path| palettes::write(&path, &palettes))?;
                        Ok(Done::Nothing)
                    });
                }
                if tinted(ui, |ui| ui.add_enabled(free, Button::new(tr("Import…")))).clicked() {
                    self.problem = None;
                    self.files.with_dialog(ui.ctx(), || {
                        let path = rfd::FileDialog::new()
                            .set_title(tr("Import chart palettes"))
                            .add_filter(tr("Chart palettes"), &["json"])
                            .pick_file();
                        path.map_or(Ok(Done::Nothing), |path| {
                            palettes::read(&path).map(Done::Palettes)
                        })
                    });
                }
                let room = self.draft.palettes.len() < MAX_PALETTES;
                let new = tinted(ui, |ui| ui.add_enabled(room, Button::new(tr("New"))));
                if new
                    .on_hover_text(tr("Start from the current colors"))
                    .clicked()
                {
                    let finish = theme::finish(self.draft.theme, ui.visuals().dark_mode);
                    let colors = theme::chart_colors(finish, &self.draft);
                    self.add_palette(tr("My palette"), Colors::from_all(colors));
                }
            },
        );
        if self.draft.palettes.is_empty() {
            note(
                ui,
                tr("There are no custom palettes yet. New starts from the current colors."),
            );
        }
        let draft = &mut self.draft;
        for palette in &draft.palettes {
            let look = Settings {
                theme: draft.theme,
                custom_palette: palette.name.clone(),
                palettes: vec![palette.clone()],
                ..Default::default()
            };
            let selected = draft.custom_palette == palette.name;
            let name = palette_button(selected, palette.name.clone(), &look);
            if ui.add_sized(vec2(344.0, 28.0), name).clicked() {
                draft.custom_palette.clone_from(&palette.name);
            }
        }
        let chosen = &self.draft.custom_palette;
        let place = self.draft.palettes.iter();
        let place = place.clone().position(|palette| palette.name == *chosen);
        let Some(place) = place else { return };
        let mut palette = self.draft.palettes.remove(place);
        let mut delete = false;
        choice(ui, tr("Name"), "", |ui| {
            delete = tinted(ui, |ui| ui.button(tr("Delete"))).clicked();
            // As typed, because a name that is cleaned at every key loses the space before the next word.
            let typed = self.typed.take().filter(|(of, _)| *of == place);
            let mut name = typed.map_or_else(|| palette.name.clone(), |(_, name)| name);
            let edit = egui::TextEdit::singleline(&mut name).desired_width(200.0);
            let edit = ui.add(edit).accessible_name(tr("Palette name"));
            if edit.changed()
                && let Some(name) = palettes::clean_name(&name)
            {
                palette.name = palettes::unique_name(&name, &self.draft.palettes);
            }
            self.typed = edit.has_focus().then_some((place, name));
        });
        choice(
            ui,
            tr("Colors"),
            tr("Hard to see ones are adjusted to the theme."),
            |ui| {
                for (name, color) in palette.colors.named().into_iter().rev() {
                    let [red, green, blue, _] = color.to_array();
                    let mut rgb = [red, green, blue];
                    let button = ui.color_edit_button_srgb(&mut rgb).on_hover_text(name);
                    button.accessible_name(name);
                    *color = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                }
            },
        );
        if delete {
            self.draft.custom_palette.clear();
        } else {
            self.draft.custom_palette = palette.name.clone();
            self.draft.palettes.insert(place, palette);
        }
    }

    fn background(&mut self, ui: &mut Ui) {
        let folder = self.path.as_deref().and_then(Path::parent);
        let folder = folder.map(Path::to_path_buf);
        let shown = !self.draft.picture.is_empty();
        if shown && self.picture.is_none() && self.loaded != self.draft.picture {
            self.loaded.clone_from(&self.draft.picture);
            let folder = folder.as_deref();
            self.picture =
                folder.and_then(|folder| picture::load(ui.ctx(), folder, &self.draft.picture));
        }
        choice(
            ui,
            tr("Background picture"),
            tr("Replaces the glass of translucent themes."),
            |ui| {
                if drawn_button(ui, shown, tr("Remove"), pictures::cancel).clicked() {
                    self.draft.picture.clear();
                    self.picture = None;
                }
                let ready = !self.files.running() && folder.is_some();
                if tinted(ui, |ui| ui.add_enabled(ready, Button::new(tr("Choose…")))).clicked()
                    && let Some(folder) = folder.clone()
                {
                    self.problem = None;
                    self.files.with_dialog(ui.ctx(), move || {
                        let path = rfd::FileDialog::new()
                            .set_title(tr("Choose a background picture"))
                            .add_filter(tr("Pictures"), &["jpg", "jpeg", "png"])
                            .pick_file();
                        path.map_or(Ok(Done::Nothing), |path| {
                            picture::import(&path, &folder).map(Done::Picture)
                        })
                    });
                }
            },
        );
        if !self.draft.picture.is_empty() {
            choice(ui, tr("Picture opacity"), "", |ui| {
                let opacity = &mut self.draft.picture_opacity;
                let slider = egui::Slider::new(opacity, settings::PICTURE_OPACITY).suffix("%");
                ui.add(slider).accessible_name(tr("Picture opacity"));
            });
        }
    }

    fn gauge_style(&mut self, ui: &mut Ui, sample: Option<&SystemSample>) {
        let draft = &mut self.draft;
        let mut browse = false;
        choice(ui, tr("Gauge style"), "", |ui| {
            let button = tinted(ui, |ui| ui.button(tr("Browse…")));
            browse = button.on_hover_text(tr("Choose a gauge style")).clicked();
            select_gauges(ui, draft);
        });
        let about = tr("All gauges have this style. Their own styles return when this is off.");
        toggle(ui, tr("Sync gauges"), about, &mut draft.sync_gauges);
        let note = tr(
            "The mark shows the highest reading in this time. History gauges cover the same time.",
        );
        choice(ui, tr("Gauge peak marker"), note, |ui| {
            select_peak(ui, &mut draft.peak_minutes);
        });
        if browse {
            let title = tr("Choose a gauge style").into();
            self.browse_styles(ui.ctx(), None, title, self.draft.gauges);
        }
        self.shown_gauges(ui, sample);
    }

    #[cfg(test)]
    pub fn has_layout(&self, layout: &GaugeLayout) -> bool {
        GaugeLayout::of(&self.draft) == *layout
    }

    /// Takes over what was arranged on the dashboard in this theme, unless it was changed here too.
    pub fn follow_gauges(&mut self, theme: Theme, before: &GaugeLayout, now: &GaugeLayout) {
        let draft = &mut self.draft;
        let own = draft.theme;
        draft.change_theme(theme);
        if GaugeLayout::of(draft) == *before {
            now.put(draft);
        }
        draft.change_theme(own);
    }

    /// Takes over what was chosen elsewhere, such as in the menu of the dashboard, except what was changed here too.
    pub fn follow(&mut self, before: &Settings, now: &Settings) {
        fn take<T: Clone + PartialEq>(draft: &mut T, before: &T, now: &T) {
            if draft == before {
                draft.clone_from(now);
            }
        }
        // Compare against the dashboard's previous sizes for the theme it is switching to.
        let previous = if before.theme == now.theme {
            GaugeLayout::of(before)
        } else {
            let mut previous = before.clone();
            previous.change_theme(now.theme);
            GaugeLayout::of(&previous)
        };
        if self.draft.theme == before.theme {
            self.draft.change_theme(now.theme);
        }
        self.follow_gauges(now.theme, &previous, &GaugeLayout::of(now));
        let draft = &mut self.draft;
        take(&mut draft.palette, &before.palette, &now.palette);
        take(
            &mut draft.custom_palette,
            &before.custom_palette,
            &now.custom_palette,
        );
        take(&mut draft.gauges, &before.gauges, &now.gauges);
        take(
            &mut draft.peak_minutes,
            &before.peak_minutes,
            &now.peak_minutes,
        );
        take(
            &mut draft.monitoring.keep_spikes,
            &before.monitoring.keep_spikes,
            &now.monitoring.keep_spikes,
        );
        take(
            &mut draft.monitoring.keep_minutes,
            &before.monitoring.keep_minutes,
            &now.monitoring.keep_minutes,
        );
        take(
            &mut draft.sync_gauges,
            &before.sync_gauges,
            &now.sync_gauges,
        );
        self.theme = now.theme;
        if let Some(gallery) = &mut self.gallery {
            gallery.in_use = now.theme;
        }
    }

    /// Whether the pictures of the themes or of the styles are open.
    pub fn shows_pictures(&self) -> bool {
        self.gallery.is_some() || self.styles.is_some()
    }

    pub fn close_pictures(&mut self) {
        (self.gallery, self.styles) = (None, None);
    }

    /// Opens the pictures of the styles for one gauge or for all of them.
    fn browse_styles(&mut self, ctx: &Context, of: Option<Reading>, title: String, now: Gauges) {
        if self.styles.is_some() {
            dialog::raise(ctx, Styles::id());
        }
        if !self.styles.as_ref().is_some_and(|open| open.is_for(of)) {
            self.styles = Some(Styles::new(of, title, now));
        }
    }

    /// Which gauges there are, in which order, and which of them have a style of their own.
    fn shown_gauges(&mut self, ui: &mut Ui, sample: Option<&SystemSample>) {
        heading(ui, tr("Shown gauges"));
        let empty = SystemSample::default();
        let devices = Devices::new(&self.draft.monitoring, sample.unwrap_or(&empty));
        choice(ui, tr("Position of the gauges"), "", |ui| {
            select_side(ui, &mut self.draft);
        });
        let design = design_of(ui, self.draft.theme);
        let side = design.side;
        if self.draft.gauge_side.or(side) == GaugeSide::Both {
            choice(ui, tr("Gauges at the left"), "", |ui| {
                select_left(ui, &mut self.draft, &devices);
            });
        }
        if self.draft.gauge_side.or(side).is_beside() {
            let mut only = self.draft.beside_chart_only(design);
            let about = tr("The lists below the chart then have the whole width.");
            toggle(ui, tr("Beside the chart only"), about, &mut only);
            if only != self.draft.beside_chart_only(design) {
                self.draft.set_beside_chart_only(design, only);
            }
        }
        picture_of_gauges(ui, &self.draft, &devices);
        if self.draft.gauge_side.or(side).is_beside() && !fits_as_column(ui, &self.draft, &devices)
        {
            note(
                ui,
                tr("The gauges are higher than the screen, so the compact view stays a strip."),
            );
        }
        let resources: Vec<Resource> = devices.shown().collect();
        let here = |reading: &Reading| resources.contains(&reading.resource());
        let own_styles = !self.draft.sync_gauges;
        let gauges = &mut self.draft.shown_gauges;
        // Those of a second disk stay in the list while there is none, but nobody sees them.
        let rows: Vec<(usize, Reading)> = gauges
            .iter()
            .enumerate()
            .filter_map(|(at, gauge)| Some((at, Reading::find(&gauge.reading).filter(here)?)))
            .collect();
        let (mut swap, mut remove, mut browse) = (None, None, None);
        // The buttons of a row, with its style where that is its own.
        let buttons = if own_styles { 288.0 } else { 108.0 };
        let palette = theme::palette(ui);
        let mut dragging = false;
        for (row, (at, reading)) in rows.iter().enumerate() {
            let name = reading.name(&devices);
            let next = rows.get(row + 1).map(|next| next.0);
            let last = row.checked_sub(1).map(|row| rows[row].0);
            // Named after the reading, so that the drag stays with the gauge when it changes rows.
            let id = Id::unique(("drag gauge", reading.key()));
            let held = ui.ctx().is_being_dragged(id);
            let behind = ui.painter().add(Shape::Noop);
            let line = ui.horizontal(|ui| {
                ui.set_min_height(32.0);
                let width = ui.available_width();
                ui.allocate_ui_with_layout(
                    vec2((width - buttons).max(80.0), 32.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_min_width(ui.available_width());
                        if rows.len() > 1 {
                            // No stop for Tab: the arrows do the same with keys.
                            let drag = ui.interact(ui.max_rect(), id, Sense::DRAG);
                            let drag = drag.on_hover_and_drag_cursor(if held {
                                CursorIcon::Grabbing
                            } else {
                                CursorIcon::Grab
                            });
                            let (dots, _) =
                                ui.allocate_exact_size(vec2(12.0, 16.0), Sense::hover());
                            let color = if held || drag.hovered() {
                                palette.accent
                            } else {
                                palette.weak
                            };
                            pictures::grip(ui.painter(), dots.center(), color);
                        }
                        ui.add(egui::Label::new(&name).truncate().selectable(false));
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut button = |enabled: bool, label: String, draw: Draw| {
                        let button = |ui: &mut Ui| widgets::icon_button(ui, &label, draw);
                        ui.add_enabled_ui(enabled, button).inner.clicked()
                    };
                    if button(rows.len() > 1, tf!("Remove {name}", name), pictures::cancel) {
                        remove = Some(*at);
                    }
                    if button(
                        next.is_some(),
                        tf!("Move {name} down", name),
                        pictures::down,
                    ) {
                        swap = next.map(|next| (*at, next));
                    }
                    if button(last.is_some(), tf!("Move {name} up", name), pictures::up) {
                        swap = last.map(|last| (*at, last));
                    }
                    if own_styles {
                        let style = gauges[*at].style;
                        let shown = match style {
                            Gauges::Theme => tr("As chosen above"),
                            style => tr(style.name()),
                        };
                        let label = tf!("Style of {name}", name);
                        let size = vec2(ui.available_width(), 28.0);
                        let button = Button::new(shown).truncate();
                        let button = tinted(ui, |ui| ui.add_sized(size, button));
                        let spoken = format!("{label}: {shown}");
                        if button.accessible_name(&spoken).clicked() {
                            browse = Some((*reading, label, style));
                        }
                    }
                });
            });
            if held {
                dragging = true;
                let area = line.response.rect;
                let shape = egui::epaint::RectShape::new(
                    area.expand2(vec2(4.0, 1.0)),
                    palette.corners(4),
                    palette.hover,
                    Stroke::new(1.0, palette.accent),
                    StrokeKind::Inside,
                );
                ui.painter().set(behind, shape);
                // With half of the gap on each side the rows touch, so a gauge between two of them stays still.
                let area = area.expand2(vec2(0.0, ui.spacing().item_spacing.y / 2.0));
                if let Some(pointer) = ui.ctx().pointer_interact_pos() {
                    let to = if pointer.y > area.bottom() {
                        next
                    } else if pointer.y < area.top() {
                        last
                    } else {
                        None
                    };
                    swap = to.map(|to| (*at, to));
                }
                // A row that the edge of the page cuts off comes into view. Beyond the edge the list scrolls on.
                let pace = egui::style::ScrollAnimation::new(200.0, Rangef::new(0.1, 0.3));
                ui.scroll_to_rect_animation(area, None, pace);
            }
        }
        if !dragging {
            self.before_drag = None;
        } else if self.before_drag.is_none() {
            self.before_drag = Some(gauges.clone());
        }
        if let Some((one, other)) = swap {
            gauges.swap(one, other);
            // A quick drag passes more than one row.
            ui.ctx().request_repaint();
        }
        if let Some(at) = remove {
            self.draft.remove_gauge(at);
        }
        let drawn = self.draft.drawn(&devices);
        let others = Reading::all().filter(here);
        let others = others.filter(|reading| drawn.iter().all(|(shown, _)| shown != reading));
        let others: Vec<Reading> = others.collect();
        let about = tr("A reading that this computer does not tell stays a dash.");
        let mut added = None;
        let room = self.draft.shown_gauges.len() < MAX_GAUGES;
        ui.add_enabled_ui(room && !others.is_empty(), |ui| {
            choice(ui, tr("Add a gauge"), about, |ui| {
                select(ui, tr("Add a gauge"), tr("Choose…").into(), |ui| {
                    let others = others.into_iter().map(|one| (one.resource(), one));
                    fields::by_device(ui, &devices, others, |ui, reading| {
                        if ui.selectable_label(false, reading.name(&devices)).clicked() {
                            added = Some(reading);
                        }
                    });
                });
            });
        });
        if let Some(reading) = added {
            self.draft.add_gauge(&devices, reading);
        }
        let first = SavedLayout::first(&self.draft.monitoring).gauges;
        let changed = GaugeLayout::of(&self.draft) != first;
        ui.add_space(8.0);
        let reset = Button::new(tr("Reset to defaults"));
        if tinted(ui, |ui| ui.add_enabled(changed, reset)).clicked() {
            first.put(&mut self.draft);
        }
        if let Some((reading, title, style)) = browse {
            self.browse_styles(ui.ctx(), Some(reading), title, style);
        }
    }

    fn devices(&mut self, ui: &mut Ui, sample: Option<&SystemSample>) {
        let draft = &mut self.draft;
        let empty = SystemSample::default();
        let sample = sample.unwrap_or(&empty);
        let disks: Vec<Device<'_>> = sample
            .disks
            .iter()
            .map(|disk| (&*disk.id, &*disk.name))
            .collect();
        heading(ui, tr("Disk monitoring"));
        let first = ("", tr("First volume"));
        device(
            ui,
            tr("Primary disk"),
            &[first],
            &disks,
            &mut draft.monitoring.disk,
        );
        let choices = [("", tr("Next volume")), (NO_DISK, tr("None"))];
        device(
            ui,
            tr("Secondary disk"),
            &choices,
            &disks,
            &mut draft.monitoring.second_disk,
        );
        let none = [("", tr("None"))];
        let monitoring = &mut draft.monitoring;
        for (label, chosen) in [
            (tr("Third disk"), &mut monitoring.third_disk),
            (tr("Fourth disk"), &mut monitoring.fourth_disk),
        ] {
            device(ui, label, &none, &disks, chosen);
        }
        heading(ui, tr("Network"));
        let networks = sample.networks.iter();
        let networks: Vec<_> = networks
            .map(|network| (&*network.id, &*network.id))
            .collect();
        let automatic = ("", tr("Automatic, the busiest"));
        device(
            ui,
            tr("Network adapter"),
            &[automatic],
            &networks,
            &mut draft.monitoring.network,
        );
        if cfg!(windows) {
            probes(ui, &mut draft.monitoring);
        }
        heading(ui, "GPU");
        let gpus = sample.gpus.iter();
        let gpus: Vec<_> = gpus.map(|gpu| (&*gpu.id, &*gpu.name)).collect();
        device(
            ui,
            tr("Graphics processor"),
            &[automatic],
            &gpus,
            &mut draft.monitoring.gpu,
        );
        ui.add_space(8.0);
        let note =
            tr("A device that is not connected stays chosen and has no readings until it returns.");
        ui.label(RichText::new(note).small().weak());
    }

    fn history(&mut self, ui: &mut Ui) {
        heading(ui, tr("Recent history"));
        let note = tr("Detailed readings, held in memory.");
        choice(ui, tr("Keep readings for"), note, |ui| {
            let selected = minutes(self.draft.monitoring.history_minutes);
            select(ui, tr("Keep readings for"), selected, |ui| {
                for choice in settings::HISTORY_MINUTES {
                    let kept = &mut self.draft.monitoring.history_minutes;
                    ui.selectable_value(kept, choice, minutes(choice));
                }
            });
        });
        let note = tr(
            "Saves these readings on this computer every minute, with the names of the busiest \
            programs. Turning this off deletes what was saved.",
        );
        let none = Kinds::default();
        let recordings = Kinds {
            recordings: true,
            ..none
        };
        self.kept(
            ui,
            [tr("Keep history across restarts"), note],
            |monitoring| &mut monitoring.keep_history,
            None,
            (recordings, tr("saved history")),
        );
        heading(ui, tr("Longer trends"));
        let note = tr(
            "One-minute averages and peaks for the longer trends in History. They name no \
            programs.",
        );
        let trends = Kinds {
            trends: true,
            ..none
        };
        self.kept(
            ui,
            [tr("Keep resource trends"), note],
            |monitoring| &mut monitoring.keep_trends,
            Some((
                tr("Keep resource trends for"),
                |monitoring| &mut monitoring.keep_trend_days,
                &TREND_DAYS,
            )),
            (trends, tr("resource trends")),
        );
        let note = tr(
            "The busiest programs of each minute, with their names and what they used on average. This also \
            shows when each of them was used. Choose a minute in Longer trends to see them. Turning this off \
            deletes what was saved.",
        );
        let minutes = Kinds {
            minutes: true,
            ..none
        };
        self.kept(
            ui,
            [tr("Keep programs by minute"), note],
            |monitoring| &mut monitoring.keep_minutes,
            Some((
                tr("Keep programs by minute for"),
                |monitoring| &mut monitoring.keep_minute_days,
                &TREND_DAYS,
            )),
            (minutes, tr("programs by minute")),
        );
        let note = tr(
            "Processor time, reads and writes and GPU time of each program, by the hour, with the \
            names of the programs. For the list Usage, and for Memory growth the least memory of each \
            running process by the hour.",
        );
        let usage = Kinds {
            usage: true,
            ..none
        };
        self.kept(
            ui,
            [tr("Keep usage by program"), note],
            |monitoring| &mut monitoring.keep_usage,
            Some((
                tr("Keep usage by program for"),
                |monitoring| &mut monitoring.keep_usage_days,
                &USAGE_DAYS,
            )),
            (usage, tr("usage by program")),
        );
        let note = tr(
            "When the processor, the memory, a disk or the GPU is at its limit for three seconds, one program \
            keeps a processor busy for 30 seconds, an app does not respond, or no readings come for three \
            seconds, the 20 seconds before it and the 15 after it was noticed are saved on this computer, with \
            the names of the busiest programs. “Kept moments” in Longer trends lists them, also after a restart. \
            The newest 1,000 are kept, and none for longer than the days chosen here. Turning this off deletes \
            what was saved.",
        );
        let spikes = Kinds {
            spikes: true,
            ..none
        };
        self.kept(
            ui,
            [tr("Keep programs of spikes"), note],
            |monitoring| &mut monitoring.keep_spikes,
            Some((
                tr("Keep programs of spikes for"),
                |monitoring| &mut monitoring.keep_spike_days,
                &TREND_DAYS,
            )),
            (spikes, tr("kept spikes")),
        );
        let monitoring = &self.draft.monitoring;
        let usual = Kept {
            trends: if monitoring.keep_trends {
                monitoring.keep_trend_days
            } else {
                0
            },
            usage: if monitoring.keep_usage {
                monitoring.keep_usage_days
            } else {
                0
            },
            spikes: if monitoring.keep_spikes {
                monitoring.keep_spike_days
            } else {
                0
            },
            minutes: if monitoring.keep_minutes {
                monitoring.keep_minute_days
            } else {
                0
            },
            ..Default::default()
        };
        fields::size(ui, self.size, usual);
        if let Some(notice) = &self.notice {
            ui.add_space(12.0);
            announced(&ui.label(RichText::new(notice).color(theme::palette(ui).critical)));
        }
    }

    fn log(&mut self, ui: &mut Ui) {
        log_options(ui, &mut self.draft.log_options);
        ui.add_space(8.0);
        let note = tr(
            "With the names of programs and addresses. Turning this off deletes what was saved.",
        );
        let events = Kinds {
            events: true,
            ..Kinds::default()
        };
        self.kept(
            ui,
            [tr("Keep events across restarts"), note],
            |monitoring| &mut monitoring.keep_events,
            Some((
                tr("Keep events for"),
                |monitoring| &mut monitoring.keep_event_days,
                &USAGE_DAYS,
            )),
            (events, tr("log events")),
        );
    }

    /// Whether something is saved, with the button that deletes it at once, after a question.
    fn kept(
        &mut self,
        ui: &mut Ui,
        [label, about]: [&str; 2],
        on: fn(&mut Monitoring) -> &mut bool,
        days: Option<Days>,
        (kinds, what): (Kinds, &'static str),
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.add(Check::new(on(&mut self.draft.monitoring), label));
            ui.add_space(6.0);
            if let Some((name, days, choices)) = days {
                let on = *on(&mut self.draft.monitoring);
                ui.add_enabled_ui(on, |ui| {
                    fields::days(ui, name, days(&mut self.draft.monitoring), choices);
                });
            }
            if tinted(ui, |ui| ui.button(tf!("Clear {what}…", what))).clicked() {
                self.asking = Some((kinds, what));
            }
        });
        fields::note(ui, about);
        if self.asking.is_some_and(|(_, asked)| asked == what) {
            ui.label(tf!(
                "Delete all {what} from this computer? This cannot be undone.",
                what
            ));
            ui.horizontal(|ui| {
                if tinted(ui, |ui| ui.button(tr("Delete"))).clicked() {
                    self.clear = Some(kinds);
                    self.asking = None;
                }
                if tinted(ui, |ui| ui.button(tr("Keep"))).clicked() {
                    self.asking = None;
                }
            });
        }
        ui.add_space(6.0);
    }

    fn captures(&mut self, ui: &mut Ui, sample: Option<&SystemSample>) {
        let note = tr(
            "When a rule below holds for its time, the 30 seconds before it and the 15 after are \
            saved as an incident, with the names of the busiest programs. The newest 200 are kept.",
        );
        let on = &mut self.draft.monitoring.capture;
        toggle(ui, tr("Watch for problems"), note, on);
        let on = *on;
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for (part, name) in [
                (CaptureTab::BuiltIn, tr("Built-in triggers")),
                (CaptureTab::Named, tr("Apps, services and probes")),
                (CaptureTab::Alerts, tr("Alerts")),
                (CaptureTab::Report, tr("Report options")),
            ] {
                if tab(ui, name, self.captures == part, 13.0).clicked() {
                    self.captures = part;
                }
            }
        });
        below_tabs(ui);
        ui.add_enabled_ui(on, |ui| match self.captures {
            CaptureTab::BuiltIn => {
                self.rules(ui, sample);
            }
            CaptureTab::Named => {
                let mut rules = self.draft.monitoring.rules.iter();
                if rules.any(|rule| CaptureTab::Named.lists(rule.metric)) {
                    self.rules(ui, sample);
                } else {
                    ui.weak(tr("No app or service rules yet."));
                }
                self.new_rule(ui);
            }
            CaptureTab::Alerts => {
                ui.weak(tr("Get a notification when a drive runs low on space, an app exits or a service stops. Alerts save nothing. An app or service must be seen running first."));
                ui.add_space(6.0);
                self.rules(ui, sample);
                self.new_rule(ui);
            }
            CaptureTab::Report => self.report(ui),
        });
    }

    /// What happens when a rule holds.
    fn report(&mut self, ui: &mut Ui) {
        let monitoring = &mut self.draft.monitoring;
        let note = tr("Rules that only alert always notify.");
        toggle(
            ui,
            tr("Notify about captures"),
            note,
            &mut monitoring.notify,
        );
        choice(ui, tr("Wait before a rule fires again"), "", |ui| {
            let range = settings::COOLDOWN_MINUTES;
            let value = DragValue::new(&mut monitoring.cooldown_minutes)
                .range(range)
                // The default is less than one, which the arrow keys would round away.
                .speed(1.0)
                .suffix(tr(" min"));
            ui.add(value)
                .accessible_name(tr("Wait before a rule fires again"));
        });
        let Some(beside) = self.path.as_deref().and_then(Path::parent) else {
            return;
        };
        let folder = monitoring.incidents(beside);
        let shown = folder.display().to_string();
        choice(ui, tr("Save incidents to"), &shown, |ui| {
            if drawn_button(ui, true, tr("Open"), pictures::folder).clicked() {
                // It is made with the first incident, and the system would open another one instead.
                let _ = std::fs::create_dir_all(&folder);
                crate::processes::open(&folder);
            }
            let change = Button::new(tr("Change…"));
            let change = tinted(ui, |ui| ui.add_enabled(!self.files.running(), change));
            let help = tr("Incidents that are already saved stay where they are.");
            if change.on_hover_text(help).clicked() {
                self.files.with_dialog(ui.ctx(), move || {
                    let dialog = rfd::FileDialog::new()
                        .set_title(tr("Save incidents to"))
                        .set_directory(folder);
                    Ok(dialog.pick_folder().map_or(Done::Nothing, Done::Folder))
                });
            }
            if !monitoring.capture_folder.is_empty()
                && tinted(ui, |ui| ui.button(tr("Reset"))).clicked()
            {
                monitoring.capture_folder.clear();
            }
        });
    }

    /// The rules of the chosen tab. Returns how wide they are.
    fn rules(&mut self, ui: &mut Ui, sample: Option<&SystemSample>) -> f32 {
        let monitoring = &mut self.draft.monitoring;
        let empty = SystemSample::default();
        let devices = Devices::new(monitoring, sample.unwrap_or(&empty));
        let part = self.captures;
        let mut removed = None;
        let table = Grid::new("rules").spacing([12.0, 6.0]);
        // The window can be made narrower than this.
        let shown = ScrollArea::horizontal().id_salt("rules").show(ui, |ui| {
            let mut lines = Vec::new();
            let table = table.show(ui, |ui| {
                let titles = [tr("Rule"), tr("Limit"), tr("For"), tr("Only alert")];
                // Alerts never do anything else.
                let count = if part == CaptureTab::Alerts { 3 } else { 4 };
                for (index, title) in titles[..count].iter().enumerate() {
                    let title = RichText::new(*title).strong();
                    if index == 3 {
                        ui.scope(|ui| {
                            ui.set_max_width(64.0);
                            ui.add(egui::Label::new(title).wrap());
                        });
                    } else {
                        ui.label(title);
                    }
                }
                lines.push(ui.min_rect().bottom());
                ui.end_row();
                let rules = monitoring.rules.iter_mut().enumerate();
                let listed = |rule: &Rule| {
                    part.lists(rule.metric) && devices.offers(captures::resource(rule.metric))
                };
                for (index, rule) in rules.filter(|(_, rule)| listed(rule)) {
                    if rule_row(ui, rule, &devices) {
                        removed = Some(index);
                    }
                    lines.push(ui.min_rect().bottom());
                    ui.end_row();
                }
            });
            let area = table.response.rect.expand(3.0).intersect(ui.clip_rect());
            widgets::row_lines(ui, area, &lines);
        });
        if let Some(index) = removed {
            monitoring.rules.remove(index);
        }
        shown.content_size.x
    }

    /// Adds a rule about something with a name to the chosen tab.
    fn new_rule(&mut self, ui: &mut Ui) {
        let alerts = self.captures == CaptureTab::Alerts;
        let mut kinds = kinds();
        kinds.retain(|(metric, ..)| metric.only_alerts() == alerts);
        ui.add_space(10.0);
        ui.label(if alerts {
            tr("Alert when")
        } else if cfg!(windows) {
            tr("Watch one program, service or address")
        } else {
            tr("Watch one program")
        });
        let monitoring = &mut self.draft.monitoring;
        ui.horizontal(|ui| {
            let before = self.metric;
            if before.only_alerts() != alerts {
                self.metric = kinds[0].0;
            }
            let chosen = kinds.iter().find(|(metric, ..)| *metric == self.metric);
            widgets::select(
                ui,
                tr("What to watch"),
                chosen.map_or("", |kind| kind.1).into(),
                |ui| {
                    for (metric, name, ..) in &kinds {
                        ui.selectable_value(&mut self.metric, *metric, *name);
                    }
                },
            );
            if before.is_probe() != self.metric.is_probe() {
                self.program.clear();
            }
            if self.metric.is_probe() {
                let known = monitoring.probed();
                if known.is_empty() {
                    ui.weak(tr("First choose addresses under Monitored devices."));
                    return;
                }
                if !known.contains(&self.program) {
                    self.program.clone_from(&known[0]);
                }
                widgets::select(ui, tr("Address"), self.program.clone(), |ui| {
                    for address in known {
                        ui.selectable_value(&mut self.program, address.clone(), address);
                    }
                });
            } else {
                let (label, hint) = if self.metric.is_service() {
                    (tr("Service"), tr("Name, such as Spooler"))
                } else {
                    (tr("Program"), tr("Name, such as backup.exe"))
                };
                let name = TextEdit::singleline(&mut self.program)
                    .hint_text(hint)
                    .desired_width((ui.available_width() - 110.0).max(120.0));
                let name = ui.add(name).accessible_name(label);
                if std::mem::take(&mut self.show_rule) {
                    name.scroll_to_me(Some(Align::Center));
                    name.request_focus();
                }
            }
            let same = monitoring.rules.iter();
            let same = same.filter(|rule| rule.metric == self.metric);
            let room = same.count() < MAX_PROGRAMS;
            let named = !self.program.trim().is_empty();
            if tinted(ui, |ui| {
                ui.add_enabled(room && named, Button::new(tr("Add")))
            })
            .clicked()
                && let Some((metric, _, limit, seconds)) = chosen
            {
                let rule = Rule {
                    on: true,
                    program: std::mem::take(&mut self.program).trim().into(),
                    ..Rule::new(*metric, *limit, *seconds)
                };
                // Saving keeps only one of them.
                monitoring
                    .rules
                    .retain(|old| !resourcemon_monitor::settings::same(old, &rule));
                monitoring.rules.push(rule);
            }
        });
    }
}

/// A drop-down list of all there is of something.
fn one_of<T: Copy + PartialEq>(ui: &mut Ui, name: &str, value: &mut T, all: &[(T, &'static str)]) {
    let selected = all.iter().find(|(one, _)| one == value);
    let selected = selected.map_or("", |(_, name)| tr(name));
    select(ui, name, selected.into(), |ui| {
        for (one, name) in all {
            ui.selectable_value(value, *one, tr(name));
        }
    });
}

/// What the log beside the dashboard tells, and how. All of it shows without scrolling, so some notes wait for the pointer.
fn log_options(ui: &mut Ui, options: &mut LogOptions) {
    let name = tr("A line of averages every");
    choice(ui, name, "", |ui| {
        let text = |seconds: u32| format::length(seconds.into());
        select(ui, name, text(options.every), |ui| {
            for seconds in LogOptions::EVERY {
                ui.selectable_value(&mut options.every, seconds, text(seconds));
            }
        });
    });
    heading(ui, tr("High readings"));
    ui.columns(2, |sides| {
        for (at, (name, limit)) in [
            (tr("CPU"), &mut options.cpu),
            (tr("Memory"), &mut options.memory),
            (tr("Disks"), &mut options.disks),
            (tr("GPU"), &mut options.gpu),
        ]
        .into_iter()
        .enumerate()
        {
            sides[at / 2].horizontal(|ui| {
                let half = ui.available_width() / 2.0;
                let start = ui.cursor().left();
                ui.add(Check::new(&mut limit.on, name));
                ui.add_space((start + half - ui.cursor().left()).max(0.0));
                let percent = DragValue::new(&mut limit.percent)
                    .range(LogOptions::PERCENT)
                    .prefix(tr("above "))
                    .suffix("%");
                ui.add_enabled(limit.on, percent)
                    .accessible_name(tf!("Limit of {name}", name));
            });
        }
    });
    let below = log::BELOW;
    let text = tf!(
        "The log names the busiest programs then, if they are known, and says when the reading is {below} points below its limit again.",
        below
    );
    note(ui, &text);
    heading(ui, tr("Other events"));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 20.0;
        ui.add(Check::new(&mut options.missing, tr("Missing readings")));
        ui.add(Check::new(
            &mut options.addresses,
            tr("Addresses that do not answer"),
        ))
        .on_hover_text(tr(
            "Those of “Record network latency” under “Monitored devices”.",
        ));
        ui.add(Check::new(
            &mut options.rules,
            tr("Rules and their captures"),
        ))
        .on_hover_text(tr(
            "Those under “Automatic captures”, with their own limits and times.",
        ));
    });
    let name = tr("Must last");
    let about = tr(
        "For high and missing readings and for addresses. With a shorter time, short peaks are told too.",
    );
    choice(ui, name, about, |ui| {
        let hold = DragValue::new(&mut options.hold)
            .range(LogOptions::HOLD)
            .suffix(" s");
        ui.add(hold).accessible_name(name);
    });
    heading(ui, tr("Effects"));
    let name = tr("New lines appear");
    let about = if options.entry == Entry::Decoded {
        tr("Decoded lines cannot be read until their signs settle.")
    } else {
        ""
    };
    choice(ui, name, about, |ui| {
        let half = vec2(
            (ui.available_width() - ui.spacing().item_spacing.x) / 2.0,
            32.0,
        );
        ui.allocate_ui(half, |ui| {
            ui.add_enabled_ui(options.entry != Entry::AtOnce, |ui| {
                one_of(ui, tr("Speed"), &mut options.pace, &Pace::ALL);
            });
        });
        one_of(ui, name, &mut options.entry, &Entry::ALL);
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 20.0;
        ui.add(Check::new(&mut options.flash, tr("Event flash")))
            .on_hover_text(tr(
                "The row of a new event lights up in its color for a second.",
            ));
        ui.add(Check::new(&mut options.afterglow, tr("Phosphor afterglow")))
            .on_hover_text(tr("New text begins bright and dims, as on an old screen."));
    });
    ui.add_space(8.0);
    let reset = Button::new(tr("Reset to defaults"));
    let changed = *options != LogOptions::default();
    if tinted(ui, |ui| ui.add_enabled(changed, reset)).clicked() {
        *options = LogOptions::default();
    }
}

/// What can be watched about something with a name, with the limit and the duration to begin with.
fn kinds() -> Vec<(Metric, &'static str, f64, u32)> {
    let mut kinds = vec![
        (Metric::ProgramExit, tr("Stopped running"), 1.0, 10),
        (Metric::ProgramCpu, tr("CPU above a limit"), 90.0, 30),
        (
            Metric::ProgramMemory,
            tr("Memory above a limit"),
            1_024.0,
            30,
        ),
    ];
    // Other systems do not tell any of this.
    if cfg!(windows) {
        kinds.extend([
            (
                Metric::ProgramNetwork,
                tr("Network above a limit"),
                50.0,
                10,
            ),
            (Metric::ServiceStop, tr("Service: stopped"), 1.0, 10),
            (
                Metric::ServiceCpu,
                tr("Service: CPU above a limit"),
                90.0,
                30,
            ),
            (
                Metric::ServiceMemory,
                tr("Service: memory above a limit"),
                1_024.0,
                30,
            ),
            (
                Metric::ServiceNetwork,
                tr("Service: network above a limit"),
                50.0,
                10,
            ),
            (Metric::ProbeSlow, tr("Address: slow answers"), 100.0, 3),
            (Metric::ProbeTimeout, tr("Address: no answer"), 1.0, 3),
        ]);
    }
    kinds
}

/// One rule in the list. Returns whether to remove it.
fn rule_row(ui: &mut Ui, rule: &mut Rule, devices: &Devices) -> bool {
    // What the other columns leave at the default size. Disks and programs can have long names.
    const ROOM: f32 = 195.0;
    let mut name = captures::name(rule.metric, devices);
    if rule.metric.is_named() {
        name = format!("{}: {name}", rule.program);
    }
    let palette = theme::palette(ui);
    let color = match rule.metric {
        // These are not about any one resource.
        Metric::NotResponding => palette.text,
        Metric::AnyProgram | Metric::AnyDiskSpace | Metric::ProgramExit | Metric::ServiceStop => {
            palette.weak
        }
        metric => palette.chart.of(captures::resource(metric)),
    };
    ui.add(Check::new(&mut rule.on, &name).mark(color).room(ROOM));
    if rule.metric.has_limit() {
        rule_limit(ui, rule, &name);
    } else {
        ui.label("");
    }
    rule_seconds(ui, rule, &name);
    if !rule.metric.only_alerts() {
        ui.add(Check::new(&mut rule.alert_only, ""))
            .accessible_name(tf!("Only alert about {name}", name));
    }
    if rule.metric.is_named() {
        let short = [true, false, false];
        return picture_button(ui, tr("Remove"), pictures::cancel, short).clicked();
    }
    false
}

/// The limit of a rule that has one, to change.
pub fn rule_limit(ui: &mut Ui, rule: &mut Rule, name: &str) {
    let below = rule.metric.is_space();
    let limit = DragValue::new(&mut rule.limit)
        .range(rule.metric.limits())
        .prefix(if below { tr("below ") } else { tr("above ") })
        .max_decimals(1);
    let unit = captures::unit(rule.metric);
    let label = tf!("Limit of {name}", name);
    if matches!(
        rule.metric,
        Metric::AnyProgram | Metric::ProgramCpu | Metric::ServiceCpu
    ) {
        // This one is long.
        ui.vertical(|ui| {
            ui.add(limit.suffix("%")).accessible_name(&label);
            ui.add(egui::Label::new(RichText::new(unit).small().weak()).extend());
        });
    } else {
        ui.add(limit.suffix(unit)).accessible_name(&label);
    }
}

/// How long it must hold, to change.
pub fn rule_seconds(ui: &mut Ui, rule: &mut Rule, name: &str) {
    let seconds = DragValue::new(&mut rule.seconds)
        .range(1..=300)
        .speed(1.0)
        .suffix(if rule.metric.is_probe() {
            tr(" in a row")
        } else {
            " s"
        });
    ui.add(seconds)
        .accessible_name(tf!("Duration of {name}", name));
}

/// The address to begin with, as in WinMon: a public name server of Google.
const FIRST_TARGET: &str = "8.8.8.8";

/// An ID and a name.
type Device<'a> = (&'a str, &'a str);

/// Which addresses are asked for an answer.
fn probes(ui: &mut Ui, monitoring: &mut Monitoring) {
    let note = tr(
        "Asks one of these addresses every five seconds, and keeps for 7 days whether it answered and how \
        fast. Shown in History under Longer trends, for the network.",
    );
    let before = monitoring.probe;
    toggle(
        ui,
        tr("Record network latency"),
        note,
        &mut monitoring.probe,
    );
    if !monitoring.probe {
        return;
    }
    let targets = &mut monitoring.probe_targets;
    if !before && targets.is_empty() {
        targets.push(FIRST_TARGET.into());
    }
    for index in 0..MAX_TARGETS {
        let mut target = targets.get(index).cloned().unwrap_or_default();
        let label = tf!("Address {number}", number = index + 1);
        let wrong = !target.trim().is_empty() && !is_target(target.trim());
        let note = if wrong {
            tr("Not a host name or an IP address.")
        } else {
            ""
        };
        choice(ui, &label, note, |ui| {
            let edit = TextEdit::singleline(&mut target)
                .hint_text(tr("Host name or IP address"))
                .char_limit(253)
                .desired_width(ui.available_width() - 8.0);
            if ui.add(edit).accessible_name(&label).changed() {
                targets.resize(targets.len().max(index + 1), String::new());
                targets[index] = target;
                while targets.last().is_some_and(String::is_empty) {
                    targets.pop();
                }
            }
        });
    }
}

fn device(
    ui: &mut Ui,
    label: &str,
    general: &[Device<'_>],
    devices: &[Device<'_>],
    chosen: &mut String,
) {
    choice(ui, label, "", |ui| {
        let all = || general.iter().chain(devices);
        let selected = all().find(|(id, _)| *id == chosen);
        let selected = match selected {
            Some((_, name)) => (*name).to_owned(),
            None => tf!("{chosen} (not connected)", chosen),
        };
        select(ui, label, selected, |ui| {
            for (id, name) in all() {
                if ui.selectable_label(*id == chosen, *name).clicked() {
                    *chosen = (*id).to_owned();
                }
            }
        });
    });
}

/// What a theme changes besides colors, which is nothing where the system asks for high contrast.
pub fn design_of(ui: &Ui, theme: Theme) -> &'static Design {
    if theme::high_contrast(ui.ctx()) {
        &Design::PLAIN
    } else {
        &theme::finish(theme, ui.visuals().dark_mode).design
    }
}

/// Where the gauges are, to choose.
fn select_side(ui: &mut Ui, settings: &mut Settings) {
    let own = design_of(ui, settings.theme).side;
    let default = tf!("{name} (theme default)", name = tr(own.name()));
    let selected = match settings.gauge_side {
        GaugeSide::Theme => default.clone(),
        chosen => tr(chosen.name()).into(),
    };
    select(ui, tr("Position of the gauges"), selected, |ui| {
        ui.selectable_value(&mut settings.gauge_side, GaugeSide::Theme, default);
        for (side, name) in GaugeSide::ALL {
            ui.selectable_value(&mut settings.gauge_side, side, tr(name));
        }
    });
}

/// How many of the gauges are at the left with gauges at both sides, to choose.
fn select_left(ui: &mut Ui, settings: &mut Settings, devices: &Devices) {
    let half = tr("Half of them");
    let now = settings.at_left(devices);
    let selected = now.map_or(half.into(), |count| count.to_string());
    let mut chosen = now;
    select(ui, tr("Gauges at the left"), selected, |ui| {
        ui.selectable_value(&mut chosen, None, half);
        for count in 0..=settings.sided(devices).count() {
            ui.selectable_value(&mut chosen, Some(count), count.to_string());
        }
    });
    if chosen != now {
        settings.gauges_left = None;
        if let Some(count) = chosen {
            settings.set_left(devices, count);
        }
    }
}

/// Whether the compact view can be a column, also while the whole window shows.
fn fits_as_column(ui: &Ui, draft: &Settings, devices: &Devices) -> bool {
    let room = vec2(draft.compact_width, compact_room(ui));
    let compact = Settings {
        compact: true,
        ..draft.clone()
    };
    arrange(&compact, devices, design_of(ui, draft.theme), room)
        .side
        .is_beside()
}

/// A picture of where the gauges are in the main window, with their names.
fn picture_of_gauges(ui: &mut Ui, draft: &Settings, devices: &Devices) {
    const COLUMN: f32 = 110.0;
    let design = design_of(ui, draft.theme);
    let room = if draft.compact {
        vec2(draft.compact_width, compact_room(ui))
    } else {
        Vec2::from(draft.window) - vec2(0.0, title::HEIGHT)
    };
    let placed = arrange(draft, devices, design, room);
    let high = arrange(draft, devices, design, vec2(room.x, f32::INFINITY));
    let drawn = draft.drawn(devices);
    let name = |at: usize| drawn[at].0.name(devices);
    let mut names = placed.order().into_iter().map(name);
    let rows = placed.rows.iter();
    let named: Vec<Vec<String>> = rows
        .map(|row| names.by_ref().take(row.len()).collect())
        .collect();

    let palette = theme::palette(ui);
    let beside = placed.side.is_beside();
    // Those beside the chart are many, and the list below should stay in view.
    let tall = if beside { 22.0 } else { 30.0 };
    // The compact view has nothing but gauges.
    let others = !draft.compact;
    let count = if beside {
        // Without gauges beside it, the chart still has a place.
        placed.across.len() + placed.highest().max(1) + usize::from(placed.of_chart.is_some())
    } else {
        placed.rows.len() + usize::from(others)
    };
    let size = vec2(ui.available_width(), tall * count as f32);
    let (mut area, response) = ui.allocate_exact_size(size, Sense::hover());
    let (across, below) =
        area.split_top_bottom_at_y(area.top() + tall * placed.across.len() as f32);
    area = below;
    let lists = placed.of_chart.map(|_| {
        let (chart, lists) = area.split_top_bottom_at_y(area.bottom() - tall);
        area = chart;
        lists
    });
    let spoken: Vec<String> = named.iter().map(|row| row.join(", ")).collect();
    let spoken = if placed.side == GaugeSide::Both {
        let [left, right] = placed.sides().map(|rows| spoken[rows].join(", "));
        let (at_left, at_right) = (tr("At the left"), tr("At the right"));
        format!("{at_left}: {left}. {at_right}: {right}")
    } else {
        let rows = tf!("Rows of gauges: {rows}", rows = spoken.join("; "));
        if others {
            format!("{}. {rows}", tr(placed.side.name()))
        } else {
            rows
        }
    };
    let spoken = if placed.across.is_empty() {
        spoken
    } else {
        let names: Vec<String> = placed.across.iter().map(|at| name(*at)).collect();
        format!("{}: {}. {spoken}", tr("At the top"), names.join("; "))
    };
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, &spoken));
    let columns = placed.columns as f32;
    // The gauges at the left and at the right have an area each. A strip needs only one.
    let sides = placed.sides();
    let (gauges, rest) = if beside {
        let wide = if placed.quantum_bank {
            area.width() * 0.46
        } else {
            columns * COLUMN
        };
        let [left, right] = sides
            .clone()
            .map(|rows| if rows.is_empty() { 0.0 } else { wide });
        let (left, rest) = area.split_left_right_at_x(area.left() + left);
        let (rest, right) = rest.split_left_right_at_x(area.right() - right);
        ([left, right], rest)
    } else if placed.side == GaugeSide::Bottom {
        let (rest, gauges) = area.split_top_bottom_at_y(area.top() + tall);
        ([gauges; 2], rest)
    } else {
        let end = area.top() + tall * placed.rows.len() as f32;
        let (gauges, rest) = area.split_top_bottom_at_y(end);
        ([gauges; 2], rest)
    };
    let tile = |place: Rect, name: &str, fill: Color32, color: Color32| {
        let place = place.shrink(2.0);
        let line = Stroke::new(1.0, palette.border);
        let painter = ui.painter();
        painter.rect(place, palette.corners(4), fill, line, StrokeKind::Inside);
        let font = FontId::proportional(12.0);
        let mut text = LayoutJob::simple_singleline(name.to_owned(), font, color);
        text.wrap = TextWrapping::truncate_at_width(place.width() - 10.0);
        let text = painter.layout_job(text);
        painter.galley(place.center() - text.size() / 2.0, text, color);
    };
    if others {
        let name = if lists.is_some() {
            tr("Chart")
        } else {
            tr("Chart and lists")
        };
        tile(rest, name, Color32::TRANSPARENT, palette.weak);
    }
    if let Some(lists) = lists {
        tile(lists, tr("Lists"), Color32::TRANSPARENT, palette.weak);
    }
    for (row, at) in placed.across.iter().enumerate() {
        let top = across.top() + tall * row as f32;
        let place = across.with_min_y(top).with_max_y(top + tall);
        tile(place, &name(*at), palette.control, palette.text);
    }
    for (gauges, rows) in gauges.into_iter().zip(sides) {
        let mut top = gauges.top();
        let places = placed.places[rows.clone()].iter();
        // Each side has the whole height.
        let tall = if beside {
            gauges.height() / places.clone().sum::<usize>().max(1) as f32
        } else {
            tall
        };
        let rows = placed.rows[rows.clone()].iter().zip(&named[rows]);
        for ((parts, names), places) in rows.zip(places) {
            let tall = tall * *places as f32;
            let mut left = gauges.left();
            for (part, name) in parts.iter().zip(names) {
                let size = vec2(gauges.width() * part, tall);
                let place = Rect::from_min_size(pos2(left, top), size);
                tile(place, name, palette.control, palette.text);
                left += size.x;
            }
            top += tall;
        }
    }
    if beside && others {
        let about = tr(
            "At the left and at the right, a gauge can be twice as high, and the details of the gauges only show when you point at them.",
        );
        note(ui, about);
    }
    let wanted = draft.gauge_side.or(design.side);
    if others && wanted != placed.side {
        note(
            ui,
            tr("There is no room beside the chart now. Until there is, the gauges are at the top."),
        );
    }
    let fewer = placed.side == high.side && placed.rows != high.rows && !beside;
    if fewer || !placed.shrunk.is_empty() {
        note(ui, tr(quick::TOO_LARGE));
    }
}

/// The style of the gauges, to choose.
pub fn select_gauges(ui: &mut Ui, settings: &mut Settings) {
    let own = design_of(ui, settings.theme).gauges;
    let default = tf!("{name} (theme default)", name = tr(own.name()));
    let selected = match settings.gauges {
        Gauges::Theme => default.clone(),
        chosen => tr(chosen.name()).into(),
    };
    select(ui, tr("Gauge style"), selected, |ui| {
        egui::containers::menu::menu_style(ui.style_mut());
        ui.selectable_value(&mut settings.gauges, Gauges::Theme, default);
        for (group, styles) in Gauges::GROUPS {
            quick::list(ui, false, tr(group), |ui| {
                for &gauges in styles {
                    ui.selectable_value(&mut settings.gauges, gauges, tr(gauges.name()));
                }
            });
        }
    });
}

/// The time in which a gauge looks for its peak, to choose.
pub fn select_peak(ui: &mut Ui, chosen: &mut u32) {
    select(ui, tr("Gauge peak marker"), minutes(*chosen), |ui| {
        for choice in settings::PEAK_MINUTES {
            ui.selectable_value(chosen, choice, minutes(choice));
        }
    });
}

fn minutes(minutes: u32) -> String {
    match minutes {
        1 => tr("1 minute").into(),
        _ => tf!("{minutes} minutes", minutes),
    }
}

/// The name of a palette. The one that follows the theme says which one that is now.
fn palette_name(palette: ChartPalette, theme: Theme, dark: bool) -> String {
    let named = |palette| PALETTES.iter().find(|colors| colors.palette == palette);
    match named(palette) {
        Some(colors) => tr(colors.name).into(),
        None => {
            let own = named(theme::finish(theme, dark).palette);
            let name = own.map_or("", |colors| tr(colors.name));
            tf!("{name} (theme default)", name)
        }
    }
}

/// The width of the swatches.
const SWATCHES: f32 = 6.0 * 16.0;

/// A palette's name with its colors at the right. They are a part of the button, so that a click on them counts.
fn palette_button(selected: bool, name: String, look: &Settings) -> Button<'_> {
    let colors = Atom::paint(vec2(SWATCHES, 12.0), |ui, args| {
        swatches(ui, args.rect.min, look);
    });
    Button::selectable(selected, name)
        .truncate()
        .right_text(colors)
}

/// A palette's colors as small squares.
fn swatches(ui: &Ui, at: egui::Pos2, settings: &Settings) {
    const SIZE: f32 = 12.0;
    let colors = theme::swatches(ui, settings);
    for (index, color) in (0_u8..).zip(colors) {
        let corner = at + vec2(f32::from(index) * 16.0, 0.0);
        ui.painter()
            .rect_filled(Rect::from_min_size(corner, Vec2::splat(SIZE)), 3, color);
    }
}

const EXAMPLE_SECONDS: f64 = 120.0;

/// Two minutes with one spike, as WinMon's preview has.
pub fn example() -> History {
    let mut history = History::new(Duration::from_secs(EXAMPLE_SECONDS as u64));
    let disk = |id: &str, active: f64| DiskSample {
        id: id.into(),
        name: id.into(),
        total: 1 << 40,
        available: 1 << 39,
        read: Some(active * 1.2e6),
        write: Some(active * 3e5),
        active: Some(active as f32),
        response_ms: None,
        ..Default::default()
    };
    for second in 0..=120_u32 {
        let spike = (-((f64::from(second) - 92.0) / 9.0).powi(2)).exp();
        let mut sample = SystemSample {
            elapsed: f64::from(second),
            ..Default::default()
        };
        sample.cpu.total = Some((32.0 + 40.0 * spike) as f32);
        sample.cpu.logical = (0..16_u8)
            .map(|core| (12.0 + 5.0 * f32::from(core * 7 % 16) + 30.0 * spike as f32).min(100.0))
            .collect();
        sample.cpu.temperature = Some((48.0 + 30.0 * spike) as f32);
        sample.cpu.power = Some((35.0 + 60.0 * spike) as f32);
        sample.board = vec![resourcemon_core::BoardSensor {
            kind: resourcemon_core::BoardSensorKind::Fan,
            name: "CPU".into(),
            value: (900.0 + 700.0 * spike) as f32,
        }];
        sample.memory.total = 32 << 30;
        sample.memory.committed = Some(24 << 30);
        sample.memory.commit_limit = Some(48 << 30);
        sample.memory.used = (f64::from(17_u32 << 10) + 4_000.0 * spike) as u64 * (1 << 20);
        sample.disks = vec![
            disk("C:", 6.0 + 60.0 * spike),
            disk("D:", 3.0 + 18.0 * spike),
        ];
        sample.networks = vec![NetworkSample {
            id: "1".into(),
            receive: Some(9e5 + 5e6 * spike),
            transmit: Some(1.5e5),
            total_received: 0,
            total_transmitted: 0,
            since_start: None,
            link_bits_per_second: None,
        }];
        sample.gpus = vec![resourcemon_core::GpuSample {
            id: "1".into(),
            name: Arc::from("GPU"),
            usage: Some((10.0 + 40.0 * spike) as f32),
            memory_used: Some(6 << 30),
            memory_total: Some(16 << 30),
            temperature: Some((44.0 + 20.0 * spike) as f32),
            power: Some((40.0 + 120.0 * spike) as f32),
            power_percent: Some((15.0 + 45.0 * spike) as f32),
            ..Default::default()
        }];
        history.push(sample, Duration::from_secs(1));
    }
    history
}

/// Shows the pictures of the styles with the readings of `example`.
pub fn show_styles(
    ctx: &Context,
    styles: &mut Styles,
    settings: &Settings,
    example: &History,
) -> Option<Outcome<Gauges>> {
    let example = Example {
        history: example,
        sample: example.latest()?,
        devices: &example_devices(example),
        seconds: EXAMPLE_SECONDS,
    };
    styles.show(ctx, settings, &example)
}

fn example_devices(example: &History) -> Devices {
    let sample = example.latest().cloned().unwrap_or_default();
    Devices::new(&Settings::default().monitoring, &sample)
}

/// Whoever had the palette or the gauges of the theme gets those of the new theme. Each theme has its own sizes of gauges.
pub fn choose_theme(draft: &mut Settings, theme: Theme, dark: bool) {
    if draft.theme == theme {
        return;
    }
    let old = theme::finish(draft.theme, dark);
    if draft.palette == old.palette {
        draft.palette = ChartPalette::Theme;
    }
    if draft.gauges == old.design.gauges {
        draft.gauges = Gauges::Theme;
    }
    draft.change_theme(theme);
}

/// Whether the chart palette, the gauges and their position are those of the theme.
pub fn looks_as_theme(settings: &Settings) -> bool {
    settings.custom().is_none()
        && settings.palette == ChartPalette::Theme
        && settings.gauges == Gauges::Theme
        && (settings.sync_gauges
            || settings
                .shown_gauges
                .iter()
                .all(|gauge| gauge.style == Gauges::Theme))
        && settings.gauge_side == GaugeSide::Theme
        && settings.gauges_left.is_none()
        && settings.gauges_beside_chart.is_none()
}

/// Gives up what the user chose apart from the theme, so that it looks like its picture.
pub fn look_as_theme(settings: &mut Settings) {
    settings.custom_palette.clear();
    settings.palette = ChartPalette::Theme;
    settings.gauges = Gauges::Theme;
    settings.sync_gauges = true;
    settings.gauge_side = GaugeSide::Theme;
    settings.gauges_left = None;
    settings.gauges_beside_chart = None;
}

/// Separates tabs from their page, in the themes whose tabs do not have a line of their own.
fn below_tabs(ui: &mut Ui) {
    if theme::palette(ui).design.frames == Frames::Wrapped {
        ui.add_space(8.0);
    } else {
        ui.separator();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::GaugeWidth;

    #[test]
    fn preferences_follow_the_menu_unless_they_were_changed_there() {
        let before = Settings::default();
        let now = Settings {
            theme: Theme::Copper,
            custom_palette: "Mine".into(),
            gauges: Gauges::Needle,
            sync_gauges: false,
            gauge_side: GaugeSide::Left,
            ..before.clone()
        };
        let own = Settings {
            gauges: Gauges::Orbit,
            ..before.clone()
        };
        let mut preferences = Preferences::new(&own, None, tray::Status::Off);
        preferences.follow(&before, &now);
        let expected = Settings {
            gauges: Gauges::Orbit,
            ..now
        };
        assert_eq!(preferences.draft, expected);
    }

    #[test]
    fn preferences_keep_the_sizes_of_each_theme_apart() {
        let sized = |settings: &Settings, at: usize| {
            let mut settings = settings.clone();
            settings.shown_gauges[at].width = GaugeWidth::Double;
            settings
        };
        let themed = |settings: &Settings, theme| {
            let mut settings = settings.clone();
            choose_theme(&mut settings, theme, true);
            settings
        };
        let before = themed(&Settings::default(), Theme::Slate);
        let preferences = |draft: &Settings| Preferences::new(draft, None, tray::Status::Off);
        // Another theme was chosen here, and then a size on the dashboard.
        let mut open = preferences(&themed(&before, Theme::Copper));
        open.follow(&before, &sized(&before, 0));
        assert_eq!(open.draft, themed(&sized(&before, 0), Theme::Copper));
        // A size was chosen here, and then another theme on the dashboard.
        let mut open = preferences(&sized(&before, 1));
        open.follow(&before, &themed(&before, Theme::Copper));
        assert_eq!(open.draft, themed(&sized(&before, 1), Theme::Copper));
        // Only the dashboard changed.
        let mut open = preferences(&sized(&before, 0));
        let now = themed(&sized(&before, 0), Theme::Copper);
        open.follow(&sized(&before, 0), &now);
        assert_eq!(open.draft, now);
    }

    #[test]
    fn preferences_keep_an_unsaved_size_when_the_dashboard_switches_to_that_theme() {
        let mut before = Settings::default();
        choose_theme(&mut before, Theme::Slate, true);
        let mut now = before.clone();
        choose_theme(&mut now, Theme::Copper, true);
        for theme in [Theme::Copper, Theme::Slate] {
            let mut preferences = Preferences::new(&before, None, tray::Status::Off);
            choose_theme(&mut preferences.draft, Theme::Copper, true);
            preferences.draft.shown_gauges[0].width = GaugeWidth::Double;
            choose_theme(&mut preferences.draft, theme, true);
            preferences.follow(&before, &now);
            assert_eq!(preferences.draft.theme, Theme::Copper);
            assert_eq!(preferences.draft.shown_gauges[0].width, GaugeWidth::Double);
        }
    }

    #[test]
    fn a_rule_that_is_not_added_yet_is_not_dropped() {
        let settings = Settings::default();
        let mut preferences = Preferences::new(&settings, None, tray::Status::Off);
        assert_eq!(preferences.check(None), None);
        preferences.watch(Metric::ProgramExit, "backup.exe".into());
        let (section, _) = preferences.check(None).expect("a refusal");
        assert!(section == Section::Captures);
        preferences.program.clear();
        assert_eq!(preferences.check(None), None);
    }

    #[test]
    fn a_theme_can_take_back_what_was_chosen_apart_from_it() {
        let mut settings = Settings::default();
        assert!(looks_as_theme(&settings));
        settings.palette = ChartPalette::Neon;
        settings.gauge_side = GaugeSide::Left;
        assert!(!looks_as_theme(&settings));
        look_as_theme(&mut settings);
        assert_eq!(settings, Settings::default());
        settings.gauges_left = Some(1);
        assert!(!looks_as_theme(&settings));
        look_as_theme(&mut settings);
        assert_eq!(settings, Settings::default());
        settings.sync_gauges = false;
        assert!(looks_as_theme(&settings), "no gauge has its own style");
        settings.shown_gauges[0].style = Gauges::Orbit;
        assert!(!looks_as_theme(&settings));
        look_as_theme(&mut settings);
        assert!(looks_as_theme(&settings));
    }

    #[test]
    fn the_rules_fit_in_the_window_in_every_language() {
        let ctx = Context::default();
        let run = |draw: &mut dyn FnMut(&mut Ui)| {
            let mut output = ctx.run_ui(Default::default(), draw);
            output.textures_delta.clear();
        };
        run(&mut |ui| theme::install_fonts(ui.ctx()));
        let mut wide = Vec::new();
        for (id, _) in lang::LANGUAGES {
            lang::choose(id);
            let mut settings = Settings::default();
            // Their rules are only listed once they are chosen.
            settings.monitoring.third_disk = "F:\\".into();
            settings.monitoring.fourth_disk = "G:\\".into();
            for (metric, _, limit, seconds) in kinds() {
                settings.monitoring.rules.push(Rule {
                    program: "a-program-with-a-long-name.exe".into(),
                    ..Rule::new(metric, limit, seconds)
                });
            }
            let mut window = Preferences::new(&settings, None, tray::Status::Off);
            for part in [CaptureTab::BuiltIn, CaptureTab::Named, CaptureTab::Alerts] {
                window.captures = part;
                // The size of a table is right from its second frame.
                for frame in 0..3 {
                    run(&mut |ui| {
                        let salt = (id, part as u8);
                        let rules = ui.push_id(salt, |ui| window.rules(ui, None));
                        if frame == 2 {
                            wide.push((id, part, rules.inner));
                        }
                    });
                }
            }
        }
        let room = SIZE.x - 216.0 - 48.0;
        wide.retain(|(.., width)| *width > room);
        assert!(wide.is_empty(), "{room}: {wide:?}");
    }

    #[test]
    fn the_options_of_the_log_show_without_scrolling_in_every_language() {
        let ctx = Context::default();
        let run = |draw: &mut dyn FnMut(&mut Ui)| {
            let mut output = ctx.run_ui(Default::default(), draw);
            output.textures_delta.clear();
        };
        run(&mut |ui| theme::install_fonts(ui.ctx()));
        // The title of the page is above them, and the buttons of the window are below.
        let room = vec2(SIZE.x - 216.0 - 48.0, SIZE.y - 170.0);
        let mut settings = Settings::default();
        settings.log_options.entry = Entry::Decoded;
        let mut window = Preferences::new(&settings, None, tray::Status::Off);
        for (id, _) in lang::LANGUAGES {
            lang::choose(id);
            let mut size = Vec2::ZERO;
            for _ in 0..3 {
                run(&mut |ui| {
                    ui.set_max_width(room.x);
                    let shown = ui.push_id(id, |ui| window.log(ui));
                    size = shown.response.rect.size();
                });
            }
            assert!(size.x <= room.x + 0.5 && size.y <= room.y, "{id}: {size}");
        }
    }

    #[test]
    fn what_comes_from_files_reaches_the_draft() {
        let settings = Settings::default();
        let mut window = Preferences::new(&settings, None, tray::Status::Off);
        let ctx = Context::default();
        let receive = |window: &mut Preferences, done| {
            window.files = Task::done(done);
            window.receive_files(&ctx);
            assert!(!window.files.running());
        };
        receive(&mut window, Ok(Done::Nothing));
        assert!(window.draft == settings);
        receive(&mut window, Ok(Done::Folder("captures".into())));
        assert_eq!(window.draft.monitoring.capture_folder, "captures");
        receive(&mut window, Ok(Done::Picture("a.png".into())));
        assert_eq!(window.draft.picture, "a.png");
        assert_eq!(window.pictures, ["a.png"], "it can be removed again");
        assert!(
            window.picture.is_none(),
            "there is no folder to read it from"
        );
        receive(&mut window, Err("no such file".into()));
        assert_eq!(window.problem.take().as_deref(), Some("no such file"));

        let mine = CustomPalette {
            name: "Mine".into(),
            colors: Colors::from_all([eframe::egui::Color32::RED; 7]),
        };
        receive(&mut window, Ok(Done::Palettes(vec![mine.clone(); 2])));
        assert!(window.problem.is_none());
        let names: Vec<_> = window.draft.palettes.iter().map(|one| &*one.name).collect();
        assert_eq!((names.len(), names[0]), (2, "Mine"));
        assert_ne!(names[0], names[1]);
        assert_eq!(window.draft.custom_palette, names[1]);
        receive(&mut window, Ok(Done::Palettes(vec![mine; MAX_PALETTES])));
        assert_eq!(window.draft.palettes.len(), MAX_PALETTES);
        assert!(
            window
                .problem
                .is_some_and(|text| text.contains("There is room for"))
        );
    }
}
