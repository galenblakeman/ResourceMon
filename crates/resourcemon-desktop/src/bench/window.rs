//! The window with the tests. One runs at a time, beside the app, which goes on collecting.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use eframe::egui::{
    Align, Align2, Button, CentralPanel, Color32, ColorImage, ComboBox, Context, CornerRadius,
    FontId, Frame, Grid, Image, Key, Label, Layout, Margin, Panel, ProgressBar, Rect, RichText,
    Role, ScrollArea, Sense, Shape, Slider, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui,
    Vec2, ViewportCommand, ViewportId, WidgetInfo, pos2, vec2,
};
use resourcemon_collectors::GraphicsWork;
use resourcemon_core::{GpuSample, SystemSample};
use resourcemon_monitor::{format, round_up};

use super::{
    End, Findings, Plot, Progress, Series, disk, memory,
    network::{self, Provider},
    stress,
};
use crate::{
    background::Task,
    dialog, pictures, theme,
    widgets::{
        Check, Draw, QUARTERS, announced, drawn_button, expander, labels_width, named_list,
        page_row, told_to_close,
    },
};
use crate::{lang::tr, tf};

/// The side of the page with the choices for the processor and graphics.
const CHOICES: f32 = 280.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Stress,
    Memory,
    Disk,
    Network,
}

impl Page {
    const ALL: [Self; 4] = [Self::Stress, Self::Memory, Self::Disk, Self::Network];

    fn name(self) -> &'static str {
        match self {
            Self::Stress => "CPU/GPU",
            Self::Memory => tr("Memory"),
            Self::Disk => tr("Disk"),
            Self::Network => tr("Network"),
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Stress => tr("CPU/GPU Stress Test"),
            Self::Memory => tr("Memory Speed Test"),
            Self::Disk => tr("Disk Speed Test"),
            Self::Network => tr("Network Speed Test"),
        }
    }

    fn picture(self) -> Draw {
        match self {
            Self::Stress => pictures::service,
            Self::Memory => pictures::module,
            Self::Disk => pictures::drive,
            Self::Network => pictures::bars,
        }
    }

    fn about(self, provider: Provider) -> String {
        let text = match self {
            Self::Stress => tr(
                "Keeps every logical processor and one graphics adapter fully busy. The computer gets warm, and other \
                 programs get slow. Scores count what was done after the first seconds; compare only runs of the same kind.",
            ),
            Self::Memory => tr(
                "Reads, writes and copies 256 MiB ten times with one thread, then follows a random path through it for the \
                 latency. The result is the middle value. It measures speed, and does not look for faulty memory.",
            ),
            Self::Disk => tr(
                "Writes a temporary file and reads it again from start to end, past the cache of the system, and deletes it. \
                 Every pass writes the whole file, which wears a solid-state drive a little.",
            ),
            Self::Network => return provider.about(),
        };
        text.into()
    }
}

struct Run {
    page: Page,
    progress: Arc<Progress>,
    task: Task<Result<(), End>>,
    started: Instant,
}

struct Outcome {
    findings: Findings,
    /// `None` when it finished.
    problem: Option<String>,
}

pub struct TestsWindow {
    page: Page,
    run: Option<Run>,
    outcomes: [Option<Outcome>; 4],
    feed: stress::Feed,
    /// Whether to ask before closing.
    closing: bool,
    processor: bool,
    graphics: bool,
    adapter: Option<Arc<str>>,
    work: Option<GraphicsWork>,
    seconds: u32,
    limited: [bool; 2],
    limits: [f32; 2],
    drive: Option<Arc<str>>,
    size: usize,
    passes: usize,
    provider: Provider,
    /// Whether the user agrees to what this provider does with their address. Not saved, as in WinMon.
    agreed: bool,
    /// What the graphics adapter draws, and the same for the window.
    picture: Option<(Arc<ColorImage>, TextureHandle)>,
}

impl Default for TestsWindow {
    fn default() -> Self {
        Self {
            page: Page::Stress,
            run: None,
            outcomes: Default::default(),
            feed: Default::default(),
            closing: false,
            processor: true,
            graphics: cfg!(windows),
            adapter: None,
            work: None,
            seconds: 60,
            limited: [false; 2],
            limits: [90.0, 85.0],
            drive: None,
            size: 1_024,
            passes: 3,
            provider: Provider::MLab,
            agreed: false,
            picture: None,
        }
    }
}

impl Drop for TestsWindow {
    fn drop(&mut self) {
        if let Some(run) = &self.run {
            run.progress.stop();
        }
    }
}

impl TestsWindow {
    pub fn id() -> ViewportId {
        ViewportId::from_hash_of("tests")
    }

    /// Takes a new reading, also while nothing is drawn.
    pub fn observe(&self, sample: &SystemSample) {
        self.feed.observe(sample);
    }

