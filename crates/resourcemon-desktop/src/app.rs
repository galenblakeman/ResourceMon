//! Application state, menus and dialogs.

use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

#[cfg(windows)]
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[cfg(target_os = "macos")]
use crate::menu::Command;
use eframe::egui::{
    self, Align, Button, Color32, Frame, Key, KeyboardShortcut, Layout, MenuBar, Modifiers,
    Painter, Panel, PopupCloseBehavior, Pos2, Role, Stroke, Ui, Vec2, ViewportCommand, WidgetInfo,
    containers::menu::{MenuButton, MenuConfig},
    vec2,
};
use resourcemon_core::{History, ProcessSample, Sampler, SamplerStatus, SystemInfo, SystemSample};
use resourcemon_monitor::{probe, report};
use resourcemon_storage::Storage;

use crate::{
    about::{self, About},
    activity::{Activity, Tab},
    arranging::Arranging,
    ask::{self, Ask, AskPanel, Asked},
    bench::TestsWindow,
    captures::Captures,
    chart::Review,
    dashboard::compact_room,
    dialog,
    export::{self, Export},
    format::percent,
    growth,
    guide::{self, Guide},
    hardware::HardwareWindow,
    history::{self, HistoryWindow},
    keeper::Keeper,
    layouts::Layouts,
    log::{self, Log},
    picture, pictures,
    preferences::{self, Closed, Preferences, Section},
    processes::ProcessPage,
    quick::Quick,
    resources::Devices,
    settings::{self, LogHeight, Settings, Store, Theme},
    shortcuts,
    theme::{self, Surroundings},
    title::{self, Title},
    tour::{self, Topic, Tour},
    tray::{self, Tray},
    updates::Updates,
    welcome::Welcome,
};
use crate::{
    lang::tr,
    tf,
    widgets::{Check, announced, chosen, dialog_open, expander},
};

pub const GUIDE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F1);
pub const PREFERENCES: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::P);
pub const HISTORY: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F7);
/// What opened History before it had WinMon's key. macOS hides the app with it.
const HISTORY_TOO: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::H);
pub const OPEN: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::O);
pub const EXPORT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::E);
pub const HARDWARE: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::I);
pub const ASK: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::A);
pub const LOG: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::L);
pub const SEARCH: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::F);
pub const PAUSE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F8);

/// Where the window is, as far as the notification area decides it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Presence {
    Shown,
    Hidden,
    /// Asked to come back, but possibly still minimized.
    Returning,
}

/// Everything the window shows, filled from the sampler.
pub struct Readings {
    pub info: Arc<SystemInfo>,
    pub history: History,
    /// `None` when the latest pass could not list processes.
    pub processes: Option<Vec<ProcessSample>>,
}

impl Readings {
    pub fn latest(&self) -> Option<&SystemSample> {
        self.history.latest()
    }
}

/// How often settings are saved. Windows can end the app without a word when it shuts down.
const SAVE: Duration = Duration::from_secs(60);
/// The height of the longest menu.
const MENU_ROOM: f32 = 230.0;

pub struct App {
    pub store: Store,
    /// When the settings were last saved because of the time.
    saved: Instant,
    sampler: Sampler,
    status: SamplerStatus,
    pub readings: Readings,
    pub devices: Devices,
    pub process_page: ProcessPage,
    pub activity: Activity,
    pub review: Review,
    /// Whether a window without room for both shows the chart instead of the lists.
    pub chart_first: bool,
    /// What to search for in every list.
    pub search: String,
    /// Whether the search had the focus in the last frame.
    pub searching: bool,
    /// Whether a narrow window shows the row of the search.
    pub search_open: bool,
    /// Whether the window with the keyboard shortcuts is open.
    shortcuts: bool,
    /// The CSV dialog, while it is open.
    export: Option<Export>,
    /// The History window, while it is open.
    history: Option<HistoryWindow>,
    hardware: Option<HardwareWindow>,
    tests: Option<TestsWindow>,
    pub ask: AskPanel,
    pub log: Log,
    finder: log::Finder,
    /// Whether there is room for the log beside the dashboard.
    pub log_fits: bool,
    /// Where it is in this frame, if it shows.
    pub log_place: Option<log::Place>,
    guide: Guide,
    /// Whether the window about memory growth is open.
    growth: bool,
    pub tour: Option<Tour>,
    pub keeper: Keeper,
    updates: Updates,
    /// The file that a package has about the libraries inside. A build from source has none.
    about: Option<About>,
    pub captures: Captures,
    /// The Preferences window, while it is open.
    pub preferences: Option<Preferences>,
    /// The gauges being arranged on the dashboard.
    pub arranging: Option<Arranging>,
    /// Where the gauges were drawn, in their order.
    pub gauge_cells: Vec<egui::Rect>,
    pub quick: Quick,
    pub layouts: Layouts,
    /// What Preferences showed last, until the app ends.
    preferences_section: Section,
    /// Whether to show how traffic is counted.
    pub count_traffic: bool,
    around: Surroundings,
    pub tray: Tray,
    presence: Presence,
    had_focus: bool,
    lost_focus: f64,
    /// The height that the compact window was last given.
    compact_height: Option<f32>,
    /// Whether the compact window was last made a narrow column.
    compact_column: bool,
    /// How much Ctrl+Plus enlarges everything. The saved sizes are those without it, because it is not saved.
    zoom: f32,
    /// The height of the menu that holds all others there, while it is open.
    menu_height: f32,
    /// Until when sizes of the window are its old ones, after changing the view.
    changing_until: f64,
    /// The theme the native window was last told about, and whether it was dark.
    backdrop: Option<(Theme, bool)>,
    /// How many windows there were when their titles were colored.
    #[cfg(windows)]
    titles: usize,
    title: Title,
    #[cfg(windows)]
    service: crate::service::Offer,
    /// What is recorded, until the user has answered.
    welcome: Option<Welcome>,
}

impl App {
    pub fn new(
        ctx: &egui::Context,
        store: Store,
        sampler: Sampler,
        mut tray: Tray,
        glass: bool,
    ) -> Self {
        tray.show_layouts(&store.settings.layouts);
        theme::install_fonts(ctx);
        let around = Surroundings {
            glass,
            picture: load_picture(ctx, &store),
            contrast: resourcemon_collectors::high_contrast(),
        };
        theme::select(ctx, &store.settings, &around);
        let mut process_page = ProcessPage::default();
        process_page.set_pinned(&store.settings.pinned);
        process_page.restore(&store.settings.lists);
        let mut activity = Activity::default();
        activity.set_pinned(
            &store.settings.pinned_services,
            &store.settings.pinned_connections,
        );
        activity.restore(&store.settings.lists);
        let keeper = Keeper::new(ctx, &store);
        let folder = store.path().and_then(Path::parent);
        let mut captures = Captures::new(folder, &store.settings.monitoring);
        captures.read_services = Some(resourcemon_collectors::services);
        captures.read_events = Some(resourcemon_collectors::events);
        Self {
            readings: Readings {
                info: Arc::default(),
                history: History::new(store.settings.monitoring.history()),
                processes: None,
            },
            sampler,
            status: SamplerStatus::Running,
            devices: Devices::default(),
            process_page,
            activity,
            review: Review::default(),
            chart_first: false,
            search: String::new(),
            searching: false,
            search_open: false,
            shortcuts: false,
            export: None,
            history: None,
            hardware: None,
            tests: None,
            ask: AskPanel::new(store.path().filter(|_| !store.is_taken())),
            log: Log::default(),
            finder: log::Finder::default(),
            log_fits: true,
            log_place: None,
            guide: Guide::default(),
            growth: false,
            tour: None,
            keeper,
            updates: Updates::default(),
            about: None,
            captures,
            preferences: None,
            preferences_section: Section::General,
            count_traffic: false,
            around,
            tray,
            presence: Presence::Shown,
            had_focus: false,
            lost_focus: f64::NEG_INFINITY,
            backdrop: None,
            saved: Instant::now(),
            #[cfg(windows)]
            titles: 0,
            title: Title::default(),
            #[cfg(windows)]
            service: Default::default(),
            welcome: None,
            arranging: None,
            gauge_cells: Vec::new(),
            quick: Quick::default(),
            layouts: Layouts::default(),
            compact_height: None,
            compact_column: false,
            zoom: 1.0,
            menu_height: 0.0,
            changing_until: 0.0,
            store,
        }
    }

    /// Changes between the whole dashboard and only its gauges.
    pub fn set_compact(&mut self, ctx: &egui::Context, compact: bool) {
        self.store.settings.compact = compact;
        self.arranging = None;
        self.compact_height = None;
        // Long enough for every system to resize the window.
        self.changing_until = ctx.input(|input| input.time) + 1.0;
        ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
        if !compact {
            ctx.send_viewport_cmd(ViewportCommand::MaxInnerSize(Vec2::INFINITY));
            let title = vec2(0.0, self.title.extra(ctx));
            let zoom = ctx.zoom_factor();
            let size = Vec2::from(self.store.settings.window) / zoom - title;
            let least = Vec2::from(settings::MIN_WINDOW) / zoom - title;
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(least));
            // Last, because `winit` asks for the present size again with a new limit, which adds the title once more.
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        }
        self.store.save();
    }

    /// Makes the compact window exactly as high as its contents.
    fn fit_compact(&mut self, ctx: &egui::Context, height: f32, column: bool) {
        // The menu of a right click may have left the compact view in this very frame.
        if !self.store.settings.compact {
            return;
        }
        let height = height.ceil();
        if self.compact_height == Some(height) && self.compact_column == column {
            return;
        }
        if self.compact_column != column {
            self.changing_until = ctx.input(|input| input.time) + 1.0;
        }
        self.compact_height = Some(height);
        self.compact_column = column;
        let [least, most, chosen] = if column {
            [settings::COMPACT_COLUMN; 3]
        } else {
            let chosen = self.store.settings.compact_width;
            let zoom = ctx.zoom_factor();
            [settings::MIN_WINDOW[0], settings::MAX_WINDOW, chosen].map(|width| width / zoom)
        };
        let size = |width| vec2(width, height - self.title.extra(ctx));
        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(size(least)));
        ctx.send_viewport_cmd(ViewportCommand::MaxInnerSize(size(most)));
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size(chosen)));
    }

    pub fn set_on_top(&mut self, ctx: &egui::Context, on_top: bool) {
        self.store.settings.on_top = on_top;
        ctx.send_viewport_cmd(ViewportCommand::WindowLevel(if on_top {
            egui::WindowLevel::AlwaysOnTop
        } else {
            egui::WindowLevel::Normal
        }));
        self.store.save();
    }

    /// Does what was asked for in the notification area, and hides a minimized window if settings say so.
    fn follow_tray(&mut self, ctx: &egui::Context, _frame: &eframe::Frame) {
        let events = self.tray.events();
        let minimized = ctx.input(|input| input.viewport().minimized == Some(true));
        #[cfg(target_os = "linux")]
        let hidden = self.presence == Presence::Hidden;
        // On Linux the answer comes from another program, so it is asked for only if it matters.
        let hides = minimized && self.store.settings.to_tray && self.presence == Presence::Shown;
        let _returned = self.follow_events(ctx, &events, hides && self.tray.has_icon());
        #[cfg(target_os = "linux")]
        if !hidden
            && self.presence == Presence::Hidden
            && let Some(window) = _frame.winit_window()
            && let Err(error) = tray::withdraw(window)
        {
            tracing::warn!("the window may stay in the taskbar: {error}");
        }
        // For the focus command, winit presses Alt to be allowed to the front. That works only the first time.
        #[cfg(windows)]
        if _returned
            && let Some(window) = _frame.winit_window()
            && let Ok(handle) = window.window_handle()
            && let RawWindowHandle::Win32(handle) = handle.as_raw()
        {
            resourcemon_collectors::bring_to_front(handle.hwnd.get());
        }
    }

    /// Returns whether the window is back and belongs in front of the others.
    fn follow_events(
        &mut self,
        ctx: &egui::Context,
        events: &[tray::Event],
        has_icon: bool,
    ) -> bool {
        let (minimized, focused, now) = ctx.input(|input| {
            let viewport = input.viewport();
            (
                viewport.minimized == Some(true),
                viewport.focused == Some(true),
                input.time,
            )
        });
        if self.had_focus && !focused {
            self.lost_focus = now;
        }
        self.had_focus = focused;
        // X11 takes the focus away while the shortcut is pressed, before the program hears of it.
        let focused = focused || now - self.lost_focus < 0.3;
        let mut show = false;
        for event in events {
            match event {
                tray::Event::Show => show = true,
                tray::Event::Toggle
                    if self.presence == Presence::Shown && !minimized && focused =>
                {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                }
                tray::Event::Toggle => show = true,
                tray::Event::Exit => ctx.send_viewport_cmd(ViewportCommand::Close),
                #[cfg(target_os = "macos")]
                tray::Event::Menu(command) => {
                    self.follow_menu(ctx, *command);
                    // The other windows are drawn with this one, which may be away.
                    show |= *command != Command::Quit
                        && (minimized || self.presence == Presence::Hidden);
                }
            }
        }
        if self.stays_open(ctx) {
            show |= minimized || self.presence == Presence::Hidden;
        }
        if show {
            self.presence = Presence::Returning;
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            if !cfg!(windows) {
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
            ctx.request_repaint();
        } else if self.presence == Presence::Returning && !minimized {
            self.presence = Presence::Shown;
            return true;
        } else if self.presence == Presence::Shown
            && minimized
            && self.store.settings.to_tray
            && has_icon
        {
            self.presence = Presence::Hidden;
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
        false
    }

    /// Does what was chosen at the top of the screen.
    #[cfg(target_os = "macos")]
    fn follow_menu(&mut self, ctx: &egui::Context, command: Command) {
        // These are shown inside the window, where only the whole one has room for them.
        let inside = matches!(command, Command::Export | Command::Tour(_));
        if inside && self.store.settings.compact {
            self.set_compact(ctx, false);
        }
        if inside {
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, ViewportCommand::Focus);
        }
        match command {
            Command::About => self.open_about(ctx),
            Command::CheckForUpdates => {
                self.open_about(ctx);
                self.updates.ask(ctx);
            }
            Command::Preferences => self.raise_preferences(ctx),
            Command::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
            Command::OpenIncident => self.choose_incident(ctx),
            Command::Export => self.open_export(),
            Command::Full | Command::Compact => {
                let compact = command == Command::Compact;
                if compact != self.store.settings.compact {
                    self.set_compact(ctx, compact);
                }
            }
            Command::Arrange => self.start_arranging(ctx),
            Command::OnTop => self.set_on_top(ctx, !self.store.settings.on_top),
            Command::SaveLayout => self.save_layout(ctx),
            Command::ApplyLayout(at) => self.apply_saved(ctx, at),
            Command::PreviousLayout => self.previous_layout(ctx),
            Command::ManageLayouts => self.manage_layouts(ctx),
            Command::ResetLayout => self.reset_layout(ctx),
            Command::History => self.open_history(ctx),
            Command::Hardware => self.open_hardware(ctx),
            Command::Tests => self.open_tests(ctx),
            Command::Tour(topic) => self.start_tour(topic),
            Command::Guide => self.open_guide(ctx),
            Command::Shortcuts => self.open_shortcuts(ctx),
        }
    }

    fn start_tour(&mut self, topic: Topic) {
        self.end_tour();
        self.arranging = None;
        self.tour = Some(Tour::new(topic, &mut self.store.settings));
    }

    fn open_shortcuts(&mut self, ctx: &egui::Context) {
        dialog::raise(ctx, shortcuts::id());
        self.shortcuts = true;
    }

    /// Whether the window was told to close, but something has to be asked first.
    fn stays_open(&mut self, ctx: &egui::Context) -> bool {
        let closing = ctx.input(|input| input.viewport().close_requested());
        if !closing || self.process_page.controls.may_close() {
            return false;
        }
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        // The question does not fit there.
        if self.store.settings.compact {
            self.set_compact(ctx, false);
        }
        true
    }

    /// Follows new readings outside the dashboard.
    fn received(&mut self, ctx: &egui::Context) {
        let usage = self.readings.history.latest();
        let usage = percent(usage.and_then(|sample| sample.cpu.total));
        self.tray.describe(format!("ResourceMon - CPU {usage}"));
        if let (Some(tests), Some(sample)) = (&self.tests, self.readings.latest()) {
            tests.observe(sample);
        }
        if self.presence == Presence::Hidden && self.has_windows() {
            ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        }
        let contrast = resourcemon_collectors::high_contrast();
        if contrast != self.around.contrast {
            self.around.contrast = contrast;
            self.restyle(ctx);
        }
    }

    /// Whether there are others, which are drawn with this one and stay on the screen when it is hidden.
    fn has_windows(&self) -> bool {
        self.process_page.has_popouts()
            || self.preferences.is_some()
            || self.history.is_some()
            || self.hardware.is_some()
            || self.tests.is_some()
            || self.guide.open
            || self.growth
            || self.shortcuts
            || self.layouts.is_open()
            || self.about.is_some()
    }

    /// Remembers where the window is and how large.
    fn remember_place(&mut self, ctx: &egui::Context) {
        let zoom = ctx.zoom_factor();
        if self.zoom != zoom {
            // The size of the window still comes with the old zoom, and the compact one needs another.
            self.zoom = zoom;
            self.compact_height = None;
            return;
        }
        ctx.input(|input| {
            if input.time < self.changing_until {
                return;
            }
            let viewport = input.viewport();
            let resized = [viewport.maximized, viewport.minimized, viewport.fullscreen]
                .iter()
                .all(|state| *state != Some(true));
            if cfg!(windows)
                && resized
                && self.presence == Presence::Shown
                && let Some(rect) = viewport.outer_rect
            {
                let corner = rect.min * input.pixels_per_point();
                self.store.settings.position =
                    Some([corner.x, corner.y].map(|at| at.round() as i32));
            }
            // The size to restore is the one chosen by hand, not a maximized or hidden one.
            let settings = &mut self.store.settings;
            if resized
                && !(settings.compact && self.compact_column)
                && let Some(size) = viewport.inner_rect.map(|rect| rect.size() * zoom)
                && size.x >= settings::MIN_WINDOW[0]
            {
                if settings.compact {
                    settings.compact_width = size.x;
                } else if size.y >= settings::MIN_WINDOW[1] {
                    settings.window = size.into();
                }
            }
        });
    }

    /// Takes in waiting snapshots. Also runs while the window is hidden, so history has no hole afterwards.
    fn receive(&mut self, ctx: &egui::Context) -> bool {
        let settings = &self.store.settings;
        let interval = settings.monitoring.interval();
        let (readings, process_page) = (&mut self.readings, &mut self.process_page);
        let (keeper, captures) = (&mut self.keeper, &mut self.captures);
        let (activity, log) = (&mut self.activity, &mut self.log);
        activity.hold = self.review.paused();
        let devices = &mut self.devices;
        let mut received = false;
        let mut announced = Vec::new();
        self.status = self.sampler.drain(|mut snapshot| {
            tracing::trace!("reading");
            received = true;
            let mut system = snapshot.system;
            readings.info = snapshot.info;
            process_page.observe(snapshot.processes.as_mut(), &system, interval);
            *devices = Devices::new(&settings.monitoring, &system);
            captures.answers = keeper.observe(&system, devices, &settings.monitoring);
            system.probe = probe::reading(&captures.answers, &settings.monitoring.probe_targets);
            let processes = snapshot.processes.as_deref();
            let info = &readings.info;
            let monitoring = &settings.monitoring;
            keeper.count(&system, processes, info, monitoring);
            activity.growing =
                report::still_running(&keeper.growing, processes.unwrap_or_default()).len();
            activity.observe(ctx, &system, processes, info, interval);
            let answers = captures.answers.clone();
            announced.extend(captures.observe(
                &system,
                processes,
                info,
                devices,
                &settings.monitoring,
            ));
            let options = &settings.log_options;
            log.observe(&system, devices, &answers, captures, monitoring, options);
            if settings.minutes_explained {
                keeper.rank(&system, monitoring);
            }
            readings.history.push(system, interval);
            if settings.recording_explained {
                keeper.watch(&readings.history, processes, info, devices, monitoring);
            }
            readings.processes = snapshot.processes;
        });
        keeper.restore(&mut readings.history, interval);
        if let Some((events, started)) = keeper.logged() {
            log.restore(events, started, captures.folder.as_deref());
        }
        // Events of earlier runs tell of incidents too.
        if received && settings.log && !keeper.is_reading_events() {
            let (folder, rules) = (captures.folder.as_deref(), settings.log_options.rules);
            if let Some((folder, latest)) = folder.zip(readings.history.latest()) {
                self.finder.look(ctx, log, folder, latest, rules);
            }
        }
        if received {
            if let Some(storage) = keeper.storage() {
                storage.save_events(log.unsaved());
            }
            keeper.save(
                &readings.history,
                &readings.info,
                &settings.monitoring,
                false,
            );
            {
                let ctx = ctx.clone();
                captures.write(move || ctx.request_repaint(), &readings.history)
            };
        }
        for text in announced {
            if !self.tray.announce(&text) {
                let attention = egui::UserAttentionType::Critical;
                ctx.send_viewport_cmd(ViewportCommand::RequestUserAttention(attention));
            }
        }
        received
    }

    fn set_backdrop(&mut self, dark: bool, _windows: usize, _frame: &eframe::Frame) {
        let theme = (self.store.settings.theme, dark);
        #[cfg(windows)]
        if let Some(window) = _frame.winit_window()
            && (self.backdrop, self.titles) != (Some(theme), _windows)
        {
            self.titles = _windows;
            let contrast = self.around.contrast.as_ref().map(theme::contrast_finish);
            let finish = contrast.as_ref();
            theme::color_titles(window, finish.unwrap_or(theme::finish(theme.0, dark)));
        }
        if self.backdrop == Some(theme) {
            return;
        }
        self.backdrop = Some(theme);
        #[cfg(windows)]
        if self.around.glass
            && let Some(window) = _frame.winit_window()
        {
            let finish = theme::finish(theme.0, dark);
            theme::set_backdrop(window, finish, self.around.shows_glass());
        }
    }

    /// Applies the theme again after something about it changed.
    fn restyle(&mut self, ctx: &egui::Context) {
        theme::select(ctx, &self.store.settings, &self.around);
        self.backdrop = None;
        ctx.request_repaint();
    }

    fn show(&mut self, ui: &mut Ui) {
        let palette = theme::palette(ui);
        // Where a system has only one window for all, as in the tests, the one on top takes the keys.
        let covered = ui.ctx().embed_viewports() && self.preferences.is_some();
        if !dialog_open(ui.ctx()) && !covered {
            self.activity_keys(ui.ctx());
        }
        if self.has_menu_row() {
            Panel::top("menus")
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::new().inner_margin(vec2(4.0, 2.0)))
                .show(ui, |ui| {
                    if self.title.is_shown() {
                        ui.set_min_height(title::HEIGHT - 4.0);
                    }
                    let area = ui.max_rect().expand2(vec2(4.0, 2.0));
                    let painter = ui.painter().with_clip_rect(area);
                    if self.title.is_shown() {
                        palette.paint_title(&painter, area);
                    } else {
                        palette.paint_header(&painter, area);
                    }
                    let free = self.menus(ui);
                    let area = area.x_range();
                    let row = ui.min_rect().expand2(vec2(4.0, 2.0)).y_range();
                    let row = egui::Rect::from_x_y_ranges(area, row);
                    self.title.show(ui, row, free);
                    self.quick.title = if self.title.is_shown() {
                        let name = row.with_max_x(self.quick.name_end);
                        vec![name, row.with_min_x(free[0]).with_max_x(free[1])]
                    } else {
                        Vec::new()
                    };
                    self.quick.title_click = self.title.take_right_click(ui.ctx());
                });
        } else {
            // For the keys.
            self.menus(ui);
        }
        self.place_log(ui);
        if self.show_ask(ui) {
            self.show_log(ui);
            egui::CentralPanel::default()
                .frame(Frame::new().fill(palette.background))
                .show(ui, |ui| {
                    let area = ui.max_rect();
                    palette.paint_glow(ui.painter(), area);
                    palette.paint_pattern(&ui.painter().with_clip_rect(area), area);
                    palette.paint_picture(ui.painter(), area, false);
                    self.problems(ui);
                    let area = ui.available_rect_before_wrap();
                    if self.store.settings.compact {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        let column = self.is_column(ui);
                        self.compact_gauges(ui);
                        self.quick_menu(ui, area);
                        // An open menu cannot leave the window, so the window makes room for it.
                        let mut height = ui.cursor().top();
                        if egui::Popup::is_any_open(ui.ctx()) {
                            height = if column {
                                // Over the gauges, which are often high enough.
                                height.max(title::HEIGHT + self.menu_height + 24.0)
                            } else {
                                height + MENU_ROOM
                            };
                            // This one can cover the title too.
                            height = height.max(self.quick.height + 24.0);
                        }
                        self.fit_compact(ui.ctx(), height, column);
                    } else {
                        self.dashboard(ui);
                        self.quick_menu(ui, area);
                    }
                });
        }
        self.show_tour(ui);
        self.dialogs(ui);
        self.show_export(ui.ctx());
        self.show_history(ui.ctx());
        self.show_hardware(ui.ctx());
        self.show_tests(ui.ctx());
        if let Some(place) = self.guide.show(ui.ctx()) {
            self.go(ui.ctx(), place);
        }
        self.growth = self.growth && growth::show(ui.ctx(), &self.growth_text());
        if let Some(about) = &mut self.about
            && !about.show(ui.ctx(), &mut self.updates, self.sampler.dropped())
        {
            self.about = None;
        }
        self.process_page.show_popouts(ui.ctx());
        self.process_page.controls.show(ui.ctx());
        self.show_preferences(ui);
        self.show_quick(ui.ctx());
        self.show_layouts(ui.ctx());
    }

    fn show_tour(&mut self, ui: &Ui) {
        // Before the card is drawn, which is in one window at a time.
        self.lead_tour(ui.ctx());
        if self.tour.as_ref().is_none_or(|tour| tour.in_history) {
            return;
        }
        self.share(|app| {
            if let Some(tour) = &mut app.tour {
                tour.escape(ui.ctx());
                tour.show(ui, Some(&mut app.store.settings));
            }
        });
    }

    /// Shows what the next step is about, or ends the tour.
    fn lead_tour(&mut self, ctx: &egui::Context) {
        let Some(mut tour) = self.tour.take() else {
            return;
        };
        let compact = self.store.settings.compact;
        let over = compact || tour.over && !tour.asks(&self.store.settings);
        if !over && std::mem::take(&mut tour.moved) {
            tour.prepare(&mut self.store.settings);
            let tab = tour.step().history;
            let was_there = std::mem::replace(&mut tour.in_history, tab.is_some());
            if tab.is_some() && !was_there {
                let before = self.history.as_ref().map(|history| history.tab);
                tour.history.get_or_insert(before);
                self.open_history(ctx);
            } else if tab.is_none() && was_there {
                ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, ViewportCommand::Focus);
            }
            if let (Some(history), Some(tab)) = (&mut self.history, tab) {
                history.tab = tab;
            }
        }
        self.tour = Some(tour);
        if over {
            self.end_tour();
        }
    }

    /// Puts back what the tour changed.
    pub fn end_tour(&mut self) {
        let Some(tour) = self.tour.take() else { return };
        match (tour.history, &mut self.history) {
            (Some(None), _) => self.history = None,
            (Some(Some(tab)), Some(history)) => history.tab = tab,
            _ => {}
        }
        self.share(|app| tour.end(&mut app.store.settings));
    }

    /// Without menus in the window, the row is there only for a new version.
    fn has_menu_row(&self) -> bool {
        !self.shows_menus_above() || self.updates.offer().is_some()
    }

    fn shows_menus_above(&self) -> bool {
        let settings = &self.store.settings;
        let previous = self.layouts.has_previous();
        self.tray
            .shows_menus(settings.compact, settings.on_top, previous)
    }

    /// Returns where the row is free, from left to right.
    fn menus(&mut self, ui: &mut Ui) -> [f32; 2] {
        let mut free = [0.0; 2];
        self.quick.name_end = 0.0;
        let mut open_preferences = ui.input_mut(|input| input.consume_shortcut(&PREFERENCES));
        let history = ui.input_mut(|input| {
            input.consume_shortcut(&HISTORY)
                || !cfg!(target_os = "macos") && input.consume_shortcut(&HISTORY_TOO)
        });
        if history {
            self.open_history(ui.ctx());
        }
        if ui.input_mut(|input| input.consume_shortcut(&OPEN)) {
            self.choose_incident(ui.ctx());
        }
        if ui.input_mut(|input| input.consume_shortcut(&GUIDE)) {
            self.open_guide(ui.ctx());
        }
        if ui.input_mut(|input| input.consume_shortcut(&HARDWARE)) {
            self.open_hardware(ui.ctx());
        }
        if ui.input_mut(|input| input.consume_shortcut(&ASK)) && !self.store.settings.compact {
            self.toggle_ask(ui.ctx());
        }
        if ui.input_mut(|input| input.consume_shortcut(&LOG)) && !self.store.settings.compact {
            self.toggle_log();
        }
        let export = ui.input_mut(|input| input.consume_shortcut(&EXPORT));
        if export && !self.store.settings.compact {
            self.open_export();
        }
        if !dialog_open(ui.ctx()) {
            self.layout_keys(ui.ctx());
        }
        let (compact, mut on_top) = (self.store.settings.compact, self.store.settings.on_top);
        let mut chosen = compact;
        let above = self.shows_menus_above();
        if above {
            // The tour can only point at the edge that is nearest to them.
            let edge =
                egui::Rect::from_min_size(ui.max_rect().min, vec2(ui.available_width(), 1.0));
            tour::place(ui.ctx(), tour::Place::Menus, edge);
        }
        let needed = self.has_menu_row();
        let narrow = self.is_column(ui);
        let row = |ui: &mut Ui| {
            if !above && narrow {
                self.one_menu(ui, &mut open_preferences, &mut chosen, &mut on_top);
            } else if !above {
                self.title.show_name(ui);
                let first = ui.cursor().left();
                self.quick.name_end = first;
                self.menu_lists(ui, &mut open_preferences, &mut chosen, &mut on_top);
                let lists = ui.min_rect().with_min_x(first);
                tour::place(ui.ctx(), tour::Place::Menus, lists);
            }
            free[0] = ui.cursor().left();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.title.reserve(ui);
                // The row of the column has no room. Its one menu has the themes.
                if !above && !narrow {
                    self.title_menu(ui, tr("All gauges"), pictures::peak, |app, ui| {
                        app.gauges_menu(ui, &mut chosen);
                    });
                    let theme = self.store.settings.theme.name();
                    let theme = tf!("Theme: {name}", name = theme);
                    self.title_menu(ui, &theme, pictures::palette, Self::theme_menu);
                }
                // The one menu of the column has it too.
                let offer = self.updates.offer().filter(|_| above || !narrow);
                if let Some(version) = offer {
                    let button = Button::new(tf!("Update to {version}", version)).truncate();
                    if ui.add(button).clicked() {
                        self.open_about(ui.ctx());
                    }
                }
                free[1] = ui.cursor().right();
            });
        };
        if needed {
            MenuBar::new().ui(ui, row);
        }
        // These are shown inside the window, where only the whole one has room for them.
        if self.tour.is_some() || self.export.is_some() {
            chosen = false;
        }
        if chosen != self.store.settings.compact {
            self.set_compact(ui.ctx(), chosen);
        }
        if on_top != self.store.settings.on_top {
            self.set_on_top(ui.ctx(), on_top);
        }
        if open_preferences {
            self.raise_preferences(ui.ctx());
        }
        free
    }

    fn raise_preferences(&mut self, ctx: &egui::Context) {
        if self.preferences.is_some() {
            dialog::raise(ctx, preferences::id());
        }
        self.open_preferences();
    }

    fn open_preferences(&mut self) -> &mut Preferences {
        let (path, status) = (self.store.path(), self.tray.status());
        let settings = &self.store.settings;
        self.preferences.get_or_insert_with(|| {
            let mut preferences = Preferences::new(settings, path, status);
            preferences.go(self.preferences_section);
            preferences
        })
    }

    /// Opens or closes the panel, or explains it as long as it is not set up.
    pub fn toggle_ask(&mut self, ctx: &egui::Context) {
        if self.store.settings.ask.on {
            self.ask.open = !self.ask.open;
        } else {
            self.explain_ask(ctx);
        }
    }

    fn explain_ask(&mut self, ctx: &egui::Context) {
        self.open_preferences().show_ask();
        dialog::raise(ctx, preferences::id());
    }

    /// Changes settings, which Preferences takes over if it is open. Saving it would otherwise undo them.
    fn share(&mut self, change: impl FnOnce(&mut Self)) {
        let before = self.preferences.is_some();
        let before = before.then(|| self.store.settings.clone());
        change(self);
        let now = &self.store.settings;
        if let Some((preferences, before)) = self.preferences.as_mut().zip(before)
            && before != *now
        {
            preferences.follow(&before, now);
        }
    }

    /// Shows what is captured automatically.
    pub fn open_captures(&mut self, ctx: &egui::Context) {
        self.open_preferences().go(Section::Captures);
        dialog::raise(ctx, preferences::id());
    }

    /// Opens or closes the log. Where Ask AI has the whole window, it gives way.
    pub fn toggle_log(&mut self) {
        let covered = self.can_ask() && self.ask.open && !self.log_fits;
        self.store.settings.log = covered || !self.store.settings.log;
        self.ask.open &= !covered;
    }

    pub fn can_ask(&self) -> bool {
        self.store.settings.ask.on && !self.store.settings.compact
    }

    /// Shows Ask AI beside the dashboard. Returns whether there is room for the dashboard.
    fn show_ask(&mut self, ui: &mut Ui) -> bool {
        self.process_page.can_ask = self.can_ask();
        if let Some(question) = self.process_page.asked.take() {
            self.ask.suggest(question);
        }
        if let Some((metric, name)) = self.process_page.watch.take() {
            self.open_preferences().watch(metric, name);
            dialog::raise(ui.ctx(), preferences::id());
        }
        #[cfg(windows)]
        if std::mem::take(&mut self.count_traffic) {
            self.open_preferences().go(Section::Service);
            dialog::raise(ui.ctx(), preferences::id());
        }
        if !self.can_ask() || !self.ask.open {
            return true;
        }
        let path = self.store.path().map(Path::to_owned);
        let desktop = self.desktop();
        let processes = self.readings.processes.as_deref().unwrap_or_default();
        let ask = &mut self.store.settings.ask;
        let before = ask.clone();
        let room = ui.available_width() - settings::MIN_WINDOW[0];
        let beside = room >= ask::MIN_WIDTH;
        let panel = if beside {
            side_panel(room, ask.width)
        } else {
            let panel = Panel::right("ask").frame(Frame::new());
            panel.resizable(false).exact_size(ui.available_width())
        };
        let around = ask::Around {
            settings: path.as_deref(),
            history: &self.readings.history,
            devices: &self.devices,
            processes,
            desktop,
            monitoring: &self.store.settings.monitoring,
            ask,
        };
        // As high as the window, the log shares the panel.
        let below = self.log_place;
        let below = below.filter(|log| beside && log.height == LogHeight::Window);
        let options = self.store.settings.log_options;
        let mut told = None;
        let shown = panel.show(ui, |ui| {
            if let Some(place) = below {
                let high = ui.available_height();
                Panel::bottom("log below")
                    .frame(Frame::new())
                    .resizable(true)
                    .default_size(high * 0.42)
                    .size_range(140.0..=(high - 240.0).max(140.0))
                    .show(ui, |ui| {
                        told = self.log.show(ui, &self.devices, &options, &place);
                    });
            }
            self.ask.show(ui, around)
        });
        if beside {
            self.store.settings.ask.width = shown.response.rect.width();
        }
        if self.store.settings.ask.data != before.data {
            self.store.save();
        }
        if below.is_some() {
            self.log_asked(ui.ctx(), told);
        }
        if let Some(asked) = shown.inner {
            self.follow_ask(ui.ctx(), asked, beside);
        }
        beside
    }

    /// What Ask AI can be told about this window.
    fn desktop(&self) -> serde_json::Value {
        let name = self.process_page.selected_program();
        let selection = if self.store.settings.activity != Tab::Processes {
            serde_json::Value::Null
        } else if let Some(key) = self.process_page.selected_key() {
            serde_json::json!({
                "kind": "process",
                "name": name,
                "pid": key.pid,
                "start_token": key.started.to_string(),
                "running": self.readings.processes.as_ref()
                    .map(|processes| processes.iter().any(|process| process.key == key)),
            })
        } else {
            name.map_or(
                serde_json::Value::Null,
                |name| serde_json::json!({ "kind": "program_group", "name": name }),
            )
        };
        serde_json::json!({
            "resourcemon_desktop_pid": std::process::id(),
            "selection": selection,
        })
    }

    /// Does what was asked for in Ask AI. `beside` is whether the dashboard is shown too.
    fn follow_ask(&mut self, ctx: &egui::Context, asked: Asked, beside: bool) {
        match asked {
            Asked::Preferences => self.explain_ask(ctx),
            Asked::Rule(rule) => {
                let mut settings = self.store.settings.clone();
                settings.monitoring.add_rule(&rule);
                self.apply(ctx, settings);
                if let Some(preferences) = &mut self.preferences {
                    preferences.add_rule(&rule);
                }
            }
            Asked::History(moment, measure) => self.show_moment(ctx, moment, measure),
            Asked::Processes(name) => {
                self.go(ctx, guide::Place::List(Tab::Processes));
                self.search.clear();
                self.process_page.look_for(&name, None, &[]);
                // It would hide them.
                self.ask.open = beside;
            }
            Asked::Process(key) => {
                let processes = self.readings.processes.as_deref().unwrap_or_default();
                let process = processes.iter().find(|process| process.key == key);
                if let Some(process) = process.cloned() {
                    self.go(ctx, guide::Place::List(Tab::Processes));
                    if !resourcemon_core::matches_name_or_pid(
                        &process,
                        &self.search.trim().to_lowercase(),
                    ) {
                        self.search.clear();
                        self.process_page.set_filter("");
                    }
                    self.process_page.reveal_process(&process);
                    self.ask.open = beside;
                }
            }
            Asked::Incident(file) => {
                if let Some(folder) = self.captures.folder.clone() {
                    self.open_incident(ctx, folder.join(file));
                }
            }
        }
    }

    /// Finds where the log is in this frame: as high as the user wants it or, without room for that, the next higher.
    fn place_log(&mut self, ui: &Ui) {
        let mut whole = ui.available_size();
        let room = whole.x - settings::MIN_WINDOW[0];
        self.log_fits = room >= ask::MIN_WIDTH;
        let settings = &self.store.settings;
        if !settings.log || settings.compact || !self.log_fits {
            self.log_place = None;
            self.review.pointed = None;
            // It comes back at its end.
            self.log.follow = true;
            return;
        }
        if self.can_ask() && self.ask.open {
            let most = room.min(ask::MAX_WIDTH);
            whole.x -= settings.ask.width.clamp(ask::MIN_WIDTH, most);
        }
        let beside = [LogHeight::Gauges, LogHeight::Chart];
        let beside = beside.map(|height| self.log_beside(ui, whole, height));
        let settings = &self.store.settings;
        let first = match settings.log_height {
            LogHeight::Gauges => 0,
            LogHeight::Chart => 1,
            LogHeight::Window => 2,
        };
        let mut place = log::Place {
            height: LogHeight::Window,
            width: 0.0,
            widest: 0.0,
            of_strip: 0.0,
            fits: [beside[0].is_some(), beside[1].is_some(), true],
        };
        let mut heights = LogHeight::ALL.into_iter().zip(beside).skip(first);
        if let Some(((height, _), Some((widest, strip)))) = heights.find(|(_, room)| room.is_some())
        {
            let width = settings.log_width.clamp(ask::MIN_WIDTH, widest);
            let of_strip = if strip { width } else { 0.0 };
            place = log::Place {
                height,
                width,
                widest,
                of_strip,
                ..place
            };
        }
        // Its lines begin at the end in another place.
        self.log.follow |= self.log_place.map(|log| log.height) != Some(place.height);
        self.log_place = Some(place);
    }

    /// Shows a log that is as high as the window, unless it is below Ask AI.
    fn show_log(&mut self, ui: &mut Ui) {
        let asking = self.can_ask() && self.ask.open;
        let place = self.log_place.filter(|log| log.height == LogHeight::Window);
        let Some(place) = place.filter(|_| !asking) else {
            return;
        };
        let room = ui.available_width() - settings::MIN_WINDOW[0];
        let settings = &mut self.store.settings;
        let shown = side_panel(room, settings.ask.width).show(ui, |ui| {
            self.log
                .show(ui, &self.devices, &settings.log_options, &place)
        });
        settings.ask.width = shown.response.rect.width();
        self.log_asked(ui.ctx(), shown.inner);
    }

    /// Does what was asked for in the log that was just drawn.
    pub fn log_asked(&mut self, ctx: &egui::Context, asked: Option<log::Asked>) {
        if self.review.pointed != self.log.pointed {
            self.review.pointed = self.log.pointed;
            // The chart may have been drawn before.
            ctx.request_repaint();
        }
        match asked {
            Some(log::Asked::Close) => self.store.settings.log = false,
            Some(log::Asked::Height(height)) => self.store.settings.log_height = height,
            Some(log::Asked::Incident(path)) => self.open_incident(ctx, path),
            Some(log::Asked::Moment(at, time)) => self.look_at(ctx, at, time),
            None => {}
        }
    }

    /// Selects a moment in the chart, or in History if the chart no longer reaches it.
    fn look_at(&mut self, ctx: &egui::Context, at: f64, time: Option<std::time::SystemTime>) {
        let seconds = f64::from(self.store.settings.chart_minutes) * 60.0;
        let latest = self.readings.latest().map_or(0.0, |sample| sample.elapsed);
        let shows = |to: f64| (to - seconds..=to).contains(&at);
        if self.review.until().is_some_and(shows) {
            self.review.select(at);
        } else if shows(latest) {
            self.review.pause(&mut self.readings.history, seconds);
            self.review.select(at);
        } else if let Some(time) = time {
            self.show_moment(ctx, resourcemon_core::milliseconds(time), 0);
        }
    }

    fn menu_lists(
        &mut self,
        ui: &mut Ui,
        open_preferences: &mut bool,
        compact: &mut bool,
        on_top: &mut bool,
    ) {
        ui.menu_button(tr("File"), |ui| self.file_menu(ui, open_preferences, false));
        ui.menu_button(tr("View"), |ui| self.view_menu(ui, compact, on_top, false));
        ui.menu_button(tr("Tools"), |ui| self.tools_menu(ui, false));
        ui.menu_button(tr("Help"), |ui| self.help_menu(ui, false));
    }

    /// A button with a picture that opens a menu.
    fn title_menu(
        &mut self,
        ui: &mut Ui,
        name: &str,
        picture: fn(&Painter, Pos2, Color32),
        menu: impl FnOnce(&mut Self, &mut Ui),
    ) {
        // The tour and arranging change settings until they end.
        let free = self.tour.is_none() && self.arranging.is_none();
        ui.add_enabled_ui(free, |ui| {
            let button = Button::new("").min_size(Vec2::splat(28.0));
            let (button, _) = MenuButton::from_button(button).ui(ui, |ui| menu(self, ui));
            button.widget_info(|| WidgetInfo::labeled(Role::Button, free, name));
            let palette = theme::palette(ui);
            let ink = if free { palette.text } else { palette.weak };
            picture(ui.painter(), button.rect.center(), ink);
            button.on_hover_text(name);
        });
    }

    /// All menus below each other behind one button, for the narrow column of the compact view.
    fn one_menu(
        &mut self,
        ui: &mut Ui,
        open_preferences: &mut bool,
        compact: &mut bool,
        on_top: &mut bool,
    ) {
        let config = MenuConfig::new().close_behavior(PopupCloseBehavior::CloseOnClickOutside);
        let button = Button::new("").min_size(vec2(36.0, 28.0));
        let (button, _) = MenuButton::from_button(button).config(config).ui(ui, |ui| {
            narrow_menu(ui, |ui| {
                if let Some(version) = self.updates.offer() {
                    if chosen(ui, Button::new(tf!("Update to {version}", version))) {
                        self.open_about(ui.ctx());
                    }
                    ui.separator();
                }
                self.view_menu(ui, compact, on_top, true);
                ui.separator();
                crate::quick::list(ui, true, tr("Theme"), |ui| self.theme_menu(ui));
                ui.separator();
                self.tools_menu(ui, true);
                ui.separator();
                self.help_menu(ui, true);
                ui.separator();
                self.file_menu(ui, open_preferences, true);
            });
            self.menu_height = ui.min_rect().height();
        });
        button.widget_info(|| WidgetInfo::labeled(Role::Button, true, tr("Menu")));
        pictures::menu(ui.painter(), button.rect.center(), theme::palette(ui).text);
        button.on_hover_text(tr("Menu"));
    }

    fn file_menu(&mut self, ui: &mut Ui, open_preferences: &mut bool, narrow: bool) {
        let button = item(ui, tr("Open incident…"), &OPEN, narrow);
        if chosen(ui, button) {
            self.choose_incident(ui.ctx());
        }
        let button = item(ui, tr("Export CSV…"), &EXPORT, narrow);
        if chosen(ui, button) {
            self.open_export();
        }
        ui.separator();
        let button = item(ui, tr("Preferences…"), &PREFERENCES, narrow);
        *open_preferences |= chosen(ui, button);
        ui.separator();
        if chosen(ui, Button::new(tr("Exit"))) {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn view_menu(&mut self, ui: &mut Ui, compact: &mut bool, on_top: &mut bool, narrow: bool) {
        view_choices(ui, compact);
        ui.separator();
        self.arrange_choice(ui, compact);
        on_top_choice(ui, on_top);
        ui.separator();
        let before = (self.store.settings.compact, self.store.settings.on_top);
        self.layout_choices(ui, narrow);
        let now = (self.store.settings.compact, self.store.settings.on_top);
        if now != before {
            (*compact, *on_top) = now;
        }
        ui.separator();
        let button = item(ui, tr("History"), &HISTORY, narrow);
        if chosen(ui, button) {
            self.open_history(ui.ctx());
        }
    }

    /// In the View menu and in the menu of a right click.
    pub fn arrange_choice(&mut self, ui: &mut Ui, compact: &mut bool) {
        if chosen(ui, Button::new(tr("Arrange gauges"))) {
            self.start_arranging(ui.ctx());
            *compact = false;
        }
    }

    fn tools_menu(&mut self, ui: &mut Ui, narrow: bool) {
        let button = item(ui, tr("Hardware Info"), &HARDWARE, narrow);
        if chosen(ui, button) {
            self.open_hardware(ui.ctx());
        }
        // Only Windows tells how much memory belongs to a process alone.
        if cfg!(windows) && chosen(ui, Button::new(tr("Memory growth"))) {
            self.open_growth(ui.ctx());
        }
        if chosen(ui, Button::new(tr("Performance tests"))) {
            self.open_tests(ui.ctx());
        }
    }

    fn help_menu(&mut self, ui: &mut Ui, narrow: bool) {
        let topics = |ui: &mut Ui| {
            for (topic, name) in Topic::ALL {
                if chosen(ui, Button::new(tr(name))) {
                    self.start_tour(topic);
                }
                if topic == Topic::Basics {
                    ui.separator();
                }
            }
        };
        if narrow {
            // A list beside this one would not fit in the window.
            let id = egui::Id::unique("topics of the tour");
            expander(ui, id, tr("Guided tour"), topics);
        } else {
            ui.menu_button(tr("Guided tour"), topics);
        }
        ui.separator();
        let button = item(ui, tr("Guide"), &GUIDE, narrow);
        if chosen(ui, button) {
            self.open_guide(ui.ctx());
        }
        if chosen(ui, Button::new(tr("Keyboard shortcuts"))) {
            self.open_shortcuts(ui.ctx());
        }
        if chosen(ui, Button::new(tr("About ResourceMon"))) {
            self.open_about(ui.ctx());
        }
    }

    fn problems(&self, ui: &mut Ui) {
        let color = theme::palette(ui).critical;
        let problem = |ui: &mut Ui, text: &str| {
            Frame::new()
                .stroke(Stroke::new(1.5, color))
                .corner_radius(4)
                .inner_margin(8)
                .outer_margin(8)
                .show(ui, |ui| announced(&ui.label(text)));
        };
        if self.status == SamplerStatus::Stopped {
            problem(
                ui,
                tr(
                    "Collection stopped unexpectedly. These readings are old. Restart ResourceMon to continue.",
                ),
            );
        }
        if let Some(text) = &self.store.problem {
            problem(ui, text);
        }
        if let Some(text) = self.keeper.storage().and_then(Storage::problem) {
            problem(ui, &text);
        }
    }

    /// Tells once what is recorded and lets the user choose. Returns whether it is open. The compact window has no room for it,
    /// and without a folder nothing is recorded.
    fn explain_recording(&mut self, ctx: &egui::Context) -> bool {
        let settings = &self.store.settings;
        let lasting = self.store.path().is_some() && !self.store.is_taken();
        let explained = settings.recording_explained && settings.minutes_explained;
        if explained || settings.compact || !lasting {
            return false;
        }
        let welcome = self
            .welcome
            .get_or_insert_with(|| Welcome::new(&settings.monitoring));
        let Some(answer) = welcome.show(ctx) else {
            return true;
        };
        self.welcome = None;
        let before = self.store.settings.monitoring.clone();
        self.share(|app| {
            let monitoring = &mut app.store.settings.monitoring;
            monitoring.keep_spikes = answer.spikes;
            monitoring.keep_minutes = answer.minutes;
        });
        self.keeper.apply(&before, &self.store.settings.monitoring);
        self.store.settings.recording_explained = true;
        self.store.settings.minutes_explained = true;
        self.store.save();
        #[cfg(windows)]
        if answer.service {
            self.open_preferences().go(Section::Service);
        }
        true
    }

    fn dialogs(&mut self, ui: &mut Ui) {
        if self.explain_recording(ui.ctx()) {
            return;
        }
        // The compact window has no room for it.
        #[cfg(windows)]
        if !self.store.settings.compact && self.service.show(ui.ctx()) {
            self.store.settings.service_offered = env!("CARGO_PKG_VERSION").into();
            self.store.save();
        }
        if self.shortcuts {
            let state = match self.tray.status() {
                tray::Status::Unavailable => tr(" (unavailable)"),
                tray::Status::Off | tray::Status::Ready => "",
            };
            let shortcut = match self.store.settings.shortcut.as_str() {
                tray::OFF => tr("Off"),
                shortcut => shortcut,
            };
            self.shortcuts = shortcuts::show(ui.ctx(), &format!("{shortcut}{state}"));
        }
    }

    fn growth_text(&self) -> String {
        let processes = self.readings.processes.as_deref().unwrap_or_default();
        let growing = report::still_running(&self.keeper.growing, processes);
        let kept = self.keeper.storage().is_some() && self.store.settings.monitoring.keep_usage;
        growth::text(kept.then_some(&*growing))
    }

    fn open_about(&mut self, ctx: &egui::Context) {
        if self.about.is_some() {
            dialog::raise(ctx, about::id());
            return;
        }
        self.about = Some(About::new(self.store.path()));
    }

    pub fn open_growth(&mut self, ctx: &egui::Context) {
        if self.growth {
            dialog::raise(ctx, growth::id());
        }
        self.growth = true;
    }

    /// Opens the History window, or brings it to the front.
    pub fn open_history(&mut self, ctx: &egui::Context) {
        if self.history.is_some() {
            dialog::raise(ctx, history::id());
            return;
        }
        let window = HistoryWindow::new(&self.around_history());
        self.history = Some(window);
    }

    /// Asks for an incident file, for the History window.
    fn choose_incident(&mut self, ctx: &egui::Context) {
        self.open_history(ctx);
        if let Some(history) = &mut self.history {
            history.open_file(ctx, self.captures.folder.as_deref());
        }
    }

    fn open_guide(&mut self, ctx: &egui::Context) {
        if self.guide.open {
            dialog::raise(ctx, guide::id());
        }
        self.guide.open = true;
    }

    /// Shows what a topic of the guide is about.
    fn go(&mut self, ctx: &egui::Context, place: guide::Place) {
        if matches!(place, guide::Place::List(_) | guide::Place::Export) {
            // The main window may be hidden, minimized or compact.
            self.presence = Presence::Returning;
            for command in [
                ViewportCommand::Visible(true),
                ViewportCommand::Minimized(false),
                ViewportCommand::Focus,
            ] {
                ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, command);
            }
            if self.store.settings.compact {
                self.set_compact(ctx, false);
            }
        }
        match place {
            guide::Place::List(tab) => {
                self.store.settings.activity = tab;
                self.store.settings.activity_collapsed = false;
                self.chart_first = false;
            }
            guide::Place::Export => self.open_export(),
            guide::Place::History => self.open_history(ctx),
            guide::Place::Preferences(section) => {
                self.open_preferences().go(section);
                dialog::raise(ctx, preferences::id());
            }
            guide::Place::Shortcuts => self.open_shortcuts(ctx),
            guide::Place::Growth => self.open_growth(ctx),
            guide::Place::Tests => self.open_tests(ctx),
        }
    }

    pub fn open_hardware(&mut self, ctx: &egui::Context) {
        if self.hardware.is_some() {
            dialog::raise(ctx, HardwareWindow::id());
        }
        self.hardware.get_or_insert_default();
    }

    pub fn open_tests(&mut self, ctx: &egui::Context) {
        if self.tests.is_some() {
            dialog::raise(ctx, TestsWindow::id());
        }
        self.tests.get_or_insert_default();
    }

    fn show_tests(&mut self, ctx: &egui::Context) {
        if let Some(window) = &mut self.tests
            && !window.show(ctx, self.readings.latest())
        {
            self.tests = None;
        }
    }

    fn show_hardware(&mut self, ctx: &egui::Context) {
        if let Some(window) = &mut self.hardware
            && !window.show(ctx, &self.readings.info, self.readings.latest())
        {
            self.hardware = None;
        }
    }

    fn around_history(&self) -> history::Around<'_> {
        history::Around {
            readings: &self.readings,
            devices: &self.devices,
            settings: &self.store.settings,
            storage: self.keeper.storage(),
            folder: self.captures.folder.as_deref(),
        }
    }

    /// Opens an incident file in the History window.
    pub fn open_incident(&mut self, ctx: &egui::Context, path: std::path::PathBuf) {
        self.open_history(ctx);
        if let Some(history) = &mut self.history {
            history.open_path(ctx, path);
        }
    }

    /// Shows a moment in the History window, in milliseconds since 1970.
    fn show_moment(&mut self, ctx: &egui::Context, moment: i64, measure: usize) {
        self.open_history(ctx);
        if let Some(mut history) = self.history.take() {
            history.show_moment(&self.around_history(), moment, measure);
            self.history = Some(history);
        }
    }

    fn show_history(&mut self, ctx: &egui::Context) {
        let Some(mut history) = self.history.take() else {
            return;
        };
        history.can_ask = self.can_ask();
        history.can_log = self.log_fits && !self.store.settings.compact;
        let mut tour = self.tour.take();
        let inside = tour.as_mut().filter(|tour| tour.in_history);
        let open = history.show(ctx, &self.around_history(), inside);
        if let Some(tour) = tour.as_mut().filter(|tour| tour.in_history && !open) {
            tour.over = true;
            ctx.request_repaint();
        }
        self.tour = tour;
        if let Some(question) = history.asked.take() {
            self.ask.suggest(question);
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, ViewportCommand::Focus);
        }
        if let Some((incident, latest)) = history.logged.take().zip(self.readings.latest()) {
            self.log.reveal(incident, latest);
            self.store.settings.log = true;
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, ViewportCommand::Focus);
        }
        self.store.settings.trend_days = history.trend_days();
        self.history = open.then_some(history);
    }

    /// Suggests what the list shows.
    fn open_export(&mut self) {
        let shown = self.store.settings.activity;
        self.export.get_or_insert_with(|| Export::new(shown));
    }

    fn show_export(&mut self, ctx: &egui::Context) {
        let Some(export) = &mut self.export else {
            return;
        };
        let latest = self.readings.latest().map(|sample| sample.elapsed);
        let to = self.review.until().or(latest).unwrap_or(0.0);
        let seconds = f64::from(self.store.settings.chart_minutes) * 60.0;
        let source = export::Source {
            history: &self.readings.history,
            devices: &self.devices,
            processes: self.readings.processes.as_deref(),
            activity: &self.activity,
            interval: self.store.settings.monitoring.interval(),
            chart: (to - seconds, to),
        };
        if !export.show(ctx, &source) {
            self.export = None;
        }
    }

    fn show_preferences(&mut self, ui: &mut Ui) {
        let Some(preferences) = &mut self.preferences else {
            return;
        };
        let closed = {
            let notice = self.keeper.storage().and_then(Storage::notice);
            let latest = self.readings.history.latest();
            preferences.show(ui.ctx(), latest, notice, &mut self.updates)
        };
        if let Some(shortcut) = &preferences.recorded {
            let free = self.tray.is_free(shortcut);
            preferences.accept(free);
        }
        // The present shortcut must reach the window while another is recorded.
        self.tray.pause(preferences.recording && closed.is_none());
        if let Some(clear) = preferences.clear.take()
            && let Some(storage) = self.keeper.storage()
        {
            storage.clear(clear);
            if clear.usage {
                self.keeper.growing.clear();
            }
            if clear.events {
                self.log.forget_events();
            }
        }
        let Some(closed) = closed else {
            return;
        };
        let mut unused = std::mem::take(&mut preferences.pictures);
        let reset_charts = preferences.reset_charts;
        self.preferences_section = preferences.section_shown();
        self.preferences = None;
        if let Closed::Saved(settings) = closed {
            unused.push(self.store.settings.picture.clone());
            if reset_charts {
                self.store.settings.reset_charts();
            }
            self.apply(ui.ctx(), *settings);
        }
        unused.retain(|picture| *picture != self.store.settings.picture);
        // Another copy of the app still shows what it saved. Settings that could not be saved name the old one in their file.
        if let Some(folder) = self.store.path().and_then(Path::parent)
            && !self.store.is_taken()
            && !self.store.is_unsaved()
        {
            for picture in unused {
                picture::delete(folder, &picture);
            }
        }
    }

    /// Takes over the settings from Preferences, except those that the main window changes itself.
    pub fn apply(&mut self, ctx: &egui::Context, saved: Settings) {
        let before = &self.store.settings;
        let mut after = Settings {
            window: before.window,
            position: before.position,
            compact: before.compact,
            compact_width: before.compact_width,
            on_top: before.on_top,
            process_top: before.process_top,
            pinned: before.pinned.clone(),
            pinned_services: before.pinned_services.clone(),
            pinned_connections: before.pinned_connections.clone(),
            chart: before.chart,
            chart_hidden: before.chart_hidden.clone(),
            chart_focus: before.chart_focus,
            chart_minutes: before.chart_minutes,
            chart_views: before.chart_views.clone(),
            lists: before.lists.clone(),
            layouts: before.layouts.clone(),
            actions_hidden: before.actions_hidden,
            trend_days: before.trend_days,
            chart_share: before.chart_share,
            log: before.log,
            log_height: before.log_height,
            log_width: before.log_width,
            chart_collapsed: before.chart_collapsed,
            activity_collapsed: before.activity_collapsed,
            activity: before.activity,
            gauge_details: before.gauge_details,
            service_offered: before.service_offered.clone(),
            recording_explained: before.recording_explained,
            minutes_explained: before.minutes_explained,
            // The panel changes these.
            ask: Ask {
                width: before.ask.width,
                data: before.ask.data.clone(),
                ..saved.ask
            },
            ..saved
        }
        .sanitized();
        after.add_disks(&before.monitoring);
        after.follow_theme(before.theme);
        let other_picture = after.picture != before.picture;
        if after.language != before.language || after.fahrenheit != before.fahrenheit {
            after.speak();
            self.tray.translate();
        }
        if after.shortcut != before.shortcut {
            self.tray.set_shortcut(&after.shortcut);
        }
        if after.monitoring.interval_ms != before.monitoring.interval_ms {
            self.sampler.set_interval(after.monitoring.interval());
        }
        self.readings.history.set_span(after.monitoring.history());
        self.keeper.apply(&before.monitoring, &after.monitoring);
        let watching = |settings: &Settings| {
            let rules = settings.monitoring.rules.clone();
            (
                settings.monitoring.capture,
                settings.monitoring.cooldown_minutes,
                rules,
            )
        };
        if watching(before) != watching(&after) {
            self.captures.set_rules(&after.monitoring);
        }
        let folder = self.store.path().and_then(Path::parent);
        self.captures.folder = folder.map(|folder| after.monitoring.incidents(folder));
        self.store.settings = after;
        self.arranging = None;
        if !self.store.settings.ask.on {
            self.ask.stop();
        }
        if other_picture {
            self.around.picture = load_picture(ctx, &self.store);
        }
        self.restyle(ctx);
        self.choose_devices();
        self.store.save();
    }
}

