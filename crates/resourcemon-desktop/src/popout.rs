//! A small window that follows one process or program, as WinMon's Pop-out Monitor.

use std::{sync::Arc, time::Duration};

use eframe::egui::{
    self, Align, Color32, Context, Frame, Key, Label, Layout, Modifiers, Panel, RichText, Ui,
    ViewportBuilder, ViewportId, WindowLevel, vec2,
};
use resourcemon_core::{
    CpuSample, DiskSample, GpuSample, History, MemorySample, SortKey, SystemSample, Usage,
};

use crate::{
    chart::{Chart, ChartKind, Review, Titles},
    dialog, format, pictures,
    resources::{Devices, Resource},
    theme, title,
    widgets::{Check, Draw, announced, choose, drawn_button, told_to_close},
};
use crate::{lang::tr, tf};

const RANGES: [u32; 3] = [2, 10, 30];
const SHOWN: [Resource; 4] = [
    Resource::Cpu,
    Resource::Disk(0),
    Resource::Disk(1),
    Resource::Gpu,
];

pub struct PopOut {
    /// Tells windows apart: one for each process or program.
    pub id: String,
    pub title: String,
    pub details: String,
    /// The present readings, or the last ones of an ended process.
    usage: Usage,
    running: bool,
    /// The readings of this target in the form of a machine's, which is what charts draw.
    history: History,
    devices: Devices,
    review: Review,
    minutes: u32,
    on_top: bool,
}

/// The readings of one moment as those of a machine: files, networks and devices are its two disks.
pub fn sample(elapsed: f64, usage: &Usage, total: u64) -> SystemSample {
    let disk = |id: &str, rate| DiskSample {
        id: id.into(),
        name: id.into(),
        total: 0,
        available: 0,
        read: rate,
        write: None,
        active: None,
        response_ms: None,
        ..Default::default()
    };
    SystemSample {
        elapsed,
        cpu: CpuSample {
            total: usage.cpu,
            ..Default::default()
        },
        memory: MemorySample {
            used: usage.memory.unwrap_or(0),
            total,
            ..Default::default()
        },
        disks: vec![
            disk(tr("I/O read"), usage.read),
            disk(tr("I/O write"), usage.write),
        ],
        gpus: vec![GpuSample {
            id: "".into(),
            name: "".into(),
            usage: usage.gpu,
            memory_used: usage.gpu_memory,
            memory_total: None,
            ..Default::default()
        }],
        ..Default::default()
    }
}

impl PopOut {
    pub fn new(id: String, title: String, details: String) -> Self {
        let longest = RANGES[RANGES.len() - 1];
        Self {
            id,
            title,
            details,
            usage: Usage::default(),
            running: true,
            history: History::new(Duration::from_secs(u64::from(longest) * 60)),
            devices: Devices::of_process(),
            review: Review::default(),
            minutes: RANGES[0],
            on_top: false,
        }
    }

    /// Adds a moment to the chart. `interval` is the longest expected time since the last one.
    pub fn push(&mut self, sample: SystemSample, interval: Duration) {
        self.history.push(sample, interval);
    }

    /// Takes in the present readings, or `None` when the target has ended.
    pub fn update(&mut self, usage: Option<Usage>) {
        self.running = usage.is_some();
        if let Some(usage) = usage {
            self.usage = usage;
        }
    }

    #[cfg(test)]
    pub fn cpu(&self) -> Vec<f32> {
        let samples = self.history.samples();
        samples.filter_map(|sample| sample.cpu.total).collect()
    }

    #[cfg(test)]
    pub fn running(&self) -> bool {
        self.running
    }

    fn viewport(&self) -> ViewportId {
        ViewportId::from_hash_of(("pop-out", &self.id))
    }

    pub fn focus(&self, ctx: &Context) {
        dialog::raise(ctx, self.viewport());
    }

    /// Shows the window. Returns whether it stays open.
    pub fn show(&mut self, ctx: &Context) -> bool {
        let name = format!("{} - ResourceMon", self.title);
        let above = title::height(ctx);
        let builder = ViewportBuilder::default()
            .with_app_id("ResourceMon")
            .with_inner_size([710.0, 450.0 + above])
            .with_min_inner_size([550.0, 360.0 + above])
            .with_window_level(if self.on_top || dialog::is_on_top(ctx) {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            });
        title::show_window(ctx, self.viewport(), &name, builder, |ui| {
            let palette = theme::palette(ui);
            let frame = Frame::new().fill(palette.surface);
            egui::CentralPanel::default().frame(frame).show(ui, |ui| {
                self.contents(ui);
            });
            !ui.input(told_to_close)
        })
    }