    /// Shows the window. Returns whether it stays open.
    pub fn show(
        &mut self,
        ctx: &Context,
        sample: Option<&SystemSample>,
        interval: Duration,
    ) -> bool {
        self.finish();
        let title = tr("ResourceMon Performance Tests");
        dialog::show(
            ctx,
            Self::id(),
            title,
            [1120.0, 800.0],
            [720.0, 480.0],
            |ui| {
                let palette = theme::palette(ui);
                let mut open = true;
                let escape = ui.input(|input| input.key_pressed(Key::Escape))
                    && !eframe::egui::Popup::is_any_open(ui.ctx());
                if escape || ui.input(told_to_close) {
                    if self.run.is_some() {
                        ui.ctx().send_viewport_cmd(ViewportCommand::CancelClose);
                        self.closing = true;
                    } else {
                        open = false;
                    }
                }
                if ui.input_mut(|input| input.consume_key(Default::default(), Key::F5)) {
                    self.toggle(ui.ctx(), sample, interval);
                }
                Panel::bottom("run")
                    .resizable(false)
                    .frame(
                        Frame::new()
                            .fill(palette.control)
                            .inner_margin(Margin::symmetric(20, 14)),
                    )
                    .show(ui, |ui| open &= self.footer(ui, sample, interval));
                Panel::left("pages")
                    .exact_size(210.0)
                    .resizable(false)
                    .frame(
                        Frame::new()
                            .fill(palette.control)
                            .inner_margin(Margin::symmetric(10, 18)),
                    )
                    .show(ui, |ui| self.pages(ui));
                let frame = Frame::new()
                    .fill(palette.surface)
                    .inner_margin(Margin::symmetric(24, 16));
                CentralPanel::default().frame(frame).show(ui, |ui| {
                    let height = ui.available_height();
                    ScrollArea::vertical()
                        .auto_shrink(false)
                        .show(ui, |ui| self.content(ui, sample, height));
                });
                open
            },
        )
    }

    fn pages(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 2.0;
        for page in Page::ALL {
            let running = self.run.as_ref().is_some_and(|run| run.page == page);
            let status = match &self.outcomes[page as usize] {
                _ if running => tr("Running"),
                Some(outcome) if outcome.problem.is_none() => tr("Finished"),
                _ => "",
            };
            let name = if status.is_empty() {
                page.title().to_owned()
            } else {
                format!("{}, {status}", page.title())
            };
            let selected = self.page == page;
            let (button, color) = page_row(ui, 48.0, &name, page.picture(), selected);
            let at = button.rect.left_center() + vec2(36.0, 0.0);
            let text = |up: f32, align, text: &str, size| {
                let font = FontId::proportional(size);
                ui.painter()
                    .text(at - vec2(0.0, up), align, text, font, color);
            };
            if status.is_empty() {
                text(0.0, Align2::LEFT_CENTER, page.name(), 14.0);
            } else {
                text(-1.0, Align2::LEFT_BOTTOM, page.name(), 14.0);
                text(-2.0, Align2::LEFT_TOP, status, 12.0);
            }
            if button.clicked() {
                self.page = page;
            }
        }
    }

    /// Takes over what a test found when it is over.
    fn finish(&mut self) {
        let Some(run) = &mut self.run else { return };
        let Some(ended) = run.task.take() else { return };
        let problem = match ended.unwrap_or_else(|error| Err(End::Failed(error))) {
            Ok(()) => None,
            Err(End::Stopped) => Some(tr("Stopped. What was measured until then is below.").into()),
            Err(End::Failed(text)) => Some(text),
        };
        self.outcomes[run.page as usize] = Some(Outcome {
            findings: std::mem::take(&mut run.progress.findings()),
            problem,
        });
        self.run = None;
        self.picture = None;
    }