/// Fills a menu of the narrow column of the compact view.
pub fn narrow_menu(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    ui.set_max_width(settings::COMPACT_COLUMN - 32.0);
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
    // The topics of the tour can make it higher than the screen, where the taskbar needs room too.
    let most = compact_room(ui) - 2.0 * title::HEIGHT - 24.0;
    ui.set_max_height(most);
    let list = egui::ScrollArea::vertical().max_height(most);
    list.show(ui, contents);
}

fn view_choices(ui: &mut Ui, compact: &mut bool) {
    for (value, name) in [(false, tr("Full view")), (true, tr("Compact view"))] {
        if chosen(ui, egui::RadioButton::new(*compact == value, name)) {
            *compact = value;
        }
    }
}

fn on_top_choice(ui: &mut Ui, on_top: &mut bool) {
    let check = ui.add(Check::new(on_top, tr("Keep on top")));
    if check
        .on_hover_text(tr("Keep the window on top of others"))
        .clicked()
    {
        ui.close();
    }
}

/// An item of a menu with its keys, for which a `narrow` menu has no room.
pub fn item(ui: &Ui, name: &str, keys: &egui::KeyboardShortcut, narrow: bool) -> Button<'static> {
    let button = Button::new(name.to_owned());
    if narrow {
        button
    } else {
        button.shortcut_text(ui.ctx().format_shortcut(keys))
    }
}

fn load_picture(ctx: &egui::Context, store: &Store) -> Option<egui::TextureHandle> {
    let folder = store.path()?.parent()?;
    picture::load(ctx, folder, &store.settings.picture)
}

impl App {
    /// Keeps what would be lost if the app ended now.
    fn keep(&mut self, now: Instant) {
        self.ask.receive();
        // The tour changes settings only while it runs.
        if now.duration_since(self.saved) >= SAVE && self.tour.is_none() {
            self.saved = now;
            self.store.save();
        }
    }
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // The panels cover the whole window. Anything here would tint the glass.
        [0.0; 4]
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.receive(ctx) {
            self.received(ctx);
        }
        self.updates.follow(ctx, self.store.settings.check_updates);
        #[cfg(windows)]
        self.service
            .follow(ctx, &self.store.settings.service_offered);
        self.follow_tray(ctx, _frame);
        self.remember_place(ctx);
        self.keep(Instant::now());
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        #[cfg(windows)]
        self.title.install(ui.ctx(), frame);
        #[cfg(not(windows))]
        self.title.choose(
            ui.ctx(),
            cfg!(target_os = "linux") && self.store.settings.menu_in_title,
        );
        let windows = ui.input(|input| input.raw.viewports.len());
        self.set_backdrop(ui.visuals().dark_mode, windows, frame);
        let shown = self.presence == Presence::Shown;
        dialog::follow(ui.ctx(), frame, shown, self.store.settings.on_top);
        // With `RUST_LOG=resourcemon=trace`, the profiling script times startup and counts frames.
        tracing::trace!("frame");
        self.show(ui);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.end_tour();
        // First, because the others wait for the disk and Windows may not.
        self.store.save();
        let (history, info) = (&self.readings.history, &self.readings.info);
        self.captures.close(history);
        self.ask.close();
        self.keeper
            .close(history, info, &self.store.settings.monitoring);
    }
}

/// The place of Ask AI and of the log, which so have the same width.
fn side_panel(room: f32, width: f32) -> Panel {
    Panel::right("ask")
        .frame(Frame::new())
        .resizable(true)
        .default_size(width)
        .size_range(ask::MIN_WIDTH..=room.min(ask::MAX_WIDTH))
}

#[cfg(test)]
mod tests {
    use std::{
        sync::mpsc,
        time::{Duration, SystemTime},
    };

