//! Application state, menus and dialogs.

use std::{path::Path, sync::Arc};

#[cfg(windows)]
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

use eframe::egui::{
    self, Align, Button, Frame, Grid, Key, KeyboardShortcut, Layout, MenuBar, Modal, Modifiers,
    Panel, RichText, Stroke, Ui, Vec2, ViewportCommand, vec2,
};
use resourcemon_core::{History, ProcessSample, Sampler, SamplerStatus, SystemInfo, SystemSample};

use crate::{
    chart::Review,
    format::percent,
    picture,
    preferences::{Closed, Preferences},
    processes::ProcessPage,
    resources::Devices,
    settings::{self, Settings, Store, Theme},
    theme::{self, Surroundings},
    tray::{self, Tray},
};

const ON_TOP: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F7);
const PREFERENCES: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::P);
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dialog {
    Shortcuts,
    About,
}

pub struct App {
    pub store: Store,
    sampler: Sampler,
    status: SamplerStatus,
    pub readings: Readings,
    pub devices: Devices,
    pub process_page: ProcessPage,
    pub review: Review,
    dialog: Option<Dialog>,
    /// The Preferences window, while it is open.
    preferences: Option<Preferences>,
    around: Surroundings,
    tray: Tray,
    presence: Presence,
    /// The height that the compact window was last given.
    compact_height: Option<f32>,
    /// Until when sizes of the window are its old ones, after changing the view.
    changing_until: f64,
    /// The theme the native window was last told about, and whether it was dark.
    backdrop: Option<(Theme, bool)>,
}

impl App {
    pub fn new(
        ctx: &egui::Context,
        store: Store,
        sampler: Sampler,
        tray: Tray,
        glass: bool,
    ) -> Self {
        theme::install_fonts(ctx);
        let around = Surroundings {
            glass,
            picture: load_picture(ctx, &store),
            contrast: resourcemon_collectors::high_contrast(),
        };
        theme::select(ctx, &store.settings, &around);
        let mut process_page = ProcessPage::default();
        process_page.set_pinned(&store.settings.pinned);
        Self {
            readings: Readings {
                info: Arc::default(),
                history: History::new(store.settings.history()),
                processes: None,
            },
            store,
            sampler,
            status: SamplerStatus::Running,
            devices: Devices::default(),
            process_page,
            review: Review::default(),
            dialog: None,
            preferences: None,
            around,
            tray,
            presence: Presence::Shown,
            backdrop: None,
            compact_height: None,
            changing_until: 0.0,
        }
    }