    fn contents(&mut self, ui: &mut Ui) {
        let palette = theme::palette(ui);
        Panel::top("target")
            .resizable(false)
            .frame(Frame::new().inner_margin(vec2(14.0, 10.0)))
            .show(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    ui.add(Check::new(&mut self.on_top, tr("Always on top")));
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        let title = RichText::new(&self.title).font(theme::semibold(20.0));
                        ui.add(Label::new(title).truncate());
                        let ended = if self.running { "" } else { tr(" · Ended") };
                        let details = format!("{}{ended}", self.details);
                        announced(&ui.add(Label::new(RichText::new(details).weak()).truncate()));
                    });
                });
            });
        let seconds = f64::from(self.minutes) * 60.0;
        Panel::top("readings")
            .resizable(false)
            .frame(Frame::new().inner_margin(vec2(12.0, 8.0)))
            .show(ui, |ui| self.readings(ui, seconds));
        let mut toggled = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::F8));
        // When the chart stands still, and at which moment of it the user looks.
        let still = self.review.selected().or(self.review.until());
        let still = still.filter(|_| self.review.paused());
        let still = still.and_then(|at| self.history.nearest(at)?.time);
        let still = still.map(format::date_and_time);
        Panel::bottom("range")
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(palette.solid_header())
                    .inner_margin(vec2(8.0, 5.0)),
            )
            .show(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for minutes in RANGES.into_iter().rev() {
                        let name = format!("{minutes}m");
                        let button = choose(ui, &mut self.minutes, minutes, &name);
                        button.accessible_name(tf!("Last {minutes} minutes", minutes));
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let (name, picture): (_, Draw) = if self.review.paused() {
                            (tr("Resume live"), pictures::play)
                        } else {
                            (tr("Pause view"), pictures::pause)
                        };
                        let button = drawn_button(ui, true, name, picture);
                        toggled |= button.on_hover_text("F8").clicked();
                        if let Some(when) = &still {
                            let when = match self.review.selected() {
                                Some(_) => tf!("Reviewing · {when}", when),
                                None => tf!("Paused at {when}", when),
                            };
                            ui.add(Label::new(RichText::new(when).weak()).truncate());
                        }
                    });
                });
            });
        let chart = Chart {
            history: &self.history,
            devices: &self.devices,
            palette: &palette,
            kind: ChartKind::SmallMultiples,
            shown: &SHOWN,
            focus: Resource::Cpu,
            sort: SortKey::Cpu,
            seconds,
            marks: &[],
            titles: &Titles::new(),
        };
        let chosen = chart.show(ui, ui.available_size(), &mut self.review);
        if toggled && self.review.paused() {
            self.review.resume(&mut self.history);
        } else if toggled || (chosen.is_some() && !self.review.paused()) {
            self.review.pause(&mut self.history, seconds);
        }
        if let Some(at) = chosen {
            self.review.select(at);
        }
    }

    /// The present readings, and the highest ones of the time shown.
    fn readings(&self, ui: &mut Ui, seconds: f64) {
        let palette = theme::palette(ui);
        let until = self.review.until();
        let until = until.or(self.history.latest().map(|sample| sample.elapsed));
        let until = until.unwrap_or(0.0);
        let peak = |metric: &dyn Fn(&SystemSample) -> Option<f64>| {
            let samples = self.history.between(until - seconds, until);
            samples.filter_map(metric).reduce(f64::max)
        };
        let percent = |value: Option<f64>| format::percent(value.map(|value| value as f32));
        let bytes = |value: Option<f64>| format::bytes(value.map(|value| value as u64));
        let resource = |resource: Resource| peak(&|sample| self.devices.value(resource, sample));
        let usage = &self.usage;
        let count = |name: &str, value: Option<u32>| {
            value.map(|value| format!("{name} {}", format::count(value.into())))
        };
        let memory = peak(&|sample| Some(sample.memory.used as f64).filter(|used| *used > 0.0));
        let total = self
            .history
            .latest()
            .map_or(0, |sample| sample.memory.total);
        let share = usage.memory.filter(|_| total > 0);
        let share = share.map(|used| used as f64 / total as f64 * 100.0);
        let columns: [(&str, Color32, String, Vec<Option<String>>); 4] = [
            (
                "CPU",
                palette.readout.cpu,
                percent(usage.cpu.map(f64::from)),
                vec![
                    Some(tf!(
                        "Peak {percent}",
                        percent = percent(resource(Resource::Cpu))
                    )),
                    count(tr("Threads"), usage.threads),
                    count(tr("Handles"), usage.handles),
                ],
            ),
            (
                tr("Memory"),
                palette.readout.memory,
                format::bytes(usage.memory),
                vec![
                    share.map(|share| {
                        tf!("{percent} of this computer", percent = percent(Some(share)))
                    }),
                    Some(tf!("Peak {bytes}", bytes = bytes(memory))),
                ],
            ),
            (
                tr("Process I/O"),
                palette.readout.disks[0],
                tf!("{rate} read", rate = format::rate(usage.read)),
                vec![
                    Some(tf!("{rate} written", rate = format::rate(usage.write))),
                    Some(tf!(
                        "Peak {rate} read",
                        rate = format::rate(resource(Resource::Disk(0)))
                    )),
                    Some(tf!(
                        "Peak {rate} written",
                        rate = format::rate(resource(Resource::Disk(1)))
                    )),
                ],
            ),
            (
                "GPU",
                palette.readout.gpu,
                percent(usage.gpu.map(f64::from)),
                vec![
                    Some(tf!(
                        "Peak {percent}",
                        percent = percent(resource(Resource::Gpu))
                    )),
                    usage
                        .gpu_memory
                        .map(|used| tf!("Memory {bytes}", bytes = format::bytes(Some(used)))),
                ],
            ),
        ];
        ui.columns(columns.len(), |parts| {
            for (ui, (name, color, value, details)) in parts.iter_mut().zip(columns) {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(name).color(color));
                let value = RichText::new(value).font(theme::semibold(15.0));
                ui.add(Label::new(value).truncate());
                for detail in details.into_iter().flatten() {
                    ui.add(Label::new(RichText::new(detail).size(11.0).weak()).truncate());
                }
            }
        });
    }
}