    fn footer(&mut self, ui: &mut Ui, sample: Option<&SystemSample>, interval: Duration) -> bool {
        let mut open = true;
        if self.closing {
            let running = self.run.is_some();
            ui.horizontal(|ui| {
                ui.label(tr("A test is running."));
                open = !(ui.button(tr("Stop and close")).clicked() || !running);
                if ui.button(tr("Keep it running")).clicked() {
                    self.closing = false;
                }
            });
            return open;
        }
        ui.horizontal(|ui| {
            ui.visuals_mut().weak_text_color = Some(theme::palette(ui).header_weak);
            if let Some(run) = &self.run {
                let seconds = run.started.elapsed().as_secs();
                let step = run.progress.findings().step.clone();
                let mut text = format!("{}: {step}", run.page.name());
                // The load test counts the seconds itself.
                if run.page != Page::Stress {
                    text += &format!(". {seconds} s");
                }
                ui.add(Label::new(RichText::new(text).weak()).truncate());
            } else {
                let outcome = self.outcomes[self.page as usize].as_ref();
                let ended = outcome.is_some_and(|outcome| outcome.problem.is_none());
                announced(&ui.weak(if ended { tr("Finished") } else { tr("Ready") }));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (name, draw, ready): (_, Draw, _) = match &self.run {
                    Some(run) => (tr("Stop test"), pictures::stop, !run.progress.stopped()),
                    None => (tr("Start test"), pictures::play, self.ready(sample)),
                };
                let start = main_button(ui, ready, name, draw).on_hover_text("F5");
                if start.clicked() {
                    self.toggle(ui.ctx(), sample, interval);
                }
                let outcome = self.outcomes[self.page as usize].as_ref();
                let copy = drawn_button(ui, outcome.is_some(), tr("Copy result"), pictures::copy);
                if let Some(outcome) = outcome
                    && copy.clicked()
                {
                    ui.ctx().copy_text(as_text(self.page, outcome));
                }
            });
        });
        open
    }

    fn ready(&self, sample: Option<&SystemSample>) -> bool {
        sample.is_some_and(|sample| match self.page {
            Page::Stress => self.processor || self.adapter(sample).is_some(),
            Page::Disk => self.drive(sample).is_some(),
            Page::Memory => true,
            Page::Network => self.agreed,
        })
    }

    /// The chosen adapter, or else the first one.
    fn gpu<'a>(&self, sample: &'a SystemSample) -> Option<&'a GpuSample> {
        let mut gpus = sample.gpus.iter();
        let chosen = gpus.find(|gpu| Some(&gpu.id) == self.adapter.as_ref());
        chosen.or(sample.gpus.first())
    }

    /// The adapter to test, if one is wanted.
    fn adapter(&self, sample: &SystemSample) -> Option<Arc<str>> {
        let wanted = self.graphics && cfg!(windows);
        wanted.then(|| self.gpu(sample).map(|gpu| gpu.id.clone()))?
    }

    fn drive(&self, sample: &SystemSample) -> Option<Arc<str>> {
        let ids = sample.disks.iter().map(|disk| &disk.id);
        let chosen = ids.clone().find(|id| Some(*id) == self.drive.as_ref());
        chosen.or(ids.clone().next()).cloned()
    }

    /// Starts the test of this page, or stops the one that runs.
    fn toggle(&mut self, ctx: &Context, sample: Option<&SystemSample>, interval: Duration) {
        if let Some(run) = &self.run {
            run.progress.stop();
            return;
        }
        let Some(sample) = sample.filter(|_| self.ready(sample)) else {
            return;
        };
        let progress = Arc::new(Progress::new(ctx));
        let shared = progress.clone();
        let mut task = Task::default();
        match self.page {
            Page::Stress => {
                let limit = |index: usize| self.limited[index].then_some(self.limits[index]);
                let setup = stress::Setup {
                    processor: self.processor,
                    graphics: self.adapter(sample),
                    work: self.work,
                    seconds: self.seconds,
                    limits: [
                        limit(0).filter(|_| self.processor),
                        limit(1).filter(|_| self.adapter(sample).is_some()),
                    ],
                    interval,
                };
                let feed = self.feed.clone();
                task.start(ctx, move || Ok(stress::run(&shared, &setup, &feed)));
            }
            Page::Memory => {
                let available = sample.memory.available;
                task.start(ctx, move || {
                    Ok(memory::run(&shared, available, memory::LENGTH))
                });
            }
            Page::Disk => {
                let Some(drive) = self.drive(sample) else {
                    return;
                };
                let free = sample.disks.iter().find(|disk| disk.id == drive);
                let needed = (self.size as u64) << 20;
                if free.is_none_or(|disk| disk.available < needed * 2) {
                    self.outcomes[self.page as usize] = Some(Outcome {
                        findings: Findings::default(),
                        problem: Some(
                            tr("The drive needs twice the size of the file free.").into(),
                        ),
                    });
                    return;
                }
                let (blocks, passes) = (self.size, self.passes);
                let ids: Vec<_> = sample.disks.iter().map(|disk| disk.id.clone()).collect();
                task.start(ctx, move || {
                    let mount = |id: &Arc<str>| resourcemon_collectors::mount_point(id);
                    let setup = disk::Setup {
                        drive: mount(&drive),
                        mounts: ids.iter().map(mount).collect(),
                        blocks,
                        passes,
                    };
                    Ok(disk::run(&shared, &setup))
                });
            }
            Page::Network => {
                let provider = self.provider;
                task.start(ctx, move || Ok(network::run(&shared, provider)));
            }
        }
        self.outcomes[self.page as usize] = None;
        self.run = Some(Run {
            page: self.page,
            progress,
            task,
            started: Instant::now(),
        });
    }

    /// `height` is that of the page, which the last chart fills.
    fn content(&mut self, ui: &mut Ui, sample: Option<&SystemSample>, height: f32) {
        let top = ui.cursor().top();
        ui.label(RichText::new(self.page.title()).font(theme::semibold(26.0)));
        ui.add_space(2.0);
        ui.label(RichText::new(self.page.about(self.provider)).weak());
        ui.add_space(10.0);
        let Some(sample) = sample else {
            ui.label(tr("Waiting for the first reading…"));
            return;
        };
        let here = self.run.as_ref().filter(|run| run.page == self.page);
        let findings = here.map(|run| run.progress.findings().clone());
        let outcome = self.outcomes[self.page as usize].as_ref();
        let problem = outcome.and_then(|outcome| outcome.problem.clone());
        let findings = findings.or(outcome.map(|outcome| outcome.findings.clone()));
        let findings = findings.unwrap_or_default();
        if let Some(problem) = problem {
            ui.label(RichText::new(problem).color(theme::palette(ui).critical));
            ui.add_space(8.0);
        }
        match self.page {
            Page::Stress => {
                self.stress(ui, sample, &findings);
                table(ui, &self.loads(sample, &findings));
                others(ui, &[], &findings);
            }
            Page::Memory => {
                let names = [tr("Read"), tr("Write"), tr("Copy"), tr("Latency")];
                let lines = names.map(|name| {
                    let value = value(&findings, name).unwrap_or(format::MISSING);
                    (name.to_owned(), value.to_owned())
                });
                let head = (tr("Measurement").into(), tr("Median result").into());
                card(ui, |ui| {
                    results(ui, &[&[head], &lines[..]].concat());
                });
            }
            Page::Disk => {
                ui.add_enabled_ui(self.run.is_none(), |ui| self.disk_choices(ui, sample));
                ui.add_space(10.0);
                let [read, write] = [disk::READ, disk::WRITE].map(|color| colors(ui)[color]);
                let names = [(tr("Read"), read), (tr("Write"), write)];
                large(ui, &names, &findings);
            }
            Page::Network => {
                let server = value(&findings, tr("Tested against")).map(str::to_owned);
                self.network_choices(ui, server.as_deref());
                ui.add_space(10.0);
                let text = theme::palette(ui).text;
                let names = [tr("Download"), tr("Upload"), self.provider.latency()];
                // The choices have these.
                let above = [tr("Provider"), tr("Tested against")];
                let mut findings = findings.clone();
                findings
                    .lines
                    .retain(|(name, _)| !above.contains(&name.as_str()));
                large(ui, &names.map(|name| (name, text)), &findings);
            }
        }
        ui.add_space(12.0);
        let empty = match self.page {
            Page::Stress => stress::load(),
            Page::Memory => memory::speeds(),
            Page::Disk => disk::speeds(vec![
                Series::new(tr("Read"), disk::READ, false),
                Series::new(tr("Write"), disk::WRITE, true),
            ]),
            Page::Network => network::speeds(vec![network::series(false), network::series(true)]),
        };
        let mut plots: Vec<_> = findings.plots.iter().filter(|plot| plot.some()).collect();
        if plots.is_empty() {
            plots.push(&empty);
        }
        let used = ui.cursor().top() - top;
        for (index, plot) in plots.into_iter().enumerate() {
            // The first one fills the page. Any other is below that.
            let height = if index > 0 {
                ui.add_space(12.0);
                0.0
            } else {
                height - used
            };
            draw(ui, plot, height.max(150.0));
        }
    }

    /// The choices for the processor and graphics, and what they do now.
    fn stress(&mut self, ui: &mut Ui, sample: &SystemSample, findings: &Findings) {
        let shown = self.picture.as_ref().map(|(image, _)| image);
        if findings.picture.as_ref().map(Arc::as_ptr) != shown.map(Arc::as_ptr) {
            self.picture = findings.picture.clone().map(|image| {
                let options = TextureOptions::LINEAR;
                let texture = ui.ctx().load_texture("work", image.clone(), options);
                (image, texture)
            });
        }
        let idle = self.run.is_none();
        let beside = ui.available_width() > CHOICES + 280.0;
        if beside {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(CHOICES);
                    ui.add_enabled_ui(idle, |ui| self.stress_choices(ui, sample));
                });
                ui.add_space(8.0);
                ui.vertical(|ui| self.preview(ui, sample));
            });
        } else {
            ui.add_enabled_ui(idle, |ui| self.stress_choices(ui, sample));
            ui.add_space(8.0);
            self.preview(ui, sample);
        }
        ui.add_space(12.0);
        if let Some(run) = self.run.as_ref().filter(|run| run.page == Page::Stress) {
            let part = run.started.elapsed().as_secs_f32() / self.seconds as f32;
            ui.add(ProgressBar::new(part.min(1.0)).desired_height(6.0));
            ui.add_space(8.0);
        }
    }

    /// What the graphics adapter draws, or how busy each logical processor is when it draws nothing.
    fn preview(&self, ui: &mut Ui, sample: &SystemSample) {
        let palette = theme::palette(ui);
        let graphics = self.adapter(sample).is_some();
        ui.label(heading(if graphics {
            tr("GPU workload preview")
        } else {
            tr("Logical processors")
        }));
        ui.add_space(4.0);
        let size = vec2(ui.available_width(), 228.0);
        let (area, _) = ui.allocate_exact_size(size, Sense::hover());
        let line = Stroke::new(1.0, palette.border);
        // What the adapter draws has this color at its edges.
        let fill = match &self.picture {
            Some(_) if graphics => Color32::from_rgb(7, 12, 15),
            _ => palette.background,
        };
        ui.painter().rect(area, 4, fill, line, StrokeKind::Inside);
        let inside = area.shrink(if graphics { 1.0 } else { 8.0 });
        if !graphics {
            let builder = eframe::egui::UiBuilder::new().max_rect(inside);
            ui.scope_builder(builder, |ui| processors(ui, &sample.cpu.logical));
            return;
        }
        if let Some((_, texture)) = &self.picture {
            let size = texture.resolution_vec2();
            let scale = (inside.width() / size.x).min(inside.height() / size.y);
            let place = Rect::from_center_size(inside.center(), size * scale);
            let name = tr("What the graphics adapter draws now");
            let image = Image::new(texture).fit_to_exact_size(size * scale);
            ui.put(place, image.alt_text(name));
        } else {
            say(ui, inside, tr("The preview starts with the GPU test"));
        }
    }

    /// For the processor and the graphics adapter: how busy and how warm they are, and the highest values.
    fn loads(&self, sample: &SystemSample, findings: &Findings) -> Loads {
        let highest = |plot: usize, series: usize| {
            let series = findings.plots.get(plot)?.series.get(series)?;
            let values = series.points.iter().map(|at| at[1] as f32);
            values.reduce(f32::max)
        };
        let gpu = self.gpu(sample);
        let now = [
            (sample.cpu.total, sample.cpu.temperature),
            (
                gpu.and_then(|gpu| gpu.usage),
                gpu.and_then(|gpu| gpu.temperature),
            ),
        ];
        let ended = self.run.is_none() && findings.plots.iter().any(Plot::some);
        let mut rows = [[None; 3]; 2];
        for (index, (busy, warm)) in now.into_iter().enumerate() {
            let busy = if ended { highest(0, index) } else { busy };
            rows[index] = [busy, warm, highest(1, index)];
        }
        Loads { ended, rows }
    }

    fn stress_choices(&mut self, ui: &mut Ui, sample: &SystemSample) {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(heading(tr("Configuration")));
        ui.add_space(4.0);
        ui.label(tr("Workload"));
        let possible = cfg!(windows) && !sample.gpus.is_empty();
        let now = [self.processor, self.adapter(sample).is_some()];
        let kinds = [
            ("CPU + GPU", [true, true]),
            ("CPU", [true, false]),
            ("GPU", [false, true]),
        ];
        ui.horizontal(|ui| {
            // Their borders lie on each other.
            ui.spacing_mut().item_spacing.x = -1.0;
            for (index, (name, kind)) in kinds.into_iter().enumerate() {
                let enabled = possible || !kind[1];
                let joined = |ui: &mut Ui| joined(ui, name, now == kind, index, kinds.len());
                if ui.add_enabled_ui(enabled, joined).inner.clicked() {
                    [self.processor, self.graphics] = kind;
                }
            }
        });
        if !cfg!(windows) {
            ui.weak(tr("The GPU can only be tested on Windows."));
        }
        if let Some(gpu) = self.gpu(sample).filter(|_| now[1]) {
            field(ui, tr("Graphics adapter"), &gpu.name, CHOICES, |ui| {
                for one in &sample.gpus {
                    if ui.selectable_label(one.id == gpu.id, &*one.name).clicked() {
                        self.adapter = Some(one.id.clone());
                    }
                }
            });
            let id = ui.scope_id().with("graphics options");
            expander(ui, id, tr("Advanced GPU options"), |ui| {
                let name =
                    |work: Option<GraphicsWork>| work.map_or(tr("All kinds in turn"), stress::name);
                let width = ui.available_width();
                field(ui, tr("Kind of work"), name(self.work), width, |ui| {
                    for work in [None].into_iter().chain(GraphicsWork::ALL.map(Some)) {
                        ui.selectable_value(&mut self.work, work, name(work));
                    }
                });
            });
        }
        let minutes = |seconds: u32| tf!("{count} min", count = seconds / 60);
        field(ui, tr("Duration"), &minutes(self.seconds), 110.0, |ui| {
            for one in [1, 3, 5, 10, 15, 30] {
                ui.selectable_value(&mut self.seconds, one * 60, minutes(one * 60));
            }
        });
        let id = ui.scope_id().with("limits");
        expander(ui, id, tr("Temperature limits"), |ui| {
            self.limit_choices(ui, sample);
        });
    }

    fn limit_choices(&mut self, ui: &mut Ui, sample: &SystemSample) {
        let gpu = self.gpu(sample).filter(|_| self.adapter(sample).is_some());
        let now = [
            sample.cpu.temperature.filter(|_| self.processor),
            gpu.and_then(|gpu| gpu.temperature),
        ];
        for (index, name) in [
            tr("Stop when the CPU reaches"),
            tr("Stop when the GPU reaches"),
        ]
        .into_iter()
        .enumerate()
        {
            let known = now[index].is_some();
            // A limit without readings would end the test at once.
            self.limited[index] &= known;
            let check = Check::new(&mut self.limited[index], name);
            ui.add_enabled(known, check);
            let slider = Slider::new(&mut self.limits[index], 40.0..=110.0).suffix(" °C");
            ui.add_enabled(self.limited[index], slider.step_by(1.0))
                .accessible_name(name);
            let text = match now[index] {
                Some(_) => tf!(
                    "now {temperature}",
                    temperature = format::temperature(now[index])
                ),
                None => tr("No temperature is available.").into(),
            };
            ui.weak(text);
        }
    }

    fn disk_choices(&mut self, ui: &mut Ui, sample: &SystemSample) {
        let drive = self.drive(sample);
        let disk = sample
            .disks
            .iter()
            .find(|disk| Some(&disk.id) == drive.as_ref());
        let room = ui.available_width() - 3.0 * ui.spacing().item_spacing.x;
        let widths = [2.0, 1.0, 1.0, 0.8].map(|part| room * part / 4.8);
        ui.horizontal_top(|ui| {
            let name = disk.map_or(tr("No drive"), |disk| &*disk.name);
            field(ui, tr("Drive"), name, widths[0], |ui| {
                for disk in &sample.disks {
                    let now = Some(&disk.id) == drive.as_ref();
                    if ui.selectable_label(now, &*disk.name).clicked() {
                        self.drive = Some(disk.id.clone());
                    }
                }
            });
            ui.vertical(|ui| {
                ui.set_width(widths[1]);
                ui.label(tr("Free space"));
                ui.add_space(4.0);
                ui.label(format::bytes(disk.map(|disk| disk.available)));
            });
            let size = |mebibytes: usize| format::bytes(Some((mebibytes as u64) << 20));
            let now = size(self.size);
            field(ui, tr("Size of the file"), &now, widths[2], |ui| {
                for mebibytes in [256, 1_024, 2_048] {
                    ui.selectable_value(&mut self.size, mebibytes, size(mebibytes));
                }
            });
            let now = self.passes.to_string();
            field(ui, tr("Passes"), &now, widths[3], |ui| {
                for count in [1, 3, 5] {
                    ui.selectable_value(&mut self.passes, count, count.to_string());
                }
            });
        });
    }

    /// Who measures, and what the user agrees to with that.
    fn network_choices(&mut self, ui: &mut Ui, server: Option<&str>) {
        let idle = self.run.is_none();
        let before = self.provider;
        ui.horizontal_top(|ui| {
            ui.add_enabled_ui(idle, |ui| {
                field(ui, tr("Provider"), self.provider.name(), 220.0, |ui| {
                    for provider in Provider::ALL {
                        ui.selectable_value(&mut self.provider, provider, provider.name());
                    }
                });
            });
            ui.add_space(16.0);
            ui.vertical(|ui| {
                ui.label(tr("Tested against"));
                ui.add_space(4.0);
                ui.add(Label::new(server.unwrap_or(format::MISSING)).truncate());
            });
        });
        if self.provider != before {
            self.agreed = false;
            self.outcomes[Page::Network as usize] = None;
        }
        ui.add_space(8.0);
        let room = ui.available_width();
        let check = Check::new(&mut self.agreed, self.provider.consent()).room(room);
        ui.add_enabled(idle, check);
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            for (name, address) in self.provider.policies() {
                ui.hyperlink_to(name, address);
            }
        });
    }
}

