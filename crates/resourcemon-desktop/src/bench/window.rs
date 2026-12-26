//! The window with the tests. One runs at a time, beside the app, which goes on collecting.

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use eframe::egui::{
    Align, Align2, Button, CentralPanel, Color32, ColorImage, ComboBox, Context, FontId, Frame,
    Grid, Image, Key, Label, Layout, Panel, ProgressBar, Rect, RichText, Role, ScrollArea, Sense,
    Shape, Slider, Stroke, TextureHandle, TextureOptions, Ui, ViewportBuilder, ViewportCommand,
    ViewportId, WidgetInfo, pos2, vec2,
};
use resourcemon_collectors::GraphicsWork;
use resourcemon_core::SystemSample;
use resourcemon_monitor::{format, round_up};

use super::{End, Findings, Plot, Progress, disk, memory, network, stress};
use crate::{
    background::Task,
    theme,
    widgets::{Check, tab, told_to_close},
};
use crate::{lang::tr, tf};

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
            Self::Stress => tr("CPU and GPU"),
            Self::Memory => tr("Memory"),
            Self::Disk => tr("Disk"),
            Self::Network => tr("Network"),
        }
    }

    fn about(self) -> &'static str {
        match self {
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
            Self::Network => tr(
                "Measures latency, download and upload with Cloudflare's public speed test servers. Cloudflare sees your \
                 internet address. A run can use up to 145 MB.",
            ),
        }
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
        let builder = ViewportBuilder::default()
            .with_app_id("ResourceMon")
            .with_title(tr("ResourceMon Performance Tests"))
            .with_inner_size([860.0, 660.0])
            .with_min_inner_size([620.0, 480.0]);
        ctx.show_viewport_immediate(Self::id(), builder, |ui, _| {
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
            Panel::top("pages")
                .resizable(false)
                .frame(Frame::new().fill(palette.header).inner_margin(6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for page in Page::ALL {
                            let running = self.run.as_ref().is_some_and(|run| run.page == page);
                            let name = page.name();
                            let name = if running {
                                tf!("{name} (running)", name)
                            } else {
                                name.into()
                            };
                            if tab(ui, &name, self.page == page, 14.0).clicked() {
                                self.page = page;
                            }
                        }
                    });
                });
            Panel::bottom("run")
                .resizable(false)
                .frame(Frame::new().fill(palette.header).inner_margin(10))
                .show(ui, |ui| open &= self.footer(ui, sample, interval));
            let frame = Frame::new().fill(palette.card).inner_margin(14);
            CentralPanel::default().frame(frame).show(ui, |ui| {
                ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| self.content(ui, sample));
            });
            open
        })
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
            if let Some(run) = &self.run {
                let seconds = run.started.elapsed().as_secs();
                let step = run.progress.findings().step.clone();
                let text = format!("{}: {step}. {seconds} s", run.page.name());
                ui.add(Label::new(text).truncate());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let button = |text| Button::new(text).min_size(vec2(96.0, 28.0));
                let (name, ready) = match &self.run {
                    Some(run) => (tr("Stop test"), !run.progress.stopped()),
                    None => (tr("Start test"), self.ready(sample)),
                };
                let start = ui.add_enabled(ready, button(name)).on_hover_text("F5");
                if start.clicked() {
                    self.toggle(ui.ctx(), sample, interval);
                }
                let outcome = self.outcomes[self.page as usize].as_ref();
                let copy = ui.add_enabled(outcome.is_some(), button(tr("Copy result")));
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
            Page::Memory | Page::Network => true,
        })
    }

    /// The adapter to test, if one is wanted.
    fn adapter(&self, sample: &SystemSample) -> Option<Arc<str>> {
        let gpus = sample.gpus.iter().map(|gpu| &gpu.id);
        let chosen = gpus.clone().find(|id| Some(*id) == self.adapter.as_ref());
        let wanted = self.graphics && cfg!(windows);
        wanted.then(|| chosen.or(gpus.clone().next()).cloned())?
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
                let setup = disk::Setup {
                    drive: PathBuf::from(&*drive),
                    blocks: self.size,
                    passes: self.passes,
                };
                task.start(ctx, move || Ok(disk::run(&shared, &setup)));
            }
            Page::Network => task.start(ctx, move || Ok(network::run(&shared))),
        }
        self.outcomes[self.page as usize] = None;
        self.run = Some(Run {
            page: self.page,
            progress,
            task,
            started: Instant::now(),
        });
    }

    fn content(&mut self, ui: &mut Ui, sample: Option<&SystemSample>) {
        ui.label(RichText::new(self.page.name()).font(theme::semibold(20.0)));
        ui.label(RichText::new(self.page.about()).weak());
        ui.add_space(8.0);
        let Some(sample) = sample else {
            ui.label(tr("Waiting for the first reading…"));
            return;
        };
        let running = self.run.is_some();
        ui.add_enabled_ui(!running, |ui| match self.page {
            Page::Stress => self.stress_choices(ui, sample),
            Page::Disk => self.disk_choices(ui, sample),
            Page::Memory | Page::Network => {}
        });
        ui.add_space(8.0);
        let here = self.run.as_ref().filter(|run| run.page == self.page);
        if let Some(run) = here {
            if self.page == Page::Stress {
                let part = run.started.elapsed().as_secs_f32() / self.seconds as f32;
                ui.add(ProgressBar::new(part.min(1.0)).desired_height(6.0));
            }
            let findings = run.progress.findings();
            let shown = self.picture.as_ref().map(|(image, _)| image);
            if findings.picture.as_ref().map(Arc::as_ptr) != shown.map(Arc::as_ptr) {
                self.picture = findings.picture.clone().map(|image| {
                    let options = TextureOptions::LINEAR;
                    let texture = ui.ctx().load_texture("work", image.clone(), options);
                    (image, texture)
                });
            }
            if let Some((_, texture)) = &self.picture {
                ui.add_space(8.0);
                let name = tr("What the graphics adapter draws now");
                ui.add(Image::new(texture).corner_radius(4).alt_text(name));
                ui.add_space(8.0);
            }
            show(ui, &findings);
        } else if let Some(outcome) = &self.outcomes[self.page as usize] {
            if let Some(problem) = &outcome.problem {
                ui.label(RichText::new(problem).color(theme::palette(ui).critical));
            }
            show(ui, &outcome.findings);
        }
    }

    fn stress_choices(&mut self, ui: &mut Ui, sample: &SystemSample) {
        ui.horizontal(|ui| {
            ui.add(Check::new(&mut self.processor, "CPU"));
            if cfg!(windows) {
                ui.add_enabled(
                    !sample.gpus.is_empty(),
                    Check::new(&mut self.graphics, "GPU"),
                );
            } else {
                ui.label(RichText::new(tr("The GPU can only be tested on Windows.")).weak());
            }
            if let Some(adapter) = self.adapter(sample) {
                let named = |id: &Arc<str>| {
                    let gpu = sample.gpus.iter().find(|gpu| gpu.id == *id);
                    gpu.map_or("", |gpu| &*gpu.name).to_owned()
                };
                choose(ui, tr("Graphics adapter"), named(&adapter), |ui| {
                    for gpu in &sample.gpus {
                        let one = Some(gpu.id.clone());
                        let now = one.as_ref() == Some(&adapter);
                        if ui.selectable_label(now, &*gpu.name).clicked() {
                            self.adapter = one;
                        }
                    }
                });
                let name =
                    |work: Option<GraphicsWork>| work.map_or(tr("All kinds in turn"), stress::name);
                choose(ui, tr("Kind of work"), name(self.work).into(), |ui| {
                    for work in [None].into_iter().chain(GraphicsWork::ALL.map(Some)) {
                        ui.selectable_value(&mut self.work, work, name(work));
                    }
                });
            }
        });
        ui.horizontal(|ui| {
            let label = ui.label(tr("Duration"));
            let slider = Slider::new(&mut self.seconds, 10..=stress::LONGEST)
                .logarithmic(true)
                .suffix(" s");
            ui.add(slider).labelled_by(label.id);
        });
        let gpu = self.adapter(sample);
        let gpu = sample.gpus.iter().find(|one| Some(&one.id) == gpu.as_ref());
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
            ui.horizontal(|ui| {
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
                ui.label(RichText::new(text).weak());
            });
        }
    }

    fn disk_choices(&mut self, ui: &mut Ui, sample: &SystemSample) {
        ui.horizontal(|ui| {
            let drive = self.drive(sample);
            let disk = sample
                .disks
                .iter()
                .find(|disk| Some(&disk.id) == drive.as_ref());
            let name = disk.map_or(tr("No drive"), |disk| &*disk.name);
            choose(ui, tr("Drive"), name.into(), |ui| {
                for disk in &sample.disks {
                    let now = Some(&disk.id) == drive.as_ref();
                    if ui.selectable_label(now, &*disk.name).clicked() {
                        self.drive = Some(disk.id.clone());
                    }
                }
            });
            let size = |mebibytes: usize| format::bytes(Some((mebibytes as u64) << 20));
            choose(ui, tr("Size of the file"), size(self.size), |ui| {
                for mebibytes in [256, 1_024, 2_048] {
                    ui.selectable_value(&mut self.size, mebibytes, size(mebibytes));
                }
            });
            let passes = |count: usize| {
                if count == 1 {
                    tr("1 pass").into()
                } else {
                    tf!("{count} passes", count)
                }
            };
            choose(ui, tr("Passes"), passes(self.passes), |ui| {
                for count in [1, 3, 5] {
                    ui.selectable_value(&mut self.passes, count, passes(count));
                }
            });
            if let Some(disk) = disk {
                let free = format::bytes(Some(disk.available));
                ui.label(RichText::new(tf!("{free} free", free)).weak());
            }
        });
    }
}