/// The readings of a program: its processes added up.
pub fn total<'a>(usages: impl Iterator<Item = &'a Usage>) -> Option<Usage> {
    let mut sum = None;
    for usage in usages {
        sum.get_or_insert_with(Usage::default).add(usage);
    }
    sum
}

/// Names a target for [`PopOut::id`].
pub fn program_id(name: &Arc<str>) -> String {
    format!("program {name}")
}

#[cfg(test)]
mod tests {
    use egui_kittest::{Harness, kittest::Queryable};

    use super::*;

    #[test]
    fn a_missing_rate_is_not_drawn_as_zero() {
        let rates = |usage: &Usage| {
            let disks = sample(0.0, usage, 0).disks;
            disks.iter().map(DiskSample::throughput).collect::<Vec<_>>()
        };
        assert_eq!(rates(&Usage::default()), [None, None]);
        let read = Usage {
            read: Some(5.0),
            ..Default::default()
        };
        assert_eq!(rates(&read), [Some(5.0), None]);
    }

    #[test]
    fn f8_stops_the_chart_and_says_when() {
        let mut popout = PopOut::new("a".into(), "alpha".into(), String::new());
        for elapsed in 0..5 {
            let mut sample = sample(elapsed.into(), &Usage::default(), 0);
            sample.time = Some(std::time::SystemTime::UNIX_EPOCH);
            popout.push(sample, Duration::from_secs(1));
        }
        let mut themed = false;
        let show = move |ui: &mut Ui, popout: &mut PopOut| {
            if std::mem::replace(&mut themed, true) {
                popout.contents(ui);
            } else {
                // They are there from the next frame.
                theme::install_fonts(ui.ctx());
            }
        };
        let mut harness = Harness::builder()
            .with_size(vec2(710.0, 450.0))
            .build_ui_state(show, popout);
        for paused in [true, false] {
            harness.key_press(Key::F8);
            harness.run();
            assert_eq!(harness.state().review.paused(), paused);
            assert_eq!(
                harness.query_by_label_contains("Paused at").is_some(),
                paused
            );
        }
    }
}