struct Loads {
    /// The first column then has the highest load instead of the load now.
    ended: bool,
    rows: [[Option<f32>; 3]; 2],
}

fn heading(text: &str) -> RichText {
    RichText::new(text).font(theme::semibold(16.0))
}

/// A list with its name above.
fn field(ui: &mut Ui, name: &str, selected: &str, width: f32, options: impl FnOnce(&mut Ui)) {
    ui.vertical(|ui| {
        ui.set_width(width);
        ui.label(name);
        let list = ComboBox::from_id_salt(name)
            .width(width)
            .truncate()
            .selected_text(selected)
            .show_ui(ui, options);
        named_list(list.response, name);
    });
}

/// One of several buttons without gaps.
fn joined(
    ui: &mut Ui,
    name: &str,
    selected: bool,
    index: usize,
    count: usize,
) -> eframe::egui::Response {
    let palette = theme::palette(ui);
    let [left, right] = [index == 0, index + 1 == count].map(|round| if round { 4 } else { 0 });
    let round = CornerRadius {
        nw: left,
        sw: left,
        ne: right,
        se: right,
    };
    let mut text = RichText::new(name).size(13.0);
    let mut line = palette.border;
    if selected {
        text = text.color(palette.selected_text);
        line = palette.accent;
    }
    let mut button = Button::new(text)
        .min_size(vec2(72.0, 28.0))
        .corner_radius(round)
        .stroke(Stroke::new(1.0, line));
    if selected {
        button = button.fill(palette.selected);
    }
    let response = ui.add(button);
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, selected, name));
    response
}