fn choose(ui: &mut Ui, name: &str, selected: String, options: impl FnOnce(&mut Ui)) {
    ComboBox::from_id_salt(name)
        .selected_text(selected)
        .show_ui(ui, options)
        .response
        .on_hover_text(name)
        .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, name));
}

fn as_text(page: Page, outcome: &Outcome) -> String {
    let mut text = tf!("ResourceMon performance test: {name}\n", name = page.name());
    if let Some(problem) = &outcome.problem {
        text += &format!("{problem}\n");
    }
    for (name, value) in &outcome.findings.lines {
        text += &format!("{name}: {value}\n");
    }
    text
}

fn show(ui: &mut Ui, findings: &Findings) {
    Grid::new("results")
        .num_columns(2)
        .spacing([24.0, 4.0])
        .show(ui, |ui| {
            for (name, value) in &findings.lines {
                ui.label(name);
                ui.label(RichText::new(value).font(theme::semibold(15.0)));
                ui.end_row();
            }
        });
    for plot in &findings.plots {
        if plot.series.iter().any(|series| !series.points.is_empty()) {
            ui.add_space(10.0);
            draw(ui, plot);
        }
    }
}

fn draw(ui: &mut Ui, plot: &Plot) {
    let palette = theme::palette(ui);
    let colors = [
        palette.chart.cpu,
        palette.chart.memory,
        palette.chart.disk,
        palette.chart.second_disk,
        palette.chart.network,
        palette.chart.gpu,
    ];
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!("{} ({})", plot.title, plot.unit)).font(theme::semibold(14.0)),
        );
        for series in plot
            .series
            .iter()
            .filter(|series| !series.points.is_empty())
        {
            let (rect, _) = ui.allocate_exact_size(vec2(22.0, 14.0), Sense::hover());
            let ends = [rect.left_center(), rect.right_center()];
            line(ui.painter(), &ends, colors[series.color % 6], series.dashed);
            ui.label(&series.name);
        }
    });
    let size = vec2(ui.available_width(), 180.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| {
        WidgetInfo::labeled(Role::Image, true, tf!("{title} chart", title = plot.title))
    });
    let area = Rect::from_min_max(rect.min + vec2(64.0, 8.0), rect.max - vec2(12.0, 24.0));
    if !area.is_positive() {
        return;
    }
    let points = || plot.series.iter().flat_map(|series| &series.points);
    let most = |axis: usize| points().map(|at| at[axis]).fold(0.0, f64::max);
    let top = if plot.unit == "%" {
        100.0
    } else {
        round_up((most(1) * 1.05).max(1.0))
    };
    let end = most(0).max(0.01);
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let grid = Stroke::new(1.0, palette.border);
    let font = FontId::proportional(12.0);
    for quarter in 0..=4_u8 {
        let part = f32::from(quarter) / 4.0;
        let y = area.bottom() - area.height() * part;
        painter.hline(area.x_range(), y, grid);
        let value = label(top * f64::from(part));
        let at = pos2(area.left() - 6.0, y);
        painter.text(at, Align2::RIGHT_CENTER, value, font.clone(), palette.weak);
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
            plots: vec![
                Plot::new("Load", "%", "s", lines),
                Plot::new("Empty", "MB/s", "", vec![with("None", 0, &[])]),
            ],
            ..Default::default()
        };
        let mut ready = false;
        let mut harness = Harness::new_ui(move |ui| {
            if !std::mem::replace(&mut ready, true) {
                theme::install_fonts(ui.ctx());
                return;
            }
            show(ui, &findings);
        });
        harness.run_steps(3);
        for label in ["CPU score", "7 million", "Load (%)", "CPU", "GPU"] {
            harness.get_by_label(label);
        }
        assert!(harness.query_by_label("Nothing").is_none());
        assert!(harness.query_by_label("Empty chart").is_none());
        let chart = harness.get_by_label("Load chart").rect();
        harness.hover_at(chart.right_center() - vec2(13.0, 0.0));
        harness.run_steps(30);
        harness.get_by_label("CPU: 90.0 %");
        harness.get_by_label("GPU: 0.2 %");
    }
}
