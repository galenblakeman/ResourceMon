//! The Preferences window. Changes apply when they are saved, as in WinMon.

use std::{sync::Arc, time::Duration};

use eframe::egui::{
    self, Align, Button, CentralPanel, Context, Frame, Key, Layout, Panel, Rect, RichText,
    ScrollArea, Sense, Ui, Vec2, ViewportBuilder, ViewportId, vec2,
};
use resourcemon_core::{DiskSample, History, NetworkSample, SortKey, SystemSample};

use crate::{
    chart::{Chart, ChartKind, Review},
    finishes::PALETTES,
    gauges::{self, Gauge},
    resources::{Devices, Resource},
    settings::{self, ChartPalette, Gauges, NO_DISK, Settings, StartView, Theme},
    theme::{self, Palette},
    widgets::{select, tab},
};

const SIZE: Vec2 = vec2(780.0, 720.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    General,
    Appearance,
    Devices,
    History,
}

impl Section {
    const ALL: [(Self, &str); 4] = [
        (Self::General, "General"),
        (Self::Appearance, "Appearance"),
        (Self::Devices, "Monitored devices"),
        (Self::History, "History"),
    ];
}

/// How the window was closed.
pub enum Closed {
    Saved(Settings),
    Cancelled,
}

pub struct Preferences {
    draft: Settings,
    section: Section,
    /// Whether Appearance shows its gauges tab.
    gauges: bool,
    /// Made-up readings for the previews.
    example: History,
    saved_in: Option<String>,
}

impl Preferences {
    pub fn new(settings: &Settings, saved_in: Option<String>) -> Self {
        Self {
            draft: settings.clone(),
            section: Section::General,
            gauges: false,
            example: example(),
            saved_in,
        }
    }