/// The button that a page is for, filled with the accent.
fn main_button(ui: &mut Ui, enabled: bool, name: &str, draw: Draw) -> eframe::egui::Response {
    let palette = theme::palette(ui);
    let button = |ui: &mut Ui| {
        let color = theme::on(palette.accent);
        let font = theme::semibold(13.0);
        let text = ui.painter().layout_no_wrap(name.to_owned(), font, color);
        let size = vec2((text.size().x + 46.0).max(112.0), 30.0);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
        let fill = if response.hovered() {
            palette.accent.gamma_multiply(0.85)
        } else {
            palette.accent
        };
        let line = if response.has_focus() {
            Stroke::new(2.0, palette.text)
        } else {
            Stroke::NONE
        };
        ui.painter().rect(rect, 4, fill, line, StrokeKind::Outside);
        let left = rect.center().x - (text.size().x + 20.0) / 2.0;
        draw(ui.painter(), pos2(left + 7.0, rect.center().y), color);
        let at = pos2(left + 20.0, rect.center().y - text.size().y / 2.0);
        ui.painter().galley(at, text, color);
        response
    };
    ui.add_enabled_ui(enabled, button).inner
}

/// A few words in the middle of something that is still empty.
fn say(ui: &mut Ui, area: Rect, text: &str) {
    let text = RichText::new(text).weak();
    ui.put(area, Label::new(text).wrap().halign(Align::Center));
}

