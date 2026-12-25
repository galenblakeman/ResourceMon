//! Application state, navigation and the settings page.

use std::sync::Arc;

use eframe::egui::{
    self, Align, Button, ComboBox, Frame, Layout, Margin, Panel, Rect, RichText, ScrollArea, Sense,
    Stroke, Ui, Vec2,
};
use resourcemon_core::{History, ProcessSample, Sampler, SamplerStatus, SystemInfo, SystemSample};

use crate::{
    finishes::PALETTES,
    pages,
    processes::ProcessPage,
    settings::{self, ChartPalette, Gauges, Store, Theme},
    theme, widgets,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Overview,
    Processes,
    Cpu,
    Memory,
    Gpu,
    Disk,
    Network,
    Settings,
}

impl Page {
    pub const ALL: [Self; 8] = [
        Self::Overview,
        Self::Processes,
        Self::Cpu,
        Self::Memory,
        Self::Gpu,
        Self::Disk,
        Self::Network,
        Self::Settings,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Processes => "Processes",
            Self::Cpu => "CPU",
            Self::Memory => "Memory",
            Self::Gpu => "GPU",
            Self::Disk => "Disk",
            Self::Network => "Network",
            Self::Settings => "Settings",
        }
    }
}

/// Everything the pages show, filled from the sampler.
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

/// Devices chosen on their pages, by ID. `None` follows the busiest or first one.
#[derive(Default)]
pub struct Selections {
    pub gpu: Option<Arc<str>>,
    pub disk: Option<Arc<str>>,
    pub network: Option<Arc<str>>,
}

pub struct App {
    store: Store,
    sampler: Sampler,
    status: SamplerStatus,
    readings: Readings,
    page: Page,
    selections: Selections,
    process_page: ProcessPage,
    /// Whether the window can be translucent.
    glass: bool,
    /// The theme the native window was last told about, and whether it was dark.
    backdrop: Option<(Theme, bool)>,
}

impl App {
    pub fn new(ctx: &egui::Context, store: Store, sampler: Sampler, glass: bool) -> Self {
        theme::select(ctx, store.settings.theme, store.settings.palette, glass);
        Self {
            readings: Readings {
                info: Arc::default(),
                history: History::new(store.settings.history()),
                processes: None,
            },
            store,
            sampler,
            status: SamplerStatus::Running,
            page: Page::Overview,
            selections: Selections::default(),
            process_page: ProcessPage::default(),
            glass,
            backdrop: None,
        }
    }

    /// Takes in waiting snapshots. Also runs while the window is hidden, so history has no hole afterwards.
    fn receive(&mut self) {
        let interval = self.store.settings.interval();
        let (readings, process_page) = (&mut self.readings, &mut self.process_page);
        self.status = self.sampler.drain(|snapshot| {
            tracing::trace!("reading");
            readings.info = snapshot.info;
            readings.history.push(snapshot.system, interval);
            readings.processes = snapshot.processes;
            process_page.invalidate();
        });
    }

    fn set_backdrop(&mut self, dark: bool, _frame: &eframe::Frame) {
        let theme = (self.store.settings.theme, dark);
        if self.backdrop == Some(theme) {
            return;
        }
        self.backdrop = Some(theme);
        #[cfg(windows)]
        if self.glass
            && let Some(window) = _frame.winit_window()
        {
            theme::set_backdrop(window, theme::finish(theme.0, dark));
        }
    }