    /// Changes between the whole dashboard and only its gauges.
    fn set_compact(&mut self, ctx: &egui::Context, compact: bool) {
        self.store.settings.compact = compact;
        self.compact_height = None;
        // Long enough for every system to resize the window.
        self.changing_until = ctx.input(|input| input.time) + 1.0;
        ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
        if !compact {
            ctx.send_viewport_cmd(ViewportCommand::MaxInnerSize(Vec2::INFINITY));
            let size = self.store.settings.window.into();
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
            let least = settings::MIN_WINDOW.into();
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(least));
        }
        self.store.save();
    }

    /// Makes the compact window exactly as high as its contents.
    fn fit_compact(&mut self, ctx: &egui::Context, height: f32) {
        let height = height.ceil();
        if self.compact_height == Some(height) {
            return;
        }
        self.compact_height = Some(height);
        let size = |width| vec2(width, height);
        let least = size(settings::MIN_WINDOW[0]);
        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(least));
        let most = size(settings::MAX_WINDOW);
        ctx.send_viewport_cmd(ViewportCommand::MaxInnerSize(most));
        let chosen = size(self.store.settings.compact_width);
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(chosen));
    }

    fn set_on_top(&mut self, ctx: &egui::Context, on_top: bool) {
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
        let (minimized, focused) = ctx.input(|input| {
            let viewport = input.viewport();
            (
                viewport.minimized == Some(true),
                viewport.focused == Some(true),
            )
        });
        let mut show = false;
        for event in self.tray.events() {
            match event {
                tray::Event::Show => show = true,
                tray::Event::Toggle
                    if self.presence == Presence::Shown && !minimized && focused =>
                {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                }
                tray::Event::Toggle => show = true,
                tray::Event::Exit => ctx.send_viewport_cmd(ViewportCommand::Close),
            }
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
            // For the focus command, winit presses Alt to be allowed to the front. That works only the first time.
            #[cfg(windows)]
            if let Some(window) = _frame.winit_window()
                && let Ok(handle) = window.window_handle()
                && let RawWindowHandle::Win32(handle) = handle.as_raw()
            {
                resourcemon_collectors::bring_to_front(handle.hwnd.get());
            }
        } else if self.presence == Presence::Shown
            && minimized
            && self.store.settings.to_tray
            && self.tray.has_icon()
        {
            self.presence = Presence::Hidden;
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
    }

    /// Takes in waiting snapshots. Also runs while the window is hidden, so history has no hole afterwards.
    fn receive(&mut self) -> bool {
        let interval = self.store.settings.interval();
        let (readings, process_page) = (&mut self.readings, &mut self.process_page);
        let mut received = false;
        self.status = self.sampler.drain(|mut snapshot| {
            tracing::trace!("reading");
            received = true;
            readings.info = snapshot.info;
            process_page.observe(snapshot.processes.as_mut(), &snapshot.system, interval);
            readings.history.push(snapshot.system, interval);
            readings.processes = snapshot.processes;
        });
        if received {
            self.choose_devices();
        }
        received
    }

    fn set_backdrop(&mut self, dark: bool, _frame: &eframe::Frame) {
        let theme = (self.store.settings.theme, dark);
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
        Panel::top("menus")
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().inner_margin(vec2(4.0, 2.0)))
            .show(ui, |ui| {
                let area = ui.max_rect().expand2(vec2(4.0, 2.0));
                palette.paint_header(&ui.painter().with_clip_rect(area), area);
                self.menus(ui);
            });
        egui::CentralPanel::default()
            .frame(Frame::new().fill(palette.background))
            .show(ui, |ui| {
                let area = ui.max_rect();
                palette.paint_grain(&ui.painter().with_clip_rect(area), area);
                palette.paint_picture(ui.painter(), area, false);
                self.problems(ui);
                if self.store.settings.compact {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    self.gauge_strip(ui);
                    self.fit_compact(ui.ctx(), ui.cursor().top());
                } else {
                    self.dashboard(ui);
                }
            });
        self.dialogs(ui);
        self.process_page.show_popouts(ui.ctx());
        self.show_preferences(ui);
    }

    fn menus(&mut self, ui: &mut Ui) {
        let mut open_preferences = ui.input_mut(|input| input.consume_shortcut(&PREFERENCES));
        let (compact, mut on_top) = (self.store.settings.compact, self.store.settings.on_top);
        let mut chosen = compact;
        if ui.input_mut(|input| input.consume_shortcut(&ON_TOP)) {
            on_top = !on_top;
        }
        MenuBar::new().ui(ui, |ui| {
            if !compact {
                self.menu_lists(ui, &mut open_preferences, &mut chosen, &mut on_top);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let keep = Button::selectable(on_top, "Keep on top");
                let hint = ui.ctx().format_shortcut(&ON_TOP);
                if ui.add(keep).on_hover_text(hint).clicked() {
                    on_top = !on_top;
                }
                let (name, help) = if compact {
                    ("Full", "Show the chart and activity again")
                } else {
                    ("Compact", "Show only the gauges")
                };
                if ui.button(name).on_hover_text(help).clicked() {
                    chosen = !compact;
                }
            });
        });
        if chosen != compact {
            self.set_compact(ui.ctx(), chosen);
        }
        if on_top != self.store.settings.on_top {
            self.set_on_top(ui.ctx(), on_top);
        }
        if open_preferences && self.preferences.is_none() {
            let path = self.store.path();
            let status = self.tray.status();
            self.preferences = Some(Preferences::new(&self.store.settings, path, status));
        }
    }

    /// The menus. The compact view has no room for them to open.
    fn menu_lists(
        &mut self,
        ui: &mut Ui,
        open_preferences: &mut bool,
        compact: &mut bool,
        on_top: &mut bool,
    ) {
        ui.menu_button("File", |ui| {
            let shortcut = ui.ctx().format_shortcut(&PREFERENCES);
            let button = Button::new("Preferences…").shortcut_text(shortcut);
            *open_preferences |= ui.add(button).clicked();
            ui.separator();
            if ui.button("Exit").clicked() {
                ui.ctx().send_viewport_cmd(ViewportCommand::Close);
            }
        });
        ui.menu_button("View", |ui| {
            ui.radio_value(compact, false, "Full view");
            ui.radio_value(compact, true, "Compact view");
            ui.separator();
            ui.checkbox(on_top, "Keep on top");
        });
        ui.menu_button("Help", |ui| {
            if ui.button("Keyboard shortcuts").clicked() {
                self.dialog = Some(Dialog::Shortcuts);
            }
            if ui.button("About ResourceMon").clicked() {
                self.dialog = Some(Dialog::About);
            }
        });
    }

    fn problems(&self, ui: &mut Ui) {
        let color = theme::palette(ui).critical;
        let problem = |ui: &mut Ui, text: &str| {
            Frame::new()
                .stroke(Stroke::new(1.5, color))
                .corner_radius(4)
                .inner_margin(8)
                .outer_margin(8)
                .show(ui, |ui| ui.label(text));
        };
        if self.status == SamplerStatus::Stopped {
            problem(
                ui,
                "Collection stopped unexpectedly. These readings are old. Restart ResourceMon to continue.",
            );
        }
        if let Some(text) = &self.store.problem {
            problem(ui, text);
        }
    }

    fn dialogs(&mut self, ui: &mut Ui) {
        let Some(dialog) = self.dialog else { return };
        let modal = Modal::new(egui::Id::unique("dialog")).show(ui.ctx(), |ui| {
            ui.set_width(340.0);
            let title = match dialog {
                Dialog::Shortcuts => "Keyboard shortcuts",
                Dialog::About => "ResourceMon",
            };
            ui.label(RichText::new(title).font(theme::semibold(18.0)));
            ui.add_space(8.0);
            match dialog {
                Dialog::Shortcuts => {
                    Grid::new("shortcuts").spacing([24.0, 6.0]).show(ui, |ui| {
                        for (shortcut, action) in [
                            (PREFERENCES, "Open Preferences"),
                            (SEARCH, "Search processes"),
                            (ON_TOP, "Keep the window on top of others"),
                            (PAUSE, "Pause the chart, or return to live readings"),
                        ] {
                            ui.label(ui.ctx().format_shortcut(&shortcut));
                            ui.label(action);
                            ui.end_row();
                        }
                        let state = match self.tray.status() {
                            tray::Status::Unavailable => " (unavailable)",
                            tray::Status::Off | tray::Status::Ready => "",
                        };
                        let shortcut = &self.store.settings.shortcut;
                        let off = shortcut == tray::OFF;
                        ui.label(if off { "Off" } else { shortcut });
                        ui.label(format!("Show or hide the window from anywhere{state}"));
                        ui.end_row();
                        ui.label("Up, Down");
                        ui.label("Choose another process");
                        ui.end_row();
                        ui.label("Left, Right");
                        ui.label("Choose another moment, with the focus on the chart");
                        ui.end_row();
                        ui.label("Esc, End");
                        ui.label("Return the chart to live readings");
                        ui.end_row();
                    });
                }
                Dialog::About => {
                    ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
                    ui.label("Released under the MIT license.");
                    let dropped = self.sampler.dropped();
                    if dropped > 0 {
                        ui.label(format!(
                            "{dropped} readings were skipped because the window was not responding."
                        ));
                    }
                }
            }
            ui.add_space(8.0);
            ui.vertical_centered(|ui| ui.button("Close").clicked())
                .inner
        });
        if modal.inner || modal.should_close() {
            self.dialog = None;
        }
    }

    fn show_preferences(&mut self, ui: &mut Ui) {
        let Some(preferences) = &mut self.preferences else {
            return;
        };
        let closed = preferences.show(ui.ctx(), self.readings.history.latest());
        // The present shortcut must reach the window while another is recorded.
        self.tray.pause(preferences.recording && closed.is_none());
        let Some(closed) = closed else {
            return;
        };
        let mut unused = std::mem::take(&mut preferences.pictures);
        self.preferences = None;
        if let Closed::Saved(settings) = closed {
            unused.push(self.store.settings.picture.clone());
            self.apply(ui.ctx(), *settings);
        }
        unused.retain(|picture| *picture != self.store.settings.picture);
        if let Some(folder) = self.store.path().and_then(Path::parent) {
            for picture in unused {
                picture::delete(folder, &picture);
            }
        }
    }

    /// Takes over the settings from Preferences, except those that the main window changes itself.
    fn apply(&mut self, ctx: &egui::Context, saved: Settings) {
        let before = &self.store.settings;
        let after = Settings {
            window: before.window,
            compact: before.compact,
            compact_width: before.compact_width,
            on_top: before.on_top,
            process_top: before.process_top,
            pinned: before.pinned.clone(),
            chart: before.chart,
            chart_hidden: before.chart_hidden.clone(),
            chart_focus: before.chart_focus,
            chart_minutes: before.chart_minutes,
            chart_share: before.chart_share,
            chart_collapsed: before.chart_collapsed,
            activity_collapsed: before.activity_collapsed,
            gauge_details: before.gauge_details,
            ..saved
        }
        .sanitized();
        let other_picture = after.picture != before.picture;
        if after.shortcut != before.shortcut {
            self.tray.set_shortcut(&after.shortcut);
        }
        if after.interval_ms != before.interval_ms {
            self.sampler.set_interval(after.interval());
        }
        self.readings.history.set_span(after.history());
        self.store.settings = after;
        if other_picture {
            self.around.picture = load_picture(ctx, &self.store);
        }
        self.restyle(ctx);
        self.choose_devices();
        self.store.save();
    }
}