/// How busy each logical processor is, as small bars.
fn processors(ui: &mut Ui, busy: &[f32]) {
    if busy.is_empty() {
        say(ui, ui.max_rect(), tr("Unavailable"));
        return;
    }
    let palette = theme::palette(ui);
    let scroll = ScrollArea::vertical().id_salt("processors");
    scroll.auto_shrink(false).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(6.0);
            for (index, busy) in busy.iter().enumerate() {
                let (area, cell) = ui.allocate_exact_size(vec2(88.0, 36.0), Sense::hover());
                let share = format!("{busy:.0}%");
                cell.widget_info(|| {
                    WidgetInfo::labeled(Role::ProgressIndicator, true, format!("{index}: {share}"))
                });
                let line = Stroke::new(1.0, palette.border);
                let painter = ui.painter();
                painter.rect(area, 4, palette.control, line, StrokeKind::Inside);
                let inside = area.shrink2(vec2(8.0, 6.0));
                let font = FontId::proportional(12.0);
                painter.text(
                    inside.min,
                    Align2::LEFT_TOP,
                    index,
                    font.clone(),
                    palette.header_weak,
                );
                painter.text(
                    inside.right_top(),
                    Align2::RIGHT_TOP,
                    share,
                    font,
                    palette.text,
                );
                let mut bar = inside;
                bar.min.y = bar.max.y - 3.0;
                painter.rect_filled(bar, 1.5, palette.track);
                bar.set_width(bar.width() * (busy / 100.0).clamp(0.0, 1.0));
                painter.rect_filled(bar, 1.5, palette.chart.cpu);
            }
        });
    });
}