    /// Shows the window. `sample` has the devices to choose from.
    pub fn show(&mut self, ctx: &Context, sample: Option<&SystemSample>) -> Option<Closed> {
        let builder = ViewportBuilder::default()
            .with_title("ResourceMon Preferences")
            .with_inner_size(SIZE)
            .with_min_inner_size([560.0, 420.0]);
        let id = ViewportId::from_hash_of("preferences");
        ctx.show_viewport_immediate(id, builder, |ui, _| {
            let mut closed = None;
            // A list that is open takes the key first.
            let open = egui::Popup::is_any_open(ui.ctx());
            let escape = ui.input(|input| input.key_pressed(Key::Escape));
            if (escape && !open) || ui.input(|input| input.viewport().close_requested()) {
                closed = Some(Closed::Cancelled);
            }
            let palette = theme::palette(ui);
            Panel::left("sections")
                .exact_size(200.0)
                .resizable(false)
                .frame(Frame::new().fill(palette.header).inner_margin(8))
                .show(ui, |ui| self.sections(ui));
            Panel::bottom("save")
                .resizable(false)
                .frame(Frame::new().fill(palette.header).inner_margin(12))
                .show(ui, |ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let size = vec2(96.0, 30.0);
                        if ui.add(Button::new("Save").min_size(size)).clicked() {
                            closed = Some(Closed::Saved(self.draft.clone().sanitized()));
                        }
                        if ui.add(Button::new("Cancel").min_size(size)).clicked() {
                            closed = Some(Closed::Cancelled);
                        }
                    });
                });
            let frame = Frame::new().fill(palette.card).inner_margin(24);
            CentralPanel::default().frame(frame).show(ui, |ui| {
                ScrollArea::vertical()
                    .id_salt(self.section as u8)
                    .auto_shrink(false)
                    .show(ui, |ui| self.section(ui, sample));
            });
            closed
        })
    }

    fn sections(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 4.0;
        for (section, name) in Section::ALL {
            let selected = self.section == section;
            let button =
                Button::selectable(selected, name).min_size(vec2(ui.available_width(), 36.0));
            if ui.add(button).clicked() {
                self.section = section;
            }
        }
    }

    fn section(&mut self, ui: &mut Ui, sample: Option<&SystemSample>) {
        let name = Section::ALL
            .iter()
            .find(|(section, _)| *section == self.section);
        let name = name.map_or("", |(_, name)| name);
        ui.label(RichText::new(name).font(theme::semibold(20.0)));
        ui.add_space(10.0);
        match self.section {
            Section::General => self.general(ui),
            Section::Appearance => self.appearance(ui),
            Section::Devices => self.devices(ui, sample),
            Section::History => self.history(ui),
        }
    }

    fn general(&mut self, ui: &mut Ui) {
        let note = "Shorter intervals use more processor time.";
        choice(ui, "Sampling interval", note, |ui| {
            let name = |ms: u32| format!("{} s", f64::from(ms) / 1_000.0);
            let interval = &mut self.draft.interval_ms;
            select(ui, "Sampling interval", name(*interval), |ui| {
                for ms in settings::INTERVALS_MS {
                    ui.selectable_value(interval, ms, name(ms));
                }
            });
        });
        choice(ui, "Startup view", "", |ui| {
            let view = &mut self.draft.start_view;
            let selected = StartView::ALL.iter().find(|(choice, _)| choice == view);
            let selected = selected.map_or("", |(_, name)| name);
            select(ui, "Startup view", selected.into(), |ui| {
                for (choice, name) in StartView::ALL {
                    ui.selectable_value(view, choice, name);
                }
            });
        });
        if let Some(path) = &self.saved_in {
            ui.add_space(8.0);
            ui.label(RichText::new(format!("Saved in {path}")).small().weak());
        }
    }

    fn appearance(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for (gauges, name) in [(false, "Theme and charts"), (true, "Gauges")] {
                if tab(ui, name, self.gauges == gauges, 13.0).clicked() {
                    self.gauges = gauges;
                }
            }
        });
        ui.separator();
        if self.gauges {
            self.gauge_style(ui);
        } else {
            self.theme(ui);
        }
    }

    fn theme(&mut self, ui: &mut Ui) {
        let draft = &mut self.draft;
        choice(ui, "Theme", "", |ui| {
            select(ui, "Theme", format!("{:?}", draft.theme), |ui| {
                for theme in Theme::ALL {
                    ui.selectable_value(&mut draft.theme, theme, format!("{theme:?}"));
                }
            });
        });
        choice(ui, "Chart palette", "", |ui| {
            let theme = draft.theme;
            let selected = palette_name(draft.palette).into();
            select(ui, "Chart palette", selected, |ui| {
                for palette in ChartPalette::ALL {
                    ui.horizontal(|ui| {
                        let name =
                            Button::selectable(draft.palette == palette, palette_name(palette));
                        if ui.add(name.min_size(vec2(130.0, 0.0))).clicked() {
                            draft.palette = palette;
                            ui.close();
                        }
                        swatches(ui, theme, palette);
                    });
                }
            });
            swatches(ui, theme, draft.palette);
        });
        ui.add_space(8.0);
        let finish = theme::finish(draft.theme, ui.visuals().dark_mode);
        let palette = Palette::new(finish, draft.palette, false);
        let frame = Frame::new()
            .fill(palette.background)
            .stroke((1.0, palette.border))
            .corner_radius(4);
        frame.show(ui, |ui| {
            let devices = example_devices(&self.example);
            let shown: Vec<Resource> = devices.shown().collect();
            let chart = Chart {
                history: &self.example,
                devices: &devices,
                palette: &palette,
                seconds: EXAMPLE_SECONDS,
                kind: ChartKind::Overlay,
                shown: &shown,
                focus: Resource::Cpu,
                sort: SortKey::Cpu,
            };
            let size = vec2(ui.available_width(), 300.0);
            chart.show(ui, size, &mut Review::default());
        });
        ui.label(RichText::new("Example readings").small().weak());
    }

    fn gauge_style(&mut self, ui: &mut Ui) {
        let draft = &mut self.draft;
        choice(ui, "Gauge style", "", |ui| {
            select(ui, "Gauge style", draft.gauges.name().into(), |ui| {
                for (gauges, name) in Gauges::ALL {
                    ui.selectable_value(&mut draft.gauges, gauges, name);
                }
            });
        });
        let note =
            "The mark shows the highest reading in this time. History gauges cover the same time.";
        choice(ui, "Gauge peak marker", note, |ui| {
            let selected = minutes(draft.peak_minutes);
            select(ui, "Gauge peak marker", selected, |ui| {
                for choice in settings::PEAK_MINUTES {
                    ui.selectable_value(&mut draft.peak_minutes, choice, minutes(choice));
                }
            });
        });
        ui.add_space(8.0);
        let colors = theme::palette(ui);
        let devices = example_devices(&self.example);
        let Some(sample) = self.example.latest() else {
            return;
        };
        ui.columns(3, |columns| {
            for (column, resource) in
                columns
                    .iter_mut()
                    .zip([Resource::Cpu, Resource::Disk, Resource::Network])
            {
                let gauge = Gauge {
                    name: devices.name(resource),
                    color: resource.color(&colors.readout),
                    unit: devices.unit(resource),
                    metric: &|sample| devices.value(resource, sample),
                    text: devices.text(resource, sample),
                    detail: devices.detail(resource, sample),
                    peak_text: &|sample| devices.peak_text(resource, sample),
                };
                gauges::show(column, &self.example, draft.gauges, EXAMPLE_SECONDS, &gauge);
            }
        });
        ui.label(RichText::new("Example readings").small().weak());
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
        let first = ("", "First volume");
        device(ui, "Primary disk", &[first], &disks, &mut draft.disk);
        let choices = [("", "Next volume"), (NO_DISK, "None")];
        device(
            ui,
            "Secondary disk",
            &choices,
            &disks,
            &mut draft.second_disk,
        );
        let networks = sample.networks.iter();
        let networks: Vec<_> = networks
            .map(|network| (&*network.id, &*network.id))
            .collect();
        let automatic = ("", "Automatic, the busiest");
        device(
            ui,
            "Network adapter",
            &[automatic],
            &networks,
            &mut draft.network,
        );
        let gpus = sample.gpus.iter();
        let gpus: Vec<_> = gpus.map(|gpu| (&*gpu.id, &*gpu.name)).collect();
        device(
            ui,
            "Graphics processor",
            &[automatic],
            &gpus,
            &mut draft.gpu,
        );
        ui.add_space(8.0);
        let note =
            "A device that is not connected stays chosen and has no readings until it returns.";
        ui.label(RichText::new(note).small().weak());
    }

    fn history(&mut self, ui: &mut Ui) {
        let note = "Readings are held in memory and cleared when ResourceMon closes.";
        choice(ui, "Keep readings for", note, |ui| {
            let selected = minutes(self.draft.history_minutes);
            select(ui, "Keep readings for", selected, |ui| {
                for choice in settings::HISTORY_MINUTES {
                    let kept = &mut self.draft.history_minutes;
                    ui.selectable_value(kept, choice, minutes(choice));
                }
            });
        });
    }
}