fn load_picture(ctx: &egui::Context, store: &Store) -> Option<egui::TextureHandle> {
    let folder = store.path()?.parent()?;
    picture::load(ctx, folder, &store.settings.picture)
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // The panels cover the whole window. Anything here would tint the glass.
        [0.0; 4]
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.receive() {
            let usage = self.readings.history.latest();
            let usage = percent(usage.and_then(|sample| sample.cpu.total));
            self.tray.describe(format!("ResourceMon - CPU {usage}"));
            // These windows are drawn with this one, and stay on the screen when it is hidden.
            if self.presence == Presence::Hidden
                && (self.process_page.has_popouts() || self.preferences.is_some())
            {
                ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
            }
            let contrast = resourcemon_collectors::high_contrast();
            if contrast != self.around.contrast {
                self.around.contrast = contrast;
                self.restyle(ctx);
            }
        }
        self.follow_tray(ctx, _frame);
        ctx.input(|input| {
            if input.time < self.changing_until {
                return;
            }
            let viewport = input.viewport();
            let resized = [viewport.maximized, viewport.minimized, viewport.fullscreen]
                .iter()
                .all(|state| *state != Some(true));
            // The size to restore is the one chosen by hand, not a maximized or hidden one.
            if resized
                && let Some(rect) = viewport.inner_rect
                && rect.width() >= settings::MIN_WINDOW[0]
            {
                let settings = &mut self.store.settings;
                if settings.compact {
                    settings.compact_width = rect.width();
                } else if rect.height() >= settings::MIN_WINDOW[1] {
                    settings.window = rect.size().into();
                }
            }
        });
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.set_backdrop(ui.visuals().dark_mode, frame);
        // With `RUST_LOG=resourcemon=trace`, the profiling script times startup and counts frames.
        tracing::trace!("frame");
        self.show(ui);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.store.save();
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, time::Duration};

    use eframe::egui::{Role, Vec2};
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };
    use resourcemon_core::{
        Apps, Collector, CpuSample, DiskSample, GpuSample, MemorySample, NetworkSample, ProcessKey,
        Snapshot, Usage,
    };

    use super::*;
    use crate::{
        chart::ChartKind,
        resources::Resource,
        settings::{ChartPalette, Gauges},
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
                total: Some(42.0),
                logical: vec![40.0, 44.0],
                clock_mhz: Some(4_300.0),
                kernel: Some(9.0),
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
                id: "C:\\".into(),
                name: "Main (C:)".into(),
                active: Some(6.4),
                response_ms: Some(0.4),
                total: 100 << 30,
                available: 25 << 30,
                read: Some(5e6),
                write: Some(0.0),
            }],
            networks: vec![NetworkSample {
                id: "Ethernet".into(),
                receive: Some(1e6),
                transmit: Some(2e3),
                total_received: 1,
                total_transmitted: 2,
                link_bits_per_second: Some(1_000_000_000),
            }],
            gpus: vec![GpuSample {
                id: "0".into(),
                name: "Test GPU".into(),
                usage: None,
                memory_used: None,
                memory_total: Some(8 << 30),
            }],
            apps: Apps::new(&processes),
            time: Some(std::time::SystemTime::UNIX_EPOCH),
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

    /// Runs the app on `snapshots`, all of which arrive before it is returned.
    fn harness(snapshots: Vec<Snapshot>) -> Harness<'static, App> {
        let (notify, notified) = mpsc::channel();
        let count = snapshots.len();
        let sampler = Sampler::start(
            Duration::from_millis(1),
            move || Script(snapshots),
            move || {
                let _ = notify.send(());
            },
        )
        .unwrap();
        for _ in 0..count {
            notified.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        // The script would otherwise go on repeating itself during the test.
        sampler.set_interval(Duration::from_secs(3_600));
        let mut store = Store::open(None);
        store.problem = None;
        let mut themed = false;
        Harness::builder()
            .with_size(Vec2::new(1_100.0, 900.0))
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
                    app.receive();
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

    #[test]
    fn the_dashboard_works_at_every_size_and_with_every_gauge() {
        for snapshots in [vec![empty()], vec![full(0.0, vec![]), full(1.0, vec![])]] {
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
                    // The other one is a column of the process table.
                    let gauges = labels.filter(|label| label.rect().top() < 60.0);
                    assert_eq!(gauges.count(), 1, "{name}");
                }
            }
        }
    }

    #[test]
    fn every_chart_works_at_every_size() {
        for snapshots in [
            vec![empty()],
            (0..5)
                .map(|at| {
                    full(
                        at.into(),
                        vec![process(1, "alpha", 5.0), process(2, "b", 1.0)],
                    )
                })
                .collect(),
        ] {
            let mut harness = harness(snapshots);
            for (kind, name, _) in ChartKind::ALL {
                for focus in [
                    Resource::Cpu,
                    Resource::Memory,
                    Resource::Disk,
                    Resource::Network,
                    Resource::Gpu,
                ] {
                    let settings = &mut harness.state_mut().store.settings;
                    settings.chart = kind;
                    settings.chart_focus = focus;
                    for size in [[600.0, 480.0], [1_000.0, 860.0], [2_000.0, 300.0]] {
                        harness.set_size(size.into());
                        harness.run();
                        harness.get_by_label_contains(&format!("Chart of the last 2 min: {name}"));
                    }
                }
            }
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
        let mut harness = harness(vec![full(0.0, vec![])]);
        harness.run();
        harness.get_by_label("Chart options").click();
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
    }

    #[test]
    fn the_compact_view_shows_only_the_gauges() {
        let mut harness = harness(vec![full(0.0, vec![process(1, "alpha", 1.0)])]);
        harness.run_steps(2);
        harness.get_by_label("Compact").click();
        harness.run();
        assert!(harness.query_by_label("alpha").is_none());
        assert!(harness.query_by_label("File").is_none());
        assert!(harness.query_by_label_contains("CPU").is_some());
        let height = harness.state().compact_height.unwrap();
        assert!((100.0..220.0).contains(&height), "{height}");
        assert!(harness.state().store.settings.compact);
        harness.key_press(Key::F7);
        harness.run();
        assert!(harness.state().store.settings.on_top);
        harness.get_by_label("Full").click();
        harness.run();
        assert!(harness.query_by_label("alpha").is_some());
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
    fn preferences_apply_when_saved_and_not_when_cancelled() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        for (button, theme) in [("Cancel", Theme::System), ("Save", Theme::Copper)] {
            harness.get_by_label("File").click();
            harness.run();
            harness.get_by_label_contains("Preferences…").click();
            harness.run();
            harness.get_by_label("Appearance").click();
            harness.run();
            for (list, choice) in [("Theme", "Copper"), ("Chart palette", "High contrast")] {
                harness.get_by_role_and_label(Role::ComboBox, list).click();
                harness.run();
                harness.get_by_label(choice).click();
                harness.run();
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
    fn a_palette_can_be_made_used_and_deleted() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        for (button, left) in [("New", 1), ("Delete", 0)] {
            harness.get_by_label("File").click();
            harness.run();
            harness.get_by_label_contains("Preferences…").click();
            harness.run();
            harness.get_by_label("Appearance").click();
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
        harness.get_by_label("Utilization: Not reported");
        harness.get_by_label("Memory: –");
        assert!(harness.query_by_label("0.0%").is_none());

        let mut harness = self::harness(vec![empty()]);
        harness.state_mut().store.settings.gauge_details = true;
        harness.run();
        harness.get_by_label("Adapter: No supported GPU found");
    }

    #[test]
    fn gpu_memory_is_hidden_when_not_reported() {
        let mut snapshot = full(0.0, vec![]);
        snapshot.system.gpus[0].memory_total = None;
        let mut harness = harness(vec![snapshot]);
        harness.state_mut().store.settings.gauge_details = true;
        harness.run();
        harness.get_by_label("Adapter: Test GPU");
        assert!(harness.query_by_label("Memory: –").is_none());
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
        let page = &mut harness.state_mut().process_page;
        page.filter().push_str("ALP");
        page.invalidate();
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
        harness.get_by_label("End group");
        harness.get_by_label_contains("50.0%");

        harness.get_by_label("Tree").click();
        harness.run();
        assert!(harness.query_by_label("End group").is_none());
        harness.get_by_label("Close branch").click();
        harness.run();
        assert!(harness.query_by_label("beta").is_none());
        harness.get_by_label("Open branch").click();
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
        harness.run();
        harness.get_by_label("Running");
        harness.get_by_label("Close").click();
        harness.run();
        harness.get_by_label("End process").click();
        harness.run();
        harness.get_by_label("End waiting?");
        harness.get_by_label("Cancel").click();
        harness.run();
        assert!(child.try_wait().unwrap().is_none(), "it still runs");
        harness.get_by_label("End process").click();
        harness.run();
        let buttons = harness.query_all_by_label("End process");
        buttons.last().unwrap().click();
        harness.run();
        assert!(harness.query_by_label("End waiting?").is_none());
        child.wait().unwrap();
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
        harness.state_mut().store.settings.history_minutes = 60;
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
    }
}