/// Something with a border and the background of a control.
fn card(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    let palette = theme::palette(ui);
    Frame::new()
        .fill(palette.control)
        .stroke(Stroke::new(1.0, palette.border))
        .corner_radius(4)
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.visuals_mut().weak_text_color = Some(palette.header_weak);
            contents(ui);
        });
}

fn table(ui: &mut Ui, loads: &Loads) {
    let palette = theme::palette(ui);
    card(ui, |ui| {
        let width = (ui.available_width() - 3.0 * 12.0) / 4.0;
        let grid = Grid::new("loads").min_col_width(width).max_col_width(width);
        grid.spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("");
            ui.label(if loads.ended {
                tr("Peak utilization")
            } else {
                tr("Utilization")
            });
            ui.label(tr("Temperature"));
            ui.label(tr("Peak temperature"));
            ui.end_row();
            let names = [
                ("CPU", palette.readout.cpu),
                ("GPU (3D)", palette.readout.gpu),
            ];
            for ((name, color), [busy, warm, peak]) in names.into_iter().zip(loads.rows) {
                let name = RichText::new(name).font(theme::semibold(14.0));
                ui.label(name.color(color));
                ui.label(format::percent(busy));
                ui.label(format::temperature(warm));
                ui.label(format::temperature(peak));
                ui.end_row();
            }
        });
    });
}

fn value<'a>(findings: &'a Findings, name: &str) -> Option<&'a str> {
    let line = findings.lines.iter().find(|(other, _)| other == name);
    line.map(|(_, value)| &**value)
}

/// The most important results beside each other, and the others below.
fn large(ui: &mut Ui, names: &[(&str, Color32)], findings: &Findings) {
    let palette = theme::palette(ui);
    card(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 24.0;
        ui.columns(names.len(), |columns| {
            for (index, (ui, (name, color))) in columns.iter_mut().zip(names).enumerate() {
                ui.label(*name);
                let value = value(findings, name).unwrap_or(format::MISSING);
                let (value, more) = value.split_once('\n').unwrap_or((value, ""));
                let text = RichText::new(value).font(theme::semibold(26.0));
                ui.label(text.color(*color));
                if !more.is_empty() {
                    ui.weak(more);
                }
                if index > 0 {
                    let x = ui.max_rect().left() - 12.0;
                    let line = Stroke::new(1.0, palette.border);
                    ui.painter().vline(x, ui.min_rect().y_range(), line);
                }
            }
        });
    });
    others(ui, names, findings);
}

/// The results that are not `shown` larger.
fn others(ui: &mut Ui, shown: &[(&str, Color32)], findings: &Findings) {
    let text = |(name, value): &(String, String)| {
        let shown = shown.iter().any(|(other, _)| other == name);
        (!shown).then(|| format!("{name}: {value}"))
    };
    let others: Vec<_> = findings.lines.iter().filter_map(text).collect();
    if !others.is_empty() {
        ui.add_space(4.0);
        ui.weak(others.join("  ·  "));
    }
}

fn as_text(page: Page, outcome: &Outcome) -> String {
    let mut text = tf!(
        "ResourceMon performance test: {name}\n",
        name = page.title()
    );
    if let Some(problem) = &outcome.problem {
        text += &format!("{problem}\n");
    }
    let findings = &outcome.findings;
    for (name, value) in findings.lines.iter().chain(&findings.peaks) {
        text += &format!("{name}: {}\n", value.replace('\n', ", "));
    }
    text
}

/// Names at the left and values at the right, below a line that names both.
fn results(ui: &mut Ui, lines: &[(String, String)]) {
    let bold = |text: &str| RichText::new(text).font(theme::semibold(14.0));
    ui.spacing_mut().item_spacing.y = 4.0;
    for (index, (name, value)) in lines.iter().enumerate() {
        if index > 0 {
            ui.separator();
        }
        ui.horizontal(|ui| {
            ui.label(if index == 0 { bold(name) } else { name.into() });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(bold(value));
            });
        });
    }
}

fn colors(ui: &Ui) -> [Color32; 6] {
    let chart = theme::palette(ui).chart;
    [
        chart.cpu,
        chart.memory,
        chart.disks[0],
        chart.disks[1],
        chart.network,
        chart.gpu,
    ]
}