    use eframe::egui::{Event, PointerButton, Role, Vec2};
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };
    use resourcemon_core::{
        Apps, BoardSensor, BoardSensorKind, Collector, CpuSample, DiskSample, GpuSample,
        MemorySample, NetworkSample, ProcessKey, Snapshot, ThermalZone, Usage,
    };

    use resourcemon_monitor::{measures::Part, reading::Reading};

    use super::*;
    use crate::{
        activity::{SERVICES, Tab},
        chart::ChartKind,
        resources::Resource,
        settings::{ChartPalette, GaugeSide, GaugeWidth, Gauges, ShownGauge},
    };

    /// Replays snapshots, then repeats the last one.
    struct Script(Vec<Snapshot>);

    impl Collector for Script {
        fn collect(&mut self) -> Snapshot {
            if self.0.len() > 1 {
                self.0.remove(0)
            } else {
                self.0[0].clone()
            }
        }
    }

    fn process(pid: u32, name: &str, cpu: f32) -> ProcessSample {
        ProcessSample {
            key: ProcessKey { pid, started: 1 },
            name: name.into(),
            usage: Usage {
                cpu: Some(cpu),
                memory: Some(1 << 20),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn full(elapsed: f64, processes: Vec<ProcessSample>) -> Snapshot {
        let info = SystemInfo {
            os: "Test OS".into(),
            cpu_model: "Test CPU".into(),
            logical_processors: 2,
            ..Default::default()
        };
        let system = SystemSample {
            elapsed,
            uptime_seconds: Some(90),
            cpu: CpuSample {
                temperature: Some(64.4),
                total: Some(42.0),
                logical: vec![40.0, 44.0],
                clock_mhz: Some(4_300.0),
                kernel: Some(9.0),
                user: Some(33.0),
                power: Some(65.4),
                performance_limit: Some(87.0),
                zones: vec![ThermalZone {
                    name: "TZ00".into(),
                    celsius: 27.9,
                }],
            },
            memory: MemorySample {
                total: 16 << 30,
                available: 12 << 30,
                used: 4 << 30,
                swap_total: 1 << 30,
                swap_used: None,
                ..Default::default()
            },
            disks: vec![DiskSample {
                temperature: Some(45.0),
                health: Some(resourcemon_core::DiskHealth {
                    used_percent: 12,
                    spare_percent: 100,
                    warning: false,
                }),
                id: "C:\\".into(),
                name: "Main (C:)".into(),
                active: Some(6.4),
                response_ms: Some(0.4),
                queue: Some(2.0),
                total: 100 << 30,
                available: 25 << 30,
                read_only: false,
                read: Some(5e6),
                write: Some(0.0),
                users: None,
            }],
            networks: vec![NetworkSample {
                id: "Ethernet".into(),
                receive: Some(1e6),
                transmit: Some(2e3),
                total_received: 1,
                total_transmitted: 2,
                since_start: None,
                link_bits_per_second: Some(1_000_000_000),
            }],
            gpus: vec![GpuSample {
                temperature: Some(35.7),
                fan_rpm: Some(1_200),
                power_percent: Some(8.25),
                power: Some(21.4),
                engine: Some("3D".into()),
                clock_mhz: Some(697.2),
                warning: Some(83.0),
                maximum: Some(93.0),
                id: "0".into(),
                name: "Test GPU".into(),
                usage: None,
                memory_used: None,
                memory_total: Some(8 << 30),
                memory_shared: Some(1 << 30),
            }],
            apps: Apps::new(&processes),
            changes: None,
            stalled: None,
            hung: None,
            board: vec![BoardSensor {
                kind: BoardSensorKind::Fan,
                name: "CPU Fan".into(),
                value: 1_240.0,
            }],
            time: Some(std::time::SystemTime::UNIX_EPOCH),
            probe: None,
        };
        Snapshot {
            info: Arc::new(info),
            system,
            processes: Some(processes),
        }
    }

    fn empty() -> Snapshot {
        Snapshot {
            info: Arc::default(),
            system: SystemSample::default(),
            processes: None,
        }
    }

    /// Checks cases that need nothing of each other on threads of their own, because drawing takes long in tests.
    fn side_by_side<T: Send>(cases: impl IntoIterator<Item = T>, check: impl Fn(T) + Sync) {
        let check = &check;
        std::thread::scope(|scope| {
            for case in cases {
                scope.spawn(move || check(case));
            }
        });
    }

    /// Runs the app on `snapshots`, all of which arrive before it is returned.
    fn harness(snapshots: Vec<Snapshot>) -> Harness<'static, App> {
        harness_in(Store::open(None), snapshots)
    }

    fn harness_in(mut store: Store, snapshots: Vec<Snapshot>) -> Harness<'static, App> {
        let (notify, notified) = mpsc::channel();
        let count = snapshots.len();
        let (go_on, slowed) = mpsc::channel::<()>();
        let sent = std::cell::Cell::new(0);
        let sampler = Sampler::start(
            Duration::from_millis(1),
            move || Script(snapshots),
            move || {
                let _ = notify.send(());
                sent.set(sent.get() + 1);
                // The script would otherwise repeat itself before the interval below arrives.
                if sent.get() == count {
                    let _ = slowed.recv();
                }
            },
        )
        .unwrap();
        for _ in 0..count {
            notified.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        sampler.set_interval(Duration::from_secs(3_600));
        drop(go_on);
        store.problem = None;
        // It would cover what the tests are about.
        store.settings.recording_explained = true;
        store.settings.minutes_explained = true;
        let mut themed = false;
        Harness::builder()
            .with_size(Vec2::new(1_100.0, 900.0))
            // Lists that are read beside the window ask for further frames when they arrive.
            .with_max_steps(30)
            .build_ui_state(
                move |ui, app: &mut App| {
                    // A style applies from the next frame, so this one cannot draw with it yet.
                    if !std::mem::replace(&mut themed, true) {
                        theme::install_fonts(ui.ctx());
                        let settings = Settings {
                            theme: Theme::Dark,
                            ..Default::default()
                        };
                        theme::select(ui.ctx(), &settings, &Surroundings::default());
                        return;
                    }
                    let ctx = ui.ctx().clone();
                    app.receive(&ctx);
                    app.show(ui);
                },
                App::new(
                    &egui::Context::default(),
                    store,
                    sampler,
                    Tray::default(),
                    false,
                ),
            )
    }

    /// The sampler asks for only one frame for each reading.
    #[test]
    fn one_frame_shows_all_of_a_new_reading() {
        side_by_side(ChartKind::ALL, |(chart, name, _)| {
            let readings = (0..3).map(|at| {
                let busy = [3.0, 9.0, 27.0][at];
                full(
                    at as f64,
                    vec![process(5, "one", busy), process(6, "two", 7.0)],
                )
            });
            let mut readings: Vec<_> = readings.collect();
            let newest = readings.pop().unwrap();
            let mut harness = harness(readings);
            let settings = &mut harness.state_mut().store.settings;
            // The marker of an instrument moves by itself.
            (settings.chart, settings.instrument_motion) = (chart, false);
            harness.run();
            let (notify, notified) = mpsc::channel();
            let sampler = Sampler::start(
                Duration::from_secs(3_600),
                move || Script(vec![newest]),
                move || {
                    let _ = notify.send(());
                },
            );
            harness.state_mut().sampler = sampler.unwrap();
            notified.recv_timeout(Duration::from_secs(10)).unwrap();
            let drawn = |harness: &Harness<'_, App>| format!("{:?}", harness.output().shapes);
            let before = drawn(&harness);
            harness.step();
            let first = drawn(&harness);
            assert_ne!(before, first, "{name}: the reading was not shown");
            harness.step();
            assert!(first == drawn(&harness), "{name}: the next frame differs");
        });
    }

    #[test]
    fn the_dashboard_works_at_every_size_and_with_every_gauge() {
        let all = [vec![empty()], vec![full(0.0, vec![]), full(1.0, vec![])]];
        side_by_side(all, |snapshots| {
            let mut harness = harness(snapshots);
            let settings = Settings {
                theme: Theme::Copper,
                palette: ChartPalette::Neon,
                ..Default::default()
            };
            let around = Surroundings {
                glass: true,
                ..Default::default()
            };
            theme::select(&harness.ctx, &settings, &around);
            for (gauges, name) in Gauges::ALL {
                harness.state_mut().store.settings.gauges = gauges;
                for size in [[600.0, 480.0], [1_000.0, 860.0], [2_000.0, 300.0]] {
                    harness.set_size(size.into());
                    harness.run();
                    let labels = harness.query_all_by_label("CPU");
                    // The other one is a column of the process table. Prism lens has the name in its ring.
                    let gauges = labels.filter(|label| label.rect().top() < 80.0);
                    assert_eq!(gauges.count(), 1, "{name}");
                    assert_eq!(harness.query_all_by_label("Network").count(), 1, "{name}");
                }
            }
        });
    }

    #[test]
    fn every_gauge_uses_the_whole_width_of_a_row_of_its_own() {
        let mut harness = harness(vec![full(0.0, vec![]), full(1.0, vec![])]);
        harness.state_mut().store.settings.shown_gauges[0].width = GaugeWidth::Row;
        let styles = Gauges::ALL.into_iter();
        for (gauges, name) in styles.filter(|(gauges, _)| *gauges != Gauges::None) {
            harness.state_mut().store.settings.gauges = gauges;
            harness.run();
            let labels = harness.query_all_by_label("CPU");
            let top = labels.map(|label| label.rect().top());
            let top = top.fold(f32::INFINITY, f32::min);
            // Below the row with the name and the peak, and above the end of the lowest style.
            let drawing = egui::Rangef::new(top + 16.0, top + 98.0);
            let right = harness.output().shapes.iter().map(|shape| {
                let area = shape.shape.visual_bounding_rect();
                let text = matches!(shape.shape, egui::Shape::Text(_));
                let inside = drawing.contains(area.center().y) && area.height() < 110.0;
                if inside && !text { area.right() } else { 0.0 }
            });
            let right = right.fold(0.0, f32::max);
            assert!(right > 1_050.0, "{name}: {right}");
        }
    }

    #[test]
    fn chosen_gauges_continue_in_another_row_and_have_their_own_details() {
        let mut harness = harness(vec![full(0.0, vec![]), full(1.0, vec![])]);
        let state = harness.state_mut();
        let keys = [
            "cpu_temperature_celsius",
            "cpu_fan_rpm",
            "gpu_power_percent",
        ];
        let readings = Reading::all().filter(|one| one.part() == Part::Level);
        let more = keys.map(|key| Reading::find(key).unwrap());
        let shown = readings.chain(more).map(ShownGauge::new);
        state.store.settings.shown_gauges = shown.collect();
        state.store.settings.sync_gauges = false;
        state.store.settings.gauge_details = true;
        let top = |harness: &Harness<'_, App>, name: &str| {
            let all = harness.query_all_by_label(name);
            let tops = all.map(|label| label.rect().top());
            tops.fold(f32::INFINITY, f32::min)
        };
        for (width, rows) in [(1_400.0, 1), (1_000.0, 2), (600.0, 2)] {
            harness.set_size(Vec2::new(width, 900.0));
            harness.run();
            let [first, last] = ["CPU", "GPU power of its limit"].map(|name| top(&harness, name));
            assert_eq!(last > first + 98.0, rows == 2, "{width}");
            assert!(last < 400.0, "{width}: {last}");
            // The temperature and the fan have the only rows with a lowest value in these units.
            harness.get_by_label("Lowest: 64 °C");
            harness.get_by_label("Average: 1240 RPM");
            harness.get_by_label("Highest: 8.2%");
        }
    }

    #[test]
    fn gauges_that_need_room_continue_in_another_row_instead_of_changing() {
        let mut harness = harness(vec![full(0.0, vec![]), full(1.0, vec![])]);
        let temperature = Reading::find("cpu_temperature_celsius").unwrap();
        let state = harness.state_mut();
        let settings = &mut state.store.settings;
        settings.shown_gauges.push(ShownGauge::new(temperature));
        let devices = &state.devices;
        let shown = settings.gauges(devices);
        assert_eq!(shown.len(), 6);
        let names = [0, 1, 5].map(|index| shown[index].0.name(devices));
        for (style, width, rows) in [
            (Gauges::Orbit, 1_000.0, 1),
            // Six of 148 points, and the margins of the test window.
            (Gauges::Orbit, 904.0, 1),
            (Gauges::Orbit, 903.0, 2),
            (Gauges::Orbit, 600.0, 2),
            (Gauges::Bowl, 600.0, 1),
        ] {
            harness.state_mut().store.settings.gauges = style;
            harness.set_size(Vec2::new(width, 900.0));
            harness.run();
            // Other parts of the window have the same names, below the gauges.
            let [first, second, last] = names.each_ref().map(|name| {
                let all = harness.query_all_by_label(name);
                let places = all.map(|label| label.rect().min);
                places.min_by(|a, b| a.y.total_cmp(&b.y)).unwrap()
            });
            assert_eq!(last.y > first.y + 98.0, rows == 2, "{style:?} {width}");
            assert!(last.y < 250.0, "{style:?} {width}: {last}");
            let wide = second.x - first.x - 18.0;
            assert!(style == Gauges::Bowl || wide >= 129.9, "{width}: {wide}");
        }
    }

    #[test]
    fn gauges_are_added_moved_and_removed_in_preferences() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.set_size(Vec2::new(1_200.0, 1_400.0));
        harness
            .state_mut()
            .open_preferences()
            .go(Section::Appearance);
        harness.run();
        let list = harness.get_all_by_label("Gauges");
        list.last().unwrap().click();
        harness.run();
        // There is only one disk here, so the second one has no row.
        assert!(harness.query_by_label("Remove Disk").is_none());
        harness
            .get_by_role_and_label(Role::ComboBox, "Add a gauge")
            .click();
        harness.run();
        // Each device has its readings together, below its name.
        let top = |name: &str| harness.get_by_label(name).rect().top();
        let (fan, committed) = (top("CPU fan"), top("Committed memory"));
        assert!(top("CPU temperature") < committed && fan < committed);
        let mut names = harness.query_all_by_label("Memory");
        assert!(names.any(|name| (fan..committed).contains(&name.rect().top())));
        drop(names);
        // The list is longer than its window.
        harness.get_by_label("CPU temperature").scroll_to_me();
        harness.run();
        harness.get_by_label("CPU temperature").click();
        harness.run();
        harness.get_by_label("Move CPU temperature up").click();
        harness.run();
        harness.get_by_label("Remove Memory").click();
        harness.run();
        // The new gauge has a style of its own, which shows only while the gauges are not in step.
        harness.get_by_label("Sync gauges").click();
        harness.run();
        harness.get_by_label("Save").click();
        harness.run();
        let settings = &harness.state().store.settings;
        let shown = settings.gauges(&harness.state().devices);
        let shown: Vec<_> = shown
            .iter()
            .map(|(one, style)| (one.key(), *style))
            .collect();
        let expected = [("cpu", Gauges::Theme), ("disk", Gauges::Theme)];
        assert_eq!(shown[..2], expected);
        assert_eq!(
            shown[shown.len() - 2],
            ("cpu_temperature_celsius", Gauges::Thermometer)
        );
        assert_eq!(shown[shown.len() - 1], ("gpu", Gauges::Theme));
    }

    #[test]
    fn a_gauge_joins_those_that_are_drawn_in_place_of_a_missing_disk() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.set_size(Vec2::new(1_200.0, 1_400.0));
        harness.run();
        let app = harness.state_mut();
        app.store
            .settings
            .shown_gauges
            .retain(|gauge| gauge.reading == "second-disk");
        assert_eq!(app.store.settings.shown_gauges.len(), 1);
        let drawn = app.store.settings.drawn(&app.devices).len();
        assert!(drawn > 1);
        app.open_preferences().go(Section::Appearance);
        harness.run();
        let list = harness.get_all_by_label("Gauges");
        list.last().unwrap().click();
        harness.run();
        harness
            .get_by_role_and_label(Role::ComboBox, "Add a gauge")
            .click();
        harness.run();
        harness.get_by_label("CPU temperature").scroll_to_me();
        harness.run();
        harness.get_by_label("CPU temperature").click();
        harness.run();
        harness.get_by_label("Save").click();
        harness.run();
        let app = harness.state();
        assert_eq!(app.store.settings.drawn(&app.devices).len(), drawn + 1);
    }

    #[test]
    fn every_theme_draws_the_gauges_at_every_side() {
        let sides = GaugeSide::ALL.map(|(side, _)| side);
        side_by_side(sides, |side| {
            let mut harness = harness(vec![full(0.0, vec![]), full(1.0, vec![])]);
            for finish in &crate::finishes::FINISHES {
                let settings = &mut harness.state_mut().store.settings;
                (settings.theme, settings.gauge_side) = (finish.theme, side);
                let settings = settings.clone();
                theme::select(&harness.ctx, &settings, &Surroundings::default());
                for size in [[1_000.0, 860.0], [600.0, 480.0]] {
                    harness.set_size(size.into());
                    harness.run();
                    let gauge = harness.get_by_label("Network").rect();
                    let chart = harness.get_by_label("Chart type").rect();
                    let theme = finish.theme;
                    let is_there = match side {
                        GaugeSide::Bottom => gauge.top() > chart.bottom(),
                        GaugeSide::Left if size[0] > 600.0 => gauge.right() < chart.left(),
                        GaugeSide::Right if size[0] > 600.0 => gauge.left() > chart.right(),
                        // LCARS has its blocks there too, and no room for both in this window.
                        GaugeSide::Both if size[0] > 600.0 && theme != Theme::Lcars => {
                            gauge.left() > chart.right()
                        }
                        _ => gauge.bottom() < chart.top(),
                    };
                    assert!(is_there, "{theme:?} {side:?} {size:?}: {gauge} {chart}");
                    if side == GaugeSide::Both && size[0] > 600.0 && theme != Theme::Lcars {
                        let mut named = harness.query_all_by_label("CPU");
                        assert!(
                            named.any(|one| one.rect().right() < chart.left()),
                            "{theme:?}"
                        );
                    }
                    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, size.into());
                    assert!(window.contains_rect(gauge), "{theme:?} {side:?}: {gauge}");
                }
            }
        });
    }

    #[test]
    fn every_theme_leaves_the_lists_the_whole_width_below_gauges_beside_the_chart_only() {
        let sides = [GaugeSide::Left, GaugeSide::Right, GaugeSide::Both];
        side_by_side(sides, |side| {
            let mut harness = harness(vec![full(0.0, vec![]), full(1.0, vec![])]);
            harness.set_size(Vec2::new(1_200.0, 860.0));
            for finish in &crate::finishes::FINISHES {
                let theme = finish.theme;
                let settings = &mut harness.state_mut().store.settings;
                (settings.theme, settings.gauge_side) = (theme, side);
                settings.gauges_beside_chart = Some(false);
                let mut chosen = settings.clone();
                theme::select(&harness.ctx, &chosen, &Surroundings::default());
                harness.run();
                let lists = |harness: &Harness<'_, App>| {
                    // LCARS names the chosen list twice.
                    let tab = harness.get_by_label("Connections").rect();
                    let hide = harness.get_by_label("Hide activity").rect();
                    (tab, hide)
                };
                let before = lists(&harness);
                chosen.gauges_beside_chart = Some(true);
                harness.state_mut().store.settings = chosen;
                harness.run();
                let (tab, hide) = lists(&harness);
                let chart = harness.get_by_label("Chart type").rect();
                let cells = harness.state().gauge_cells.clone();
                assert!(!cells.is_empty());
                for cell in cells {
                    let beside = cell.right() < chart.left() || cell.left() > chart.right();
                    assert!(beside, "{theme:?} {side:?}: {cell} {chart}");
                    assert!(cell.bottom() < tab.top(), "{theme:?} {side:?}: {cell}");
                }
                if side != GaugeSide::Right {
                    assert!(tab.left() < before.0.left() - 100.0, "{theme:?} {side:?}");
                }
                if side != GaugeSide::Left {
                    assert!(
                        hide.right() > before.1.right() + 100.0,
                        "{theme:?} {side:?}"
                    );
                }
            }
        });
    }

    #[test]
    fn both_sides_have_a_history_below_their_gauges_or_neither_has() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        for finish in &crate::finishes::FINISHES {
            let design = &finish.design;
            // Pulse Ribbon always fills its tile.
            if design.side != GaugeSide::Both || design.gauges == Gauges::PulseRibbon {
                continue;
            }
            // Three at the left and two at the right, which have more room each.
            for only in [true, false] {
                harness.set_size(Vec2::new(1_000.0, 860.0));
                let settings = &mut harness.state_mut().store.settings;
                (settings.theme, settings.gauge_side) = (finish.theme, GaugeSide::Theme);
                settings.gauges_beside_chart = Some(only);
                let settings = settings.clone();
                theme::select(&harness.ctx, &settings, &Surroundings::default());
                harness.run();
                let cells = harness.state().gauge_cells.clone();
                assert!(cells[3].left() > cells[0].right(), "{:?}", finish.theme);
                assert_eq!(cells[3].height() > cells[0].height() + 1.0, only);
                // The same drawing is in the middle of each tile.
                let [left, right] =
                    [("CPU", cells[0]), ("Network", cells[3])].map(|(name, cell)| {
                        let names = harness.query_all_by_label(name).map(|one| one.rect());
                        let names = names.filter(|name| cell.contains_rect(*name));
                        cell.center().y - names.map(|name| name.top()).fold(f32::INFINITY, f32::min)
                    });
                assert!(
                    (left - right).abs() < 1.5,
                    "{:?} {only}: {left} {right}",
                    finish.theme
                );
            }
        }
    }

    #[test]
    fn gauges_fill_the_height_beside_the_chart_and_only_turbines_grow_with_it() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.set_size(Vec2::new(1_280.0, 860.0));
        let settings = &mut harness.state_mut().store.settings;
        (settings.theme, settings.gauge_side) = (Theme::Airlock, GaugeSide::Theme);
        settings.gauges_beside_chart = Some(false);
        let settings = settings.clone();
        theme::select(&harness.ctx, &settings, &Surroundings::default());
        harness.run();
        // How high the gauge of the CPU is, and how far its name is above its number.
        let sizes = |harness: &Harness<'_, App>| {
            let cell = harness.state().gauge_cells[0];
            let [name, number] = ["CPU", "42.0%"].map(|text| {
                let all = harness.query_all_by_label(text).map(|one| one.rect());
                let inside = all.filter(|place| cell.contains_rect(*place));
                // The peak beside the name is the same number.
                inside.max_by(|a, b| a.top().total_cmp(&b.top())).unwrap()
            });
            (cell.height(), number.top() - name.bottom())
        };
        let (high, apart) = sizes(&harness);
        assert!(high > 250.0 && apart > 140.0, "{high} {apart}");
        let settings = &mut harness.state_mut().store.settings;
        settings.sync_gauges = false;
        settings.shown_gauges[0].style = Gauges::Bowl;
        harness.run();
        let (high, apart) = sizes(&harness);
        assert!(high > 250.0 && apart < 40.0, "{high} {apart}");
    }

    #[test]
    fn at_the_bottom_the_details_of_the_gauges_open_upward() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.state_mut().store.settings.gauge_side = GaugeSide::Bottom;
        harness.run();
        let gauge = |harness: &Harness<'_, App>| {
            let all = harness.query_all_by_label("Network");
            all.map(|one| one.rect().top()).fold(0.0, f32::max)
        };
        let closed = gauge(&harness);
        let handle = harness.get_by_label("Show details of the gauges");
        assert!(handle.rect().bottom() < closed);
        handle.focus();
        harness.run();
        harness.key_press(Key::ArrowUp);
        harness.run();
        assert_eq!(gauge(&harness), closed - 72.0);
        harness.key_press(Key::ArrowDown);
        harness.run();
        assert_eq!(gauge(&harness), closed);
        // Pulled more than half of the way, it opens.
        let from = harness.get_by_label("Show details of the gauges").rect();
        let from = from.center();
        harness.drag_at(from);
        harness.run();
        harness.hover_at(from - vec2(0.0, 30.0));
        harness.run();
        harness.hover_at(from - vec2(0.0, 60.0));
        harness.run();
        harness.drop_at(from - vec2(0.0, 60.0));
        harness.run();
        assert!(harness.state().store.settings.gauge_details);
        assert_eq!(gauge(&harness), closed - 72.0);
    }

    #[test]
    fn the_position_of_the_gauges_is_chosen_in_preferences() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.set_size(Vec2::new(1_200.0, 1_400.0));
        harness
            .state_mut()
            .open_preferences()
            .go(Section::Appearance);
        harness.run();
        harness.get_all_by_label("Gauges").last().unwrap().click();
        harness.run();
        harness
            .get_by_role_and_label(Role::ComboBox, "Position of the gauges")
            .click();
        harness.run();
        harness.get_by_label("At the right").click();
        harness.run();
        harness.get_by_label("At the right. Rows of gauges: CPU; Memory; Disk (C:); Network; GPU");
        harness
            .get_by_role_and_label(Role::ComboBox, "Position of the gauges")
            .click();
        harness.run();
        harness.get_by_label("At both sides").click();
        harness.run();
        harness.get_by_label("At the left: CPU, Memory, Disk (C:). At the right: Network, GPU");
        harness
            .get_by_role_and_label(Role::ComboBox, "Gauges at the left")
            .click();
        harness.run();
        harness.get_by_label("4").click();
        harness.run();
        harness.get_by_label("At the left: CPU, Memory, Disk (C:), Network. At the right: GPU");
        harness.get_by_label("Beside the chart only").click();
        harness.run();
        harness.get_by_label("At the left: CPU, Memory, Disk (C:), Network. At the right: GPU");
        harness.get_by_label("Save").click();
        harness.run();
        let settings = &harness.state().store.settings;
        assert_eq!(settings.gauge_side, GaugeSide::Both);
        assert_eq!(settings.gauges_beside_chart, Some(true));
    }

    #[test]
    fn the_shown_gauges_return_to_their_defaults_in_preferences() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.set_size(Vec2::new(1_200.0, 1_400.0));
        let settings = &mut harness.state_mut().store.settings;
        settings.monitoring.third_disk = "Z:\\".into();
        let mut expected = settings.clone();
        expected.add_disks(&Default::default());
        let expected = crate::arranging::Layout::of(&expected);
        settings.gauges = Gauges::Bowl;
        settings.gauge_side = GaugeSide::Both;
        settings.gauges_left = Some(1);
        settings.gauges_beside_chart = Some(true);
        settings.shown_gauges.swap(0, 1);
        settings.shown_gauges[0].style = Gauges::Tape;
        settings.shown_gauges[1].width = GaugeWidth::Double;
        settings.shown_gauges.truncate(3);
        harness
            .state_mut()
            .open_preferences()
            .go(Section::Appearance);
        harness.run();
        harness.get_all_by_label("Gauges").last().unwrap().click();
        harness.run();
        harness.get_by_label("Reset to defaults").click_accesskit();
        harness.run();
        let reset = harness.get_by_label("Reset to defaults");
        assert!(reset.accesskit_node().is_disabled());
        harness.get_by_label("Save").click();
        harness.run();
        let settings = &harness.state().store.settings;
        assert_eq!(crate::arranging::Layout::of(settings), expected);
        // The style for all gauges is above the list, so it stays.
        assert_eq!(settings.gauges, Gauges::Bowl);
    }

    #[test]
    fn gauges_keep_a_width_and_a_row_and_preferences_show_them() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.set_size(Vec2::new(1_200.0, 1_400.0));
        let gauges = &mut harness.state_mut().store.settings.shown_gauges;
        gauges[0].width = GaugeWidth::Row;
        let mut network = gauges.iter_mut().filter(|gauge| gauge.reading == "network");
        network.next().unwrap().new_row = true;
        harness
            .state_mut()
            .open_preferences()
            .go(Section::Appearance);
        harness.run();
        harness.get_all_by_label("Gauges").last().unwrap().click();
        harness.run();
        harness.get_by_label("At the top. Rows of gauges: CPU; Memory, Disk (C:); Network, GPU");
        // They are chosen at the gauges, not here.
        assert!(harness.query_by_label_contains("Width of ").is_none());
        assert!(harness.query_by_label_contains("Begin a new row").is_none());
        harness.get_by_label("Save").click();
        harness.run();
        let settings = &harness.state().store.settings;
        assert_eq!(settings.shown_gauges[0].width, GaugeWidth::Row);
        assert!(!settings.shown_gauges[0].new_row);
        let place = |harness: &Harness<'_, App>, name: &str| {
            let all = harness.query_all_by_label(name);
            let places = all.map(|label| label.rect().min);
            places.min_by(|a, b| a.y.total_cmp(&b.y)).unwrap()
        };
        for compact in [false, true] {
            harness.state_mut().store.settings.compact = compact;
            harness.run();
            let names = ["CPU", "Memory", "Disk (C:)", "Network", "GPU"];
            let [cpu, memory, disk, network, gpu] = names.map(|name| place(&harness, name));
            assert!(memory.y > cpu.y + 98.0 && network.y > memory.y + 98.0);
            assert!(memory.y == disk.y && network.y == gpu.y);
            // Two in a row have half of it each. The compact window has a width of its own.
            let half = if compact { 492.0 } else { 592.0 };
            assert_eq!([disk.x - memory.x, gpu.x - network.x], [half; 2]);
        }
        // Too low for three rows and the lists, so all are numbers in one row.
        harness.state_mut().store.settings.compact = false;
        harness.set_size(Vec2::new(1_200.0, 480.0));
        harness.run();
        let [cpu, disk, gpu] = ["CPU", "Disk (C:)", "GPU"].map(|name| place(&harness, name));
        assert!(cpu.y == disk.y && gpu.y == cpu.y);
    }

    #[test]
    fn a_style_is_chosen_from_pictures_for_all_gauges_or_for_one() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.set_size(Vec2::new(1_200.0, 1_400.0));
        harness
            .state_mut()
            .open_preferences()
            .go(Section::Appearance);
        harness.run();
        harness.get_all_by_label("Gauges").last().unwrap().click();
        harness.run();
        let general = |harness: &Harness<'_, App>| {
            let list = harness.get_by_role_and_label(Role::ComboBox, "Gauge style");
            list.accesskit_node().value().unwrap()
        };
        let before = general(&harness);
        let pick = |harness: &mut Harness<'_, App>, open: &str, style: &str, button: &str| {
            harness.get_by_label(open).click();
            harness.run();
            let card = harness.get_by_role_and_label(Role::RadioButton, style);
            if button == "Cancel" {
                // On the text in the picture, which must not take the click.
                card.click();
            } else {
                card.focus();
                harness.run();
                harness.key_press(Key::Space);
            }
            harness.run();
            assert!(harness.query_all_by_label(style).count() > 1, "{style}");
            let note = "Only for the CPU. Other gauges have Honeycomb instead.";
            let noted = harness.query_by_label(note).is_some();
            assert_eq!(noted, style == "Core map");
            harness.get_all_by_label(button).last().unwrap().click();
            harness.run();
            assert!(harness.query_by_label("Use this style").is_none());
        };
        pick(&mut harness, "Browse…", "Bowl", "Cancel");
        assert_eq!(general(&harness), before);
        // The list itself has a submenu for each group.
        harness
            .get_by_role_and_label(Role::ComboBox, "Gauge style")
            .click();
        harness.run();
        choose(&mut harness, &["Bars", "Tape"]);
        assert_eq!(general(&harness), "Tape");
        assert!(!egui::Popup::is_any_open(&harness.ctx));
        pick(&mut harness, "Browse…", "Geiger", "Use this style");
        assert_eq!(general(&harness), "Geiger");
        // The rows only have styles while the gauges are not in step.
        assert!(harness.query_by_label_contains("Style of CPU").is_none());
        harness.get_by_label("Sync gauges").click();
        harness.run();
        let row = "Style of CPU: As chosen above";
        pick(&mut harness, row, "Core map", "Use this style");
        assert!(harness.query_by_label("Style of CPU: Core map").is_some());
        harness.get_by_label("Save").click();
        harness.run();
        let shown = harness
            .state()
            .store
            .settings
            .gauges(&harness.state().devices);
        assert_eq!(shown[0].1, Gauges::CoreMap);
        assert_eq!(shown[1].1, Gauges::Geiger);
    }

    fn right_click(harness: &mut Harness<'_, App>, at: egui::Pos2) {
        harness.hover_at(at);
        harness.run_steps(2);
        for pressed in [true, false] {
            harness.input_mut().events.push(Event::PointerButton {
                pos: at,
                button: PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        harness.run_steps(4);
    }

    /// Chooses items of a menu, one inside the other.
    fn choose(harness: &mut Harness<'_, App>, items: &[&str]) {
        for item in items {
            harness.get_all_by_label(item).last().unwrap().click();
            harness.run_steps(4);
        }
    }

    #[test]
    fn a_right_click_on_a_gauge_changes_that_gauge() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        let settings = &mut harness.state_mut().store.settings;
        settings.gauge_side = GaugeSide::Top;
        settings.gauges = Gauges::Bowl;
        // A style of its own that nobody sees while the gauges are in step.
        assert_eq!(settings.shown_gauges[1].reading, "memory");
        settings.shown_gauges[1].style = Gauges::Tape;
        harness.run_steps(3);
        let memory = harness.state().gauge_cells[1].center();
        right_click(&mut harness, memory);
        // What is for all gauges is elsewhere.
        for other in ["Theme", "Position", "Full view", "Preferences…"] {
            assert!(harness.query_by_label(other).is_none(), "{other}");
        }
        choose(&mut harness, &["Style", "Dials", "Geiger"]);
        let styles = |harness: &Harness<'_, App>| {
            let app = harness.state();
            let shown = app.store.settings.gauges(&app.devices).into_iter();
            shown.map(|(_, style)| style).collect::<Vec<_>>()
        };
        let mut expected = vec![Gauges::Bowl; 5];
        expected[1] = Gauges::Geiger;
        assert_eq!(styles(&harness), expected);
        assert!(!egui::Popup::is_any_open(&harness.ctx));

        // The others do not get back styles that nobody saw.
        let cpu = harness.state().gauge_cells[0].center();
        right_click(&mut harness, cpu);
        choose(&mut harness, &["Style", "Dials", "Needle"]);
        expected[0] = Gauges::Needle;
        assert_eq!(styles(&harness), expected);

        right_click(&mut harness, cpu);
        choose(&mut harness, &["Size", "A row of its own"]);
        let cells = &harness.state().gauge_cells;
        assert!(cells[1].top() >= cells[0].bottom());

        right_click(&mut harness, cpu);
        choose(&mut harness, &["Remove"]);
        assert_eq!(drawn(&harness), ["memory", "disk", "network", "gpu"]);

        // Off again, their own styles return.
        let mut own = [Gauges::Bowl; 4];
        own[0] = Gauges::Geiger;
        for expected in [[Gauges::Bowl; 4], own] {
            let chart = harness.get_by_label("Chart").rect().center();
            right_click(&mut harness, chart);
            choose(&mut harness, &["Style", "Sync gauges"]);
            assert_eq!(styles(&harness), expected);
        }

        let first = harness.state().gauge_cells[0].center();
        right_click(&mut harness, first);
        choose(&mut harness, &["Style", "Use this style for all gauges"]);
        assert_eq!(styles(&harness), [Gauges::Geiger; 4]);
        assert!(harness.state().store.settings.sync_gauges);
    }

    #[test]
    fn keys_open_the_menu_of_a_gauge_and_choose_in_it() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.state_mut().store.settings.gauge_side = GaugeSide::Top;
        harness.run_steps(3);
        harness.get_by_label("Menu of Memory").focus();
        harness.run_steps(2);
        harness.key_press_modifiers(Modifiers::SHIFT, Key::F10);
        harness.run_steps(4);
        harness.get_by_label("Remove");
        // The first arrow is at the first item.
        harness.key_press(Key::ArrowDown);
        harness.run_steps(4);
        assert!(harness.get_by_label("Style").is_focused());
        harness.get_by_label("Remove").focus();
        harness.run_steps(2);
        harness.key_press(Key::Space);
        harness.run_steps(4);
        assert_eq!(drawn(&harness), ["cpu", "disk", "network", "gpu"]);
        assert!(!egui::Popup::is_any_open(&harness.ctx));
    }

    #[test]
    fn a_gauge_gets_a_row_of_its_own_above_the_chart_and_returns_to_a_side() {
        for only in [false, true] {
            let mut harness = harness(vec![full(0.0, vec![])]);
            harness.set_size(vec2(1_200.0, 1_000.0));
            let settings = &mut harness.state_mut().store.settings;
            settings.gauge_side = GaugeSide::Both;
            settings.gauges_beside_chart = Some(only);
            harness.run_steps(3);
            let cells = |harness: &Harness<'_, App>| harness.state().gauge_cells.clone();
            let memory = cells(&harness)[1].center();
            right_click(&mut harness, memory);
            choose(&mut harness, &["Size", "A row of its own"]);
            harness.run_steps(3);
            let now = cells(&harness);
            assert_eq!(now.len(), 5);
            assert!(now[1].width() > 1_100.0);
            let below = now.iter().enumerate().filter(|(at, _)| *at != 1);
            assert!(below.clone().all(|(_, cell)| cell.top() >= now[1].bottom()));
            // Two are at each side, as high as each other.
            assert!(
                below
                    .clone()
                    .all(|(_, cell)| cell.height() == now[0].height())
            );
            assert!(now[2].right() < 600.0 && now[3].left() > 600.0);

            // Its menu is still its own.
            right_click(&mut harness, now[1].center());
            assert!(harness.query_all_by_label("Memory").count() > 1);
            harness.key_press(Key::Escape);
            harness.run_steps(4);

            let ctx = harness.ctx.clone();
            harness.state_mut().start_arranging(&ctx);
            harness.run_steps(3);
            let to = now[4].center_bottom() - vec2(0.0, 10.0);
            drag(&mut harness, now[1].center(), to);
            harness.drop_at(to);
            harness.run_steps(3);
            let settings = &harness.state().store.settings;
            assert!(
                settings
                    .shown_gauges
                    .iter()
                    .all(|one| one.width == GaugeWidth::Normal)
            );
            assert_eq!(drawn(&harness), ["cpu", "disk", "network", "gpu", "memory"]);
            assert_eq!(settings.at_left(&harness.state().devices), Some(2));
        }
    }

    #[test]
    fn the_menu_of_a_gauge_tells_that_there_is_no_room_for_its_size() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        let settings = &mut harness.state_mut().store.settings;
        settings.gauge_side = GaugeSide::Both;
        settings.gauges_beside_chart = Some(false);
        settings.shown_gauges[0].width = GaugeWidth::Double;
        settings.shown_gauges[1].width = GaugeWidth::Double;
        settings.shown_gauges[2].width = GaugeWidth::Double;
        for (high, told) in [(1_200.0, false), (430.0, true)] {
            harness.set_size(vec2(1_200.0, high));
            harness.run_steps(3);
            let last = harness.state().gauge_cells[2].center();
            right_click(&mut harness, last);
            choose(&mut harness, &["Size"]);
            let note = harness.query_by_label(crate::quick::TOO_LARGE);
            assert_eq!(note.is_some(), told, "{high}");
            // It breaks into lines instead of making the menu wide.
            assert!(note.is_none_or(|note| note.rect().width() <= 220.0));
            harness.key_press(Key::Escape);
            harness.key_press(Key::Escape);
            harness.run_steps(4);
        }
    }

    #[test]
    fn all_gauges_get_a_size_at_once() {
        let sizes = |harness: &Harness<'_, App>| {
            let gauges = harness.state().store.settings.shown_gauges.iter();
            gauges.map(|gauge| gauge.width).collect::<Vec<_>>()
        };
        for compact in [false, true] {
            let mut harness = harness(vec![full(0.0, vec![])]);
            harness.set_size(vec2(1_200.0, 1_200.0));
            let settings = &mut harness.state_mut().store.settings;
            settings.gauge_side = GaugeSide::Top;
            settings.compact = compact;
            settings.shown_gauges[1].width = GaugeWidth::Row;
            let mixed = sizes(&harness);
            harness.run_steps(3);
            // To look at the sizes changes none.
            choose(&mut harness, &["All gauges", "Size"]);
            assert_eq!(sizes(&harness), mixed);
            choose(&mut harness, &["Large"]);
            assert_eq!(sizes(&harness), vec![GaugeWidth::Double; mixed.len()]);
            assert!(!egui::Popup::is_any_open(&harness.ctx));
            choose(&mut harness, &["All gauges", "Size", "Normal size"]);
            assert_eq!(sizes(&harness), vec![GaugeWidth::Normal; mixed.len()]);
        }
        // The menu of a right click has it too, and both tell when there is no room.
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.state_mut().store.settings.gauge_side = GaugeSide::Both;
        for (high, told) in [(1_200.0, false), (430.0, true)] {
            harness.set_size(vec2(1_200.0, high));
            harness.run_steps(3);
            let chart = harness.get_by_label("Chart").rect().center();
            right_click(&mut harness, chart);
            choose(&mut harness, &["Size", "Large"]);
            for title in [false, true] {
                if title {
                    choose(&mut harness, &["All gauges"]);
                } else {
                    right_click(&mut harness, chart);
                }
                choose(&mut harness, &["Size"]);
                let note = harness.query_by_label(crate::quick::TOO_LARGE);
                assert_eq!(note.is_some(), told, "{high} {title}");
                harness.key_press(Key::Escape);
                harness.key_press(Key::Escape);
                harness.run_steps(4);
            }
        }
    }

    #[test]
    fn all_gauges_return_to_the_defaults_of_the_theme() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        let settings = &mut harness.state_mut().store.settings;
        settings.shown_gauges.swap(0, 1);
        let expected = settings.clone();
        let change = |settings: &mut Settings| {
            settings.gauges = Gauges::Bowl;
            settings.sync_gauges = false;
            settings.gauge_side = GaugeSide::Both;
            settings.gauges_left = Some(1);
            settings.gauges_beside_chart = Some(true);
            settings.shown_gauges[0].style = Gauges::Tape;
            settings.shown_gauges[1].width = GaugeWidth::Double;
            settings.shown_gauges[2].new_row = true;
        };
        let gauges = |settings: &Settings| {
            let look = (settings.gauges, settings.sync_gauges);
            (look, crate::arranging::Layout::of(settings))
        };
        for title in [true, false] {
            change(&mut harness.state_mut().store.settings);
            harness.run_steps(3);
            if title {
                choose(&mut harness, &["All gauges"]);
            } else {
                let chart = harness.get_by_label("Chart").rect().center();
                right_click(&mut harness, chart);
            }
            choose(&mut harness, &["Reset to defaults"]);
            // Which gauges there are and their order stay.
            assert_eq!(
                gauges(&harness.state().store.settings),
                gauges(&expected),
                "{title}"
            );
            assert!(!egui::Popup::is_any_open(&harness.ctx));
        }
        // Then there is nothing to reset.
        choose(&mut harness, &["All gauges"]);
        let reset = harness.get_by_label("Reset to defaults");
        assert!(reset.accesskit_node().is_disabled());
    }

    #[test]
    fn keys_open_the_menu_of_a_row() {
        let rows = vec![process(1, "alpha", 5.0), process(2, "beta", 4.0)];
        let mut harness = harness(vec![full(0.0, rows)]);
        harness.run_steps(3);
        let menu = |harness: &mut Harness<'_, App>, modifiers, key| {
            harness.key_press_modifiers(modifiers, key);
            harness.run_steps(4);
            egui::Popup::is_any_open(&harness.ctx)
        };
        assert!(!menu(&mut harness, Modifiers::SHIFT, Key::F10), "no row");
        harness.get_by_label("beta").click();
        harness.run_steps(3);
        for (modifiers, key) in [(Modifiers::SHIFT, Key::F10), (Modifiers::NONE, Key::Menu)] {
            assert!(menu(&mut harness, modifiers, key), "{key:?}");
            let row = harness.get_by_label("beta · PID 2").rect();
            let last = harness.get_by_label("End process tree…").rect();
            // There is no room below it.
            assert!((row.top() - last.bottom()).abs() < 20.0, "{row} {last}");
            // The first arrow is at the first item, and the selection stays.
            harness.key_press(Key::ArrowDown);
            harness.run_steps(4);
            let items = harness.get_all_by_label("Properties");
            assert!(items.last().unwrap().is_focused());
            harness.key_press(Key::Escape);
            harness.run_steps(4);
            assert!(!egui::Popup::is_any_open(&harness.ctx));
        }
        let selected = harness.state().process_page.selected_program();
        assert_eq!(selected.map(|name| &**name), Some("beta"));

        // Tab leads to the parts of rows, also of one that is not selected.
        let row = harness.get_by_label("alpha · PID 1");
        row.focus();
        harness.run_steps(2);
        assert!(menu(&mut harness, Modifiers::SHIFT, Key::F10));
        let selected = harness.state().process_page.selected_program();
        assert_eq!(selected.map(|name| &**name), Some("alpha"));
        harness.get_by_label("End process…");

        // In another list too.
        harness.key_press(Key::Escape);
        harness.run_steps(4);
        harness.get_by_label("Usage").click();
        harness.run_steps(4);
        harness.get_by_label("alpha").click();
        harness.run_steps(3);
        assert!(menu(&mut harness, Modifiers::SHIFT, Key::F10));
        harness.get_by_label("Show in Processes");
    }

    #[test]
    fn a_right_click_elsewhere_changes_the_look_and_leaves_rows_their_own_menu() {
        let rows = vec![process(1, "alpha", 5.0)];
        let mut harness = harness(vec![full(0.0, rows)]);
        harness.run_steps(3);
        let chart = harness.get_by_label("Chart").rect().center();
        right_click(&mut harness, chart);
        assert!(harness.query_by_label("Remove").is_none());
        choose(&mut harness, &["Theme", "Classic", "Midnight"]);
        assert_eq!(harness.state().store.settings.theme, Theme::Midnight);
        right_click(&mut harness, chart);
        choose(&mut harness, &["Position", "At the right"]);
        right_click(&mut harness, chart);
        choose(&mut harness, &["Position", "Beside the chart only"]);
        let only = harness.state().store.settings.gauges_beside_chart;
        assert_eq!(only, Some(true));
        right_click(&mut harness, chart);
        choose(&mut harness, &["Position", "At the bottom"]);
        let side = harness.state().store.settings.gauge_side;
        assert_eq!(side, GaugeSide::Bottom);
        right_click(&mut harness, chart);
        choose(&mut harness, &["Style", "Dials", "Needle"]);
        assert_eq!(harness.state().store.settings.gauges, Gauges::Needle);

        // From the pictures too, without Save.
        for (button, theme) in [
            ("Cancel", Theme::Midnight),
            ("Use this theme", Theme::Copper),
        ] {
            right_click(&mut harness, chart);
            choose(&mut harness, &["Theme", "Browse…"]);
            let card = harness.get_by_role_and_label(Role::RadioButton, "Copper");
            card.focus();
            harness.run_steps(3);
            harness.key_press(Key::Space);
            harness.run_steps(3);
            choose(&mut harness, &[button]);
            assert!(harness.query_by_label("Use this theme").is_none());
            assert_eq!(harness.state().store.settings.theme, theme, "{button}");
        }

        let row = harness.get_all_by_label_contains("alpha").next().unwrap();
        let row = row.rect().center();
        right_click(&mut harness, row);
        assert!(egui::Popup::is_any_open(&harness.ctx));
        assert!(harness.query_by_label("Position").is_none());
        // And the other way round, from one menu to the other.
        right_click(&mut harness, chart);
        choose(&mut harness, &["Arrange gauges"]);
        assert!(harness.state().arranging.is_some());
        // It would end what is being arranged.
        right_click(&mut harness, chart);
        assert!(!egui::Popup::is_any_open(&harness.ctx));
    }

    #[test]
    fn a_gauge_is_added_from_a_right_click_on_the_gauges() {
        for side in [GaugeSide::Top, GaugeSide::Bottom, GaugeSide::Right] {
            let mut harness = harness(vec![full(0.0, vec![])]);
            // Too narrow for all in one row, so the last row has room left. Beside the chart it is below them.
            let beside = side.is_beside();
            harness.set_size(if beside {
                vec2(1_400.0, 2_200.0)
            } else {
                vec2(900.0, 1_400.0)
            });
            let settings = &mut harness.state_mut().store.settings;
            settings.gauge_side = side;
            harness.run_steps(3);
            let first = harness.state().gauge_cells[0].center();
            right_click(&mut harness, first);
            choose(&mut harness, &["Add a gauge", "CPU temperature"]);
            let last = |harness: &Harness<'_, App>| drawn(harness).last().cloned();
            assert_eq!(drawn(&harness).len(), 6, "{side:?}");
            assert_eq!(last(&harness).as_deref(), Some("cpu_temperature_celsius"));
            assert!(!egui::Popup::is_any_open(&harness.ctx));

            right_click(&mut harness, first);
            choose(&mut harness, &["Add a gauge", "CPU fan"]);

            // In the free room there is only this.
            harness.run_steps(3);
            let cells = harness.state().gauge_cells.clone();
            let free = if side.is_beside() {
                cells[6].center_bottom() + vec2(0.0, 20.0)
            } else {
                egui::pos2(
                    harness.ctx.content_rect().right() - 20.0,
                    cells[6].center().y,
                )
            };
            assert!(cells.iter().all(|cell| !cell.contains(free)), "{side:?}");
            right_click(&mut harness, free);
            for other in ["Remove", "Theme", "Arrange gauges", "Full view"] {
                assert!(harness.query_by_label(other).is_none(), "{side:?}: {other}");
            }
            // One that is there is not offered again.
            choose(&mut harness, &["Add a gauge"]);
            let offered = |name| {
                let found = harness.query_by_role_and_label(Role::Button, name);
                found.is_some()
            };
            assert!(!offered("CPU temperature") && offered("Committed memory"));
            choose(&mut harness, &["Committed memory"]);
            assert_eq!(drawn(&harness).len(), 8, "{side:?}");
        }
    }

    #[test]
    fn the_menu_for_all_gauges_opens_only_on_the_chart_and_the_tabs() {
        // In the second one the tabs are beside the lists.
        for theme in [Theme::Dark, Theme::Lcars] {
            let rows = vec![process(1, "alpha", 5.0)];
            let mut harness = harness(vec![full(0.0, rows)]);
            let settings = &mut harness.state_mut().store.settings;
            settings.theme = theme;
            settings.gauge_side = GaugeSide::Top;
            let ctx = harness.ctx.clone();
            harness.state_mut().restyle(&ctx);
            harness.run_steps(3);
            let title = harness.get_by_label("Chart").rect().center();
            let tab = harness.get_by_label("Connections").rect().center();
            let row = harness.get_all_by_label_contains("alpha").next().unwrap();
            let below = row.rect().center() + vec2(0.0, 60.0);
            let gauges = &harness.state().gauge_cells;
            let menus = egui::pos2(harness.ctx.content_rect().center().x, 4.0);
            assert!(gauges.iter().all(|gauge| !gauge.contains(menus)));
            let plot = title + vec2(200.0, 80.0);
            for (at, opens) in [
                (title, true),
                (plot, true),
                (tab, true),
                (below, false),
                (menus, false),
            ] {
                right_click(&mut harness, at);
                let shown = harness.query_by_label("Arrange gauges").is_some();
                assert_eq!(shown, opens, "{theme:?}: {at}");
                for gone in ["Full view", "Compact view", "Keep on top", "Preferences…"] {
                    assert!(harness.query_by_label(gone).is_none(), "{gone}");
                }
                harness.key_press(Key::Escape);
                harness.run_steps(4);
                assert!(!egui::Popup::is_any_open(&harness.ctx));
            }
        }
    }

    #[test]
    fn a_button_in_the_title_lists_the_themes() {
        for compact in [false, true] {
            let mut harness = harness(vec![full(0.0, vec![])]);
            let settings = &mut harness.state_mut().store.settings;
            settings.theme = Theme::Dark;
            settings.compact = compact;
            harness.run_steps(5);
            choose(&mut harness, &["Theme: Dark", "Classic", "Midnight"]);
            assert_eq!(harness.state().store.settings.theme, Theme::Midnight);
            assert!(!egui::Popup::is_any_open(&harness.ctx));
            choose(&mut harness, &["Theme: Midnight", "Browse…"]);
            harness.get_by_label("Use this theme");
        }
        // The column has it in its one menu.
        let mut harness = harness(vec![full(0.0, vec![])]);
        let settings = &mut harness.state_mut().store.settings;
        settings.compact = true;
        settings.gauge_side = GaugeSide::Right;
        harness.set_size(vec2(crate::settings::COMPACT_COLUMN, 860.0));
        harness.run_steps(5);
        assert!(harness.query_by_label_contains("Theme: ").is_none());
        choose(&mut harness, &["Menu", "Theme", "Classic", "Midnight"]);
        assert_eq!(harness.state().store.settings.theme, Theme::Midnight);
    }

    #[test]
    fn a_right_click_on_the_title_opens_the_menu_for_all_gauges() {
        for compact in [false, true] {
            let mut harness = harness(vec![full(0.0, vec![])]);
            harness.state_mut().title = Title::drawn();
            harness.state_mut().store.settings.compact = compact;
            harness.run_steps(5);
            let name = harness.get_by_label("ResourceMon").rect().center();
            let theme = harness.get_by_label_contains("Theme: ").rect();
            let free = theme.left_center() - vec2(30.0, 0.0);
            for at in [name, free] {
                right_click(&mut harness, at);
                harness.get_by_label("Theme");
                let back = harness.query_by_label("Full view").is_some();
                assert_eq!(back, compact);
                harness.key_press(Key::Escape);
                harness.run_steps(4);
            }
            // The menus have nothing to do with it.
            let file = harness.get_by_label("File").rect().center();
            right_click(&mut harness, file);
            assert!(harness.query_by_label("Theme").is_none());
        }
    }

    #[test]
    fn the_menu_of_a_right_click_fits_in_the_compact_view() {
        for side in [GaugeSide::Bottom, GaugeSide::Right] {
            let mut harness = harness(vec![full(0.0, vec![])]);
            let settings = &mut harness.state_mut().store.settings;
            settings.compact = true;
            settings.gauge_side = side;
            let width = if side.is_beside() {
                crate::settings::COMPACT_COLUMN
            } else {
                1_000.0
            };
            harness.set_size(vec2(width, 860.0));
            harness.run_steps(5);
            let gauge = harness.state().gauge_cells[0].center();
            right_click(&mut harness, gauge);
            // The window is as high as the app asks for.
            let height = harness.state().compact_height.unwrap();
            harness.set_size(vec2(width, height));
            harness.run_steps(5);
            let window = harness.ctx.content_rect();
            for item in ["Style", "Details", "Remove", "Add a gauge", "Full view"] {
                let item = harness.get_by_label(item).rect();
                let item = item.expand(6.0);
                assert!(window.contains_rect(item), "{side:?}: {item} in {window}");
            }
            choose(&mut harness, &["Style"]);
            // Nor does a long list make it as high as the screen.
            assert!(harness.state().compact_height.unwrap() < 750.0, "{side:?}");
            choose(&mut harness, &["Dials", "Bowl"]);
            let app = harness.state();
            assert_eq!(app.store.settings.gauges(&app.devices)[0].1, Gauges::Bowl);
            assert!(app.store.settings.compact);
            // The whole view does not keep the size of this one.
            let gauge = app.gauge_cells[0].center();
            right_click(&mut harness, gauge);
            choose(&mut harness, &["Full view"]);
            assert!(!harness.state().store.settings.compact);
            assert_eq!(harness.state().compact_height, None, "{side:?}");
        }
    }

    #[test]
    fn gauges_are_dragged_to_another_place_and_escape_puts_them_back() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.set_size(Vec2::new(1_200.0, 1_400.0));
        harness
            .state_mut()
            .open_preferences()
            .go(Section::Appearance);
        harness.run();
        let list = harness.get_all_by_label("Gauges");
        list.last().unwrap().click();
        harness.run();
        // The buttons are on the right of the row that the pointer drags.
        let row = |harness: &Harness<'_, App>, name: &str| {
            let button = harness.get_by_label(&format!("Remove {name}")).rect();
            let names = harness.get_all_by_label(name).map(|label| label.rect());
            let mut names = names.filter(|label| label.y_range().contains(button.center().y));
            names.next().unwrap().center()
        };
        let order = |harness: &Harness<'_, App>| {
            let names = ["CPU", "Memory", "Disk (C:)", "Network"];
            let mut rows = names.map(|name| (row(harness, name).y, name));
            rows.sort_by(|one, other| one.0.total_cmp(&other.0));
            rows.map(|(_, name)| name)
        };
        assert_eq!(order(&harness), ["CPU", "Memory", "Disk (C:)", "Network"]);
        // Two rows in one go, and then back over one.
        let (from, to) = (row(&harness, "CPU"), row(&harness, "Disk (C:)"));
        let between = row(&harness, "Memory");
        harness.drag_at(from);
        harness.run();
        harness.hover_at(to);
        harness.run();
        assert_eq!(order(&harness), ["Memory", "Disk (C:)", "CPU", "Network"]);
        harness.hover_at(between);
        harness.run();
        assert_eq!(order(&harness), ["Memory", "CPU", "Disk (C:)", "Network"]);
        harness.drop_at(between);
        harness.run();
        // Escape ends only the drag, and gives back the order before it.
        harness.drag_at(row(&harness, "Network"));
        harness.run();
        harness.hover_at(from);
        harness.run();
        assert_eq!(order(&harness), ["Network", "Memory", "CPU", "Disk (C:)"]);
        harness.key_press(Key::Escape);
        harness.run();
        assert_eq!(order(&harness), ["Memory", "CPU", "Disk (C:)", "Network"]);
        harness.drop_at(from);
        harness.run();
        harness.get_by_label("Save").click();
        harness.run();
        let settings = &harness.state().store.settings;
        let shown = settings.shown_gauges.iter().map(|gauge| &*gauge.reading);
        // The gauge of the second disk, which is not here, kept its place.
        let expected = ["memory", "cpu", "disk", "second-disk", "network", "gpu"];
        assert_eq!(shown.collect::<Vec<_>>(), expected);
    }

    /// Drags with the mouse, and leaves the button down.
    fn drag(harness: &mut Harness<'_, App>, from: egui::Pos2, to: egui::Pos2) {
        harness.hover_at(from);
        harness.run_steps(2);
        harness.drag_at(from);
        harness.run_steps(2);
        harness.hover_at(to);
        harness.run_steps(2);
    }

    fn drawn(harness: &Harness<'_, App>) -> Vec<String> {
        let app = harness.state();
        let drawn = app.store.settings.drawn(&app.devices).into_iter();
        drawn.map(|(_, gauge)| gauge.reading).collect()
    }

    #[test]
    fn a_gauge_is_dragged_to_the_other_side_on_the_dashboard() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.set_size(Vec2::new(1_000.0, 860.0));
        harness.state_mut().store.settings.gauge_side = GaugeSide::Both;
        harness.run_steps(3);
        harness.get_by_label("View").click();
        harness.run_steps(3);
        harness.get_by_label("Arrange gauges").click();
        harness.run_steps(3);
        harness.get_by_label("Drag a gauge to move it, also to the other side.");
        let before = drawn(&harness);
        assert_eq!(before, ["cpu", "memory", "disk", "network", "gpu"]);
        let left = |harness: &Harness<'_, App>| {
            let app = harness.state();
            app.store.settings.at_left(&app.devices).unwrap()
        };
        let cell = |harness: &Harness<'_, App>, at: usize| harness.state().gauge_cells[at].center();

        // Within a side, half of them stay there.
        let (from, to) = (cell(&harness, 0), cell(&harness, 1) + vec2(0.0, 20.0));
        drag(&mut harness, from, to);
        harness.drop_at(to);
        harness.run_steps(3);
        assert_eq!(drawn(&harness), ["memory", "cpu", "disk", "network", "gpu"]);
        assert_eq!(harness.state().store.settings.gauges_left, None);

        // Below the others of the other side.
        let (from, to) = (cell(&harness, 1), cell(&harness, 4) + vec2(0.0, 200.0));
        drag(&mut harness, from, to);
        harness.drop_at(to);
        harness.run_steps(3);
        let moved = ["memory", "disk", "network", "gpu", "cpu"];
        assert_eq!(
            (drawn(&harness), left(&harness)),
            (moved.map(String::from).to_vec(), 2)
        );

        // Escape ends only the drag.
        let (from, to) = (cell(&harness, 0), cell(&harness, 3));
        drag(&mut harness, from, to);
        harness.key_press(Key::Escape);
        harness.run_steps(3);
        harness.drop_at(to);
        harness.run_steps(3);
        assert_eq!(
            (drawn(&harness), left(&harness)),
            (moved.map(String::from).to_vec(), 2)
        );
        assert!(harness.state().arranging.is_some());

        // A side can be emptied, and takes gauges again.
        for _ in 0..2 {
            let (from, to) = (cell(&harness, 0), cell(&harness, 4));
            drag(&mut harness, from, to);
            harness.drop_at(to);
            harness.run_steps(3);
        }
        assert_eq!(left(&harness), 0);
        let from = cell(&harness, 0);
        let to = egui::pos2(60.0, 300.0);
        drag(&mut harness, from, to);
        harness.drop_at(to);
        harness.run_steps(3);
        assert_eq!(left(&harness), 1);

        // The next Escape gives back what was there before all of this.
        harness.key_press(Key::Escape);
        harness.run_steps(3);
        assert!(harness.state().arranging.is_none());
        assert_eq!(drawn(&harness), before);
        assert_eq!(harness.state().store.settings.gauges_left, None);
    }

    #[test]
    fn full_width_gauges_can_be_reordered_above_side_columns() {
        for (side, readings, expected) in [
            (
                GaugeSide::Left,
                &["cpu", "memory", "disk", "network", "gpu"][..],
                ["memory", "disk", "network", "gpu", "cpu"],
            ),
            (
                GaugeSide::Both,
                &["cpu", "disk", "gpu"][..],
                ["disk", "memory", "gpu", "network", "cpu"],
            ),
        ] {
            let mut harness = harness(vec![full(0.0, vec![])]);
            harness.set_size(vec2(1_200.0, 1_200.0));
            let settings = &mut harness.state_mut().store.settings;
            settings.gauge_side = side;
            settings.gauges_left = Some(3);
            for gauge in &mut settings.shown_gauges {
                if readings.contains(&gauge.reading.as_str()) {
                    gauge.width = GaugeWidth::Row;
                }
            }
            harness.run_steps(3);
            choose(&mut harness, &["View", "Arrange gauges"]);
            let cells = &harness.state().gauge_cells;
            let from = cells[0].center();
            let to = cells[4].center() + vec2(0.0, 20.0);
            drag(&mut harness, from, to);
            harness.drop_at(to);
            harness.run_steps(3);

            assert_eq!(drawn(&harness), expected, "{side:?}");
            let settings = &harness.state().store.settings;
            assert_eq!(settings.gauges_left, Some(3));
            for gauge in &settings.shown_gauges {
                let full_width = readings.contains(&gauge.reading.as_str());
                assert_eq!(gauge.width == GaugeWidth::Row, full_width);
            }
        }
    }

    #[test]
    fn rows_and_widths_of_gauges_are_dragged_on_the_dashboard() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.set_size(Vec2::new(1_000.0, 860.0));
        harness.state_mut().store.settings.gauge_side = GaugeSide::Top;
        harness.run_steps(3);
        let ctx = harness.ctx.clone();
        harness.state_mut().start_arranging(&ctx);
        harness.run_steps(3);
        let cell = |harness: &Harness<'_, App>, at: usize| harness.state().gauge_cells[at];
        let from = cell(&harness, 4).center();
        let to = egui::pos2(500.0, cell(&harness, 0).bottom());
        drag(&mut harness, from, to);
        harness.drop_at(to);
        harness.run_steps(3);
        assert!(cell(&harness, 4).top() >= cell(&harness, 0).bottom());
        let row = cell(&harness, 4).width();
        assert_eq!(harness.state().gauge_cells.len(), 5);
        assert_eq!(cell(&harness, 0).width(), row / 4.0);

        // The first of four gets two of five parts.
        let edge = cell(&harness, 0).right_center();
        drag(&mut harness, edge, edge + vec2(130.0, 0.0));
        assert_eq!(cell(&harness, 0).width(), row * 0.4);
        // The way back is open as long as the button is down.
        harness.hover_at(edge);
        harness.run_steps(2);
        assert_eq!(cell(&harness, 0).width(), row / 4.0);
        harness.hover_at(edge + vec2(130.0, 0.0));
        harness.run_steps(2);
        harness.drop_at(edge + vec2(130.0, 0.0));
        harness.run_steps(3);
        harness.get_by_label("Keep changes").click();
        harness.run_steps(3);
        let app = harness.state();
        assert!(app.arranging.is_none());
        let gauges = &app.store.settings.shown_gauges;
        assert_eq!(gauges[0].width, crate::settings::GaugeWidth::Double);
        assert!(gauges.iter().any(|one| one.reading == "gpu" && one.new_row));
        // Preferences follows if it is open, so that saving there does not bring back what was before.
        let app = harness.state_mut();
        app.open_preferences();
        let other = crate::arranging::Layout::of(&Settings::default());
        app.put_layout(&other);
        assert!(app.preferences.as_ref().unwrap().has_layout(&other));
    }

    #[test]
    fn ask_ai_is_off_until_it_is_set_up_and_then_sits_beside_the_dashboard() {
        let mut harness = harness(vec![full(1.0, vec![process(1, "alpha", 5.0)])]);
        harness.run_steps(3);
        assert!(harness.query_by_label("New chat").is_none());
        harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::A);
        harness.run_steps(3);
        assert!(harness.state().preferences.is_some());
        let state = harness.state_mut();
        state.preferences = None;
        state.store.settings.ask.on = true;
        state.process_page.asked = Some("What is alpha?".into());
        for (size, beside) in [([1_100.0, 900.0], true), ([700.0, 600.0], false)] {
            harness.set_size(size.into());
            harness.run_steps(4);
            harness.get_by_label("New chat");
            assert_eq!(harness.query_all_by_label("Processes").count() > 0, beside);
        }
        // A rule that the user turned on is watched, and stays the only one for its metric.
        let rule = resourcemon_core::Rule::new(resourcemon_core::Metric::Cpu, 75.0, 20);
        let monitoring = &mut harness.state_mut().store.settings.monitoring;
        monitoring.add_rule(&rule);
        let cpu = monitoring
            .rules
            .iter()
            .filter(|other| other.metric == rule.metric);
        let cpu: Vec<_> = cpu.collect();
        assert!(monitoring.capture && cpu.len() == 1);
        assert!(cpu[0].on && cpu[0].limit == 75.0);
    }

    #[test]
    fn what_ask_ai_offers_is_shown_in_the_window() {
        let alpha = process(1, "alpha", 5.0);
        let mut harness = harness(vec![full(1.0, vec![alpha.clone()])]);
        harness.run_steps(3);
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.store.settings.activity = Tab::Connections;
        assert!(app.desktop()["selection"].is_null());

        // Without room beside it, the panel gives way to the list.
        app.ask.open = true;
        app.search = "other".into();
        app.follow_ask(&ctx, Asked::Processes("alpha".into()), false);
        assert!(!app.ask.open && app.search.is_empty());
        assert_eq!(app.store.settings.activity, Tab::Processes);
        let group = serde_json::json!({ "kind": "program_group", "name": "alpha" });
        assert_eq!(app.desktop()["selection"], group);

        app.ask.open = true;
        for (search, kept) in [("alp", "alp"), ("other", "")] {
            app.search = search.into();
            app.follow_ask(&ctx, Asked::Process(alpha.key), true);
            assert_eq!((app.ask.open, &*app.search), (true, kept));
        }
        let selection = &app.desktop()["selection"];
        assert_eq!(selection["kind"], "process");
        assert_eq!(selection["pid"], 1);
        assert_eq!(selection["running"], true);
        // Another process has its number now.
        let other = ProcessKey {
            started: 2,
            ..alpha.key
        };
        app.follow_ask(&ctx, Asked::Process(other), true);
        assert_eq!(app.process_page.selected_key(), Some(alpha.key));

        app.follow_ask(&ctx, Asked::Preferences, true);
        let rule = resourcemon_core::Rule::new(resourcemon_core::Metric::Cpu, 73.0, 20);
        app.follow_ask(&ctx, Asked::Rule(rule), true);
        let monitoring = &app.store.settings.monitoring;
        let on = |rule: &resourcemon_core::Rule| rule.on && rule.limit == 73.0;
        assert!(monitoring.capture && monitoring.rules.iter().any(on));
        assert!(app.preferences.is_some());

        app.captures.folder = None;
        app.follow_ask(&ctx, Asked::Incident("a.json".into()), true);
        assert!(app.history.is_none(), "there is no folder to look in");
        let folder = tempfile::tempdir().unwrap();
        app.captures.folder = Some(folder.path().to_owned());
        app.follow_ask(&ctx, Asked::Incident("a.json".into()), true);
        assert!(app.history.take().is_some());
        app.follow_ask(&ctx, Asked::History(0, 0), true);
        assert!(app.history.is_some());
    }

    #[test]
    fn temperatures_follow_the_chosen_unit() {
        let snapshots = (0..5).map(|at| full(at.into(), Vec::new())).collect();
        let mut harness = harness(snapshots);
        let settings = &mut harness.state_mut().store.settings;
        settings.chart = ChartKind::Temperature;
        settings.speak();
        harness.run();
        harness.get_by_label_contains("CPU 64 °C");
        let settings = &mut harness.state_mut().store.settings;
        settings.fahrenheit = true;
        settings.speak();
        harness.run();
        harness.get_by_label_contains("CPU 148 °F");
        resourcemon_monitor::format::use_fahrenheit(false);
    }

    #[test]
    fn every_chart_works_at_every_size() {
        let busy = |at: u32| {
            let processes = vec![process(1, "alpha", 5.0), process(2, "b", 1.0)];
            full(at.into(), processes)
        };
        let cases = ChartKind::ALL
            .into_iter()
            .flat_map(|chart| [(chart, 0), (chart, 5)]);
        side_by_side(cases, |((kind, name, _), readings)| {
            let snapshots = match readings {
                0 => vec![empty()],
                _ => (0..readings).map(busy).collect(),
            };
            let mut harness = harness(snapshots);
            for focus in [
                Resource::Cpu,
                Resource::Memory,
                Resource::Disk(0),
                Resource::Network,
                Resource::Gpu,
            ] {
                let settings = &mut harness.state_mut().store.settings;
                settings.chart = kind;
                settings.chart_focus = focus;
                for size in [[600.0, 480.0], [1_000.0, 860.0], [2_000.0, 300.0]] {
                    // A low window has no room for the lists too.
                    harness.state_mut().store.settings.activity_collapsed = size[1] < 860.0;
                    harness.set_size(size.into());
                    harness.run();
                    // An instrument needs some height.
                    let low = crate::instruments::View::of(kind).is_some() && size[1] < 480.0;
                    let name = if low { "Overlay" } else { name };
                    harness.get_by_label_contains(&format!("Chart of the last 2 min: {name}"));
                }
            }
        });
    }

    #[test]
    fn the_smallest_window_opens_the_chart_or_the_lists() {
        let mut harness = harness(vec![full(0.0, vec![process(1, "alpha", 5.0)])]);
        let shown = |harness: &Harness<'_, App>| {
            let chart = harness.query_by_label_contains("Chart of the last");
            let list = harness.query_by_role_and_label(Role::ListItem, "alpha · PID 1");
            [chart.is_some(), list.is_some()]
        };
        let size = |harness: &mut Harness<'_, App>, size: [f32; 2]| {
            harness.set_size(size.into());
            harness.run();
        };
        size(&mut harness, settings::MIN_WINDOW);
        assert_eq!(shown(&harness), [false, true]);
        assert!(!harness.state().store.settings.chart_collapsed);
        size(&mut harness, [1_000.0, 860.0]);
        assert_eq!(shown(&harness), [true, true]);
        size(&mut harness, settings::MIN_WINDOW);
        for (button, expected) in [
            ("Show chart", [true, false]),
            ("Show activity", [false, true]),
        ] {
            harness.get_by_label(button).click();
            harness.run();
            assert_eq!(shown(&harness), expected, "{button}");
        }
        // Whichever is open, both return in a higher window.
        harness.get_by_label("Show chart").click();
        harness.run();
        size(&mut harness, [1_000.0, 860.0]);
        assert_eq!(shown(&harness), [true, true]);
        size(&mut harness, settings::MIN_WINDOW);
        assert_eq!(shown(&harness), [true, false]);
        harness.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Tab);
        harness.run();
        let hidden = |harness: &Harness<'_, App>| {
            let settings = &harness.state().store.settings;
            [settings.chart_collapsed, settings.activity_collapsed]
        };
        assert!(
            harness
                .query_by_label_contains("Chart of the last")
                .is_none()
        );
        assert_eq!(hidden(&harness), [false, false], "nothing of it is saved");

        // The keys of the chart work while there is no room for it.
        for key in [egui::Key::Escape, egui::Key::End, egui::Key::F8] {
            harness.key_press(egui::Key::F8);
            harness.run();
            assert!(harness.state().review.paused());
            harness.key_press(key);
            harness.run();
            assert!(!harness.state().review.paused(), "{key:?}");
        }
    }

    #[test]
    fn the_keyboard_focus_is_drawn_on_choices_and_rows() {
        let mut harness = harness(vec![full(0.0, vec![process(1, "alpha", 5.0)])]);
        let settings = settings::Settings {
            theme: Theme::Light,
            ..Default::default()
        };
        harness.state_mut().store.settings.theme = settings.theme;
        theme::select(&harness.ctx, &settings, &Surroundings::default());
        harness.run();
        let outlines = |harness: &Harness<'_, App>, around: egui::Rect| {
            let shapes = harness.output().shapes.iter();
            let rects = shapes.filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) if rect.stroke.width >= 1.5 => Some(rect.rect),
                _ => None,
            });
            rects
                .filter(|rect| around.expand(3.0).contains_rect(*rect))
                .count()
        };
        for (role, name) in [
            (Role::RadioButton, "Grouped"),
            (Role::ListItem, "alpha · PID 1"),
        ] {
            let area = harness.get_by_role_and_label(role, name).rect();
            assert_eq!(outlines(&harness, area), 0, "{name}");
            harness.get_by_role_and_label(role, name).focus();
            harness.run();
            assert_eq!(outlines(&harness, area), 1, "{name}");
        }
    }

    #[test]
    fn a_moment_can_be_chosen_and_left() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run();
        for at in 1..120 {
            let sample = full(at.into(), vec![]).system;
            let history = &mut harness.state_mut().readings.history;
            history.push(sample, Duration::from_secs(1));
        }
        harness.run();
        let chart = harness.get_by_label_contains("Chart of the last");
        chart.click();
        harness.run();
        harness.get_by_label_contains("Reviewing · ");
        let chosen = harness.state().review.selected().unwrap();

        // A finger leaves no pointer behind when it is lifted.
        let chart = harness.get_by_label_contains("Chart of the last");
        let at = chart.rect().center() - vec2(100.0, 0.0);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let touch = [Event::PointerMoved(at), button(true)];
        harness.input_mut().events.extend(touch);
        harness.step();
        let lift = [button(false), Event::PointerGone];
        harness.input_mut().events.extend(lift);
        harness.run();
        assert!(harness.state().review.selected().unwrap() < chosen);
        let chosen = harness.state().review.selected().unwrap();

        harness.key_press(Key::ArrowLeft);
        harness.run();
        assert_eq!(harness.state().review.selected(), Some(chosen - 1.0));

        // The chosen moment stays although newer readings arrive.
        let history = &mut harness.state_mut().readings.history;
        for at in 120..4_000 {
            let sample = full(at.into(), vec![]).system;
            history.push(sample, Duration::from_secs(1));
        }
        assert_eq!(history.nearest(chosen).unwrap().elapsed, chosen);
        harness.run();
        let mut buttons = harness.query_all_by_label("Resume live");
        buttons.next().unwrap().click();
        drop(buttons);
        harness.run();
        assert!(!harness.state().review.paused());
        assert!(
            harness
                .state()
                .readings
                .history
                .nearest(chosen)
                .unwrap()
                .elapsed
                > chosen
        );

        harness.key_press(Key::F8);
        harness.run();
        harness.get_by_label_contains("Paused at");
        harness.key_press(Key::Escape);
        harness.run();
        assert!(harness.query_by_label_contains("Paused at").is_none());
    }

    #[test]
    fn a_resource_can_be_left_out_of_the_chart() {
        side_by_side([Theme::System, Theme::Orbital, Theme::Helix], |theme| {
            let mut harness = harness(vec![full(0.0, vec![])]);
            harness.state_mut().store.settings.theme = theme;
            let settings = harness.state().store.settings.clone();
            theme::select(&harness.ctx, &settings, &Surroundings::default());
            harness.run();
            harness
                .get_by_role_and_label(Role::Button, "Chart options")
                .focus();
            harness.run();
            harness.key_press(Key::Space);
            harness.run();
            harness
                .get_by_role_and_label(Role::CheckBox, "Memory")
                .click();
            harness.run();
            let hidden = &harness.state().store.settings.chart_hidden;
            assert_eq!(*hidden, [Resource::Memory]);
            let chart = harness.get_by_label_contains("Chart of the last");
            let label = chart.accesskit_node().label().unwrap_or_default();
            assert!(
                !label.contains("Memory") && label.contains("CPU"),
                "{label}"
            );
        });
    }

    #[test]
    fn the_compact_view_shows_only_the_gauges() {
        let mut harness = harness(vec![full(0.0, vec![process(1, "alpha", 1.0)])]);
        harness.run_steps(2);
        // Everything about the window is in one menu, with the same menus in both views.
        let view = |harness: &mut Harness<'_, App>, choice: &str| {
            harness.get_by_label("View").click();
            harness.run();
            let menu = harness.state().compact_height;
            harness.get_by_label(choice).click();
            harness.run();
            menu
        };
        view(&mut harness, "Compact view");
        assert!(harness.query_by_label("alpha").is_none());
        assert!(harness.query_by_label("File").is_some());
        assert!(harness.query_by_label("Menu of CPU").is_some());
        let height = harness.state().compact_height.unwrap();
        assert!((100.0..220.0).contains(&height), "{height}");
        assert!(harness.state().store.settings.compact);
        // The window makes room for the menu, and gives it back.
        let with_menu = view(&mut harness, "Keep on top").unwrap();
        assert!(with_menu >= height + MENU_ROOM, "{with_menu}");
        assert!(harness.state().store.settings.on_top);
        harness.key_press(Key::Escape);
        harness.run();
        assert_eq!(harness.state().compact_height, Some(height));
        view(&mut harness, "Full view");
        assert!(harness.query_by_label("alpha").is_some());
    }

    #[test]
    fn the_compact_view_can_be_a_column_with_all_menus_behind_one_button() {
        let mut harness = harness(vec![full(0.0, vec![process(1, "alpha", 1.0)])]);
        let settings = &mut harness.state_mut().store.settings;
        settings.compact = true;
        settings.gauge_side = GaugeSide::Left;
        // Two gauges, so that the menu is higher than they are.
        settings.shown_gauges.truncate(2);
        harness.set_size(vec2(200.0, 250.0));
        harness.run();
        let [cpu, memory] = ["CPU", "Memory"].map(|name| harness.get_by_label(name).rect());
        assert_eq!(cpu.left(), memory.left());
        assert_eq!(memory.top() - cpu.top(), 106.0);
        assert!(harness.query_by_label("File").is_none());
        assert!(
            harness
                .query_by_label_contains("details of the gauges")
                .is_none()
        );
        // The window moves with a gauge, also by the text on it.
        let from = cpu.left_bottom() + vec2(80.0, 40.0);
        harness.hover_at(from);
        harness.run();
        harness.drag_at(from);
        harness.step();
        let output = &harness.output().viewport_output[&egui::ViewportId::ROOT];
        let moves = output.commands.contains(&ViewportCommand::StartDrag);
        assert!(moves, "{:?}", output.commands);
        harness.drop_at(from);
        harness.run();
        let height = harness.state().compact_height.unwrap();
        assert!((212.0..260.0).contains(&height), "{height}");
        harness.get_by_label("Menu").click();
        harness.run();
        let with_menu = harness.state().compact_height.unwrap();
        assert!(with_menu > 300.0, "{with_menu}");
        harness.set_size(vec2(200.0, with_menu));
        harness.run();
        let window = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(200.0, with_menu));
        for item in ["Compact view", "Hardware Info", "About ResourceMon", "Exit"] {
            let place = harness.get_by_label(item).rect();
            assert!(window.contains_rect(place), "{item}: {place}");
        }
        // Its topics are below it instead of beside it, and the window grows with them.
        assert!(harness.query_by_label("Start with the basics").is_none());
        harness.get_by_label("Guided tour").click();
        harness.run();
        harness.get_by_label("Start with the basics");
        let with_tour = harness.state().compact_height.unwrap();
        assert!(with_tour > with_menu + 100.0, "{with_tour}");
        harness.set_size(vec2(200.0, with_tour));
        harness.run();
        let exit = harness.get_by_label("Exit").rect();
        assert!(exit.bottom() < with_tour, "{exit}");
        harness.get_by_label("Full view").click();
        harness.run();
        assert!(!harness.state().store.settings.compact);
    }

    #[test]
    fn the_position_of_the_gauges_changes_the_shape_of_the_compact_view() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        let settings = &mut harness.state_mut().store.settings;
        settings.compact = true;
        settings.compact_width = 800.0;
        harness.set_size(vec2(1_000.0, 860.0));
        harness.run_steps(5);
        assert!(!harness.state().compact_column);
        // A theme does the same for those who chose no position.
        for (gauge_side, theme, column) in [
            (GaugeSide::Right, Theme::System, true),
            (GaugeSide::Theme, Theme::Dark, false),
            (GaugeSide::Theme, Theme::Helix, true),
        ] {
            let ctx = harness.ctx.clone();
            let app = harness.state_mut();
            let after = Settings {
                gauge_side,
                theme,
                ..app.store.settings.clone()
            };
            app.apply(&ctx, after);
            harness.run_steps(5);
            assert_eq!(harness.state().compact_column, column, "{theme:?}");
        }
        // The strip gets its width back later.
        assert_eq!(harness.state().store.settings.compact_width, 800.0);
    }

    #[test]
    fn both_panels_collapse_and_return() {
        let mut harness = harness(vec![full(0.0, vec![process(1, "alpha", 1.0)])]);
        harness.run_steps(2);
        for (name, contents) in [
            ("chart", "Chart of the last 2 min"),
            ("activity", "Processes 1"),
        ] {
            assert!(harness.query_by_label_contains(contents).is_some());
            harness.get_by_label(&format!("Hide {name}")).click();
            harness.run();
            assert!(harness.query_by_label_contains(contents).is_none());
            harness.get_by_label(&format!("Show {name}")).click();
            harness.run();
            assert!(harness.query_by_label_contains(contents).is_some());
        }
    }

    #[test]
    fn a_gap_parts_the_chart_from_the_gauges_beside_it_in_every_theme() {
        side_by_side(Theme::ALL, |theme| {
            let mut harness = harness(vec![full(0.0, vec![])]);
            harness.set_size(vec2(1_200.0, 900.0));
            let settings = &mut harness.state_mut().store.settings;
            settings.theme = theme;
            settings.gauge_side = GaugeSide::Both;
            let settings = settings.clone();
            theme::select(&harness.ctx, &settings, &Surroundings::default());
            harness.run_steps(3);
            let cells = &harness.state().gauge_cells;
            let middle = harness.ctx.content_rect().center().x;
            let (left, right): (Vec<egui::Rect>, Vec<egui::Rect>) =
                cells.iter().partition(|cell| cell.right() < middle);
            let left = left.iter().map(|cell| cell.right()).fold(0.0, f32::max);
            let right = right
                .iter()
                .map(|cell| cell.left())
                .fold(f32::INFINITY, f32::min);
            // The bar above the chart keeps 8 points free inside it.
            let title = harness.get_by_label("Chart").rect();
            let last = harness.get_by_label("Hide chart").rect();
            assert!(
                title.left() - left >= 16.0,
                "{theme:?}: {title} after {left}"
            );
            assert!(
                right - last.right() >= 16.0,
                "{theme:?}: {last} before {right}"
            );
        });
    }

    #[test]
    fn themes_with_a_design_of_their_own_keep_every_choice() {
        side_by_side(Theme::ALL, |theme| {
            let mut harness = harness(vec![full(0.0, vec![process(1, "one", 1.0)])]);
            harness.state_mut().store.settings.theme = theme;
            harness
                .state_mut()
                .store
                .settings
                .monitoring
                .history_minutes = 60;
            let settings = harness.state().store.settings.clone();
            theme::select(&harness.ctx, &settings, &Surroundings::default());
            // LCARS has its blocks only at the first width.
            for width in [1_100.0, 600.0] {
                harness.set_size(Vec2::new(width, 900.0));
                harness.run();
                for (kind, _, _) in ChartKind::ALL {
                    harness.state_mut().store.settings.chart = kind;
                    harness.run();
                }
                for (name, minutes) in [("Last 60 minutes", 60), ("Last 2 minutes", 2)] {
                    let button = harness.get_by_role_and_label(Role::RadioButton, name);
                    if minutes == 2 {
                        button.focus();
                        harness.run();
                        harness.key_press(Key::Space);
                    } else {
                        button.click();
                    }
                    harness.run();
                    assert_eq!(harness.state().store.settings.chart_minutes, minutes);
                }
                for (name, list) in [(SERVICES, Tab::Services), ("Processes", Tab::Processes)] {
                    let tab = harness.get_by_role_and_label(Role::RadioButton, name);
                    if list == Tab::Processes {
                        tab.focus();
                        harness.run();
                        harness.key_press(Key::Space);
                    } else {
                        tab.click();
                    }
                    harness.run();
                    assert_eq!(harness.state().store.settings.activity, list);
                }
                for (name, paused) in [("Pause view", true), ("Resume live", false)] {
                    harness.get_by_label(name).click();
                    harness.run();
                    assert_eq!(harness.state().review.paused(), paused);
                }
            }
        });
    }

    #[test]
    fn the_frames_of_some_themes_have_the_color_of_an_alert_while_a_gauge_is_full() {
        for theme in [Theme::Lcars, Theme::Photon, Theme::Helix] {
            for (cpu, full_up) in [(42.0, false), (99.0, true)] {
                let mut snapshot = full(0.0, vec![]);
                snapshot.system.cpu.total = Some(cpu);
                let mut harness = harness(vec![snapshot]);
                harness.state_mut().store.settings.theme = theme;
                let settings = harness.state().store.settings.clone();
                theme::select(&harness.ctx, &settings, &Surroundings::default());
                harness.run();
                let look = theme::palette_of(&harness.ctx, true);
                let area = harness.ctx.content_rect();
                // The bands of LCARS and the lines of Photon are wider than any gauge.
                let wide = harness
                    .output()
                    .shapes
                    .iter()
                    .any(|shape| match &shape.shape {
                        egui::Shape::Rect(rect) => {
                            rect.fill == look.critical && rect.rect.width() > area.width() / 3.0
                        }
                        egui::Shape::LineSegment { points, stroke } => {
                            let width = (points[1].x - points[0].x).abs();
                            stroke.color == look.critical && width > area.width() / 3.0
                        }
                        _ => false,
                    });
                let expected = full_up && theme != Theme::Helix;
                assert_eq!(wide, expected, "{theme:?} at {cpu}");
            }
        }
    }

    #[test]
    fn a_button_in_the_title_changes_all_gauges() {
        for compact in [false, true] {
            let mut harness = harness(vec![full(0.0, vec![])]);
            harness.state_mut().store.settings.compact = compact;
            harness.run_steps(5);
            assert!(harness.query_by_label("Preferences").is_none());
            choose(&mut harness, &["All gauges", "Style", "Dials", "Bowl"]);
            assert_eq!(harness.state().store.settings.gauges, Gauges::Bowl);
            assert!(!egui::Popup::is_any_open(&harness.ctx));
            choose(&mut harness, &["All gauges", "Position", "At the bottom"]);
            let side = harness.state().store.settings.gauge_side;
            assert_eq!(side, GaugeSide::Bottom);
            choose(&mut harness, &["All gauges", "Arrange gauges"]);
            assert!(harness.state().arranging.is_some());
            assert!(!harness.state().store.settings.compact);
        }
        // The column has no room for it.
        let mut harness = harness(vec![full(0.0, vec![])]);
        let settings = &mut harness.state_mut().store.settings;
        settings.compact = true;
        settings.gauge_side = GaugeSide::Left;
        harness.run();
        assert!(harness.query_by_label("All gauges").is_none());
        harness.get_by_label("Menu");
    }

    #[test]
    fn preferences_apply_when_saved_and_not_when_cancelled() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        for (button, theme) in [("Cancel", Theme::System), ("Save", Theme::Crystal)] {
            harness.get_by_label("File").click();
            harness.run();
            harness.get_by_label_contains("Preferences…").click();
            harness.run();
            harness
                .get_by_role_and_label(Role::Button, "Appearance")
                .click();
            harness.run();
            for (list, choices) in [
                ("Theme", &["Classic", "Crystal"][..]),
                ("Chart palette", &["High contrast"]),
            ] {
                harness.get_by_role_and_label(Role::ComboBox, list).click();
                harness.run();
                choose(&mut harness, choices);
                assert!(!egui::Popup::is_any_open(&harness.ctx), "{list}");
            }
            harness.get_by_label(button).click();
            harness.run();
            assert!(harness.query_by_label("Appearance").is_none(), "{button}");
            assert_eq!(harness.state().store.settings.theme, theme, "{button}");
        }
        let palette = harness.state().store.settings.palette;
        assert_eq!(palette, ChartPalette::HighContrast);
    }

    #[test]
    fn a_click_on_the_colors_of_a_chart_palette_chooses_it() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.set_size(Vec2::new(1_200.0, 1_000.0));
        harness
            .state_mut()
            .open_preferences()
            .go(Section::Appearance);
        harness.run();
        harness
            .get_by_role_and_label(Role::ComboBox, "Chart palette")
            .click();
        harness.run();
        let row = harness.get_by_label("High contrast").rect();
        // Wide enough for the name and the colors at its right.
        assert!(row.width() >= 300.0, "{row}");
        let at = egui::pos2(row.right() - 20.0, row.center().y);
        harness.hover_at(at);
        harness.run_steps(2);
        for pressed in [true, false] {
            harness.input_mut().events.push(Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        harness.run_steps(4);
        assert!(!egui::Popup::is_any_open(&harness.ctx));
        harness.get_by_label("Save").click();
        harness.run();
        let palette = harness.state().store.settings.palette;
        assert_eq!(palette, ChartPalette::HighContrast);
    }

    #[test]
    fn a_theme_can_be_chosen_from_pictures() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.set_size(Vec2::new(1_200.0, 1_000.0));
        harness
            .state_mut()
            .open_preferences()
            .go(Section::Appearance);
        harness.run();
        let look = |harness: &Harness<'_, App>| {
            let dark = harness.ctx.global_style().visuals.dark_mode;
            theme::palette_of(&harness.ctx, dark).background
        };
        let before = look(&harness);
        let theme = |harness: &Harness<'_, App>| {
            let list = harness.get_by_role_and_label(Role::ComboBox, "Theme");
            list.accesskit_node().value()
        };
        for (button, shown) in [("Cancel", "System"), ("Choose", "Midnight")] {
            harness.get_by_label("Browse…").click();
            harness.run();
            assert!(harness.query_by_label("System, In use").is_some());
            harness
                .get_by_role_and_label(Role::RadioButton, "Retro")
                .click();
            harness.run();
            assert!(harness.query_by_label("Midnight").is_none());
            harness
                .get_by_role_and_label(Role::RadioButton, "All")
                .click();
            harness.run();
            // With the keyboard.
            harness
                .get_by_role_and_label(Role::RadioButton, "Midnight")
                .focus();
            harness.run();
            harness.key_press(Key::Space);
            harness.run();
            let about = "Dark · Gauges: Cockpit · Chart palette: ";
            assert!(harness.query_by_label_contains(about).is_some());
            // Only the window with the pictures has its colors.
            assert_eq!(look(&harness), before);
            harness.get_all_by_label(button).last().unwrap().click();
            harness.run();
            assert!(harness.query_by_label("Choose a theme").is_none());
            assert_eq!(theme(&harness).as_deref(), Some(shown), "{button}");
        }
        harness.get_by_label("Save").click();
        harness.run();
        assert_eq!(harness.state().store.settings.theme, Theme::Midnight);
    }

    /// Asks only this computer.
    #[test]
    #[cfg(windows)]
    fn addresses_are_asked_once_the_user_chose_them() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(Some(folder.path().join("settings.toml")));
        let mut harness = harness_in(store, vec![full(0.0, vec![])]);
        harness.get_by_label("File").click();
        harness.run();
        harness.get_by_label_contains("Preferences…").click();
        harness.run();
        harness.get_by_label("Monitored devices").click();
        harness.run();
        assert!(harness.query_by_label("Address 1").is_none());
        harness
            .get_by_role_and_label(Role::CheckBox, "Record network latency")
            .click();
        harness.run();
        let field = harness.get_by_role_and_label(Role::TextInput, "Address 1");
        assert_eq!(field.accesskit_node().value().as_deref(), Some("8.8.8.8"));
        assert!(!harness.state().keeper.asks(), "nothing before Save");
        field.focus();
        harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
        harness.key_press(Key::Delete);
        harness.run();
        for (field, text) in [("Address 1", "127.0.0.1"), ("Address 3", "no address")] {
            let field = harness.get_by_role_and_label(Role::TextInput, field);
            field.focus();
            field.type_text(text);
            harness.run();
        }
        harness.get_by_label_contains("Not a host name");
        harness.get_by_label("Save").click();
        harness.run();
        assert!(
            harness.state().preferences.is_some(),
            "it is not dropped silently"
        );
        harness
            .get_by_role_and_label(Role::TextInput, "Address 3")
            .focus();
        harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
        harness.key_press(Key::Delete);
        harness.run();
        harness.get_by_label("Save").click();
        harness.run();
        let monitoring = &harness.state().store.settings.monitoring;
        assert_eq!(monitoring.probed(), ["127.0.0.1"]);
        assert!(harness.state().keeper.asks());
    }

    #[test]
    fn a_third_disk_chosen_in_preferences_gets_a_gauge() {
        let mut snapshot = full(0.0, vec![]);
        for id in ["Y:\\", "Z:\\"] {
            let name = format!("Volume {id}");
            snapshot.system.disks.push(DiskSample {
                id: id.into(),
                name: name.into(),
                ..snapshot.system.disks[0].clone()
            });
        }
        let mut harness = harness(vec![snapshot]);
        let shown = |harness: &Harness<App>| {
            let gauges = harness.state().store.settings.shown_gauges.iter();
            gauges.filter(|one| one.reading == "third-disk").count()
        };
        assert!(harness.query_by_label("Disk (Z:)").is_none());
        let mut choose = |disk: &str, name: &str| {
            if harness.state().preferences.is_none() {
                harness.key_press_modifiers(Modifiers::COMMAND, Key::P);
                harness.run();
                let app = harness.state_mut();
                app.preferences.as_mut().unwrap().go(Section::Devices);
                harness.run();
            }
            let list = harness.get_by_role_and_label(Role::ComboBox, disk);
            list.click();
            harness.run();
            harness.get_by_label(name).click();
            harness.run();
            harness.get_by_label("Save").click();
            harness.run();
            (harness.state().preferences.is_none(), shown(&harness))
        };
        assert_eq!(choose("Third disk", "Volume Z:\\"), (true, 1));
        // One volume cannot be two disks.
        assert_eq!(choose("Fourth disk", "Volume Z:\\"), (false, 1));
        assert_eq!(choose("Fourth disk", "Volume Y:\\"), (true, 1));
        assert_eq!(harness.state().store.settings.shown_gauges.len(), 8);
        assert!(harness.query_all_by_label("Disk (Z:)").next().is_some());
    }

    #[test]
    fn preferences_clear_and_reset_with_buttons() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        let settings = &mut harness.state_mut().store.settings;
        settings.show_chart(ChartKind::Heatmap, Resource::Cpu);
        settings.chart_minutes = 10;
        settings.show_chart(ChartKind::Overlay, Resource::Cpu);
        let heatmap = |harness: &Harness<App>| {
            let mut views = harness.state().store.settings.chart_views.iter();
            let view = views.find(|view| view.kind == ChartKind::Heatmap);
            view.unwrap().minutes
        };
        harness.key_press_modifiers(Modifiers::COMMAND, Key::P);
        harness.run();
        let app = harness.state_mut();
        app.preferences.as_mut().unwrap().go(Section::History);
        harness.run();
        let names = ["saved history", "resource trends", "usage by program"];
        let kept = [
            "Keep history across restarts",
            "Keep resource trends",
            "Keep usage by program",
        ];
        for (name, kept) in names.into_iter().zip(kept) {
            let clear = format!("Clear {name}…");
            let button = harness.get_by_label(&clear);
            let kept = harness.get_by_role_and_label(Role::CheckBox, kept);
            assert!(button.rect().y_range().contains(kept.rect().center().y));
            button.click();
            harness.run();
            harness.get_by_label_contains(&format!("Delete all {name}"));
            harness.get_by_label("Keep").click();
            harness.run();
            assert!(harness.query_by_label("Keep").is_none());
        }
        harness.get_by_label("Updates").click();
        harness.run();
        harness.get_by_label("Not checked since ResourceMon started");
        harness.get_by_label("Appearance").click();
        harness.run();
        let reset = "Reset chart view settings";
        harness.get_by_label(reset).click_accesskit();
        harness.run();
        assert!(harness.get_by_label(reset).accesskit_node().is_disabled());
        harness.get_by_label_contains("Reset takes effect when you save");
        assert_eq!(heatmap(&harness), 10);
        harness.get_by_label("Save").click();
        harness.run();
        assert!(harness.state().preferences.is_none());
        assert_eq!(heatmap(&harness), 2);
    }

    #[test]
    fn a_shortcut_can_be_recorded() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.get_by_label("File").click();
        harness.run();
        harness.get_by_label_contains("Preferences…").click();
        harness.run();
        harness.get_by_label("Shortcut").click();
        harness.run();
        // One modifier is not enough, so the recording goes on.
        harness.key_press_modifiers(Modifiers::CTRL, Key::K);
        harness.run();
        harness.get_by_label_contains("at least two");
        harness.key_press_modifiers(Modifiers::CTRL | Modifiers::ALT, Key::K);
        harness.run();
        harness.get_by_label("Save").click();
        harness.run();
        assert_eq!(harness.state().store.settings.shortcut, "Ctrl+Alt+K");

        // One that another program has does not end the recording.
        harness.get_by_label("File").click();
        harness.run();
        harness.get_by_label_contains("Preferences…").click();
        harness.run();
        harness.get_by_label("Shortcut").click();
        harness.run();
        let preferences = harness.state_mut().preferences.as_mut().unwrap();
        preferences.recorded = Some("Ctrl+Alt+J".into());
        preferences.accept(false);
        harness.run();
        harness.get_by_label("Another app is using Ctrl+Alt+J. Choose another.");
        harness.key_press_modifiers(Modifiers::CTRL | Modifiers::ALT, Key::L);
        harness.run();
        harness.get_by_label("Save").click();
        harness.run();
        assert_eq!(harness.state().store.settings.shortcut, "Ctrl+Alt+L");

        // Escape ends a recording and leaves Preferences open.
        harness.get_by_label("File").click();
        harness.run();
        harness.get_by_label_contains("Preferences…").click();
        harness.run();
        harness.get_by_label("Shortcut").click();
        harness.run();
        harness.key_press(Key::Escape);
        harness.run();
        assert!(!harness.state().preferences.as_ref().unwrap().recording);
    }

    #[test]
    fn the_name_of_a_palette_can_have_several_words() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.get_by_label("File").click();
        harness.run();
        harness.get_by_label_contains("Preferences…").click();
        harness.run();
        harness
            .get_by_role_and_label(Role::Button, "Appearance")
            .click();
        harness.run();
        harness.get_by_label("Custom palettes").click();
        harness.run();
        harness.get_by_label("New").click();
        harness.run();
        harness.get_by_label("Palette name").focus();
        harness.run();
        harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
        for key in ["Sea", " ", "green"] {
            harness.get_by_label("Palette name").type_text(key);
            harness.run();
        }
        harness.get_by_label("Save").click();
        harness.run();
        let settings = &harness.state().store.settings;
        assert_eq!(settings.palettes[0].name, "Sea green");
        assert_eq!(settings.custom_palette, "Sea green");
    }

    #[test]
    fn a_palette_can_be_made_used_and_deleted() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        for (button, left) in [("New", 1), ("Delete", 0)] {
            harness.get_by_label("File").click();
            harness.run();
            harness.get_by_label_contains("Preferences…").click();
            harness.run();
            harness
                .get_by_role_and_label(Role::Button, "Appearance")
                .click();
            harness.run();
            harness.get_by_label("Custom palettes").click();
            harness.run();
            harness.get_by_label(button).click();
            harness.run();
            assert_eq!(harness.query_by_label("Palette name").is_some(), left == 1);
            harness.get_by_label("Save").click();
            harness.run();
            let settings = &harness.state().store.settings;
            assert_eq!(settings.palettes.len(), left, "{button}");
            assert_eq!(settings.custom().is_some(), left == 1, "{button}");
        }
    }

    #[test]
    fn unsupported_readings_are_not_shown_as_zero() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.state_mut().store.settings.gauge_details = true;
        harness.run();
        harness.get_by_label_contains("VRAM: –");
        assert!(harness.query_by_label("0.0%").is_none());

        let mut harness = self::harness(vec![empty()]);
        harness.state_mut().store.settings.gauge_details = true;
        harness.run();
        let of_the_system = if cfg!(windows) {
            ["VRAM: –", "Shared: –", "Kernel: –"]
        } else if cfg!(target_os = "macos") {
            ["Shared: –", "User: –", "Pressure: –"]
        } else {
            ["VRAM: –", "User: –", "Pressure: –"]
        };
        for missing in ["Latency: –"].into_iter().chain(of_the_system) {
            harness.get_by_label(missing);
        }
    }

    #[test]
    fn the_details_of_the_gauges_open_with_keys_and_the_mouse() {
        let latency = if cfg!(target_os = "macos") {
            "Latency: 0.40 ms"
        } else {
            "Latency: 0.4 ms"
        };
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run_steps(2);
        assert!(harness.query_by_label(latency).is_none());
        harness.get_by_label("Show details of the gauges").focus();
        harness.run();
        harness.key_press(Key::ArrowDown);
        harness.run();
        harness.get_by_label(latency);
        harness.key_press(Key::Home);
        harness.run();
        assert!(harness.query_by_label(latency).is_none());
        harness.get_by_label("Show details of the gauges").click();
        harness.run();
        harness.get_by_label(latency);
        // Pulled more than half of the way, it closes.
        let handle = harness.get_by_label("Hide details of the gauges").rect();
        let from = handle.center();
        harness.drag_at(from);
        harness.run();
        harness.hover_at(from - vec2(0.0, 30.0));
        harness.run();
        harness.hover_at(from - vec2(0.0, 60.0));
        harness.run();
        harness.drop_at(from - vec2(0.0, 60.0));
        harness.run();
        assert!(!harness.state().store.settings.gauge_details);
    }

    #[test]
    fn processor_time_without_a_process_is_told() {
        let mut snapshot = full(0.0, vec![process(1, "alpha", 5.0)]);
        snapshot.system.cpu.total = Some(12.5);
        let mut harness = harness(vec![snapshot]);
        harness.run_steps(3);
        harness.get_by_label("7.5% unattributed");
    }

    #[test]
    fn a_program_keeps_its_title_after_it_ended() {
        let mut one = process(1, "alpha.exe", 5.0);
        one.program = Some(Arc::new(resourcemon_core::Program {
            title: Some("Alpha Editor".into()),
            ..Default::default()
        }));
        let mut harness = harness(vec![full(0.0, vec![one]), full(1.0, vec![])]);
        harness.run_steps(3);
        assert_eq!(
            &*harness.state().activity.titles["alpha.exe"],
            "Alpha Editor"
        );
    }

    #[test]
    fn gpu_memory_is_hidden_when_not_reported() {
        let mut snapshot = full(0.0, vec![]);
        snapshot.system.gpus[0].memory_total = None;
        // On Linux that would take its place.
        snapshot.system.gpus[0].memory_shared = None;
        let mut harness = harness(vec![snapshot]);
        harness.state_mut().store.settings.gauge_details = true;
        harness.run();
        // The GPU of a Mac has no memory of its own.
        let mac = cfg!(target_os = "macos");
        harness.get_by_label(if mac { "Shared: –" } else { "VRAM: –" });
    }

    #[test]
    fn a_selected_process_stays_selected_when_rows_move_or_end() {
        let quiet = vec![process(1, "alpha", 1.0), process(2, "beta", 50.0)];
        let mut harness = harness(vec![full(0.0, quiet)]);
        harness.run_steps(3);
        harness.get_by_label("alpha").click();
        harness.run_steps(2);
        let selected = |harness: &Harness<'_, App>| harness.state().process_page.selected_key();
        assert_eq!(selected(&harness).unwrap().pid, 1);

        // Alpha becomes the busiest and changes places with beta.
        let state = harness.state_mut();
        state.readings.processes = Some(vec![process(2, "beta", 1.0), process(1, "alpha", 90.0)]);
        state.process_page.invalidate();
        harness.run_steps(2);
        assert_eq!(selected(&harness).unwrap().pid, 1);
        // Once in its row and once in the details below the table.
        assert_eq!(harness.query_all_by_label("alpha").count(), 2);

        // Another process takes over its ID.
        let mut reused = process(1, "gamma", 5.0);
        reused.key.started = 2;
        let state = harness.state_mut();
        state.readings.processes = Some(vec![reused]);
        state.process_page.invalidate();
        harness.run_steps(2);
        harness.get_by_label_contains("has ended");
    }

    #[test]
    fn search_limits_the_rows() {
        let processes = vec![process(1, "alpha", 1.0), process(2, "beta", 50.0)];
        let mut harness = harness(vec![full(0.0, processes)]);
        harness.run_steps(3);
        assert!(harness.query_by_label("beta").is_some());
        harness.state_mut().search = "ALP".into();
        harness.run_steps(2);
        assert!(harness.query_by_label("alpha").is_some());
        assert!(harness.query_by_label("beta").is_none());
    }

    /// Alpha started beta. There are two gammas, one of them with a window.
    fn programs() -> Vec<ProcessSample> {
        let mut processes = vec![
            process(1, "alpha", 1.0),
            process(2, "beta", 5.0),
            process(3, "gamma", 20.0),
            process(4, "gamma", 30.0),
        ];
        processes[1].parent = Some(1);
        for process in &mut processes {
            process.windowed = Some(process.key.pid == 4);
        }
        processes
    }

    #[test]
    fn processes_can_be_grouped_shown_as_a_tree_and_pinned() {
        let mut harness = harness(vec![full(0.0, programs())]);
        harness.run_steps(3);
        assert_eq!(harness.query_all_by_label("gamma").count(), 2);
        harness.get_by_label("Grouped").click();
        harness.run();
        harness.get_by_label("gamma ×2").click();
        harness.run();
        assert!(harness.state().process_page.selected_program().is_some());
        harness.get_by_label_contains("50.0%");

        harness.get_by_label("Tree").click();
        harness.run();
        assert!(harness.state().process_page.selected_program().is_none());
        harness.get_by_label_contains("Close branch: ").click();
        harness.run();
        assert!(harness.query_by_label("beta").is_none());
        harness.get_by_label_contains("Open branch: ").click();
        harness.run();

        harness.get_by_label("Pin beta").click();
        harness.run();
        harness.get_by_label("Unpin beta");
        assert_eq!(harness.state().store.settings.pinned, ["beta"]);
        harness.get_by_label("Pinned only").click();
        harness.get_by_label("Individual").click();
        harness.run();
        assert!(harness.query_by_label("beta").is_some());
        assert!(harness.query_by_label("alpha").is_none());
        harness.get_by_label("Pinned only").click();
        harness.get_by_label("Apps only").click();
        harness.run();
        assert!(harness.query_by_label("beta").is_none());
        assert_eq!(harness.query_all_by_label("gamma").count(), 1);
    }

    #[test]
    fn a_process_ends_only_after_the_question() {
        // Waits for input that never comes.
        let program = if cfg!(windows) { "sort.exe" } else { "cat" };
        let mut child = std::process::Command::new(program)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut collector = resourcemon_collectors::SystemCollector::new().unwrap();
        let mut processes = collector.collect().processes.unwrap();
        processes.retain(|process| process.key.pid == child.id());
        processes[0].program = None;
        processes[0].name = "waiting".into();

        let mut harness = harness(vec![full(0.0, processes)]);
        harness.run_steps(3);
        harness.get_by_label("waiting").click();
        harness.run();
        harness.get_by_label("Properties").click();
        harness.run_steps(2);
        harness.get_by_label("Running");
        // The command line follows from another thread.
        for _ in 0..200 {
            if harness.query_by_label(program).is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            harness.step();
        }
        harness.get_by_label(program);
        // The dialog grew with it, which moves the button.
        harness.run();
        harness.get_by_label("Close").click();
        harness.run();
        assert!(harness.query_by_label("End process…").is_none(), "in More");
        let ask = |harness: &mut Harness<'static, App>| {
            harness.get_by_label("More").click();
            harness.run();
            harness.get_by_label("End process…").click();
            harness.run();
        };
        ask(&mut harness);
        harness.get_by_label("End waiting?");
        harness.get_by_label("Cancel").click();
        harness.run();
        assert!(child.try_wait().unwrap().is_none(), "it still runs");
        ask(&mut harness);
        let buttons = harness.query_all_by_label("End process");
        buttons.last().unwrap().click();
        harness.run();
        assert!(harness.query_by_label("End waiting?").is_none());
        child.wait().unwrap();
    }

    #[test]
    #[cfg(windows)]
    fn a_suspended_process_is_resumed_before_the_window_closes() {
        use resourcemon_collectors::Priority;
        let mut child = std::process::Command::new("sort.exe")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut collector = resourcemon_collectors::SystemCollector::new().unwrap();
        let mut processes = collector.collect().processes.unwrap();
        processes.retain(|process| process.key.pid == child.id());
        processes[0].program = None;
        processes[0].name = "waiting".into();
        let key = processes[0].key;
        let control = || resourcemon_collectors::control(key).unwrap();

        let mut harness = harness(vec![full(0.0, processes)]);
        harness.run_steps(3);
        harness.get_by_label("waiting").click();
        harness.run();
        let choose = |harness: &mut Harness<'static, App>, entry: &str| {
            harness.get_by_label("More").click();
            harness.run();
            harness.get_by_label_contains("Control").click();
            harness.run();
            harness.get_by_label(entry).click();
            harness.run();
        };
        choose(&mut harness, "Priority below normal");
        assert_eq!(control().priority, Some(Priority::BelowNormal));

        if let Some((_, present)) = control().processors {
            choose(&mut harness, "Choose processors…");
            harness.get_by_label("None").click();
            harness.run();
            harness.get_by_label("OK").click();
            harness.run();
            assert_eq!(
                control().processors,
                Some((present, present)),
                "none is refused"
            );
            harness.get_by_label("0").click();
            harness.run();
            harness.get_by_label("OK").click();
            harness.run();
            assert_eq!(control().processors, Some((1, present)));
        }

        choose(&mut harness, "Suspend…");
        harness.get_by_label("Suspend waiting?");
        harness.get_by_label("Suspend").click();
        harness.run();
        // The end of its input would end it.
        drop(child.stdin.take());
        assert!(!harness.state_mut().process_page.controls.may_close());
        harness.run();
        harness.get_by_label("Cancel").click();
        harness.run();
        assert!(child.try_wait().unwrap().is_none(), "it stands still");
        assert!(!harness.state_mut().process_page.controls.may_close());
        harness.run();
        harness.get_by_label("Resume and close").click();
        harness.run_steps(3);
        assert!(child.wait().unwrap().success());
        assert!(harness.state_mut().process_page.controls.may_close());
    }

    #[test]
    fn a_chosen_moment_shows_its_programs() {
        let mut harness = harness(vec![full(0.0, programs()), full(1.0, programs())]);
        harness.run_steps(3);
        harness.state_mut().review.select(0.0);
        harness.run_steps(2);
        harness.get_by_label_contains("The busiest programs at");
        assert!(harness.query_all_by_label_contains("gamma ×2").count() > 0);
    }

    #[test]
    fn ctrl_tab_goes_through_the_lists_and_brings_them_back() {
        let mut harness = harness(vec![full(0.0, programs())]);
        harness.run_steps(3);
        let activity = |harness: &Harness<'_, App>| harness.state().store.settings.activity;
        harness.state_mut().store.settings.activity_collapsed = true;
        harness.key_press_modifiers(Modifiers::CTRL, Key::Tab);
        harness.run();
        assert_eq!(activity(&harness), Tab::Services);
        assert!(!harness.state().store.settings.activity_collapsed);
        for expected in [Tab::Processes, Tab::Startup] {
            harness.key_press_modifiers(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab);
            harness.run();
            assert_eq!(activity(&harness), expected);
        }
        // From the compact view, it opens the whole one.
        harness.get_by_label("View").click();
        harness.run();
        harness.get_by_label("Compact view").click();
        harness.run();
        harness.key_press_modifiers(Modifiers::CTRL, Key::Tab);
        harness.run();
        assert_eq!(activity(&harness), Tab::Processes);
        assert!(!harness.state().store.settings.compact);
    }

    #[test]
    fn one_search_serves_every_list_and_escape_clears_it_first() {
        let mut harness = harness(vec![full(0.0, programs()), full(1.0, programs())]);
        harness.run_steps(3);
        harness.key_press(Key::F8);
        harness.run();
        assert!(harness.state().review.paused());
        harness.state_mut().store.settings.activity_collapsed = true;
        harness.key_press_modifiers(Modifiers::COMMAND, Key::F);
        harness.run();
        assert!(!harness.state().store.settings.activity_collapsed);
        let field = |harness: &Harness<'_, App>, text: &str| {
            let field = harness.get_by_role_and_label(Role::TextInput, "Search the list");
            field.type_text(text);
        };
        field(&harness, "alp");
        harness.run();
        assert_eq!(harness.state().search, "alp");
        assert!(harness.query_by_label("beta").is_none());

        // It stays for the next list, and what is typed after Ctrl+F replaces it.
        harness.state_mut().store.settings.activity = Tab::Usage;
        harness.run();
        assert_eq!(harness.state().search, "alp");
        harness.key_press_modifiers(Modifiers::COMMAND, Key::F);
        harness.run();
        field(&harness, "bet");
        harness.run();
        assert_eq!(harness.state().search, "bet");

        // Escape clears the search, and only then returns to live readings.
        harness.key_press(Key::Escape);
        harness.run();
        assert_eq!(harness.state().search, "");
        assert!(harness.state().review.paused());
        harness.key_press(Key::Escape);
        harness.run();
        assert!(!harness.state().review.paused());
    }

    #[test]
    fn screen_readers_get_rows_as_items_and_hear_what_is_selected() {
        let mut harness = harness(vec![full(0.0, programs())]);
        harness.run_steps(3);
        let rows = |harness: &Harness<'_, App>| {
            let rows = harness.get_all_by_role(Role::ListItem);
            let rows = rows.map(|row| {
                let row = row.accesskit_node();
                let texts = (row.label().unwrap(), row.description().unwrap());
                (texts, row.is_selected() == Some(true))
            });
            rows.collect::<Vec<_>>()
        };
        let before = rows(&harness);
        assert!(before.iter().all(|(_, selected)| !selected));
        let ((name, readings), _) = &before[0];
        assert!(name.contains(" · PID "), "{name}");
        assert!(readings.starts_with("CPU "), "{readings}");
        harness.key_press(Key::ArrowDown);
        harness.run_steps(3);
        let chosen = rows(&harness).into_iter().filter(|(_, selected)| *selected);
        assert_eq!(chosen.count(), 1);
        let live = |node: &egui_kittest::Node<'_>| {
            node.accesskit_node().live() == egui::accesskit::Live::Polite
        };
        let said = harness.get_all_by_role(Role::Label).filter(live);
        assert_eq!(said.count(), 2, "the name and the details");
    }

    #[test]
    fn keys_and_a_double_click_work_on_rows() {
        let mut harness = harness(vec![full(0.0, programs())]);
        harness.run_steps(3);
        let open = |harness: &Harness<'_, App>| harness.query_by_label("Properties").is_some();
        let pos = harness.get_by_label("alpha").rect().center();
        for pressed in [true, false, true, false] {
            harness.input_mut().events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        // More about the process comes from another thread.
        harness.run_steps(6);
        harness.get_by_label("Close").click();
        harness.run();
        harness.key_press(Key::Enter);
        harness.run_steps(6);
        harness.get_by_label("Close").click();
        harness.run();

        harness.get_by_label("Tree").click();
        harness.run();
        harness.get_by_label("alpha").click();
        harness.run();
        assert!(open(&harness), "the bar has this button");
        harness.key_press(Key::ArrowLeft);
        harness.run();
        assert!(harness.query_by_label("beta").is_none());
        harness.key_press(Key::ArrowLeft);
        harness.run();
        assert!(harness.query_by_label("beta").is_none());
        harness.key_press(Key::ArrowRight);
        harness.run();
        assert!(harness.query_by_label("beta").is_some());
    }

    #[test]
    fn a_dialog_keeps_its_keys_from_the_window() {
        let mut harness = harness(vec![full(0.0, programs()), full(1.0, programs())]);
        harness.run_steps(3);
        harness.key_press(Key::F8);
        harness.get_by_label("alpha").click();
        harness.run_steps(2);
        harness.key_press_modifiers(Modifiers::COMMAND, Key::E);
        harness.run_steps(4);
        assert!(harness.state().export.is_some());
        harness.key_press(Key::ArrowDown);
        harness.run_steps(2);
        let selected = harness.state().process_page.selected_program();
        assert_eq!(selected.map(|name| &**name), Some("alpha"));
        harness.key_press(Key::Escape);
        harness.run_steps(3);
        assert!(harness.state().export.is_none());
        assert!(harness.state().review.paused(), "the moment stays");
    }

    #[test]
    fn the_shortcuts_have_a_window_that_names_them_all() {
        let mut harness = harness(vec![full(0.0, programs())]);
        harness.run_steps(3);
        harness.get_by_label("Help").click();
        harness.run_steps(2);
        harness.get_by_label("Keyboard shortcuts").click();
        harness.run_steps(4);
        for name in ["Global", "Main window", "Open Properties", "Ctrl+Shift+Tab"] {
            assert!(harness.query_all_by_label(name).next().is_some(), "{name}");
        }
        harness.key_press(Key::Escape);
        harness.run_steps(3);
        assert!(!harness.state().shortcuts);
    }

    #[test]
    fn a_search_without_results_says_so() {
        let mut harness = harness(vec![full(0.0, programs())]);
        harness.run_steps(3);
        harness.state_mut().search = "nothing like this".into();
        harness.run_steps(2);
        harness.get_by_label("Nothing in this list matches the search or filter.");
        harness.get_by_label("Clear search").click();
        harness.run_steps(2);
        assert!(harness.state().searching);
        harness.get_by_label("alpha");
    }

    #[test]
    fn long_names_of_the_lists_stay_beside_the_search() {
        // The languages of East Asia have short names, and need fonts of the system.
        side_by_side(["en", "de", "es", "fr", "pl", "pt-BR", "ru"], |id| {
            crate::lang::choose(id);
            let mut store = Store::open(None);
            store.settings.language = id.into();
            let mut harness = harness_in(store, vec![full(0.0, programs())]);
            harness.set_size(vec2(600.0, 760.0));
            for theme in [Theme::Light, Theme::Helix] {
                let settings = &mut harness.state_mut().store.settings;
                settings.theme = theme;
                let settings = settings.clone();
                theme::select(&harness.ctx, &settings, &Surroundings::default());
                let search = tr("Search the list");
                for (tab, name) in Tab::available() {
                    harness.state_mut().store.settings.activity = tab;
                    harness.run_steps(20);
                    let search = harness.get_by_role_and_label(Role::Button, search).rect();
                    let tab = harness.get_by_role_and_label(Role::RadioButton, tr(name));
                    let tab = tab.rect();
                    let fits = tab.left() >= 0.0 && tab.right() <= search.left();
                    let beside = tab.y_range().contains(search.center().y);
                    assert!(fits && beside, "{id} {theme:?} {name}: {tab} {search}");
                }
            }
        });
    }

    #[test]
    fn a_narrow_window_gives_the_search_its_own_row() {
        let mut harness = harness(vec![full(0.0, programs())]);
        // Other systems have fewer lists, which leaves more room.
        harness.set_size(vec2(if cfg!(windows) { 600.0 } else { 440.0 }, 760.0));
        harness.run_steps(3);
        let field = |harness: &Harness<'_, App>| {
            let field = harness.query_by_role_and_label(Role::TextInput, "Search the list");
            field.is_some()
        };
        assert!(!field(&harness));
        harness.get_by_label("Search the list").click();
        harness.run_steps(2);
        assert!(field(&harness) && harness.state().searching);
        let button = harness.get_by_role_and_label(Role::Button, "Search the list");
        button.click();
        harness.run_steps(2);
        assert!(!field(&harness));
        harness.key_press_modifiers(Modifiers::COMMAND, Key::F);
        harness.run_steps(2);
        assert!(field(&harness) && harness.state().searching);
    }

    #[test]
    fn enter_in_the_search_does_not_open_a_row() {
        let mut harness = harness(vec![full(0.0, programs())]);
        harness.run_steps(3);
        harness.get_by_label("alpha").click();
        harness.run();
        harness.key_press_modifiers(Modifiers::COMMAND, Key::F);
        harness.run();
        harness.key_press(Key::Enter);
        harness.run();
        assert!(harness.query_by_label("Close").is_none());
    }

    #[test]
    fn the_bar_below_the_lists_hides_in_all_of_them() {
        let mut harness = harness(vec![full(0.0, programs())]);
        harness.run_steps(3);
        harness.get_by_label("alpha").click();
        harness.run();
        harness.get_by_label("Hide actions").click();
        harness.run();
        assert!(harness.state().store.settings.actions_hidden);
        assert!(harness.query_by_label("More").is_none());
        harness.get_by_label_contains("alpha  ·  PID 1");
        harness.state_mut().store.settings.activity = Tab::Usage;
        harness.run_steps(3);
        harness.get_by_label("beta").click();
        harness.run();
        assert!(harness.query_by_label("Copy details").is_none());
        harness.get_by_label("Show actions").click();
        harness.run();
        harness.get_by_label("Copy details");
        assert!(!harness.state().store.settings.actions_hidden);
    }

    #[test]
    fn a_process_leads_to_its_usage_and_back() {
        let mut harness = harness(vec![full(0.0, programs()), full(1.0, programs())]);
        harness.run_steps(3);
        // What would hide the program is taken away.
        harness.state_mut().search = "alp".into();
        harness.state_mut().store.settings.process_top = 5;
        harness.run();
        harness.get_by_label("alpha").click();
        harness.run();
        harness.get_by_label("More").click();
        harness.run();
        harness.get_by_label("Show in Usage").click();
        harness.run_steps(3);
        assert_eq!(harness.state().store.settings.activity, Tab::Usage);
        assert_eq!(harness.state().search, "");
        // In its row and in the bar.
        assert_eq!(harness.query_all_by_label("alpha").count(), 2);
        harness.get_by_label("More").click();
        harness.run();
        harness.get_by_label("Show in Processes").click();
        harness.run_steps(3);
        assert_eq!(harness.state().store.settings.activity, Tab::Processes);
        assert!(harness.state().process_page.selected_program().is_some());
        assert!(harness.query_by_label("gamma ×2").is_some());
    }

    #[test]
    fn a_program_is_found_in_a_list_that_hides_it() {
        let mut store = Store::open(None);
        store.settings.activity = Tab::Usage;
        store.settings.lists.usage_apps_only = true;
        let mut harness = harness_in(store, vec![full(0.0, programs()), full(1.0, programs())]);
        harness.run_steps(3);
        // While another one is selected there, which has a bar of its own.
        for name in ["beta", "alpha"] {
            harness.state_mut().activity.look_for(Tab::Usage, name);
            harness.state_mut().store.settings.process_top = 1;
            harness.run_steps(4);
            assert_eq!(harness.query_all_by_label(name).count(), 2, "{name}");
        }
    }

    #[test]
    fn settings_are_saved_while_the_app_runs() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        let mut harness = harness_in(Store::open(Some(path.clone())), vec![full(0.0, vec![])]);
        harness.run_steps(3);
        let app = harness.state_mut();
        app.store.settings.process_top = 7;
        app.keep(app.saved);
        assert!(!path.exists());
        app.keep(app.saved + SAVE);
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("process_top = 7")
        );
    }

    #[test]
    fn a_program_pops_out_of_any_list() {
        let mut harness = harness(vec![full(0.0, programs()), full(1.0, programs())]);
        harness.run_steps(3);
        harness.state_mut().store.settings.activity = Tab::Usage;
        harness.run_steps(2);
        harness.get_by_label("alpha").click();
        harness.run();
        harness.get_by_label("More").click();
        harness.run();
        // The bar has these as buttons.
        assert_eq!(harness.query_all_by_label("Copy details").count(), 1);
        harness.get_by_label("Pop-out monitor").click();
        harness.run_steps(2);
        assert!(harness.state().process_page.has_popouts());
    }

    #[test]
    fn startup_apps_have_a_filter_and_no_limit() {
        let mut store = Store::open(None);
        store.settings.activity = Tab::Startup;
        store.settings.lists.startup_state = 9;
        let mut harness = harness_in(store, vec![full(0.0, programs())]);
        harness.run_steps(3);
        assert!(harness.query_by_label("Number of rows").is_none());
        harness
            .get_by_role_and_label(Role::ComboBox, "Status")
            .click();
        harness.run_steps(2);
        harness.get_by_label("Disabled").click();
        harness.run_steps(2);
        assert_eq!(harness.state().store.settings.lists.startup_state, 2);
    }

    #[test]
    fn a_list_beside_the_processes_has_its_order_in_a_drop_down_too() {
        let mut store = Store::open(None);
        store.settings.activity = Tab::Usage;
        let mut harness = harness_in(store, vec![full(0.0, programs())]);
        harness.run_steps(3);
        harness
            .get_by_role_and_label(Role::ComboBox, "Sort by")
            .click();
        harness.run_steps(2);
        harness.get_by_label("Name").click();
        harness.run_steps(2);
        assert_eq!(harness.state().store.settings.lists.usage_sort, 0);
    }

    #[test]
    fn pinned_programs_are_apart_from_the_ranking() {
        let mut harness = harness(vec![full(0.0, programs())]);
        harness.run_steps(3);
        assert!(harness.query_by_label("Ranked by CPU").is_none());
        harness.get_by_label("Pin beta").click();
        harness.run_steps(2);
        harness.get_by_label("1 pinned");
        let height = |label: &str| harness.get_by_label(label).rect().center().y;
        assert!(height("beta") < height("Ranked by CPU"));
        assert!(height("Ranked by CPU") < height("alpha"));
        harness.get_by_label("Pinned only").click();
        harness.run_steps(2);
        assert!(harness.query_by_label("Ranked by CPU").is_none());
    }

    #[test]
    fn counts_are_beside_the_filters_where_they_fit() {
        for (tab, filter, fits_narrow) in [
            (Tab::Services, "Pinned only", false),
            (Tab::Connections, "Pinned only", false),
            (Tab::Usage, "Period", false),
            // Windows and macOS have a button there too.
            (Tab::Startup, "Status", cfg!(target_os = "linux")),
        ] {
            let mut store = Store::open(None);
            store.settings.activity = tab;
            let mut harness = harness_in(store, vec![full(0.0, programs())]);
            for (width, beside) in [(1_100.0, true), (460.0, fits_narrow)] {
                harness.set_size(vec2(width, 900.0));
                harness.run_steps(3);
                // A name before a list and the list itself have the same label.
                let mut filters = harness.get_all_by_label(filter);
                let filter = filters.next().unwrap().rect();
                let counts = harness.get_by_label_contains(" shown").rect();
                let same_row = (filter.center().y - counts.center().y).abs() < 4.0;
                assert_eq!(same_row, beside, "{tab:?} {width}: {filter} {counts}");
                assert!(!filter.intersects(counts), "{tab:?} {width}");
            }
        }
    }

    #[test]
    fn a_frozen_program_says_so() {
        let mut processes = programs();
        processes[3].hung = Some(true);
        let mut harness = harness(vec![full(0.0, processes)]);
        harness.run_steps(3);
        harness.get_by_label("PID 4 · Not responding");
        harness.get_by_label("PID 3 · Background");
        harness.get_by_label("Grouped").click();
        harness.run();
        harness.get_by_label("2 processes · Not responding");
    }

    #[test]
    fn lists_look_the_same_after_a_restart() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        let mut first = harness_in(Store::open(Some(path.clone())), vec![full(0.0, programs())]);
        first.run_steps(3);
        first.get_by_label("Tree").click();
        first.get_by_label("Pinned only").click();
        first.run();
        first.state_mut().store.save();
        drop(first);
        let mut second = harness_in(Store::open(Some(path)), vec![full(0.0, programs())]);
        second.run_steps(3);
        assert!(
            second.query_by_label("alpha").is_none(),
            "nothing is pinned"
        );
        second.get_by_label("Pinned only").click();
        second.run();
        second.get_by_label_contains("Close branch: ");
    }

    #[test]
    fn a_moment_of_an_answer_opens_in_the_recording_or_in_the_trends() {
        let now = SystemTime::now();
        let mut snapshot = full(1.0, vec![process(1, "alpha", 5.0)]);
        snapshot.system.time = Some(now);
        let mut harness = harness(vec![snapshot]);
        harness.run_steps(3);
        let ctx = harness.ctx.clone();
        let now = resourcemon_core::milliseconds(now);
        for (ago, recorded) in [(3_600_000, false), (0, true)] {
            harness.state_mut().show_moment(&ctx, now - ago, 1);
            harness.run_steps(3);
            // There is none in this test, which only that tab says.
            let trends = harness.query_by_label("There is no folder to keep trends in.");
            assert_eq!(trends.is_none(), recorded);
        }
    }

    #[test]
    fn a_moment_after_history_was_opened_is_found() {
        let now = SystemTime::now();
        let mut snapshot = full(1.0, vec![]);
        snapshot.system.time = Some(now - Duration::from_secs(600));
        let mut harness = harness(vec![snapshot]);
        harness.run_steps(3);
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.open_history(&ctx);
        let mut newer = full(601.0, vec![]).system;
        newer.time = Some(now);
        app.readings.history.push(newer, Duration::from_secs(1));
        let mut window = app.history.take().unwrap();
        let at = resourcemon_core::milliseconds(now);
        assert!(window.open_moment(at, &app.around_history()));
    }

    #[test]
    fn f7_and_the_old_key_open_history() {
        for (modifiers, key) in [(Modifiers::NONE, Key::F7), (Modifiers::COMMAND, Key::H)] {
            let mut harness = harness(vec![full(0.0, vec![])]);
            harness.run();
            harness.key_press_modifiers(modifiers, key);
            harness.run();
            let opens = key == Key::F7 || !cfg!(target_os = "macos");
            assert_eq!(harness.state().history.is_some(), opens);
            assert!(!harness.state().store.settings.on_top);
        }
    }

    #[test]
    fn preferences_have_keys_and_return_to_their_section() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run_steps(2);
        let section = |harness: &Harness<'_, App>| {
            let preferences = harness.state().preferences.as_ref();
            preferences.map(|preferences| preferences.section_shown())
        };
        harness.key_press_modifiers(Modifiers::COMMAND, Key::P);
        harness.run_steps(3);
        assert_eq!(section(&harness), Some(Section::General));
        harness.key_press_modifiers(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab);
        harness.run_steps(2);
        assert_ne!(section(&harness), Some(Section::General));
        for _ in 0..2 {
            harness.key_press_modifiers(Modifiers::CTRL, Key::Tab);
            harness.run_steps(2);
        }
        assert_eq!(section(&harness), Some(Section::Appearance));
        assert_eq!(harness.state().store.settings.activity, Tab::Processes);
        harness.key_press(Key::Enter);
        harness.run_steps(3);
        assert_eq!(section(&harness), None);
        harness.key_press_modifiers(Modifiers::COMMAND, Key::P);
        harness.run_steps(3);
        assert_eq!(section(&harness), Some(Section::Appearance));
    }

    #[test]
    fn preferences_say_what_cannot_be_saved() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run_steps(2);
        harness.state_mut().store.settings.monitoring.probe = true;
        harness.key_press_modifiers(Modifiers::COMMAND, Key::P);
        harness.run_steps(3);
        harness.key_press(Key::Enter);
        harness.run_steps(3);
        harness.get_by_label_contains("Enter an address to ask");
        let preferences = harness.state().preferences.as_ref().unwrap();
        assert_eq!(preferences.section_shown(), Section::Devices);
    }

    #[test]
    fn focus_keeps_its_own_choices() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run_steps(3);
        harness.state_mut().store.settings.chart_minutes = 5;
        let settings = |harness: &Harness<'_, App>| {
            let settings = &harness.state().store.settings;
            (settings.chart, settings.chart_minutes)
        };
        let choose = |harness: &mut Harness<'_, App>, from: &str, to: &str| {
            harness.get_by_value(from).click();
            harness.run_steps(3);
            harness.get_by_label(to).click();
            harness.run_steps(3);
        };
        choose(&mut harness, "Overlay", "Focus: CPU");
        assert_eq!(settings(&harness), (ChartKind::Focus, 2));
        choose(&mut harness, "Focus: CPU", "Overlay");
        assert_eq!(settings(&harness), (ChartKind::Overlay, 5));
        harness.state_mut().store.settings.reset_charts();
        assert_eq!(settings(&harness), (ChartKind::Overlay, 2));
    }

    #[test]
    fn keys_find_the_first_sample_of_the_chart() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run();
        fill(&mut harness);
        harness.run();
        harness.get_by_label_contains("Chart of the last").click();
        harness.run();
        harness.key_press(Key::Home);
        harness.run();
        assert_eq!(harness.state().review.selected(), Some(0.0));
        // There are no marks, so this stays where it is.
        harness.key_press_modifiers(Modifiers::COMMAND, Key::ArrowRight);
        harness.run();
        assert_eq!(harness.state().review.selected(), Some(0.0));
    }

    /// Two minutes, with a peak of the processor after one.
    fn fill(harness: &mut Harness<'static, App>) {
        let history = &mut harness.state_mut().readings.history;
        for at in 1..120_u32 {
            let cpu = if at == 60 { 95.0 } else { 10.0 };
            let mut sample = full(at.into(), vec![process(1, "alpha", cpu)]).system;
            sample.time = Some(SystemTime::now() - Duration::from_secs(u64::from(120 - at)));
            sample.cpu.total = Some(cpu);
            history.push(sample, Duration::from_secs(1));
        }
    }

    #[test]
    fn the_tests_close_with_escape() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run();
        let ctx = harness.ctx.clone();
        harness.state_mut().open_tests(&ctx);
        harness.run();
        harness.get_by_label("Start test");
        harness.key_press(Key::Escape);
        harness.run();
        assert!(harness.state().tests.is_none());
    }

    #[test]
    fn the_large_chart_of_a_disk_leaves_out_an_unknown_response_time() {
        for known in [true, false] {
            let mut snapshot = full(0.0, vec![]);
            if !known {
                snapshot.system.disks[0].response_ms = None;
            }
            let mut harness = harness(vec![snapshot]);
            let settings = &mut harness.state_mut().store.settings;
            settings.show_chart(crate::chart::ChartKind::Focus, Resource::Disk(0));
            harness.run_steps(3);
            let shapes = &harness.output().shapes;
            let shown = shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == "Response")
            });
            assert_eq!(shown, known);
        }
    }

    #[test]
    fn the_guide_opens_with_f1_and_closes_with_escape() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run();
        harness.key_press(Key::F1);
        harness.run();
        // Far down in the guide, so it is out of sight at first.
        harness.get_by_label("Slow memory growth").scroll_to_me();
        harness.run();
        harness.get_by_label("Slow memory growth").click();
        harness.run();
        harness.get_by_label_contains("must see a process for 14 hours");
        harness.key_press(Key::Escape);
        harness.run();
        assert!(!harness.state().guide.open);
    }

    #[test]
    fn a_topic_of_the_guide_leads_to_its_list() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.state_mut().store.settings.activity = Tab::Usage;
        harness.state_mut().store.settings.activity_collapsed = true;
        harness.run();
        harness.key_press(Key::F1);
        harness.run();
        harness
            .get_by_label("See which app is using resources")
            .click();
        harness.run();
        harness.get_by_label("Show Processes").click();
        harness.run_steps(2);
        let app = harness.state();
        assert_eq!(app.store.settings.activity, Tab::Processes);
        assert!(!app.store.settings.activity_collapsed);
        assert!(!app.guide.open);
    }

    #[test]
    fn the_hardware_window_reads_beside_the_app() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run();
        harness.key_press_modifiers(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::I);
        harness.run_steps(2);
        for _ in 0..100 {
            harness.step();
            if harness.query_by_label("Reading…").is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        harness.get_by_label("Motherboard");
        let open = |harness: &Harness<App>| {
            let window = harness.state().hardware.as_ref().unwrap();
            let open = window.open.iter().filter(|open| **open).count();
            (open, window.open[0])
        };
        assert_eq!(open(&harness), (1, true), "only the first");
        harness.get_by_label("Motherboard").click();
        harness.run_steps(2);
        assert_eq!(open(&harness).0, 2);
        harness.get_by_label("Copy").click();
        harness.run_steps(2);
        harness.get_by_label("Copied");
        if cfg!(target_os = "macos") {
            harness.key_press_modifiers(Modifiers::COMMAND, Key::W);
        } else {
            harness.get_by_label("Close").click();
        }
        harness.run_steps(2);
        assert!(harness.state().hardware.is_none());
    }

    #[test]
    fn the_tests_window_runs_one_test_at_a_time() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run();
        let ctx = harness.ctx.clone();
        harness.state_mut().open_tests(&ctx);
        harness.run_steps(3);
        harness.get_by_label("Temperature limits").click();
        harness.run_steps(30);
        harness.get_by_role_and_label(Role::CheckBox, "Stop when the CPU reaches");
        harness.get_by_label("The chart starts with the test");
        harness
            .get_by_role_and_label(Role::RadioButton, "CPU")
            .click();
        harness.run_steps(2);
        // The tests of the other pages would use the real drive and connection.
        for (page, there) in [
            ("Memory Speed Test", "Median result"),
            ("Disk Speed Test", "Free space"),
            ("Network Speed Test", "Upload"),
            ("CPU/GPU Stress Test", "Peak temperature"),
        ] {
            harness.get_by_role_and_label(Role::Button, page).click();
            harness.run_steps(3);
            assert!(harness.query_all_by_label(there).count() > 0, "{page}");
            let copy = harness.get_by_label("Copy result");
            assert!(copy.accesskit_node().is_disabled());
            if page != "Network Speed Test" {
                continue;
            }
            // Nothing is sent before the user agrees, and each provider needs its own yes.
            let start = |harness: &Harness<'static, App>, ready: bool| {
                let start = harness.get_by_label("Start test");
                assert_ne!(start.accesskit_node().is_disabled(), ready);
            };
            start(&harness, false);
            harness.get_by_label_contains("M-Lab will collect").click();
            harness.run_steps(2);
            start(&harness, true);
            harness
                .get_by_role_and_label(Role::ComboBox, "Provider")
                .click();
            harness.run_steps(2);
            harness.get_by_label("Cloudflare").click();
            harness.run_steps(3);
            harness.get_by_label("Cloudflare Privacy Policy");
            harness.get_by_label_contains("traffic with Cloudflare");
            start(&harness, false);
        }
        harness.get_by_label("Start test").click();
        harness.run_steps(3);
        harness.get_by_label("CPU/GPU Stress Test, Running");
        harness.get_by_label("Stop test").click();
        for _ in 0..100 {
            harness.step();
            if harness.query_by_label_contains("Stopped.").is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        harness.get_by_label_contains("Stopped.");
        harness.get_by_label("Start test");
        assert!(harness.state().tests.is_some());
    }

    #[test]
    fn the_history_window_finds_peaks_and_compares_periods() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run();
        fill(&mut harness);
        harness.key_press(Key::F7);
        harness.run();
        let selected =
            |harness: &Harness<'static, App>| harness.state().history.as_ref().unwrap().selected();
        assert_eq!(selected(&harness), Some(60.0));
        harness.get_by_role_and_label(Role::ListItem, "CPU, whole machine");
        // The machine and the only program.
        assert_eq!(harness.query_all_by_label("+8.5 points").count(), 2);
        harness.get_by_label("Next").click();
        harness.run();
        assert_eq!(selected(&harness), Some(61.0));
        for (key, at) in [(Key::Home, 0.0), (Key::End, 119.0)] {
            harness.key_press(key);
            harness.run();
            assert_eq!(selected(&harness), Some(at));
        }
        let next = harness.get_by_label("Next");
        assert!(next.accesskit_node().is_disabled());
        harness.state_mut().history.as_mut().unwrap().select(61.0);
        harness.run();
        harness.get_by_label("Selected moment").click();
        harness.run();
        harness.get_by_label_contains("The busiest programs at");
        assert!(harness.query_by_label("Disk use by program").is_none());

        // It is frozen until it is refreshed, and then keeps the moment.
        let sample = full(130.0, vec![]).system;
        let history = &mut harness.state_mut().readings.history;
        history.push(sample, Duration::from_secs(1));
        harness.run();
        harness.get_by_label_contains("· 120 readings");
        harness.get_by_label("Refresh").click();
        harness.run();
        harness.get_by_label_contains("· 121 readings");
        assert_eq!(selected(&harness), Some(61.0));
        let mut sample = full(131.0, vec![]).system;
        sample.probe = Some(resourcemon_core::ProbeReading {
            target: 2,
            outcome: resourcemon_core::ProbeOutcome::Timeout,
        });
        assert!(harness.query_by_label_contains("Address 2").is_none());
        let window = harness.state_mut().history.as_mut().unwrap();
        window.show_network(sample);
        harness.run();
        harness.get_by_label_contains("Address 2 did not answer at");
        // That is the only mark.
        harness.key_press(Key::Home);
        harness.run();
        assert_eq!(selected(&harness), Some(0.0));
        for _ in 0..2 {
            harness.key_press_modifiers(Modifiers::COMMAND, Key::ArrowRight);
            harness.run();
            assert_eq!(selected(&harness), Some(131.0));
        }
        for (tab, text) in [
            ("Longer trends", "There is no folder to keep trends in."),
            (
                "Saved incidents",
                "There is no folder to keep incidents in.",
            ),
        ] {
            harness.get_by_label(tab).click();
            harness.run();
            harness.get_by_label(text);
        }
        harness.get_by_label("Close").click();
        harness.run();
        assert!(harness.state().history.is_none());
    }

    #[test]
    fn a_program_that_was_not_there_before_a_peak_is_compared_first() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run();
        let history = &mut harness.state_mut().readings.history;
        *history = resourcemon_core::History::new(Duration::from_secs(200));
        for second in 0..100_u32 {
            let peak = (46..=54).contains(&second);
            let small = if peak { 2.0 } else { 1.0 };
            let names = (0..12).map(|at| format!("background{at}.exe"));
            let mut processes: Vec<_> = names
                .enumerate()
                .map(|(at, name)| process(at as u32, &name, small))
                .collect();
            if peak {
                processes.push(process(90, "renderer.exe", 80.0));
            }
            let mut sample = full(second.into(), processes).system;
            sample.cpu.total = Some(if peak { 90.0 } else { 5.0 } + f32::from(second == 50));
            history.push(sample, Duration::from_secs(1));
        }
        harness.key_press(Key::F7);
        harness.run();
        let window = harness.state().history.as_ref().unwrap();
        assert_eq!(window.selected(), Some(50.0), "the peak");
        harness.get_by_label(
            "renderer.exe used most: 80.0%. It was not among the busiest programs before.",
        );
        let rows = harness.query_all_by_label_contains(".exe");
        // Without the sentence above the table.
        let name = |label: String| !label.contains(' ');
        let rows = rows.filter(|row| row.accesskit_node().label().is_some_and(name));
        let first = rows.min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
        let first = first.unwrap();
        assert_eq!(
            first.accesskit_node().label().as_deref(),
            Some("renderer.exe")
        );
        let line = first.rect();
        let on_line = |text| {
            let cells = harness.query_all_by_label_contains(text);
            let near = |cell: &egui_kittest::Node<'_>| {
                (cell.rect().center().y - line.center().y).abs() < 10.0
            };
            cells.filter(near).count()
        };
        assert_eq!(on_line("80.0% (9)"), 1, "with its number of readings");
        assert_eq!(
            on_line("–"),
            3,
            "no baseline, nothing after it and no change"
        );
    }

    #[test]
    fn a_low_window_has_numbers_instead_of_gauges_and_more_rows() {
        let mut harness = harness(vec![full(0.0, vec![process(1, "a.exe", 5.0)])]);
        // How many gauges there are, and how high one is.
        let look = |harness: &mut Harness<'_, App>, high| {
            harness.set_size(Vec2::new(1_280.0, high));
            harness.run_steps(4);
            let cells = &harness.state().gauge_cells;
            (cells.len(), cells[0].height())
        };
        let (count, drawn) = look(&mut harness, 860.0);
        assert!(drawn > 90.0);
        assert_eq!(look(&mut harness, 680.0), (count, 30.0));
        assert_eq!(look(&mut harness, 480.0), (count, 30.0));
        // The menu of a gauge can still be reached, and nothing else changes when the lists are closed.
        harness.get_by_label("Menu of CPU");
        harness.state_mut().store.settings.activity_collapsed = true;
        assert_eq!(look(&mut harness, 680.0), (count, drawn));
        // Open details would hide the handle that closes them.
        let settings = &mut harness.state_mut().store.settings;
        (settings.activity_collapsed, settings.gauge_details) = (false, true);
        assert_eq!(look(&mut harness, 680.0), (count, 30.0));
        assert!(look(&mut harness, 860.0).1 > drawn);
    }

    #[test]
    fn delete_asks_before_it_ends_the_selected_process() {
        let mut harness = harness(vec![full(0.0, vec![process(1, "a.exe", 5.0)])]);
        harness.run_steps(3);
        harness.key_press(Key::Delete);
        harness.run_steps(3);
        assert!(
            harness.query_by_label("Cancel").is_none(),
            "none is selected"
        );
        harness.key_press(Key::ArrowDown);
        harness.run_steps(3);
        harness.key_press(Key::Delete);
        harness.run_steps(3);
        harness.get_by_label("Cancel").click();
        harness.run_steps(3);
        assert!(harness.query_by_label("Cancel").is_none());
        // In the search, it deletes text.
        harness.key_press_modifiers(Modifiers::COMMAND, Key::F);
        harness.run_steps(3);
        harness.key_press(Key::Delete);
        harness.run_steps(3);
        assert!(harness.query_by_label("Cancel").is_none());
    }

    #[test]
    fn the_first_start_tells_what_is_recorded_and_saves_the_answer() {
        for keeps in [true, false] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("settings.toml");
            let store = Store::open(Some(path.clone()));
            let mut harness = harness_in(store, vec![full(0.0, vec![])]);
            harness.state_mut().store.settings.recording_explained = false;
            harness.run_steps(3);
            harness.get_by_label_contains("ResourceMon records only while it is open.");
            // Leaving it some other way is no answer.
            harness.key_press(Key::Escape);
            harness.run_steps(3);
            assert!(!harness.state().store.settings.recording_explained);
            if !keeps {
                harness.get_by_label("Keep programs of spikes").click();
                harness.run_steps(2);
            }
            // Preferences can be open behind the question.
            let settings = harness.state().store.settings.clone();
            let behind = Preferences::new(&settings, None, tray::Status::Off);
            harness.get_by_label("Save").click();
            harness.state_mut().preferences = Some(behind);
            harness.run_steps(3);
            assert!(
                harness
                    .query_by_label("What ResourceMon remembers")
                    .is_none()
            );
            let saved = Store::open(Some(path.clone())).settings;
            assert!(saved.recording_explained);
            assert_eq!(saved.monitoring.keep_spikes, keeps);
            harness.get_by_label("Save").click();
            harness.run_steps(3);
            assert!(harness.state().preferences.is_none());
            let saved = Store::open(Some(path)).settings;
            assert_eq!(saved.monitoring.keep_spikes, keeps, "the answer stays");
        }
    }

    /// The programs of each minute came later, and show when someone used each of them.
    #[test]
    fn who_answered_before_is_asked_about_the_programs_of_minutes() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        let mut store = Store::open(Some(path.clone()));
        store.settings.monitoring.keep_spikes = false;
        let mut harness = harness_in(store, vec![full(0.0, vec![])]);
        harness.state_mut().store.settings.minutes_explained = false;
        harness.run_steps(3);
        harness.get_by_label("Keep programs by minute").click();
        harness.run_steps(2);
        harness.get_by_label("Save").click();
        harness.run_steps(3);
        let saved = Store::open(Some(path)).settings;
        assert!(saved.minutes_explained && !saved.monitoring.keep_minutes);
        assert!(!saved.monitoring.keep_spikes, "the answer from before");
    }

    #[test]
    fn a_minute_of_the_longer_trends_names_its_programs() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(Some(folder.path().join("settings.toml")));
        let now = resourcemon_core::milliseconds(SystemTime::now()).div_euclid(60_000);
        let storage = resourcemon_storage::Storage::open(folder.path(), None, || {});
        for minute in [now - 200, now - 100] {
            let trend = resourcemon_core::Trend {
                minute,
                device: "".into(),
                average: 40.0,
                least: 30.0,
                most: 50.0,
                peak: minute * 60_000,
                seconds: 60.0,
            };
            storage.save_trends(vec![("cpu_percent", trend)]);
        }
        let used = |key| (key == resourcemon_core::SortKey::Cpu).then_some(31.0);
        storage.save_minute(resourcemon_core::Minute {
            minute: now - 100,
            seconds: 60.0,
            programs: vec![resourcemon_core::App::new("renderer.exe".into(), 1, used)],
        });
        drop(storage);
        let mut harness = harness_in(store, vec![full(0.0, vec![])]);
        harness.run_steps(2);
        harness.key_press(Key::F7);
        harness.run();
        harness.get_by_label("Longer trends").click();
        wait(&mut harness, |app| {
            app.query_by_label_contains("Busiest programs, on average: renderer.exe 31")
                .is_some()
        });
        harness.get_by_label("Earlier").click();
        wait(&mut harness, |app| {
            app.query_by_label("The programs of this minute were not kept.")
                .is_some()
        });
    }

    #[test]
    fn what_is_recorded_is_not_asked_where_nothing_is_saved_or_nothing_fits() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        for (path, compact) in [(None, false), (Some(path), true)] {
            let mut harness = harness_in(Store::open(path), vec![full(0.0, vec![])]);
            let settings = &mut harness.state_mut().store.settings;
            (settings.recording_explained, settings.compact) = (false, compact);
            harness.run_steps(3);
            assert!(
                harness
                    .query_by_label("What ResourceMon remembers")
                    .is_none()
            );
        }
    }

    #[test]
    fn a_spike_of_yesterday_shows_its_programs_after_a_restart() {
        for keeps in [true, false] {
            let folder = tempfile::tempdir().unwrap();
            let peak = SystemTime::now() - Duration::from_secs(26 * 3_600);
            let mut store = Store::open(Some(folder.path().join("settings.toml")));
            store.settings.monitoring.keep_spikes = keeps;
            if keeps {
                let sample = |second: u32| {
                    let programs = vec![process(1, "renderer.exe", 80.0)];
                    let mut sample = full(second.into(), programs.clone()).system;
                    sample.time = Some(peak + Duration::from_secs(second.into()));
                    sample.apps = resourcemon_core::Apps::new(&programs);
                    sample
                };
                let header = resourcemon_storage::Header {
                    resource: "cpu".into(),
                    moment: Some(0.0),
                    ..Default::default()
                };
                let storage = resourcemon_storage::Storage::open(folder.path(), None, || {});
                storage.save_spike(header, (0..10).map(sample).collect());
            }
            let mut harness = harness_in(store, vec![full(0.0, vec![])]);
            harness.run_steps(2);
            let ctx = harness.ctx.clone();
            let moment = resourcemon_core::milliseconds(peak);
            harness.state_mut().show_moment(&ctx, moment, 0);
            let expected = if keeps {
                "Kept spike"
            } else {
                "The detailed readings of that minute were not kept."
            };
            for _ in 0..500 {
                harness.run_steps(1);
                if harness.query_by_label_contains(expected).is_some() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            harness.get_by_label_contains(expected);
            let programs = harness.query_all_by_label_contains("renderer.exe");
            assert_eq!(programs.count() > 0, keeps);
        }
    }

    #[test]
    fn a_kept_freeze_opens_from_the_list_and_tells_what_stood_still() {
        let folder = tempfile::tempdir().unwrap();
        let mut store = Store::open(Some(folder.path().join("settings.toml")));
        store.settings.recording_explained = true;
        let start = SystemTime::now() - Duration::from_secs(3 * 3_600);
        let samples = (0..10_u32).map(|second| {
            let mut sample = full(second.into(), vec![]).system;
            sample.time = Some(start + Duration::from_secs(second.into()));
            sample.stalled = (second == 5).then_some(9.0);
            sample.hung = (second == 5).then(|| ["editor.exe".into()].into());
            sample
        });
        let header = resourcemon_storage::Header {
            reason: "No readings for 9 s".into(),
            resource: "cpu".into(),
            moment: Some(5.0),
            ..Default::default()
        };
        let storage = resourcemon_storage::Storage::open(folder.path(), None, || {});
        storage.save_spike(header, samples.collect());
        drop(storage);
        let mut harness = harness_in(store, vec![full(0.0, vec![])]);
        harness.run_steps(2);
        harness.key_press(Key::F7);
        harness.run();
        harness.get_by_label("Longer trends").click();
        wait(&mut harness, |app| {
            app.query_by_label("Kept moments").is_some()
        });
        harness
            .get_by_role_and_label(Role::ComboBox, "Kept moments")
            .click();
        harness.run();
        harness.get_by_label_contains("No readings for 9 s").click();
        wait(&mut harness, |app| {
            app.query_by_label_contains("There were no readings for 9 s before this.")
                .is_some()
        });
        harness.get_by_label_contains("Not responding: editor.exe");
    }

    #[test]
    #[cfg(windows)]
    fn memory_growth_lists_the_processes_that_still_run() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run();
        let growth = |pid| {
            let key = resourcemon_core::ProcessKey { pid, started: 1 };
            let growth = resourcemon_core::Growth {
                from: 300 << 20,
                to: 800 << 20,
                hours: 9,
            };
            (key, growth)
        };
        let folder = tempfile::tempdir().unwrap();
        let app = harness.state_mut();
        app.keeper.save_in(folder.path());
        let process = ProcessSample {
            key: growth(7).0,
            name: "leaky.exe".into(),
            ..Default::default()
        };
        app.readings.processes = Some(vec![process]);
        app.keeper.growing = vec![growth(7), growth(8)];
        app.growth = true;
        harness.run();
        harness
            .get_by_label_contains("leaky.exe (PID 7): 300.0 MiB → 800.0 MiB, +500.0 MiB in 9 h");
        assert!(harness.query_by_label_contains("PID 8").is_none());
        harness.get_by_label("Copy details").click();
        harness.run();
        harness.state_mut().keeper.growing.clear();
        harness.run();
        harness.get_by_label_contains("No running process kept growing");
        harness.state_mut().store.settings.monitoring.keep_usage = false;
        harness.run();
        harness.get_by_label_contains("This needs “Keep usage by program”");
        harness.key_press(Key::Escape);
        harness.run();
        assert!(!harness.state().growth);
    }

    /// Runs frames until `done`, because files are read beside the window.
    fn wait(harness: &mut Harness<'static, App>, done: impl Fn(&Harness<'static, App>) -> bool) {
        for _ in 0..500 {
            // Work that ends during the frames asks for more of them.
            let _ = harness.try_run();
            if done(harness) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("it took too long");
    }

    #[test]
    fn saved_history_trends_and_incidents_come_back() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        let open = || {
            let mut store = Store::open(Some(path.clone()));
            store.settings.monitoring.keep_history = true;
            harness_in(store, vec![full(0.0, vec![])])
        };
        let mut first = open();
        first.run();
        fill(&mut first);
        let app = first.state_mut();
        let (minute, info) = (Duration::from_secs(60), app.readings.info.clone());
        let mut sample = app.readings.latest().unwrap().clone();
        for ago in [3, 2] {
            sample.time = Some(SystemTime::now() - ago * minute);
            sample.elapsed += 60.0;
            let settings = &app.store.settings.monitoring;
            app.keeper.observe(&sample, &app.devices, settings);
        }
        let asked = resourcemon_core::Probes {
            minute: resourcemon_core::milliseconds(SystemTime::now()) / 60_000 - 2,
            target: "gateway.example".into(),
            timeouts: 7,
            ..Default::default()
        };
        let storage = app.keeper.storage().unwrap();
        storage.save_probes(vec![asked]);
        app.keeper
            .close(&app.readings.history, &info, &app.store.settings.monitoring);
        let incidents = app.captures.folder.clone().unwrap();
        let header = resourcemon_storage::Header {
            reason: "Test reason".into(),
            moment: Some(7.0),
            interval_ms: 1_000,
            ..Default::default()
        };
        let samples: Vec<SystemSample> = app.readings.history.samples().cloned().collect();
        let event = resourcemon_core::Event {
            time: samples[3].time.unwrap(),
            kind: resourcemon_core::EventKind::Display,
            source: "Display".into(),
            id: 4101,
            failure: None,
        };
        let header = resourcemon_storage::Header {
            events: Some(resourcemon_core::Events {
                list: vec![event],
                ..Default::default()
            }),
            ..header
        };
        header
            .save(&incidents.join("a.rmincident"), &samples)
            .unwrap();
        drop(first);

        let mut second = open();
        wait(&mut second, |app| app.state().readings.history.len() > 100);
        let earlier = second.state().readings.history.samples().next().unwrap();
        assert!(earlier.elapsed < 0.0);
        second.key_press(Key::F7);
        second.run();
        second.get_by_label("Longer trends").click();
        wait(&mut second, |app| {
            app.query_by_label_contains("Trend graph").is_some()
        });
        second.get_by_label("Find peak").click();
        second.run();
        // The graph and the line below it.
        let minute = second.query_all_by_label_contains("1 s observed");
        assert_eq!(minute.count(), 2);
        second
            .get_by_role_and_label(Role::ComboBox, "Measure")
            .click();
        second.run();
        // Each device has its measures together.
        let top = |name: &str| second.get_by_label(name).rect().top();
        assert!(top("CPU temperature") < top("Committed memory"));
        // It is further down in the list.
        second.get_by_label("Network receive").click_accesskit();
        wait(&mut second, |app| {
            app.query_by_label_contains("gateway.example: average")
                .is_some()
        });
        second.get_by_label_contains("7 timeouts");
        second.get_by_label("Saved incidents").click();
        wait(&mut second, |app| {
            app.query_by_label_contains("Test reason").is_some()
        });
        second.get_by_label("Open").click();
        wait(&mut second, |app| {
            app.query_by_label_contains("a.rmincident: Test reason")
                .is_some()
        });
        let history = second.state().history.as_ref().unwrap();
        assert_eq!(history.selected(), Some(7.0));
        second.get_by_label("Windows events").click();
        second.run();
        second
            .get_by_label_contains("Display driver restarted")
            .click();
        second.run();
        let history = second.state().history.as_ref().unwrap();
        assert_eq!(history.selected(), Some(samples[3].elapsed));
        second.get_by_label("Return to live").click();
        second.run();
        second.get_by_label_contains("Frozen recording");
        assert_eq!(second.state().store.problem, None);
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn script_listening_connection(harness: &mut Harness<'_, App>, pid: u32, address: &str) {
        use resourcemon_core::{Connection, Connections, Protocol};

        harness.state_mut().activity.scripted_connections = Some(Connections {
            list: vec![Connection {
                protocol: Protocol::Tcp,
                local: address.parse().unwrap(),
                remote: None,
                state: Some("listening"),
                pid: Some(pid),
            }],
            ipv4: true,
            ipv6: true,
            own_only: false,
        });
    }

    #[test]
    #[cfg(any(windows, target_os = "linux"))]
    fn connections_are_listed_by_program() {
        let address = "127.0.0.1:8080";
        let own = process(7, "own.exe", 1.0);
        let pid = own.key.pid;
        let others = process(1, "other.exe", 1.0);
        let mut harness = harness(vec![full(1.0, vec![own, others])]);
        script_listening_connection(&mut harness, pid, address);
        harness.get_by_label("Connections").click();
        wait(&mut harness, |harness| {
            harness.query_by_label("own.exe").is_some()
        });
        harness.get_by_label("Pin own.exe").click();
        harness.run();
        harness.get_by_label("Unpin own.exe");
        let settings = &harness.state().store.settings;
        assert_eq!(settings.pinned_connections, ["own.exe"]);
        assert!(settings.pinned.is_empty(), "the processes have their own");
        harness.get_by_label("own.exe").click();
        harness.run();
        harness.get_by_label("Properties").click();
        harness.run();
        assert!(harness.query_all_by_label_contains(address).count() > 0);
        harness.get_by_label("Close").click();
        harness.run();
        harness.get_by_label("More").click();
        harness.run();
        harness.get_by_label("Show in Processes").click();
        harness.run();
        assert_eq!(
            harness.state().store.settings.activity,
            crate::activity::Tab::Processes
        );
        // The program is selected, and the others stay in the list.
        assert!(harness.state().process_page.selected_program().is_some());
        let selected = harness.state().process_page.selected_program();
        assert_eq!(selected.map(|name| &**name), Some("own.exe"));
        assert!(harness.query_all_by_label_contains("other.exe").count() > 0);
    }

    #[test]
    fn usage_is_counted_and_can_start_again() {
        let mut busy = process(1, "busy.exe", 50.0);
        busy.usage.cpu = Some(50.0);
        let mut harness = harness(vec![full(0.0, vec![busy.clone()]), full(1.0, vec![busy])]);
        harness.get_by_label("Usage").click();
        harness.run();
        assert!(harness.query_all_by_label_contains("busy.exe").count() > 0);
        // Enter gives the harmless answer.
        harness.get_by_label("Reset").click();
        harness.run();
        harness.key_press(Key::Enter);
        harness.run();
        assert!(harness.query_by_label("Cancel").is_none());
        assert!(harness.query_all_by_label_contains("busy.exe").count() > 0);
        harness.get_by_label("Reset").click();
        harness.run();
        let reset = harness.query_all_by_label("Reset").last().unwrap();
        reset.click();
        harness.run();
        assert_eq!(harness.query_all_by_label_contains("busy.exe").count(), 0);
        let period = Role::ComboBox;
        harness.get_by_role_and_label(period, "Period").click();
        harness.run();
        harness.get_by_label("7 days").click();
        wait(&mut harness, |harness| {
            harness.query_by_label_contains("Reading").is_none()
        });
        harness.get_by_label("Earlier").click();
        harness.run();
        // A date can be typed. What is none, or was too long ago, is not taken.
        let today = resourcemon_monitor::dates::today();
        let before = |days| resourcemon_monitor::dates::days_before(today, days).to_string();
        let shown = |harness: &Harness<App>| {
            let field = harness.get_by_label("Period ending on");
            field.accesskit_node().value().unwrap_or_default()
        };
        assert_eq!(shown(&harness), before(1));
        for (typed, taken) in [
            (before(3), before(3)),
            ("x".into(), before(3)),
            ("2001-01-01".into(), before(34)),
        ] {
            harness.get_by_label("Period ending on").focus();
            harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
            harness.run();
            harness.get_by_label("Period ending on").type_text(&typed);
            harness.run();
            harness.key_press(Key::Enter);
            harness.run_steps(3);
            assert_eq!(shown(&harness), taken);
        }
    }

    #[test]
    fn lists_can_show_only_apps() {
        let mut harness = harness(vec![full(0.0, programs()), full(1.0, programs())]);
        harness.state_mut().store.settings.activity = Tab::Usage;
        harness.run_steps(3);
        let all = harness.query_all_by_label_contains("alpha").count();
        assert!(all > 0);
        harness.get_by_label("Apps only").click();
        harness.run_steps(2);
        assert!(harness.state().store.settings.lists.usage_apps_only);
        assert!(!harness.state().store.settings.lists.connections_apps_only);
        assert_eq!(harness.query_all_by_label_contains("alpha").count(), 0);
        assert!(harness.query_all_by_label_contains("gamma").count() > 0);

        // The choice outlives a start, when nothing is known at first.
        let mut store = Store::open(None);
        store.settings.activity = Tab::Usage;
        store.settings.lists.usage_apps_only = true;
        let mut harness = harness_in(store, vec![empty()]);
        harness.run_steps(3);
        assert!(harness.state().store.settings.lists.usage_apps_only);
    }

    #[test]
    fn a_program_can_get_a_capture_rule() {
        let mut harness = harness(vec![full(0.0, programs())]);
        harness.run_steps(3);
        harness.get_by_label("alpha").click();
        harness.run();
        harness.get_by_label("More").click();
        harness.run();
        harness.get_by_label("Add auto capture rule…").click();
        // Scrolling there takes a moment.
        harness.run_steps(30);
        let preferences = harness.state().preferences.as_ref().unwrap();
        assert_eq!(preferences.section_shown(), Section::Captures);
        let field = harness.get_by_role_and_label(Role::TextInput, "Program");
        assert_eq!(field.accesskit_node().value().as_deref(), Some("alpha"));
        assert!(field.accesskit_node().is_focused() && !field.accesskit_node().is_disabled());
        assert!(
            field.rect().bottom() < harness.get_by_label("Save").rect().top(),
            "in view"
        );
        assert!(
            !harness.state().store.settings.monitoring.capture,
            "not before Save"
        );
    }

    #[test]
    #[cfg(windows)]
    fn connections_say_how_to_count_traffic() {
        let mut harness = harness(vec![full(0.0, programs())]);
        harness.get_by_label("Connections").click();
        harness.run_steps(3);
        harness.get_by_label("Traffic monitoring is off");
        assert!(harness.query_by_label("Receive/s").is_none());
        harness.get_by_label("Set up…").click();
        harness.run_steps(3);
        let preferences = harness.state_mut().preferences.take().unwrap();
        assert_eq!(preferences.section_shown(), Section::Service);
        harness.run();
        harness.get_by_label("Hide").click();
        harness.run_steps(2);
        assert!(
            harness
                .query_by_label("Traffic monitoring is off")
                .is_none()
        );
        assert!(harness.state().store.settings.lists.no_traffic_hint);
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn connections_have_columns_for_counted_traffic() {
        let mut own = process(7, "own.exe", 1.0);
        let pid = own.key.pid;
        own.usage.received = Some(2_000.0);
        let mut harness = harness(vec![full(0.0, vec![own.clone()]), full(1.0, vec![own])]);
        script_listening_connection(&mut harness, pid, "127.0.0.1:8080");
        harness.get_by_label("Connections").click();
        // The columns move when the list comes.
        wait(&mut harness, |harness| {
            harness.query_by_label("own.exe").is_some()
        });
        for column in ["Receive/s", "Send/s", "Received", "Sent", "TCP", "UDP"] {
            harness.get_by_label(column);
        }
        harness.get_by_label("Received").click();
        harness.run_steps(2);
        assert_eq!(harness.state().store.settings.lists.connection_sort, 3);
        let period = Role::ComboBox;
        harness
            .get_by_role_and_label(period, "Traffic period")
            .click();
        harness.run_steps(3);
        harness.get_by_label("Since start").click();
        harness.run_steps(3);
        assert_eq!(harness.state().store.settings.lists.traffic_minutes, 0);
        harness.get_by_label_contains("since the start");
        // What was saved has other columns, and an order of its own.
        harness
            .get_by_role_and_label(period, "Traffic period")
            .click();
        harness.run_steps(3);
        harness.get_by_label("Last 24 hours").click();
        harness.run_steps(3);
        harness.get_by_label("Share");
        assert!(harness.query_by_label("UDP").is_none());
        let lists = &harness.state().store.settings.lists;
        assert_eq!((lists.traffic_minutes, lists.connection_sort), (1_440, 3));
        harness
            .get_by_role_and_label(period, "Traffic period")
            .click();
        harness.run_steps(3);
        harness.get_by_label("Last 1 min").click();
        wait(&mut harness, |harness| {
            harness.query_by_label("own.exe").is_some()
        });
        harness.get_by_label("UDP");
        assert_eq!(harness.state().store.settings.lists.connection_sort, 3);
    }

    #[test]
    fn a_folder_for_incidents_is_used_at_once() {
        let (settings, incidents) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let store = Store::open(Some(settings.path().join("settings.toml")));
        let mut harness = harness_in(store, vec![full(0.0, vec![])]);
        let folder = |harness: &Harness<App>| harness.state().captures.folder.clone().unwrap();
        assert_eq!(folder(&harness), settings.path().join("captures"));
        harness.key_press_modifiers(Modifiers::COMMAND, Key::P);
        harness.run();
        harness.get_by_label("Automatic captures").click();
        harness.run();
        harness.get_by_label("Report options").click();
        let chosen = incidents.path().display().to_string();
        harness
            .state_mut()
            .preferences
            .as_mut()
            .unwrap()
            .choose_folder(&chosen);
        harness.run_steps(2);
        harness.get_by_label(&chosen);
        harness.get_by_label("Save").click();
        harness.run();
        assert_eq!(folder(&harness), incidents.path());
        let saved = resourcemon_monitor::saved::Saved::at(&settings.path().join("settings.toml"));
        assert_eq!(
            saved.unwrap().captures(),
            incidents.path(),
            "for the other programs too"
        );
    }

    #[test]
    fn readings_can_be_exported() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.key_press_modifiers(Modifiers::COMMAND, Key::E);
        harness.run();
        harness.get_by_label("Now");
        // The first is the tab behind the dialog.
        let usage = harness.query_all_by_role_and_label(Role::RadioButton, "Usage");
        usage.last().unwrap().click();
        harness.run();
        harness.get_by_label("This session");
        harness.get_by_label("Resource history").click();
        harness.run();
        harness.get_by_label("What the chart shows");
        harness.get_by_label("Export…");
        // Without a list there is nothing to save, and so no question where.
        harness.get_by_label("Processes now").click();
        harness.run();
        harness.state_mut().readings.processes = None;
        harness.get_by_label("Export…").click();
        harness.run();
        harness.get_by_label("This list is not available right now.");
        harness.get_by_label("Cancel").click();
        harness.run();
        assert!(harness.state().export.is_none());
    }

    #[test]
    fn a_layout_is_saved_applied_and_undone_from_the_view_menu() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        let view = |harness: &mut Harness<'_, App>, item: &str| {
            harness.get_by_label("View").click();
            harness.run();
            harness.get_by_label_contains(item).click_accesskit();
            harness.run();
        };
        let name = |harness: &mut Harness<'_, App>, text: &str| {
            harness
                .get_by_role_and_label(Role::TextInput, "Layout name")
                .type_text(text);
            harness.run();
        };
        harness.run();
        harness.state_mut().store.settings.activity = Tab::Usage;
        harness.state_mut().store.settings.gauge_side = GaugeSide::Bottom;
        view(&mut harness, "Save layout");
        name(&mut harness, "Work");
        harness.get_by_label("Save").click_accesskit();
        harness.run();
        assert!(!harness.state().layouts.is_open());
        assert_eq!(harness.state().store.settings.layouts[0].name, "Work");

        // A list that is open in Preferences keeps the new one when it is saved.
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        let stale = Settings {
            layouts: Vec::new(),
            ..app.store.settings.clone()
        };
        app.apply(&ctx, stale);
        assert_eq!(app.store.settings.layouts.len(), 1);

        view(&mut harness, "Reset layout");
        let settings = &harness.state().store.settings;
        assert_eq!(settings.activity, Tab::Processes);
        assert_eq!(settings.gauge_side, GaugeSide::Theme);
        assert_eq!(settings.layouts.len(), 1);

        harness.key_press_modifiers(Modifiers::COMMAND, Key::Num1);
        harness.run();
        let settings = &harness.state().store.settings;
        assert_eq!(settings.activity, Tab::Usage);
        assert_eq!(settings.gauge_side, GaugeSide::Bottom);

        // Neither a held key nor the same layout again takes away the way back.
        for repeat in [true, false] {
            harness.event(Event::Key {
                key: Key::Num1,
                physical_key: Some(Key::Num1),
                pressed: true,
                repeat,
                modifiers: Modifiers::COMMAND,
            });
            harness.run();
        }
        harness.state_mut().apply_saved(&ctx, 0);
        harness.state_mut().previous_layout(&ctx);
        let settings = &harness.state().store.settings;
        assert_eq!(settings.activity, Tab::Processes);

        // The same name replaces it, and says so.
        view(&mut harness, "Save layout");
        name(&mut harness, "work");
        harness.get_by_label("This replaces the saved layout with this name.");
        harness.get_by_label("Replace").click_accesskit();
        harness.run();
        assert_eq!(harness.state().store.settings.layouts.len(), 1);
        harness.key_press_modifiers(Modifiers::COMMAND, Key::Num1);
        harness.run();
        assert_eq!(harness.state().store.settings.activity, Tab::Processes);
    }

    #[test]
    fn a_layout_brings_its_theme_only_if_that_was_included() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run();
        let ctx = harness.ctx.clone();
        let theme = |harness: &mut Harness<'_, App>, theme| {
            let app = harness.state_mut();
            let mut after = app.store.settings.clone();
            after.theme = theme;
            app.change_look(&ctx, after);
        };
        theme(&mut harness, Theme::Reactor);
        // Another chart than the theme brings.
        harness.state_mut().store.settings.chart = ChartKind::Overlay;
        for (name, with) in [("Plain", false), ("Themed", true)] {
            harness.state_mut().save_layout(&ctx);
            harness.run();
            harness
                .get_by_role_and_label(Role::TextInput, "Layout name")
                .type_text(name);
            harness.run();
            if with {
                harness.get_by_label("Include the theme").click();
                harness.run();
            }
            harness.get_by_label("Save").click_accesskit();
            harness.run();
            // The next one begins without a name.
            harness.state_mut().reset_layout(&ctx);
        }
        theme(&mut harness, Theme::Copper);
        let app = harness.state_mut();
        app.open_preferences();
        app.apply_saved(&ctx, 0);
        assert_eq!(app.store.settings.theme, Theme::Copper);
        for _ in 0..2 {
            app.apply_saved(&ctx, 1);
            assert_eq!(app.store.settings.theme, Theme::Reactor);
            assert_eq!(app.store.settings.chart, ChartKind::Overlay);
        }
        app.previous_layout(&ctx);
        assert_eq!(app.store.settings.theme, Theme::Copper);
        app.previous_layout(&ctx);
        assert_eq!(app.store.settings.theme, Theme::Reactor);
        app.reset_layout(&ctx);
        assert_eq!(app.store.settings.theme, Theme::Reactor);
    }

    #[test]
    fn a_layout_brings_the_style_of_all_gauges() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run();
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        let look = |app: &App| (app.store.settings.gauges, app.store.settings.sync_gauges);
        let (synced, own) = ((Gauges::Bowl, true), (Gauges::Needle, false));
        let layouts = [synced, own].map(|(gauges, sync_gauges)| {
            let settings = Settings {
                gauges,
                sync_gauges,
                ..Default::default()
            };
            crate::layouts::SavedLayout::of(format!("{gauges:?}"), &settings)
        });
        // One from before layouts had the style.
        let old = toml::from_str("name = \"Old\"").unwrap();
        app.store.settings.layouts = layouts.into_iter().chain([old]).collect();
        let text = toml::to_string(&app.store.settings).unwrap();
        app.store.settings = toml::from_str(&text).unwrap();

        app.open_preferences();
        app.apply_saved(&ctx, 0);
        assert_eq!(look(app), synced);
        app.apply_saved(&ctx, 1);
        assert_eq!(look(app), own);
        app.apply_saved(&ctx, 2);
        assert_eq!(look(app), own);
        app.reset_layout(&ctx);
        assert_eq!(look(app), (Gauges::Theme, true));
        app.previous_layout(&ctx);
        assert_eq!(look(app), own);
        // Preferences that were open all the time do not take it back.
        harness.run();
        harness.get_by_label("Save").click();
        harness.run();
        assert_eq!(look(harness.state()), own);
    }

    #[test]
    fn a_layout_changes_the_view_from_the_menu() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run();
        let app = harness.state_mut();
        let compact = Settings {
            compact: true,
            on_top: true,
            ..app.store.settings.clone()
        };
        app.store.settings.layouts =
            vec![crate::layouts::SavedLayout::of("Corner".into(), &compact)];
        harness.get_by_label("View").click();
        harness.run();
        harness.get_by_label_contains("Apply layout").click();
        harness.run();
        harness.get_by_label_contains("Corner").click_accesskit();
        harness.run();
        let settings = &harness.state().store.settings;
        assert!(settings.compact && settings.on_top);
    }

    #[test]
    fn the_compact_strip_has_room_for_the_view_menu_and_all_layouts() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run();
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.store.settings.layouts = (1..=crate::layouts::MAX_LAYOUTS)
            .map(|at| crate::layouts::SavedLayout::of(format!("Mine {at}"), &Settings::default()))
            .collect();
        app.set_compact(&ctx, true);
        harness.run();
        harness.get_by_label("View").click();
        harness.run();
        let height = harness.state().compact_height.unwrap();
        let last = harness.get_by_label_contains("History").rect().bottom();
        assert!(last + 8.0 <= height, "{last} of {height}");
        harness.get_by_label_contains("Apply layout").click();
        harness.run();
        let first = harness.get_by_label_contains("Mine 1").rect().top();
        let last = harness.get_by_label("Previous layout").rect().bottom();
        // It moves up as far as it must.
        assert!(
            last - first + 24.0 <= height,
            "{first} to {last} of {height}"
        );
    }

    #[test]
    fn the_size_of_the_full_view_is_asked_for_after_its_limits() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run();
        let ctx = harness.ctx.clone();
        harness.state_mut().set_compact(&ctx, true);
        harness.run();
        harness.state_mut().set_compact(&ctx, false);
        harness.step();
        let commands = &harness.output().viewport_output[&egui::ViewportId::ROOT].commands;
        let mut sizes = commands.iter().filter(|command| {
            use ViewportCommand::{InnerSize, MaxInnerSize, MinInnerSize};
            matches!(command, InnerSize(_) | MinInnerSize(_) | MaxInnerSize(_))
        });
        assert_eq!(sizes.clone().count(), 3);
        assert!(matches!(
            sizes.next_back(),
            Some(ViewportCommand::InnerSize(_))
        ));
    }

    #[test]
    fn layouts_are_renamed_sorted_and_removed_only_with_save() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run();
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        let named = |name: &str| crate::layouts::SavedLayout::of(name.into(), &Settings::default());
        app.store.settings.layouts = ["One", "Two", "Three"].map(named).into();
        for (button, names) in [
            ("Cancel", vec!["One", "Two", "Three"]),
            ("Save", vec!["Three", "One"]),
        ] {
            harness.state_mut().manage_layouts(&ctx);
            harness.run();
            for change in ["Remove Two", "Move Three up"] {
                harness.get_by_label(change).click_accesskit();
                harness.run();
            }
            harness.get_by_label(button).click_accesskit();
            harness.run();
            let layouts = harness.state().store.settings.layouts.iter();
            let now: Vec<_> = layouts.map(|one| &*one.name).collect();
            assert_eq!(now, names, "{button}");
        }
    }

    #[test]
    fn the_menus_have_the_order_of_winmon() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        let growth = cfg!(windows).then_some("Memory growth");
        let tools = [Some("Hardware Info"), growth, Some("Performance tests")];
        let help = [
            "Guided tour",
            "Guide",
            "Keyboard shortcuts",
            "About ResourceMon",
        ];
        for (menu, items) in [
            ("Tools", tools.into_iter().flatten().collect::<Vec<_>>()),
            ("Help", help.to_vec()),
        ] {
            harness.get_by_label(menu).click();
            harness.run();
            let starts = |node: &egui_kittest::Node<'_>, item: &str| {
                let label = node.accesskit_node().label().unwrap_or_default();
                label
                    .split_whitespace()
                    .take(item.split(' ').count())
                    .eq(item.split(' '))
            };
            let below = harness.get_by_label(menu).rect().bottom();
            let place = |item: &str| {
                let nodes = harness.get_all_by_role(Role::Button);
                let mut found =
                    nodes.filter(|node| starts(node, item) && node.rect().top() >= below);
                found
                    .next()
                    .unwrap_or_else(|| panic!("{item}"))
                    .rect()
                    .top()
            };
            let places: Vec<f32> = items.iter().map(|item| place(item)).collect();
            assert!(places.is_sorted_by(|a, b| a < b), "{menu}: {places:?}");
            // Its only button is above the chart, and only while it is on.
            assert!(harness.query_by_label_contains("Ask AI").is_none());
            harness.key_press(Key::Escape);
            harness.run();
        }
    }

    #[test]
    fn a_menu_closes_after_a_choice_without_the_mouse() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        for (menu, item, other) in [
            ("Help", "Keyboard shortcuts", "About ResourceMon"),
            ("View", "Keep on top", "Full view"),
        ] {
            harness.get_by_label(menu).click_accesskit();
            harness.run();
            harness.get_by_label(other);
            harness.get_by_label(item).click_accesskit();
            harness.run();
            assert!(harness.query_by_label(other).is_none(), "{menu}");
        }
        assert!(harness.state().store.settings.on_top);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_menus_of_the_screen_do_what_those_of_the_window_do() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run();
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.follow_menu(&ctx, Command::Compact);
        assert!(app.store.settings.compact);
        // Exporting needs the whole window.
        app.follow_menu(&ctx, Command::Export);
        assert!(!app.store.settings.compact && app.export.is_some());
        app.export = None;
        app.follow_menu(&ctx, Command::OnTop);
        assert!(app.store.settings.on_top);
        app.follow_menu(&ctx, Command::OnTop);
        assert!(!app.store.settings.on_top);
        app.follow_menu(&ctx, Command::Tour(Topic::Charts));
        assert!(app.tour.take().is_some());
        for command in [
            Command::About,
            Command::Guide,
            Command::Hardware,
            Command::History,
            Command::Preferences,
            Command::Shortcuts,
            Command::Tests,
        ] {
            app.follow_menu(&ctx, command);
        }
        assert!(app.about.is_some() && app.guide.open && app.hardware.is_some());
        assert!(app.history.is_some() && app.preferences.is_some());
        assert!(app.shortcuts && app.tests.is_some());

        app.follow_menu(&ctx, Command::Compact);
        app.follow_menu(&ctx, Command::Full);
        assert!(!app.store.settings.compact);
        app.follow_menu(&ctx, Command::Arrange);
        assert!(app.arranging.is_some());
        app.store.settings.chart_minutes = 10;
        app.follow_menu(&ctx, Command::ResetLayout);
        assert!(app.arranging.is_none() && app.store.settings.chart_minutes == 2);
        app.follow_menu(&ctx, Command::PreviousLayout);
        assert_eq!(app.store.settings.chart_minutes, 10);
        app.follow_menu(&ctx, Command::ManageLayouts);
        assert!(app.layouts.is_open());
        let commands = told(Default::default(), |ctx| {
            app.follow_menu(ctx, Command::Quit);
        });
        assert!(commands.contains(&ViewportCommand::Close));
    }

    #[test]
    fn about_shows_the_licenses_and_says_when_there_are_no_logs() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.get_by_label("Help").click();
        harness.run();
        harness.get_by_label_contains("About ResourceMon").click();
        harness.run();
        harness.get_by_label(&format!("Version {}", env!("CARGO_PKG_VERSION")));
        // The settings of this test are in no folder, so nothing opens.
        harness.get_by_label("Open logs folder").click_accesskit();
        harness.run();
        harness.get_by_label_contains("The logs folder could not be opened.");
        harness
            .get_by_role_and_label(Role::Button, "Third-party licenses")
            .click_accesskit();
        harness.run();
        harness.get_by_label("Components used by ResourceMon retain their own licenses.");
        harness.state_mut().about = None;
        harness.run();
        assert!(harness.query_by_label_contains("Components used").is_none());
    }

    #[test]
    fn a_second_click_on_a_heading_does_not_turn_the_list_around() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.toml");
        std::fs::write(&file, "[lists]\nsort = \"memory\"\ndescending = false\n").unwrap();
        let store = Store::open(Some(file));
        assert_eq!(
            store.settings.lists.sort,
            resourcemon_core::SortKey::Memory,
            "it still loads"
        );
        let few = process(1, "alpha.exe", 1.0);
        let mut many = process(2, "beta.exe", 1.0);
        many.usage.threads = Some(900);
        let mut harness = harness_in(store, vec![full(0.0, vec![few, many])]);
        for (heading, first) in [("Threads", "beta.exe"), ("Process", "alpha.exe")] {
            for _ in 0..2 {
                harness.get_by_role_and_label(Role::Button, heading).click();
                harness.run();
                let top = |name| {
                    harness
                        .get_all_by_label_contains(name)
                        .next()
                        .unwrap()
                        .rect()
                        .top()
                };
                let alpha_first = top("alpha.exe") < top("beta.exe");
                assert_eq!(alpha_first, first == "alpha.exe", "{heading}");
            }
        }
    }

    #[test]
    fn every_tour_points_at_its_parts_and_leaves_the_window_as_it_was() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        let settings = &mut harness.state_mut().store.settings;
        settings.chart_collapsed = true;
        settings.show_chart(ChartKind::Temperature, Resource::Gpu);
        settings.activity = Tab::Usage;
        harness.run();
        for (topic, name) in Topic::ALL {
            harness.get_by_label("Help").click();
            harness.run();
            harness.get_by_label_contains("Guided tour").click();
            harness.run();
            let first = harness
                .get_by_label_contains("Start with the basics")
                .rect()
                .left();
            // Parts of the window have some of these names too.
            let items = harness.get_all_by_label(name);
            let away = |node: &egui_kittest::Node<'_>| (node.rect().left() - first).abs();
            let item = items.min_by(|a, b| away(a).total_cmp(&away(b)));
            // As a key does it, without the pointer over the menu.
            item.unwrap().click_accesskit();
            harness.run();
            assert!(
                harness.query_by_label("Start with the basics").is_none(),
                "closed"
            );
            let count = tour::steps(topic).len();
            for (index, step) in tour::steps(topic).iter().enumerate() {
                harness.get_by_label(&format!("{} of {count}", index + 1));
                let settings = &harness.state().store.settings;
                assert!(!settings.chart_collapsed);
                assert!(step.chart.is_none_or(|kind| kind == settings.chart));
                assert!(step.tab.is_none_or(|tab| tab == settings.activity));
                assert!(tour::found(&harness.ctx, step.place), "{:?}", step.place);
                let shown = harness.state().history.as_ref().map(|history| history.tab);
                assert_eq!(shown, step.history, "{name} {index}");
                let last = index + 1 == count;
                // The History window has a button with this name too.
                let progress = format!("{} of {count}", index + 1);
                let row = harness.get_by_label(&progress).rect().center();
                let buttons = harness.get_all_by_label(if last { "Finish" } else { "Next" });
                let away = |node: &egui_kittest::Node<'_>| (node.rect().center().y - row.y).abs();
                let button = buttons.min_by(|a, b| away(a).total_cmp(&away(b)));
                button.unwrap().click_accesskit();
                harness.run();
            }
            assert!(harness.state().history.is_none(), "{name}");
            assert!(harness.state().tour.is_none(), "{name}");
            let settings = &harness.state().store.settings;
            assert!(settings.chart_collapsed, "{name}");
            let chart = (settings.chart, settings.chart_focus, settings.activity);
            assert_eq!(
                chart,
                (ChartKind::Temperature, Resource::Gpu, Tab::Usage),
                "{name}"
            );
        }
    }

    #[test]
    fn a_tour_plays_until_someone_does_something() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run();
        // Each frame would add to the time, and lists that arrive meanwhile ask for more frames.
        let wait = |harness: &mut Harness<'_, App>, seconds: f64| {
            let then = harness.ctx.input(|input| input.time) + seconds;
            for _ in 0..4 {
                harness.input_mut().time = Some(then);
                harness.step();
            }
        };
        harness.state_mut().start_tour(Topic::Charts);
        wait(&mut harness, 0.0);
        harness.get_by_label("1 of 5");
        wait(&mut harness, 7.0);
        harness.get_by_label("1 of 5");
        wait(&mut harness, 5.0);
        harness.get_by_label("2 of 5");
        // The focus is on the card, so this is for its buttons.
        harness.key_press(Key::Home);
        harness.run();
        harness.get_by_label("Pause tour").click();
        harness.run();
        wait(&mut harness, 60.0);
        harness.get_by_label("2 of 5");
        harness.get_by_label("Play tour").click();
        harness.run();
        for step in ["3 of 5", "4 of 5"] {
            wait(&mut harness, 15.0);
            harness.get_by_label(step);
        }
        // Anywhere but on the card.
        let edge = egui::pos2(3.0, 300.0);
        harness.drag_at(edge);
        harness.drop_at(edge);
        harness.run();
        harness.get_by_label("Play tour").click();
        harness.run();
        wait(&mut harness, 15.0);
        harness.get_by_label("5 of 5");
        assert!(harness.query_by_label("Play tour").is_none(), "the end");
        wait(&mut harness, 60.0);
        harness.get_by_label("5 of 5");
    }

    #[test]
    fn a_tour_lets_one_try_gauges_and_practice_a_rule() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run();
        let rules = harness.state().store.settings.monitoring.rules.clone();
        let before = harness.state().store.settings.peak_minutes;
        assert_ne!(before, 5);
        // It takes over what the tour changes, as saving it would undo that.
        harness.state_mut().open_preferences();
        for (button, after) in [("Restore settings", before), ("Keep changes", 5)] {
            harness.state_mut().start_tour(Topic::Gauges);
            let tour = harness.state_mut().tour.as_mut().unwrap();
            (tour.moved, tour.step) = (true, 2);
            harness.run();
            let list =
                harness.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Gauge peak marker");
            list.click();
            harness.run();
            harness.get_by_label("5 minutes").click();
            harness.run();
            assert_eq!(harness.state().store.settings.peak_minutes, 5);
            harness.get_by_label("Finish").click();
            harness.run();
            harness.get_by_label("Keep the changes?");
            harness.get_by_label(button).click();
            harness.run();
            assert!(harness.state().tour.is_none());
            assert_eq!(harness.state().store.settings.peak_minutes, after);
        }
        harness.get_by_label("Save").click();
        harness.run();
        assert!(harness.state().preferences.is_none());
        assert_eq!(harness.state().store.settings.peak_minutes, 5);
        harness.state_mut().start_tour(Topic::Captures);
        harness.run();
        harness.get_by_label("Next").click();
        harness.run();
        assert!(harness.query_by_label("Pause tour").is_none(), "it waits");
        harness.get_by_label("CPU: 90%, for 10 s. Saves an incident.");
        let duration = harness.get_by_label("Duration of CPU");
        duration.focus();
        harness.key_press(Key::ArrowUp);
        harness.run();
        harness.get_by_label("CPU: 90%, for 11 s. Saves an incident.");
        harness.get_by_label("Close").click();
        harness.run();
        assert!(harness.state().tour.is_none(), "nothing to keep");
        assert_eq!(harness.state().store.settings.monitoring.rules, rules);
    }

    #[test]
    fn a_tour_leaves_an_open_history_window_as_it_was() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run();
        let ctx = harness.ctx.clone();
        let tab = |harness: &Harness<'_, App>| {
            let history = harness.state().history.as_ref();
            history.map(|history| history.tab)
        };
        harness.state_mut().open_history(&ctx);
        for escape in [true, false] {
            harness.state_mut().start_tour(Topic::History);
            let tour = harness.state_mut().tour.as_mut().unwrap();
            (tour.moved, tour.step) = (true, 3);
            harness.run();
            assert_eq!(tab(&harness), Some(history::Tab::Incidents));
            harness.get_by_label("4 of 4");
            if escape {
                // It ends the tour and not the window.
                harness.key_press(Key::Escape);
            } else {
                harness.get_by_label("Finish").click();
            }
            harness.run();
            assert!(harness.state().tour.is_none());
            assert_eq!(tab(&harness), Some(history::Tab::Detailed));
        }
    }

    #[test]
    fn a_tour_keeps_what_was_chosen_meanwhile() {
        let mut settings = Settings::default();
        let tour = Tour::new(Topic::Charts, &mut settings);
        settings.show_chart(ChartKind::TopProcesses, Resource::Cpu);
        tour.end(&mut settings);
        assert_eq!(settings.chart, ChartKind::TopProcesses);
    }

    #[test]
    fn a_program_can_be_watched() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.key_press_modifiers(Modifiers::COMMAND, Key::P);
        harness.run();
        harness.get_by_label("Automatic captures").click();
        harness.run();
        harness
            .get_by_role_and_label(Role::CheckBox, "Watch for problems")
            .click();
        harness.run();
        harness.get_by_label("Alerts").click();
        harness.run();
        // The second one replaces the first, which means the same program.
        for name in ["Backup", "backup.exe"] {
            harness.get_by_label("Program").focus();
            harness.run();
            harness.get_by_label("Program").type_text(name);
            harness.run();
            // It is below the visible part.
            harness.get_by_label("Add").click_accesskit();
            harness.run();
            harness.get_by_label(&format!("{name}: Program exit"));
        }
        assert!(harness.query_by_label("Backup: Program exit").is_none());
        harness.get_by_label("Save").click();
        harness.run();
        let settings = &harness.state().store.settings;
        let rule = settings.monitoring.rules.last().unwrap();
        assert!(settings.monitoring.capture && rule.on && rule.alert_only);
        assert_eq!(rule.program, "backup.exe");
        harness.get_by_label("Auto captures").click();
        harness.run();
        harness.get_by_label("The rules have not noticed anything yet.");
    }

    const LONG: &str = "/Volumes/Install ChatGPT and a longer name";

    fn with_a_long_name() -> Snapshot {
        let mut only = full(0.0, vec![]);
        only.system.disks = ["/", LONG]
            .map(|id| resourcemon_core::DiskSample {
                id: id.into(),
                name: id.into(),
                ..Default::default()
            })
            .into();
        only
    }

    #[test]
    fn the_long_name_of_a_disk_is_cut_beside_its_graph() {
        let mut harness = harness(vec![with_a_long_name()]);
        let settings = &mut harness.state_mut().store.settings;
        settings.show_chart(crate::chart::ChartKind::SmallMultiples, Resource::Cpu);
        harness.run_steps(3);
        let shapes = &harness.output().shapes;
        let names = shapes.iter().filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.elided && text.galley.text().contains(LONG) => {
                Some((text.visual_bounding_rect().left(), shape.clip_rect.left()))
            }
            _ => None,
        });
        let names: Vec<_> = names.collect();
        assert!(!names.is_empty());
        assert!(names.iter().all(|(name, edge)| name >= edge), "{names:?}");
    }

    #[test]
    fn the_long_name_of_a_disk_leaves_room_for_the_rest() {
        let mut harness = harness(vec![with_a_long_name()]);
        harness.state_mut().store.settings.monitoring.capture = true;
        harness.key_press_modifiers(Modifiers::COMMAND, Key::P);
        harness.run();
        // Before the list opens, as the window grows with it here. A real one does not.
        let edge = harness.get_by_label("Save").rect().right();
        harness.get_by_label("Automatic captures").click();
        harness.run();
        let title = harness.get_by_label("Only alert").rect();
        assert!(title.right() <= edge, "{title} is beyond {edge}");
        harness.get_by_label("Alerts").click();
        harness.run();
        // The last column there.
        let time = format!("Duration of Disk ({LONG}) free space");
        let time = harness.get_by_label(&time).rect();
        assert!(time.right() <= edge, "{time} is beyond {edge}");
    }

    #[cfg(windows)]
    #[test]
    fn services_and_addresses_can_be_watched() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        let monitoring = &mut harness.state_mut().store.settings.monitoring;
        (monitoring.capture, monitoring.probe) = (true, true);
        monitoring.probe_targets = vec!["192.0.2.1".into()];
        harness.key_press_modifiers(Modifiers::COMMAND, Key::P);
        harness.run();
        harness.get_by_label("Automatic captures").click();
        harness.run();
        for (part, kind) in [
            ("Alerts", "Service: stopped"),
            ("Apps, services and probes", "Address: no answer"),
        ] {
            harness.get_by_label(part).click();
            harness.run();
            // It is below the visible part, where its list would not open.
            harness
                .get_by_role_and_label(Role::ComboBox, "What to watch")
                .scroll_to_me();
            harness.run();
            harness
                .get_by_role_and_label(Role::ComboBox, "What to watch")
                .click();
            harness.run();
            // Only a click of the mouse closes the list.
            harness.get_by_label(kind).scroll_to_me();
            harness.run();
            harness.get_by_label(kind).click();
            harness.run();
            if kind.starts_with("Service") {
                harness.get_by_label("Service").focus();
                harness.run();
                harness.get_by_label("Service").type_text("Spooler");
                harness.run();
            }
            let right = |label| harness.get_by_label(label).rect().right();
            assert!(right("Add") <= right("Save"), "the row fits");
            harness.get_by_label("Add").click_accesskit();
            harness.run();
            // Each kind of rule is listed in its own part.
            for (rule, own) in [
                ("Spooler: Service stop", "Alerts"),
                ("192.0.2.1: No answer", "Apps, services and probes"),
            ] {
                assert_eq!(
                    harness.query_by_label(rule).is_some(),
                    own == part,
                    "{rule}"
                );
            }
        }
        harness.get_by_label("Save").click();
        harness.run();
        let rules = &harness.state().store.settings.monitoring.rules;
        let [.., service, address] = &rules[..] else {
            panic!("{rules:?}");
        };
        assert!(service.alert_only && !address.alert_only);
        assert_eq!((&*address.program, address.seconds), ("192.0.2.1", 3));
    }

    /// What the window is told when `run` finds it like this.
    fn told(
        viewport: egui::ViewportInfo,
        run: impl FnOnce(&egui::Context),
    ) -> Vec<ViewportCommand> {
        let ctx = egui::Context::default();
        let mut input = egui::RawInput::default();
        input.viewports.insert(egui::ViewportId::ROOT, viewport);
        ctx.begin_pass(input);
        run(&ctx);
        let mut output = ctx.end_pass();
        output.textures_delta.clear();
        let mut commands = output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .clone();
        // egui itself sends this one first.
        commands.retain(|command| !matches!(command, ViewportCommand::SetTheme(_)));
        commands
    }

    #[test]
    fn a_minimized_window_that_is_opened_again_comes_back() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        let app = harness.state_mut();
        let ctx = egui::Context::default();
        ctx.begin_pass(egui::RawInput::default());
        app.open_hardware(&ctx);
        app.open_hardware(&ctx);
        // Commands reach only a window that is shown in the same frame.
        ctx.set_embed_viewports(false);
        ctx.show_viewport_deferred(HardwareWindow::id(), Default::default(), |_, _| {});
        let mut output = ctx.end_pass();
        output.textures_delta.clear();
        assert_eq!(
            output.viewport_output[&HardwareWindow::id()].commands,
            [ViewportCommand::Minimized(false), ViewportCommand::Focus]
        );
    }

    /// What needs a real window is left out without one, and the rest still happens.
    #[test]
    fn a_frame_without_a_window_is_followed() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        let app = harness.state_mut();
        let frame = eframe::Frame::_new_kittest();
        let window = |minimized| egui::ViewportInfo {
            minimized: Some(minimized),
            ..Default::default()
        };
        app.store.settings.to_tray = true;
        let commands = told(window(true), |ctx| app.follow_tray(ctx, &frame));
        assert_eq!(commands, [], "without an icon nobody could bring it back");
        assert_eq!(app.presence, Presence::Shown);
        app.presence = Presence::Returning;
        told(window(false), |ctx| app.follow_tray(ctx, &frame));
        assert_eq!(app.presence, Presence::Shown);

        app.backdrop = None;
        for dark in [true, true, false] {
            app.set_backdrop(dark, 1, &frame);
            assert_eq!(app.backdrop, Some((app.store.settings.theme, dark)));
        }
    }

    #[test]
    fn the_notification_area_hides_and_shows_the_window() {
        use ViewportCommand::{Close, Minimized, Visible};
        use tray::Event::{Exit, Show, Toggle};
        let mut harness = harness(vec![full(0.0, vec![])]);
        let app = harness.state_mut();
        let window = |minimized, focused| egui::ViewportInfo {
            minimized: Some(minimized),
            focused: Some(focused),
            ..Default::default()
        };
        let follow = |app: &mut App, window, events: &[tray::Event], icon| {
            let mut returned = false;
            let commands = told(window, |ctx| {
                returned = app.follow_events(ctx, events, icon)
            });
            (commands, returned)
        };
        app.store.settings.to_tray = true;
        let (commands, _) = follow(app, window(true, false), &[], false);
        assert_eq!(commands, [], "without an icon nobody could bring it back");
        app.store.settings.to_tray = false;
        assert_eq!(follow(app, window(true, false), &[], true).0, []);
        app.store.settings.to_tray = true;
        let (commands, _) = follow(app, window(true, false), &[], true);
        assert_eq!(commands, [Visible(false)]);
        assert_eq!(app.presence, Presence::Hidden);

        let (commands, returned) = follow(app, window(true, false), &[Toggle], true);
        assert!(commands.starts_with(&[Visible(true), Minimized(false)]));
        assert_eq!((app.presence, returned), (Presence::Returning, false));
        let (_, returned) = follow(app, window(true, false), &[], true);
        assert!(!returned, "it is still minimized");
        let (_, returned) = follow(app, window(false, false), &[], true);
        assert_eq!((app.presence, returned), (Presence::Shown, true));

        let (commands, _) = follow(app, window(false, true), &[Toggle], true);
        assert_eq!(commands, [Minimized(true)], "it was in front");
        let (commands, _) = follow(app, window(false, false), &[Toggle], true);
        assert_eq!(commands, [Minimized(true)], "it was in front until now");
        app.lost_focus -= 1.0;
        let (commands, _) = follow(app, window(false, false), &[Toggle], true);
        assert!(commands.contains(&Visible(true)), "it was behind another");
        let (commands, _) = follow(app, window(false, false), &[Show], true);
        assert!(commands.contains(&Visible(true)));
        assert_eq!(follow(app, window(false, true), &[Exit], true).0, [Close]);
    }

    #[test]
    fn a_hidden_window_comes_back_to_ask_before_it_closes() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        let app = harness.state_mut();
        let closing = || egui::ViewportInfo {
            events: vec![egui::ViewportEvent::Close],
            ..Default::default()
        };
        let commands = told(closing(), |ctx| {
            app.follow_events(ctx, &[], true);
        });
        assert_eq!(commands, [], "nothing keeps it open");
        // No process has this ID, so nothing can be resumed by mistake.
        let nobody = ProcessKey { pid: 1, started: 1 };
        app.process_page.controls = crate::control::Controls::holding(nobody);
        app.presence = Presence::Hidden;
        app.store.settings.compact = true;
        let commands = told(closing(), |ctx| {
            app.follow_events(ctx, &[], true);
        });
        assert!(commands.contains(&ViewportCommand::CancelClose));
        assert!(commands.contains(&ViewportCommand::Visible(true)));
        assert!(!app.store.settings.compact, "the question needs room");
    }

    #[test]
    fn other_windows_are_drawn_while_this_one_is_hidden() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run();
        let app = harness.state_mut();
        app.around.contrast = resourcemon_collectors::high_contrast();
        let drawn = [ViewportCommand::RequestPaintWhileHidden];
        let received = |app: &mut App| told(Default::default(), |ctx| app.received(ctx));
        app.guide.open = true;
        assert_eq!(received(app), [], "it is not hidden");
        app.presence = Presence::Hidden;
        assert_eq!(received(app), drawn);
        app.guide.open = false;
        assert_eq!(received(app), [], "there is no other window");
        app.open_preferences();
        assert_eq!(received(app), drawn);
    }

    #[test]
    fn only_a_size_chosen_by_hand_is_remembered() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        let app = harness.state_mut();
        let window = |width: f32, height: f32| egui::ViewportInfo {
            inner_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(width, height),
            )),
            outer_rect: Some(egui::Rect::from_min_size(
                egui::pos2(30.4, 50.0),
                Vec2::ZERO,
            )),
            ..Default::default()
        };
        told(window(900.0, 700.0), |ctx| app.remember_place(ctx));
        assert_eq!(app.store.settings.window, [900.0, 700.0]);
        assert_eq!(
            app.store.settings.position,
            cfg!(windows).then_some([30, 50])
        );
        for other in [
            window(10.0, 700.0),
            window(900.0, 10.0),
            egui::ViewportInfo {
                maximized: Some(true),
                ..window(2_000.0, 1_000.0)
            },
        ] {
            told(other, |ctx| app.remember_place(ctx));
            assert_eq!(app.store.settings.window, [900.0, 700.0]);
        }
        app.store.settings.compact = true;
        told(window(800.0, 100.0), |ctx| app.remember_place(ctx));
        assert_eq!(app.store.settings.compact_width, 800.0);
        assert_eq!(app.store.settings.window, [900.0, 700.0]);
        app.changing_until = f64::MAX;
        told(window(850.0, 100.0), |ctx| app.remember_place(ctx));
        assert_eq!(
            app.store.settings.compact_width, 800.0,
            "the app is changing it"
        );
        app.changing_until = 0.0;
        told(window(200.0, 700.0), |ctx| app.remember_place(ctx));
        assert_eq!(app.store.settings.compact_width, 800.0, "a column");
    }

    #[test]
    fn a_zoom_changes_no_saved_size_and_fits_the_compact_window_again() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        let app = harness.state_mut();
        app.store.settings.window = [900.0, 750.0];
        let ctx = egui::Context::default();
        ctx.set_zoom_factor(1.5);
        let look = |app: &mut App, run: &dyn Fn(&mut App, &egui::Context)| {
            let mut input = egui::RawInput::default();
            let window = egui::ViewportInfo {
                inner_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(600.0, 500.0),
                )),
                ..Default::default()
            };
            input.viewports.insert(egui::ViewportId::ROOT, window);
            ctx.begin_pass(input);
            run(app, &ctx);
            let mut output = ctx.end_pass();
            output.textures_delta.clear();
            output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .clone()
        };
        look(app, &|app, ctx| {
            app.compact_height = Some(90.0);
            app.store.settings.window = [1.0, 1.0];
            app.remember_place(ctx);
        });
        assert_eq!(app.store.settings.window, [1.0, 1.0], "it is the old size");
        assert_eq!(app.compact_height, None);
        look(app, &|app, ctx| app.remember_place(ctx));
        assert_eq!(app.store.settings.window, [900.0, 750.0]);
        app.store.settings.compact = true;
        app.store.settings.compact_width = 900.0;
        let commands = look(app, &|app, ctx| app.fit_compact(ctx, 90.0, false));
        let wide = |command: &ViewportCommand| matches!(command, ViewportCommand::InnerSize(size) if size.x == 600.0);
        assert!(commands.iter().any(wide), "{commands:?}");
    }

    #[test]
    fn a_stopped_collector_is_reported() {
        struct Broken;
        impl Collector for Broken {
            fn collect(&mut self) -> Snapshot {
                panic!("requested failure");
            }
        }
        let (notify, notified) = mpsc::channel();
        let sampler = Sampler::start(
            Duration::from_secs(1),
            || Broken,
            move || {
                let _ = notify.send(());
            },
        )
        .unwrap();
        notified.recv_timeout(Duration::from_secs(10)).unwrap();
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.state_mut().sampler = sampler;
        harness.run_steps(2);
        harness.get_by_label_contains("Collection stopped");
    }
    /// `cargo test --release -p resourcemon-desktop -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement, only meaningful in a release build on a quiet machine"]
    fn cost_of_drawing_the_largest_amounts() {
        let processes: Vec<_> = (0..5_000)
            .map(|pid| process(pid, &format!("process-{}", pid % 700), (pid % 97) as f32))
            .collect();
        let mut harness = harness(vec![full(0.0, processes.clone())]);
        let apps = Apps::new(&processes);
        let state = harness.state_mut();
        state.readings.history.set_span(Duration::from_secs(3_600));
        for index in 1..=7_200 {
            let mut sample = full(f64::from(index) * 0.5, vec![]).system;
            sample.cpu.total = Some((index % 100) as f32);
            sample.cpu.logical = vec![50.0; 32];
            sample.apps = apps.clone();
            state
                .readings
                .history
                .push(sample, Duration::from_millis(500));
        }
        harness
            .state_mut()
            .store
            .settings
            .monitoring
            .history_minutes = 60;
        harness.state_mut().store.settings.chart_minutes = 60;
        harness.state_mut().choose_devices();
        for (gauges, name) in Gauges::ALL {
            harness.state_mut().store.settings.gauges = gauges;
            harness.run_steps(3);
            let started = std::time::Instant::now();
            for _ in 0..50 {
                // As when a new snapshot arrives, which also sorts the processes again.
                harness.state_mut().process_page.invalidate();
                harness.step();
            }
            println!("gauges {name}: {:.2?} a frame", started.elapsed() / 50);
        }
        for theme in [
            Theme::Dark,
            Theme::Orbital,
            Theme::Synapse,
            Theme::Reactor,
            Theme::Airlock,
            Theme::Helix,
            Theme::Photon,
            Theme::Lcars,
            Theme::Phosphor,
            Theme::Singularity,
            Theme::Corona,
            Theme::SolarStorm,
        ] {
            let settings = &mut harness.state_mut().store.settings;
            (settings.theme, settings.gauges) = (theme, Gauges::Theme);
            let settings = settings.clone();
            theme::select(&harness.ctx, &settings, &Surroundings::default());
            harness.run_steps(3);
            let started = std::time::Instant::now();
            harness.run_steps(50);
            println!(
                "theme {}: {:.2?} a frame",
                theme.name(),
                started.elapsed() / 50
            );
        }
        for view in ["Grouped", "Tree", "Individual"] {
            harness.get_by_label(view).click();
            harness.run_steps(3);
            let started = std::time::Instant::now();
            for _ in 0..50 {
                harness.state_mut().process_page.invalidate();
                harness.step();
            }
            println!("processes {view}: {:.2?} a frame", started.elapsed() / 50);
        }
        for (kind, name, _) in ChartKind::ALL {
            harness.state_mut().store.settings.chart = kind;
            harness.run_steps(3);
            let started = std::time::Instant::now();
            harness.run_steps(30);
            println!("chart {name}: {:.2?} a frame", started.elapsed() / 30);
        }
        let started = std::time::Instant::now();
        let ctx = harness.ctx.clone();
        harness.state_mut().open_history(&ctx);
        println!("history opens: {:.2?}", started.elapsed());
        harness.run_steps(3);
        let started = std::time::Instant::now();
        harness.run_steps(30);
        println!("history: {:.2?} a frame", started.elapsed() / 30);
        let started = std::time::Instant::now();
        harness.get_by_label("Next").click();
        harness.step();
        println!("history, another moment: {:.2?}", started.elapsed());
    }

    #[test]
    fn a_chart_of_one_resource_is_chosen_from_the_list() {
        let mut harness = harness(vec![full(1.0, Vec::new())]);
        harness.run_steps(3);
        assert_ne!(harness.state().store.settings.chart, ChartKind::Focus);
        harness.get_by_label("Chart type").click();
        harness.run_steps(3);
        harness.get_by_label("Focus: Memory").click();
        harness.run_steps(3);
        let settings = &harness.state().store.settings;
        assert_eq!(settings.chart, ChartKind::Focus);
        assert_eq!(settings.chart_focus, Resource::Memory);
    }

    #[test]
    fn instrument_history_fits_at_high_dpi_and_can_return_to_the_standard_chart() {
        let mut harness = harness(vec![full(1.0, Vec::new()), full(2.0, Vec::new())]);
        harness.set_pixels_per_point(2.0);
        for theme in [Theme::Synapse, Theme::Reactor] {
            let ctx = harness.ctx.clone();
            let app = harness.state_mut();
            app.store.settings.activity_collapsed = true;
            let mut settings = app.store.settings.clone();
            settings.theme = theme;
            settings.instrument_motion = false;
            app.apply(&ctx, settings);
            for size in [vec2(600.0, 480.0), vec2(1100.0, 640.0)] {
                harness.set_size(size);
                harness.run_steps(3);
                let history = harness.get_by_label_contains("Chart of the last").rect();
                let pause = harness.get_by_label("Pause view").rect();
                assert!(pause.top() >= history.bottom(), "{theme:?} at {size:?}");
            }
        }
        harness.get_by_label("Chart type").click();
        harness.run_steps(3);
        harness.get_by_label("Focus: Memory").click();
        harness.run_steps(3);
        assert_eq!(harness.state().store.settings.chart, ChartKind::Focus);
        assert!(
            harness
                .query_by_label_contains("2 min: Load dial")
                .is_none()
        );
        harness.get_by_label("Chart type").click();
        harness.run_steps(3);
        let ends = ["Overlay", "Focus: GPU"].map(|name| harness.get_by_label(name).rect());
        assert!(
            ends[1].bottom() - ends[0].top() < 380.0,
            "the list scrolls: {ends:?}"
        );
        harness.get_by_label("Load dial").click();
        harness.run_steps(3);
        assert!(
            harness
                .query_by_label_contains("2 min: Load dial")
                .is_some()
        );
    }

    #[test]
    fn an_instrument_view_shows_the_moment_that_is_clicked_and_no_title() {
        for theme in [Theme::Synapse, Theme::Reactor] {
            let at = |elapsed: u32| {
                let mut snapshot = full(elapsed.into(), Vec::new());
                snapshot.system.cpu.total = Some(10.0 + elapsed as f32 / 2.0);
                snapshot
            };
            let mut harness = harness(vec![at(0)]);
            let ctx = harness.ctx.clone();
            let app = harness.state_mut();
            let mut settings = app.store.settings.clone();
            (settings.theme, settings.activity_collapsed) = (theme, true);
            settings.instrument_motion = false;
            app.apply(&ctx, settings);
            for elapsed in 1..120 {
                let history = &mut app.readings.history;
                history.push(at(elapsed).system, Duration::from_secs(1));
            }
            harness.set_size(vec2(1100.0, 640.0));
            harness.run_steps(3);
            let area = harness.get_by_label_contains("Chart of the last").rect();
            // On the scale of Reactor's dial, and half way in both.
            let pos = area.center() - vec2(0.0, 0.3 * area.height());
            harness.input_mut().events.push(Event::PointerMoved(pos));
            harness.run_steps(2);
            for pressed in [true, false] {
                harness.input_mut().events.push(Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                });
                harness.run_steps(2);
            }
            let chosen = harness.state().review.selected().expect("a moment");
            assert!((40.0..80.0).contains(&chosen), "{theme:?}: {chosen}");
            let shown = |wanted: &str| {
                let shapes = harness.output().shapes.iter();
                let texts = shapes.filter(|shape| {
                    matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == wanted)
                });
                texts.count()
            };
            let cpu = crate::format::percent(Some(10.0 + chosen as f32 / 2.0));
            // In the middle, and beside the ribbon of Synapse.
            let places = if theme == Theme::Synapse { 2 } else { 1 };
            assert_eq!(shown(&cpu), places, "{theme:?}: {cpu}");
            let chart = harness.state().store.settings.chart;
            assert_eq!(Some(chart), theme.chart());
            assert_eq!(shown(chart.name()), 1, "only in the list of charts");
            harness.get_by_label_contains("Chart of the last").focus();
            harness.run_steps(2);
            let mut before = chosen;
            for key in [Key::ArrowLeft, Key::ArrowLeft, Key::Home] {
                harness.key_press(key);
                harness.run_steps(2);
                let now = harness.state().review.selected().expect("a moment");
                assert!(now < before, "{theme:?}: {key:?} from {before} to {now}");
                before = now;
            }
            assert!(before < 3.0, "{theme:?}: {before}");
        }
    }

    #[test]
    fn the_sensors_beside_reactor_choose_a_moment_too_and_leave_with_their_readings() {
        for sensors in [true, false] {
            let at = |elapsed: u32| {
                let mut snapshot = full(elapsed.into(), Vec::new());
                if !sensors {
                    let cpu = &mut snapshot.system.cpu;
                    (cpu.temperature, cpu.power) = (None, None);
                }
                snapshot
            };
            let mut harness = harness(vec![at(0)]);
            let ctx = harness.ctx.clone();
            let app = harness.state_mut();
            app.store.settings.activity_collapsed = true;
            let mut settings = app.store.settings.clone();
            settings.theme = Theme::Reactor;
            settings.instrument_motion = false;
            app.apply(&ctx, settings);
            for elapsed in 1..=120 {
                let history = &mut app.readings.history;
                history.push(at(elapsed).system, Duration::from_secs(1));
            }
            harness.set_size(vec2(1100.0, 640.0));
            harness.run_steps(3);
            let shown = |harness: &Harness<'static, App>, wanted: &str| {
                harness.output().shapes.iter().any(|shape| {
                    matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == wanted)
                })
            };
            assert_eq!(shown(&harness, "CPU temperature"), sensors);
            assert_eq!(shown(&harness, "CPU power"), sensors);
            let area = harness.get_by_label_contains("Chart of the last").rect();
            let pos = area.left_center() + vec2(10.0, -20.0);
            harness.input_mut().events.push(Event::PointerMoved(pos));
            harness.run_steps(2);
            for pressed in [true, false] {
                harness.input_mut().events.push(Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                });
                harness.run_steps(2);
            }
            let chosen = harness.state().review.selected();
            assert_eq!(chosen.is_some_and(|at| at < 5.0), sensors, "{chosen:?}");
        }
    }

    #[test]
    fn the_buttons_above_the_chart_open_what_they_name() {
        let press = |harness: &mut Harness<'static, App>, name: &str| {
            let chart = harness.get_by_label("Chart type").rect();
            let beside = |y: f32| (y - chart.center().y).abs() < 10.0;
            harness
                .query_all_by_label(name)
                .find(|button| beside(button.rect().center().y))
                .expect(name)
                .click();
            harness.run_steps(3);
        };
        let new = || {
            let mut harness = harness(vec![full(1.0, Vec::new())]);
            harness.run_steps(3);
            harness
        };
        let mut history = new();
        press(&mut history, "History");
        assert!(history.state().history.is_some());

        let mut ask = new();
        ask.state_mut().store.settings.ask.on = true;
        ask.run_steps(3);
        press(&mut ask, "Ask AI");
        assert!(ask.state().ask.open);

        let mut rules = new();
        press(&mut rules, "Auto captures");
        rules.get_by_label("Choose what is captured…").click();
        rules.run_steps(3);
        assert!(rules.state().preferences.is_some());

        let mut incident = new();
        let mut rule = resourcemon_core::Rule::new(resourcemon_core::Metric::Cpu, 10.0, 1);
        (rule.on, rule.alert_only) = (true, true);
        let settings = resourcemon_monitor::Monitoring {
            capture: true,
            rules: vec![rule],
            ..Default::default()
        };
        let captures = &mut incident.state_mut().captures;
        *captures = Captures::new(None, &settings);
        let mut sample = SystemSample {
            elapsed: 100.0,
            ..Default::default()
        };
        sample.cpu.total = Some(50.0);
        let (info, devices) = (SystemInfo::default(), Devices::default());
        captures.observe(&sample, None, &info, &devices, &settings);
        captures.notes[0].outcome =
            resourcemon_monitor::captures::Outcome::Saved("none.rmon".into());
        incident.run_steps(3);
        press(&mut incident, "Auto captures");
        incident.get_by_label_contains("(saved)").click();
        incident.run_steps(3);
        assert!(incident.state().history.is_some());
    }

    #[test]
    fn the_log_and_saved_incidents_lead_to_each_other() {
        let folder = tempfile::tempdir().unwrap();
        let mut store = Store::open(Some(folder.path().join("settings.toml")));
        store.settings.log = true;
        let mut harness = harness_in(store, vec![full(0.0, vec![])]);
        harness.run_steps(3);
        fill(&mut harness);
        let app = harness.state_mut();
        let path = app.captures.folder.clone().unwrap().join("a.rmincident");
        let samples: Vec<SystemSample> = app.readings.history.samples().cloned().collect();
        let header = resourcemon_storage::Header {
            saved: samples[3].time,
            reason: "Test reason".into(),
            ..Default::default()
        };
        // As another program does it.
        header.save(&path, &samples).unwrap();
        let latest = samples.last().unwrap();
        const LINE: &str = "Test reason, Open incident";
        let ctx = harness.ctx.clone();
        for _ in 0..500 {
            let app = harness.state_mut();
            let folder = path.parent().unwrap();
            app.finder.look(&ctx, &mut app.log, folder, latest, true);
            harness.run_steps(1);
            if harness.query_by_label_contains(LINE).is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        harness.get_by_label_contains(LINE).click();
        wait(&mut harness, |app| {
            app.query_by_label_contains("a.rmincident: Test reason")
                .is_some()
        });

        harness.state_mut().store.settings.log = false;
        harness.get_by_label("Saved incidents").click();
        wait(&mut harness, |app| {
            app.query_by_label("Show in log").is_some()
        });
        harness.get_by_label("Show in log").click();
        harness.run_steps(4);
        assert!(harness.state().store.settings.log);
        assert!(harness.get_by_label_contains(LINE).is_focused());
    }

    /// Two minutes of readings, which the log hears of too.
    fn logged() -> Harness<'static, App> {
        let mut harness = harness(vec![full(0.0, Vec::new())]);
        harness.run_steps(3);
        fill(&mut harness);
        let App {
            readings,
            log,
            devices,
            captures,
            store,
            ..
        } = harness.state_mut();
        for sample in readings.history.samples() {
            let settings = &store.settings;
            log.observe(
                sample,
                devices,
                &[],
                captures,
                &settings.monitoring,
                &settings.log_options,
            );
        }
        harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::L);
        harness.run_steps(4);
        harness
    }

    const EDGE: &str = "Resize the log";

    #[test]
    fn each_height_of_the_log_ends_where_its_name_says() {
        let mut harness = logged();
        let edge = |harness: &Harness<'static, App>| harness.get_by_label(EDGE).rect();
        let top = |harness: &Harness<'static, App>, name| harness.get_by_label(name).rect().top();
        let splitter = "Resize the chart and the activity panel";
        // The tests have a margin around the window.
        let right = harness.ctx.content_rect().right() - 8.0;
        // At first, it is beside the gauges and the chart.
        let end = edge(&harness).bottom() - top(&harness, splitter);
        assert!(end.abs() < 0.1, "{end}");
        assert!(edge(&harness).top() < top(&harness, "Chart type") - 90.0);
        assert!((right - edge(&harness).center().x - 400.0).abs() < 1.0);

        harness.get_by_label("As high as the gauges").click();
        harness.run_steps(4);
        let log = edge(&harness);
        assert!(log.bottom() < top(&harness, "Chart type"), "{log:?}");
        assert!(log.height() > 90.0, "{log:?}");
        // The chart has the whole width again.
        let hide = harness.get_by_label("Hide chart").rect();
        assert!(right - hide.right() < 20.0, "{hide:?}");
        assert!(harness.query_all_by_label_contains(", CPU ").count() >= 3);

        harness.get_by_label("As high as the window").click();
        harness.run_steps(4);
        assert!(harness.query_by_label(EDGE).is_none());
        harness.get_by_label("Log: Close").click();
        harness.run_steps(3);
        assert!(!harness.state().store.settings.log);
        assert!(harness.query_by_label("Log: Close").is_none());
    }

    #[test]
    fn the_edge_of_the_log_sets_its_width_as_far_as_the_gauges_have_room() {
        let mut harness = logged();
        let width = |harness: &Harness<'static, App>| harness.state().store.settings.log_width;
        harness.get_by_label(EDGE).focus();
        harness.run_steps(2);
        harness.key_press(Key::ArrowRight);
        harness.run_steps(3);
        assert_eq!(width(&harness), 390.0);
        let edge = harness.get_by_label(EDGE).rect().center();
        harness.drag_at(edge);
        harness.run_steps(2);
        harness.hover_at(edge - vec2(900.0, 0.0));
        harness.run_steps(2);
        harness.drop_at(edge - vec2(900.0, 0.0));
        harness.run_steps(3);
        // The window has 1,084 points without the margin of the tests, and the gauges keep 600.
        assert_eq!(width(&harness), 484.0);
        // A narrower window takes from it only as long as it is narrow.
        harness.set_size(vec2(1_000.0, 900.0));
        harness.run_steps(4);
        assert_eq!(harness.state().log_place.unwrap().width, 384.0);
        assert_eq!(width(&harness), 484.0);
    }

    #[test]
    fn a_log_without_room_for_its_height_has_the_next_higher() {
        let mut harness = logged();
        harness.set_size(vec2(1_400.0, 900.0));
        let height = |harness: &Harness<'static, App>| harness.state().log_place.unwrap().height;
        let settings = &mut harness.state_mut().store.settings;
        settings.log_height = LogHeight::Gauges;
        settings.gauge_side = GaugeSide::Left;
        harness.run_steps(4);
        assert_eq!(height(&harness), LogHeight::Chart);
        let button = harness.get_by_label("As high as the gauges");
        assert!(button.accesskit_node().is_disabled());
        // Beside a closed chart there is no height either.
        harness.state_mut().store.settings.chart_collapsed = true;
        harness.run_steps(4);
        assert_eq!(height(&harness), LogHeight::Window);
        let settings = &mut harness.state_mut().store.settings;
        assert_eq!(settings.log_height, LogHeight::Gauges, "it stays chosen");
        settings.gauge_side = GaugeSide::Top;
        harness.run_steps(4);
        assert_eq!(height(&harness), LogHeight::Gauges);
    }

    #[test]
    fn the_log_and_ask_ai_show_together() {
        let mut harness = logged();
        harness.set_size(vec2(1_600.0, 900.0));
        harness.state_mut().store.settings.ask.on = true;
        let ctx = harness.ctx.clone();
        harness.state_mut().toggle_ask(&ctx);
        harness.run_steps(4);
        let close = |harness: &Harness<'static, App>, name: &str| {
            harness.get_by_label(&format!("{name}: Close")).rect()
        };
        assert!(close(&harness, "Log").right() < close(&harness, "Ask AI").left());
        harness.get_by_label("As high as the window").click();
        harness.run_steps(4);
        let [log, ask] = ["Log", "Ask AI"].map(|name| close(&harness, name));
        assert!(log.top() > ask.bottom() + 200.0, "{log:?} {ask:?}");
        assert_eq!(log.right(), ask.right());
        // Without room for both beside the dashboard, the log is also there.
        harness.state_mut().store.settings.log_height = LogHeight::Gauges;
        harness.set_size(vec2(1_100.0, 900.0));
        harness.run_steps(4);
        let place = harness.state().log_place.unwrap();
        assert_eq!(place.height, LogHeight::Window);
        assert!(close(&harness, "Log").top() > close(&harness, "Ask AI").bottom());

        // Where Ask AI has the whole window, the keys of the log bring the dashboard back.
        harness.set_size(vec2(800.0, 900.0));
        harness.run_steps(4);
        assert!(harness.query_by_label("Chart type").is_none());
        harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::L);
        harness.run_steps(4);
        harness.get_by_label("Chart type");
        assert!(harness.state().store.settings.log);
    }

    #[test]
    fn the_log_leaves_room_in_every_kind_of_theme_with_the_gauges_at_every_side() {
        use GaugeSide::{Both, Bottom, Left, Right, Top};
        let mut harness = logged();
        let ctx = harness.ctx.clone();
        // One for each kind of frames, and the bank of columns.
        for theme in [
            Theme::Dark,
            Theme::Orbital,
            Theme::Helix,
            Theme::Lcars,
            Theme::Studio84,
            Theme::QuantumColumns,
        ] {
            let mut settings = harness.state().store.settings.clone();
            settings.change_theme(theme);
            harness.state_mut().change_look(&ctx, settings);
            for side in [GaugeSide::Theme, Top, Bottom, Left, Right, Both] {
                for (height, _) in LogHeight::ALL {
                    for size in [vec2(900.0, 560.0), vec2(1_260.0, 860.0)] {
                        let settings = &mut harness.state_mut().store.settings;
                        settings.gauge_side = side;
                        settings.log_height = height;
                        harness.set_size(size);
                        harness.run_steps(4);
                        let about = format!("{theme:?} {side:?} {height:?} {size}");
                        let place = harness.state().log_place.expect(&about);
                        let window = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
                        let close = harness.get_by_label("Log: Close").rect();
                        assert!(window.contains_rect(close), "{about}: {close:?}");
                        // Its buttons and those of the chart are not above each other.
                        let chart = harness.query_by_label("Hide chart");
                        let chart = chart.or_else(|| harness.query_by_label("Show chart"));
                        let chart = chart.expect(&about).rect();
                        let kinds = harness.get_by_label("Chart options").rect();
                        assert!(kinds.right() < chart.left(), "{about}: {kinds:?} {chart:?}");
                        if place.height == LogHeight::Window {
                            continue;
                        }
                        let edge = harness.get_by_label(EDGE).rect();
                        assert!(edge.height() > 90.0, "{about}: {edge:?}");
                        // All its buttons are in it, also those that are above each other.
                        let names = LogHeight::ALL.map(|(_, name)| name);
                        for name in names.into_iter().chain(["Log: Close", "Events only"]) {
                            let button = harness.get_by_label(name).rect();
                            let inside = edge.expand(1.0).y_range();
                            let inside =
                                inside.contains(button.top()) && inside.contains(button.bottom());
                            assert!(inside, "{about} {name}: {button:?} {edge:?}");
                        }
                        assert!(window.expand(4.0).contains_rect(edge), "{about}: {edge:?}");
                        let gauges = &harness.state().gauge_cells;
                        let left = edge.center().x;
                        let log = edge.with_min_x(left).with_max_x(left + place.width);
                        for gauge in gauges {
                            let over = gauge.shrink(1.0).intersects(log);
                            assert!(!over, "{about}: {gauge:?} {log:?}");
                        }
                        if place.height == LogHeight::Chart {
                            assert!(chart.right() < edge.center().x, "{about}: {chart:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn preferences_change_what_the_log_tells_once_they_are_saved() {
        let mut harness = logged();
        let options = |harness: &Harness<'static, App>| harness.state().store.settings.log_options;
        harness.key_press_modifiers(Modifiers::COMMAND, Key::P);
        harness.run_steps(3);
        let preferences = harness.state_mut().preferences.as_mut().unwrap();
        preferences.go(Section::Log);
        harness.run_steps(3);
        harness
            .get_by_role_and_label(Role::CheckBox, "Missing readings")
            .click();
        harness.get_by_label("Limit of Memory");
        harness.run_steps(3);
        assert!(options(&harness).missing);
        harness.key_press(Key::Enter);
        harness.run_steps(3);
        assert!(!options(&harness).missing);
        assert!(harness.state().store.settings.log, "it stays open");
        harness.key_press_modifiers(Modifiers::COMMAND, Key::P);
        harness.run_steps(3);
        harness.get_by_label("Reset to defaults").click_accesskit();
        harness.run_steps(3);
        harness.key_press(Key::Enter);
        harness.run_steps(3);
        assert_eq!(options(&harness), Default::default());
    }

    #[test]
    fn a_narrow_window_has_no_log_and_says_so() {
        let mut harness = logged();
        harness.set_size(vec2(800.0, 700.0));
        harness.run_steps(4);
        assert!(harness.query_by_label("Log: Close").is_none());
        let button = harness.get_by_label("Log");
        assert!(button.accesskit_node().is_disabled());
        assert!(harness.state().store.settings.log, "it waits for room");
    }

    #[test]
    fn a_line_of_the_log_shows_its_moment_in_the_chart() {
        let mut harness = logged();
        let lines = |harness: &Harness<'static, App>| {
            let lines = harness.query_all_by_label_contains(", CPU ");
            lines.map(|line| line.rect()).collect::<Vec<_>>()
        };
        let all = lines(&harness);
        assert!(all.len() > 8, "{}", all.len());
        harness.hover_at(all[4].center());
        harness.run_steps(3);
        let pointed = harness.state().review.pointed.unwrap();
        assert!(!harness.state().review.paused());
        harness.drag_at(all[4].center());
        harness.drop_at(all[4].center());
        harness.run_steps(3);
        assert!(harness.state().review.paused());
        assert_eq!(harness.state().review.selected(), Some(pointed));

        // Older than the chart.
        let ctx = harness.ctx.clone();
        let time = Some(SystemTime::now() - Duration::from_secs(4_000));
        harness.state_mut().look_at(&ctx, -4_000.0, time);
        harness.run_steps(3);
        assert!(harness.state().history.is_some());
    }

    #[test]
    fn the_log_stays_where_someone_reads_until_they_ask_for_its_end() {
        let mut harness = logged();
        let add = |harness: &mut Harness<'static, App>, from: u32| {
            let state = harness.state_mut();
            for at in from..from + 1_000 {
                let sample = full(at.into(), Vec::new()).system;
                let settings = &state.store.settings;
                let (log, devices) = (&mut state.log, &state.devices);
                log.observe(
                    &sample,
                    devices,
                    &[],
                    &state.captures,
                    &settings.monitoring,
                    &settings.log_options,
                );
            }
            harness.run_steps(4);
        };
        add(&mut harness, 200);
        assert!(harness.query_by_label_contains(" new").is_none());
        let close = harness.get_by_label("Log: Close").rect();
        harness.hover_at(close.center() + vec2(-100.0, 200.0));
        harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, 600.0),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
            source: egui::MouseWheelSource::Wheel,
        });
        harness.run_steps(30);
        add(&mut harness, 1_200);
        harness.get_by_label("100 new").click();
        harness.run_steps(4);
        assert!(harness.query_by_label_contains(" new").is_none());
    }

    #[test]
    fn program_usage_offers_the_network_only_where_it_is_known() {
        for (kind, offered) in [(ChartKind::Overlay, true), (ChartKind::Flow, false)] {
            let mut harness = harness(vec![full(1.0, Vec::new())]);
            harness.state_mut().store.settings.chart = kind;
            harness.run_steps(3);
            harness.get_by_label("Chart options").click();
            harness.run_steps(3);
            harness.get_by_role_and_label(Role::CheckBox, "Memory");
            let network = harness.query_by_role_and_label(Role::CheckBox, "Network");
            assert_eq!(network.is_some(), offered, "{kind:?}");
        }
    }
}