/// An ID and a name.
type Device<'a> = (&'a str, &'a str);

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
            None => format!("{chosen} (not connected)"),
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

fn minutes(minutes: u32) -> String {
    match minutes {
        1 => "1 minute".into(),
        _ => format!("{minutes} minutes"),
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
    let (area, _) = ui.allocate_exact_size(vec2(6.0 * 16.0, SIZE), Sense::hover());
    for (index, color) in (0_u8..).zip(colors) {
        let corner = area.min + vec2(f32::from(index) * 16.0, 0.0);
        ui.painter()
            .rect_filled(Rect::from_min_size(corner, Vec2::splat(SIZE)), 3, color);
    }
}

/// One setting. Its controls are added from right to left.
fn choice(ui: &mut Ui, label: &str, note: &str, control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(38.0);
        ui.vertical(|ui| {
            ui.set_max_width((ui.available_width() - 330.0).max(140.0));
            ui.label(label);
            if !note.is_empty() {
                ui.label(RichText::new(note).small().weak());
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), control);
    });
}

const EXAMPLE_SECONDS: f64 = 120.0;

/// Two minutes with one spike, as WinMon's preview has.
fn example() -> History {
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
    };
    for second in 0..=120_u32 {
        let spike = (-((f64::from(second) - 92.0) / 9.0).powi(2)).exp();
        let mut sample = SystemSample {
            elapsed: f64::from(second),
            ..Default::default()
        };
        sample.cpu.total = Some((32.0 + 40.0 * spike) as f32);
        sample.memory.total = 32 << 30;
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
            link_bits_per_second: None,
        }];
        sample.gpus = vec![resourcemon_core::GpuSample {
            id: "1".into(),
            name: Arc::from("GPU"),
            usage: Some((10.0 + 40.0 * spike) as f32),
            memory_used: None,
            memory_total: None,
        }];
        history.push(sample, Duration::from_secs(1));
    }
    history
}

fn example_devices(example: &History) -> Devices {
    let sample = example.latest().cloned().unwrap_or_default();
    Devices::new(&Settings::default(), &sample)
}