/// A chart with its title and legend, all together this high.
fn draw(ui: &mut Ui, plot: &Plot, height: f32) {
    let palette = theme::palette(ui);
    let colors = colors(ui);
    let bottom = ui.cursor().top() + height;
    let some = plot.some();
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!("{} ({})", plot.title, plot.unit)).font(theme::semibold(14.0)),
        );
        // Before the test, all that it will have.
        let there = |series: &&Series| !some || !series.points.is_empty();
        for series in plot.series.iter().filter(there) {
            let (rect, _) = ui.allocate_exact_size(vec2(22.0, 14.0), Sense::hover());
            let ends = [rect.left_center(), rect.right_center()];
            line(ui.painter(), &ends, colors[series.color % 6], series.dashed);
            ui.label(&series.name);
        }
    });
    let height = (bottom - ui.cursor().top()).max(120.0);
    let size = vec2(ui.available_width(), height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| {
        WidgetInfo::labeled(Role::Image, true, tf!("{title} chart", title = plot.title))
    });
    let points = || plot.series.iter().flat_map(|series| &series.points);
    let most = |axis: usize| points().map(|at| at[axis]).fold(0.0, f64::max);
    let top = if plot.unit == "%" {
        100.0
    } else {
        round_up((most(1) * 1.05).max(1.0))
    };
    let end = most(0).max(0.01);
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let value = |part: f32| label(top * f64::from(part));
    let scale = (some || plot.unit == "%").then(|| QUARTERS.map(value));
    let left = labels_width(&painter, scale.into_iter().flatten());
    let area = Rect::from_min_max(rect.min + vec2(left, 8.0), rect.max - vec2(12.0, 24.0));
    if !area.is_positive() {
        return;
    }
    let grid = Stroke::new(1.0, palette.border);
    let font = FontId::proportional(12.0);
    for quarter in 0..=4_u8 {
        let part = f32::from(quarter) / 4.0;
        let y = area.bottom() - area.height() * part;
        painter.hline(area.x_range(), y, grid);
        if some || plot.unit == "%" {
            let at = pos2(area.left() - 6.0, y);
            painter.text(
                at,
                Align2::RIGHT_CENTER,
                value(part),
                font.clone(),
                palette.weak,
            );
        }
        if !some {
            continue;
        }
        let x = area.left() + area.width() * part;
        let align = if quarter == 4 {
            Align2::RIGHT_TOP
        } else {
            Align2::CENTER_TOP
        };
        let text = format!("{} {}", label(end * f64::from(part)), plot.across);
        painter.text(
            pos2(x, area.bottom() + 5.0),
            align,
            text,
            font.clone(),
            palette.weak,
        );
    }
    if !some {
        // Between two lines.
        let quarter = area.height() / 4.0;
        let place = area.with_min_y(area.top() + quarter);
        let place = place.with_max_y(area.top() + 2.0 * quarter);
        say(ui, place, tr("The chart starts with the test"));
        return;
    }
    let place = |at: &[f64; 2]| {
        let x = area.left() + area.width() * (at[0] / end) as f32;
        pos2(
            x,
            area.bottom() - area.height() * (at[1] / top).min(1.0) as f32,
        )
    };
    for series in &plot.series {
        let color = colors[series.color % 6];
        let points: Vec<_> = series.points.iter().map(place).collect();
        if let [only] = &*points {
            painter.circle_filled(*only, 3.0, color);
        }
        line(&painter, &points, color, series.dashed);
    }
    if let Some(pointer) = response.hover_pos().filter(|at| area.contains(*at)) {
        painter.vline(pointer.x, area.y_range(), Stroke::new(1.0, palette.weak));
        let x = f64::from((pointer.x - area.left()) / area.width()) * end;
        response.on_hover_ui_at_pointer(|ui| {
            for series in &plot.series {
                let nearest = series
                    .points
                    .iter()
                    .min_by(|a, b| (a[0] - x).abs().total_cmp(&(b[0] - x).abs()));
                if let Some(at) = nearest {
                    ui.label(format!("{}: {:.1} {}", series.name, at[1], plot.unit));
                }
            }
        });
    }
}

fn label(value: f64) -> String {
    if value >= 10.0 || value == 0.0 {
        format!("{value:.0}")
    } else if value >= 1.0 {
        format!("{value:.1}")
    } else {
        format!("{value:.2}")
    }
}

fn line(
    painter: &eframe::egui::Painter,
    points: &[eframe::egui::Pos2],
    color: Color32,
    dashed: bool,
) {
    let stroke = Stroke::new(2.0, color);
    if dashed {
        painter.extend(Shape::dashed_line(points, stroke, 6.0, 4.0));
    } else {
        painter.add(Shape::line(points.to_vec(), stroke));
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::{Harness, kittest::Queryable};

    use super::{super::Series, *};

    #[test]
    fn a_chart_names_its_lines_and_tells_values_under_the_pointer() {
        let with = |name, color, points: &[[f64; 2]]| Series {
            points: points.into(),
            ..Series::new(name, color, color == 5)
        };
        let lines = vec![
            with("CPU", 0, &[[0.0, 10.0], [10.0, 90.0]]),
            with("GPU", 5, &[[5.0, 0.25]]),
            with("Nothing", 1, &[]),
        ];
        let findings = Findings {
            lines: vec![("CPU score".into(), "7 million".into())],
            plots: vec![Plot::new("Work", "%", "s", lines)],
            ..Default::default()
        };
        let before = stress::load();
        let mut ready = false;
        let mut harness = Harness::new_ui(move |ui| {
            if !std::mem::replace(&mut ready, true) {
                theme::install_fonts(ui.ctx());
                return;
            }
            results(ui, &findings.lines);
            draw(ui, &findings.plots[0], 200.0);
            ui.push_id("before", |ui| draw(ui, &before, 200.0));
        });
        harness.run_steps(3);
        for label in ["CPU score", "7 million", "Work (%)", "Load (%)"] {
            harness.get_by_label(label);
        }
        assert!(harness.query_by_label("Nothing").is_none());
        // The chart that waits has the names already.
        assert_eq!(harness.query_all_by_label("GPU").count(), 2);
        let chart = harness.get_by_label("Work chart").rect();
        harness.hover_at(chart.right_center() - vec2(13.0, 0.0));
        harness.run_steps(30);
        harness.get_by_label("CPU: 90.0 %");
        harness.get_by_label("GPU: 0.2 %");
    }
}