    fn show(&mut self, ui: &mut Ui) {
        let palette = theme::palette(ui);
        Panel::left("navigation")
            .exact_size(208.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().inner_margin(Margin::symmetric(10, 16)))
            .show(ui, |ui| {
                let area = ui.max_rect().expand2(Vec2::new(10.0, 16.0));
                palette.paint_header(&ui.painter().with_clip_rect(area), area);
                self.navigation(ui);
            });

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(palette.background)
                    .inner_margin(Margin::symmetric(20, 16)),
            )
            .show(ui, |ui| {
                let area = ui.max_rect().expand2(Vec2::new(20.0, 16.0));
                palette.paint_grain(&ui.painter().with_clip_rect(area), area);
                ui.heading(self.page.title());
                ui.add_space(4.0);
                self.problems(ui);
                if self.page == Page::Processes {
                    // The table scrolls by itself, so that only visible rows are drawn.
                    self.process_page
                        .show(ui, self.readings.processes.as_deref());
                    return;
                }
                ScrollArea::vertical()
                    .id_salt(self.page.title())
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        // Keeps cards clear of the scroll bar.
                        ui.set_max_width(ui.available_width() - 6.0);
                        if self.page == Page::Settings {
                            self.settings(ui);
                        } else {
                            let gauges = self.store.settings.gauges;
                            pages::show(
                                ui,
                                self.page,
                                &self.readings,
                                &mut self.selections,
                                gauges,
                            );
                        }
                    });
            });
    }

    fn navigation(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.label(RichText::new("ResourceMon").strong().size(17.0));
        });
        ui.add_space(10.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        for page in Page::ALL {
            let value = self
                .readings
                .latest()
                .map_or_else(String::new, |sample| pages::headline(page, sample));
            let selected = self.page == page;
            let mut button = Button::selectable(selected, page.title())
                .min_size(Vec2::new(ui.available_width(), 34.0));
            if !value.is_empty() {
                button = button.right_text(RichText::new(value).small());
            }
            if ui.add(button).clicked() {
                self.page = page;
            }
        }
    }

    fn problems(&self, ui: &mut Ui) {
        let color = theme::palette(ui).critical;
        let problem = |ui: &mut Ui, text: &str| {
            Frame::new()
                .stroke(Stroke::new(1.5, color))
                .corner_radius(8)
                .inner_margin(10)
                .show(ui, |ui| ui.label(text));
            ui.add_space(4.0);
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

    fn settings(&mut self, ui: &mut Ui) {
        let before = self.store.settings.clone();
        let settings = &mut self.store.settings;
        widgets::card(ui, |ui| {
            choice(ui, "Theme", "", |ui| {
                select(ui, "Theme", format!("{:?}", settings.theme), |ui| {
                    for theme in Theme::ALL {
                        ui.selectable_value(&mut settings.theme, theme, format!("{theme:?}"));
                    }
                });
            });
            ui.separator();
            let note = "Colors of the resources in gauges and charts.";
            choice(ui, "Chart palette", note, |ui| {
                let theme = settings.theme;
                select(
                    ui,
                    "Chart palette",
                    palette_name(settings.palette).into(),
                    |ui| {
                        for palette in ChartPalette::ALL {
                            ui.horizontal(|ui| {
                                let name = Button::selectable(
                                    settings.palette == palette,
                                    palette_name(palette),
                                );
                                if ui.add(name.min_size(Vec2::new(130.0, 0.0))).clicked() {
                                    settings.palette = palette;
                                    ui.close();
                                }
                                swatches(ui, theme, palette);
                            });
                        }
                    },
                );
                swatches(ui, theme, settings.palette);
            });
            ui.separator();
            let note = "Current values above the charts on the overview.";
            choice(ui, "Gauges", note, |ui| {
                select(ui, "Gauges", settings.gauges.name().into(), |ui| {
                    for (gauges, name) in Gauges::ALL {
                        ui.selectable_value(&mut settings.gauges, gauges, name);
                    }
                });
            });
            ui.separator();
            let note = "Shorter intervals use more processor time.";
            choice(ui, "Sampling interval", note, |ui| {
                let name = |ms: u32| format!("{} s", f64::from(ms) / 1_000.0);
                let selected = name(settings.interval_ms);
                select(ui, "Sampling interval", selected, |ui| {
                    for ms in settings::INTERVALS_MS {
                        ui.selectable_value(&mut settings.interval_ms, ms, name(ms));
                    }
                });
            });
            ui.separator();
            let note =
                "Also how long readings are kept. They are held in memory and cleared on exit.";
            choice(ui, "Chart history", note, |ui| {
                let name = |minutes: u32| format!("{minutes} min");
                let selected = name(settings.history_minutes);
                select(ui, "Chart history", selected, |ui| {
                    for minutes in settings::HISTORY_MINUTES {
                        ui.selectable_value(&mut settings.history_minutes, minutes, name(minutes));
                    }
                });
            });
        });
        if let Some(path) = self.store.path() {
            let text = format!("Saved in {}", path.display());
            ui.label(RichText::new(text).small().weak());
        }
        if self.sampler.dropped() > 0 {
            let text = format!(
                "{} samples were skipped because the window was not responding.",
                self.sampler.dropped()
            );
            ui.label(RichText::new(text).small().weak());
        }
        ui.label(
            RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION")))
                .small()
                .weak(),
        );

        let after = &self.store.settings;
        if *after != before {
            if (after.theme, after.palette) != (before.theme, before.palette) {
                theme::select(ui.ctx(), after.theme, after.palette, self.glass);
            }
            if after.interval_ms != before.interval_ms {
                self.sampler.set_interval(after.interval());
            }
            self.readings.history.set_span(after.history());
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
        self.receive();
        ctx.input(|input| {
            let viewport = input.viewport();
            let resized = [viewport.maximized, viewport.minimized, viewport.fullscreen]
                .iter()
                .all(|state| *state != Some(true));
            // The size to restore is the one chosen by hand, not a maximized or hidden one.
            if resized
                && let Some(rect) = viewport.inner_rect
                && rect.width() >= settings::MIN_WINDOW[0]
                && rect.height() >= settings::MIN_WINDOW[1]
            {
                self.store.settings.window = rect.size().into();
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

fn palette_name(palette: ChartPalette) -> &'static str {
    PALETTES
        .iter()
        .find(|colors| colors.palette == palette)
        .map_or("Match theme", |colors| colors.name)
}

/// A palette's colors as small squares.
fn swatches(ui: &mut Ui, theme: Theme, palette: ChartPalette) {
    const SIZE: f32 = 12.0;
    let colors = theme::swatches(ui, theme, palette);
    let (area, _) = ui.allocate_exact_size(Vec2::new(6.0 * 16.0, SIZE), Sense::hover());
    for (index, color) in (0_u8..).zip(colors) {
        let corner = area.min + Vec2::new(f32::from(index) * 16.0, 0.0);
        ui.painter()
            .rect_filled(Rect::from_min_size(corner, Vec2::splat(SIZE)), 3, color);
    }
}

/// One setting. Its controls are added from right to left.
fn choice(ui: &mut Ui, label: &str, note: &str, control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(40.0);
        ui.vertical(|ui| {
            ui.label(label);
            if !note.is_empty() {
                ui.label(RichText::new(note).small().weak());
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            control(ui);
        });
    });
}

/// A drop-down list. Screen readers read its name.
pub fn select(ui: &mut Ui, name: &str, selected: String, options: impl FnOnce(&mut Ui)) {
    ComboBox::from_id_salt(name)
        .selected_text(selected)
        .width(160.0)
        .show_ui(ui, options)
        .response
        .accessible_name(name);
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, time::Duration};

    use egui_kittest::{Harness, kittest::Queryable};
    use resourcemon_core::{
        Collector, CpuSample, DiskSample, GpuSample, MemorySample, NetworkSample, ProcessKey,
        Snapshot,
    };

    use super::*;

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
            cpu: Some(cpu),
            memory: Some(1 << 20),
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
            },
            memory: MemorySample {
                total: 16 << 30,
                available: 12 << 30,
                used: 4 << 30,
                swap_total: 1 << 30,
                swap_used: None,
            },
            disks: vec![DiskSample {
                id: "c".into(),
                name: "Main (C:)".into(),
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
                        theme::select(ui.ctx(), Theme::Dark, ChartPalette::Theme, false);
                        return;
                    }
                    app.receive();
                    app.show(ui);
                },
                App::new(&egui::Context::default(), store, sampler, false),
            )
    }

    fn open(harness: &mut Harness<'_, App>, page: Page) {
        harness.state_mut().page = page;
        harness.run_steps(3);
    }

    #[test]
    fn every_page_works_with_and_without_readings() {
        for snapshots in [vec![empty()], vec![full(0.0, vec![]), full(1.0, vec![])]] {
            let mut harness = harness(snapshots);
            for page in Page::ALL {
                open(&mut harness, page);
            }
        }
    }

    #[test]
    fn every_page_works_with_glass_and_gauges() {
        for snapshots in [vec![empty()], vec![full(0.0, vec![]), full(1.0, vec![])]] {
            let mut harness = harness(snapshots);
            theme::select(&harness.ctx, Theme::Copper, ChartPalette::Neon, true);
            for page in Page::ALL {
                open(&mut harness, page);
            }
            open(&mut harness, Page::Overview);
            for (gauges, name) in Gauges::ALL {
                harness.state_mut().store.settings.gauges = gauges;
                for width in [640.0, 1_100.0, 2_000.0] {
                    harness.set_size(Vec2::new(width, 900.0));
                    harness.run();
                    let cpu = harness.query_all_by_label("CPU").count();
                    // The titles of the card and the gauge.
                    assert_eq!(cpu, if gauges == Gauges::None { 1 } else { 2 }, "{name}");
                }
            }
        }
    }

    #[test]
    fn a_theme_and_a_palette_can_be_chosen_from_their_lists() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        open(&mut harness, Page::Settings);
        for (shown, choice) in [("System", "Copper"), ("Match theme", "High contrast")] {
            harness.get_by_value(shown).click();
            harness.run();
            harness.get_by_label(choice).click();
            harness.run();
            assert!(harness.query_by_value(choice).is_some(), "{choice}");
        }
        let settings = &harness.state().store.settings;
        assert_eq!(settings.theme, Theme::Copper);
        assert_eq!(settings.palette, ChartPalette::HighContrast);
    }

    #[test]
    fn unsupported_readings_are_not_shown_as_zero() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        open(&mut harness, Page::Gpu);
        harness.get_by_label_contains("does not report");
        assert!(harness.query_by_label("0%").is_none());

        let mut harness = self::harness(vec![empty()]);
        open(&mut harness, Page::Gpu);
        harness.get_by_label_contains("No supported GPU");
    }

    #[test]
    fn gpu_memory_is_hidden_when_not_reported() {
        let mut harness = harness(vec![full(0.0, vec![])]);
        open(&mut harness, Page::Gpu);
        harness.get_by_label_contains("Dedicated memory");

        let mut snapshot = full(0.0, vec![]);
        snapshot.system.gpus[0].memory_total = None;
        let mut harness = self::harness(vec![snapshot]);
        open(&mut harness, Page::Gpu);
        assert!(
            harness
                .query_by_label_contains("Dedicated memory")
                .is_none()
        );
    }

    #[test]
    fn a_selected_process_stays_selected_when_rows_move_or_end() {
        let quiet = vec![process(1, "alpha", 1.0), process(2, "beta", 50.0)];
        let mut harness = harness(vec![full(0.0, quiet)]);
        open(&mut harness, Page::Processes);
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
        assert_eq!(harness.query_all_by_label_contains("90.0%").count(), 2);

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
        open(&mut harness, Page::Processes);
        assert!(harness.query_by_label("beta").is_some());
        harness.state_mut().process_page.search("ALP");
        harness.run_steps(2);
        assert!(harness.query_by_label("alpha").is_some());
        assert!(harness.query_by_label("beta").is_none());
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
        let state = harness.state_mut();
        state.readings.history.set_span(Duration::from_secs(3_600));
        for index in 1..=7_200 {
            let mut sample = full(f64::from(index) * 0.5, vec![]).system;
            sample.cpu.total = Some((index % 100) as f32);
            sample.cpu.logical = vec![50.0; 32];
            state
                .readings
                .history
                .push(sample, Duration::from_millis(500));
        }
        let pages = Page::ALL.map(|page| (page, Gauges::None));
        let gauges = Gauges::ALL.map(|(gauges, _)| (Page::Overview, gauges));
        for (page, gauges) in pages.into_iter().chain(gauges) {
            harness.state_mut().store.settings.gauges = gauges;
            open(&mut harness, page);
            let started = std::time::Instant::now();
            for _ in 0..50 {
                // As when a new snapshot arrives, which also sorts the processes again.
                harness.state_mut().process_page.invalidate();
                harness.step();
            }
            let (page, gauges) = (page.title(), gauges.name());
            println!(
                "{page}, gauges {gauges}: {:.2?} a frame",
                started.elapsed() / 50
            );
        }
    }
}
