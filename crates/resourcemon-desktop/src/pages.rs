//! Overview and resource pages.

use std::sync::Arc;

use eframe::egui::{Align, Color32, Layout, RichText, Stroke, Ui, Vec2};
use resourcemon_core::{
    DiskSample, GpuSample, MemorySample, NetworkSample, SystemInfo, SystemSample,
};

use crate::{
    app::{Page, Readings, Selections, select},
    format,
    gauges::{self, Gauge},
    settings::Gauges,
    theme,
    widgets::{GAP, Series, Unit, card, chart, columns, figures, meter},
};

const TALL: f32 = 260.0;
const SHORT: f32 = 104.0;

/// The one value that sums a page up in the navigation.
pub fn headline(page: Page, sample: &SystemSample) -> String {
    match page {
        Page::Cpu => format::percent(sample.cpu.total),
        Page::Memory => format::percent(sample.memory.used_percent()),
        Page::Gpu => format::percent(sample.busiest_gpu().and_then(|gpu| gpu.usage)),
        Page::Disk => format::rate(disk_throughput(sample)),
        Page::Network => format::rate(network_throughput(sample)),
        Page::Overview | Page::Processes | Page::Settings => String::new(),
    }
}

pub fn show(
    ui: &mut Ui,
    page: Page,
    readings: &Readings,
    selections: &mut Selections,
    gauge_style: Gauges,
) {
    let Some(sample) = readings.latest() else {
        ui.label("Taking the first readings…");
        return;
    };
    match page {
        Page::Overview => {
            if gauge_style != Gauges::None {
                gauge_strip(ui, readings, sample, gauge_style);
                ui.add_space(GAP);
            }
            overview(ui, readings, sample);
        }
        Page::Cpu => cpu(ui, readings, sample),
        Page::Memory => memory(ui, readings, sample),
        Page::Gpu => gpu(ui, readings, sample, selections),
        Page::Disk => disk(ui, readings, sample, selections),
        Page::Network => network(ui, readings, sample, selections),
        Page::Processes | Page::Settings => {}
    }
}

fn disk_throughput(sample: &SystemSample) -> Option<f64> {
    match (sample.disk_read(), sample.disk_write()) {
        (None, None) => None,
        (read, write) => Some(read.unwrap_or(0.0) + write.unwrap_or(0.0)),
    }
}

fn network_throughput(sample: &SystemSample) -> Option<f64> {
    sample.busiest_network().and_then(NetworkSample::throughput)
}

/// The strip of gauges above WinMon's chart.
fn gauge_strip(ui: &mut Ui, readings: &Readings, sample: &SystemSample, style: Gauges) {
    let palette = theme::palette(ui);
    let history = &readings.history;
    let memory = sample.memory;
    let gpu = sample.busiest_gpu();
    let network = sample.busiest_network();
    let direction = |name: &str, rate| format!("{name} {}", format::rate(rate));
    let values = [
        Gauge {
            name: "CPU",
            color: palette.readout.cpu,
            unit: Unit::Percent,
            metric: &|sample| sample.cpu.total.map(f64::from),
            detail: format!("{} processors", readings.info.logical_processors),
        },
        Gauge {
            name: "Memory",
            color: palette.readout.memory,
            unit: Unit::Percent,
            metric: &|sample| sample.memory.used_percent().map(f64::from),
            detail: format!(
                "{} of {}",
                format::bytes(Some(memory.used)),
                format::bytes(Some(memory.total))
            ),
        },
        Gauge {
            name: "Disk",
            color: palette.readout.disk,
            unit: Unit::Rate,
            metric: &disk_throughput,
            detail: direction("Write", sample.disk_write()),
        },
        Gauge {
            name: "Network",
            color: palette.readout.network,
            unit: Unit::Rate,
            metric: &network_throughput,
            detail: direction("Transmit", network.and_then(|network| network.transmit)),
        },
        Gauge {
            name: "GPU",
            color: palette.readout.gpu,
            unit: Unit::Percent,
            metric: &|sample| sample.busiest_gpu()?.usage.map(f64::from),
            detail: format::bytes(gpu.and_then(|gpu| gpu.memory_used)),
        },
    ];
    ui.spacing_mut().item_spacing.x = 24.0;
    ui.columns(values.len(), |columns| {
        for (column, gauge) in columns.iter_mut().zip(&values) {
            gauges::show(column, history, style, gauge);
        }
        for column in &columns[1..] {
            let rect = column.min_rect();
            let line = Stroke::new(1.0, palette.border);
            column
                .painter()
                .vline(rect.left() - 12.0, rect.y_range(), line);
        }
    });
}

fn overview(ui: &mut Ui, readings: &Readings, sample: &SystemSample) {
    let palette = theme::palette(ui);
    let history = &readings.history;
    type Metric<'a> = &'a dyn Fn(&SystemSample) -> Option<f64>;
    let percent_chart = |ui: &mut Ui, id: &str, color: Color32, metric: Metric<'_>| {
        let series = Series {
            name: "",
            color,
            dashed: false,
            metric,
        };
        chart(ui, id, history, Unit::Percent, SHORT, &[series]);
    };

    columns(
        ui,
        360.0,
        &mut [
            &mut |ui| {
                card(ui, |ui| {
                    let detail = &readings.info.cpu_model;
                    title(ui, "CPU", detail, &format::percent(sample.cpu.total));
                    percent_chart(ui, "overview-cpu", palette.chart.cpu, &|sample| {
                        sample.cpu.total.map(f64::from)
                    });
                });
            },
            &mut |ui| {
                card(ui, |ui| {
                    let memory = sample.memory;
                    let detail = format!(
                        "{} of {} in use",
                        format::bytes(Some(memory.used)),
                        format::bytes(Some(memory.total))
                    );
                    let value = format::percent(memory.used_percent());
                    title(ui, "Memory", &detail, &value);
                    percent_chart(ui, "overview-memory", palette.chart.memory, &|sample| {
                        sample.memory.used_percent().map(f64::from)
                    });
                });
            },
            &mut |ui| {
                card(ui, |ui| {
                    let gpu = sample.busiest_gpu();
                    let detail = gpu.map_or("No supported GPU found", |gpu| &*gpu.name);
                    let usage = gpu.and_then(|gpu| gpu.usage);
                    title(ui, "GPU", detail, &format::percent(usage));
                    match gpu {
                        Some(gpu) if usage.is_none() => gpu_unreported(ui, gpu),
                        None => {}
                        Some(_) => {
                            percent_chart(ui, "overview-gpu", palette.chart.gpu, &|sample| {
                                sample.busiest_gpu()?.usage.map(f64::from)
                            })
                        }
                    }
                });
            },
            &mut |ui| {
                card(ui, |ui| {
                    let detail = match sample.disks.len() {
                        1 => "1 volume".into(),
                        count => format!("{count} volumes together"),
                    };
                    let value = format::rate(disk_throughput(sample));
                    title(ui, "Disk", &detail, &value);
                    let series = [
                        Series {
                            name: "Read",
                            color: palette.chart.disk,
                            dashed: false,
                            metric: &SystemSample::disk_read,
                        },
                        Series {
                            name: "Write",
                            color: palette.chart.disk,
                            dashed: true,
                            metric: &SystemSample::disk_write,
                        },
                    ];
                    chart(ui, "overview-disk", history, Unit::Rate, SHORT, &series);
                });
            },
            &mut |ui| {
                card(ui, |ui| {
                    let busiest = sample.busiest_network();
                    let detail = busiest.map_or("No active interface", |network| &*network.id);
                    let value = format::rate(network_throughput(sample));
                    title(ui, "Network", detail, &value);
                    let series = [
                        Series {
                            name: "Receive",
                            color: palette.chart.network,
                            dashed: false,
                            metric: &|sample| sample.busiest_network()?.receive,
                        },
                        Series {
                            name: "Transmit",
                            color: palette.chart.network,
                            dashed: true,
                            metric: &|sample| sample.busiest_network()?.transmit,
                        },
                    ];
                    chart(ui, "overview-network", history, Unit::Rate, SHORT, &series);
                });
            },
            &mut |ui| {
                card(ui, |ui| {
                    let uptime = format::uptime(sample.uptime_seconds);
                    title(ui, "Uptime", &readings.info.os, &uptime);
                    ui.add_space(8.0);
                    let processes = readings.processes.as_ref().map(Vec::len);
                    figures(
                        ui,
                        &[
                            ("Processes", optional(processes)),
                            ("Architecture", readings.info.architecture.clone()),
                            (
                                "Logical processors",
                                readings.info.logical_processors.to_string(),
                            ),
                        ],
                    );
                });
            },
        ],
    );
}

fn cpu(ui: &mut Ui, readings: &Readings, sample: &SystemSample) {
    let accent = theme::palette(ui).chart.cpu;
    let info: &SystemInfo = &readings.info;
    ui.spacing_mut().item_spacing.y = GAP;
    card(ui, |ui| {
        let value = format::percent(sample.cpu.total);
        title(ui, "Utilization", &info.cpu_model, &value);
        let series = Series {
            name: "",
            color: accent,
            dashed: false,
            metric: &|sample| sample.cpu.total.map(f64::from),
        };
        chart(ui, "cpu", &readings.history, Unit::Percent, TALL, &[series]);
    });
    card(ui, |ui| {
        ui.label(RichText::new("Logical processors").strong());
        if sample.cpu.logical.is_empty() {
            ui.label(RichText::new("Waiting for a second reading").weak());
        }
        const CELL: f32 = 132.0;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(16.0, 10.0);
            for (index, usage) in sample.cpu.logical.iter().enumerate() {
                ui.allocate_ui_with_layout(
                    Vec2::new(CELL, 30.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        let value = format::percent(Some(*usage));
                        ui.label(RichText::new(format!("CPU {index}   {value}")).small());
                        meter(ui, Some(*usage), CELL, accent);
                    },
                );
            }
        });
    });
    card(ui, |ui| {
        let frequency = info
            .base_frequency_mhz
            .map(|mhz| format!("{:.2} GHz", mhz as f64 / 1_000.0));
        figures(
            ui,
            &[
                ("Physical cores", optional(info.physical_cores)),
                ("Logical processors", info.logical_processors.to_string()),
                ("Speed at start", optional(frequency)),
                ("Architecture", info.architecture.clone()),
            ],
        );
    });
}

fn memory(ui: &mut Ui, readings: &Readings, sample: &SystemSample) {
    let accent = theme::palette(ui).chart.memory;
    let memory = sample.memory;
    ui.spacing_mut().item_spacing.y = GAP;
    card(ui, |ui| {
        let detail = format!("{} installed", format::bytes(Some(memory.total)));
        let value = format::percent(memory.used_percent());
        title(ui, "In use", &detail, &value);
        let series = Series {
            name: "",
            color: accent,
            dashed: false,
            metric: &|sample| sample.memory.used_percent().map(f64::from),
        };
        let history = &readings.history;
        chart(ui, "memory", history, Unit::Percent, TALL, &[series]);
        figures(
            ui,
            &[
                ("Used", format::bytes(Some(memory.used))),
                ("Available", format::bytes(Some(memory.available))),
                ("Total", format::bytes(Some(memory.total))),
            ],
        );
    });
    card(ui, |ui| swap(ui, readings, &memory, accent));
}

fn swap(ui: &mut Ui, readings: &Readings, memory: &MemorySample, accent: Color32) {
    let name = if cfg!(windows) { "Page file" } else { "Swap" };
    if memory.swap_total == 0 {
        title(ui, name, "Not configured", "");
        return;
    }
    let detail = format!(
        "{} of {} in use",
        format::bytes(memory.swap_used),
        format::bytes(Some(memory.swap_total))
    );
    title(ui, name, &detail, &format::percent(memory.swap_percent()));
    let series = Series {
        name: "",
        color: accent,
        dashed: false,
        metric: &|sample| sample.memory.swap_percent().map(f64::from),
    };
    let history = &readings.history;
    chart(ui, "swap", history, Unit::Percent, SHORT, &[series]);
}

fn gpu(ui: &mut Ui, readings: &Readings, sample: &SystemSample, selections: &mut Selections) {
    let accent = theme::palette(ui).chart.gpu;
    let Some(busiest) = sample.busiest_gpu() else {
        card(ui, |ui| {
            ui.label(RichText::new("No supported GPU found").strong());
            ui.label("This computer or its driver does not offer GPU readings to ResourceMon.");
        });
        return;
    };
    let names = sample.gpus.iter().map(|gpu| (&gpu.id, &gpu.name));
    picker(ui, "Adapter", "Busiest adapter", names, &mut selections.gpu);
    let chosen = selections.gpu.clone();
    let find = move |sample: &SystemSample| -> Option<GpuSample> {
        match &chosen {
            Some(id) => sample.gpus.iter().find(|gpu| gpu.id == *id).cloned(),
            None => sample.busiest_gpu().cloned(),
        }
    };
    let gpu = find(sample).unwrap_or_else(|| busiest.clone());
    ui.spacing_mut().item_spacing.y = GAP;
    card(ui, |ui| {
        title(ui, "Utilization", &gpu.name, &format::percent(gpu.usage));
        if gpu.usage.is_none() {
            gpu_unreported(ui, &gpu);
            return;
        }
        let series = Series {
            name: "",
            color: accent,
            dashed: false,
            metric: &|sample| find(sample)?.usage.map(f64::from),
        };
        chart(ui, "gpu", &readings.history, Unit::Percent, TALL, &[series]);
    });
    // macOS shares memory between the GPU and the system, and reports neither.
    if gpu.memory_used.is_none() && gpu.memory_total.is_none() {
        return;
    }
    card(ui, |ui| {
        let detail = format!(
            "{} of {} in use",
            format::bytes(gpu.memory_used),
            format::bytes(gpu.memory_total)
        );
        let value = format::percent(gpu.memory_percent());
        title(ui, "Dedicated memory", &detail, &value);
        meter(ui, gpu.memory_percent(), ui.available_width(), accent);
    });
}

fn gpu_unreported(ui: &mut Ui, gpu: &GpuSample) {
    let text = format!("{} does not report its utilization.", gpu.name);
    ui.label(RichText::new(text).weak());
}

fn disk(ui: &mut Ui, readings: &Readings, sample: &SystemSample, selections: &mut Selections) {
    let color = theme::palette(ui).chart.disk;
    let Some(first) = sample.disks.first() else {
        ui.label("No volumes found.");
        return;
    };
    let chosen = selections.disk.get_or_insert_with(|| first.id.clone());
    let names = sample.disks.iter().map(|disk| (&disk.id, &disk.name));
    device_picker(ui, "Volume", names, chosen);
    let id = chosen.clone();
    let find = |sample: &SystemSample, value: fn(&DiskSample) -> Option<f64>| {
        value(sample.disks.iter().find(|disk| disk.id == id)?)
    };
    ui.spacing_mut().item_spacing.y = GAP;
    let Some(disk) = sample.disks.iter().find(|disk| disk.id == id) else {
        card(ui, |ui| ui.label(format!("{id} is no longer connected.")));
        return;
    };
    card(ui, |ui| {
        let value = format::rate(disk.throughput());
        title(ui, "Throughput", &disk.name, &value);
        let series = [
            Series {
                name: "Read",
                color,
                dashed: false,
                metric: &|sample| find(sample, |disk| disk.read),
            },
            Series {
                name: "Write",
                color,
                dashed: true,
                metric: &|sample| find(sample, |disk| disk.write),
            },
        ];
        chart(ui, "disk", &readings.history, Unit::Rate, TALL, &series);
        figures(
            ui,
            &[
                ("Read", format::rate(disk.read)),
                ("Write", format::rate(disk.write)),
            ],
        );
    });
    card(ui, |ui| {
        let value = format::percent(disk.used_percent());
        let detail = format!(
            "{} available of {}",
            format::bytes(Some(disk.available)),
            format::bytes(Some(disk.total))
        );
        title(ui, "Capacity used", &detail, &value);
        meter(ui, disk.used_percent(), ui.available_width(), color);
    });
}

fn network(ui: &mut Ui, readings: &Readings, sample: &SystemSample, selections: &mut Selections) {
    let color = theme::palette(ui).chart.network;
    if sample.networks.is_empty() {
        ui.label("No active network interface found.");
        return;
    }
    let names = sample
        .networks
        .iter()
        .map(|network| (&network.id, &network.id));
    let automatic = "Busiest interface";
    picker(ui, "Interface", automatic, names, &mut selections.network);
    let chosen = selections.network.clone();
    fn find<'a>(sample: &'a SystemSample, chosen: Option<&Arc<str>>) -> Option<&'a NetworkSample> {
        match chosen {
            Some(id) => sample.networks.iter().find(|network| network.id == *id),
            None => sample.busiest_network(),
        }
    }
    ui.spacing_mut().item_spacing.y = GAP;
    let Some(network) = find(sample, chosen.as_ref()) else {
        card(ui, |ui| ui.label("This interface is no longer active."));
        return;
    };
    card(ui, |ui| {
        let value = format::rate(network.throughput());
        title(ui, "Throughput", &network.id, &value);
        let series = [
            Series {
                name: "Receive",
                color,
                dashed: false,
                metric: &|sample| find(sample, chosen.as_ref())?.receive,
            },
            Series {
                name: "Transmit",
                color,
                dashed: true,
                metric: &|sample| find(sample, chosen.as_ref())?.transmit,
            },
        ];
        chart(ui, "network", &readings.history, Unit::Rate, TALL, &series);
        figures(
            ui,
            &[
                ("Receive", format::rate(network.receive)),
                ("Transmit", format::rate(network.transmit)),
                (
                    "Link speed",
                    format::link_speed(network.link_bits_per_second),
                ),
                (
                    "Received in total",
                    format::bytes(Some(network.total_received)),
                ),
                (
                    "Transmitted in total",
                    format::bytes(Some(network.total_transmitted)),
                ),
            ],
        );
    });
}

/// A heading with its current value on the right and detail below.
fn title(ui: &mut Ui, name: &str, detail: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            ui.label(RichText::new(value).text_style(theme::figure()));
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(name).strong());
                ui.add(eframe::egui::Label::new(RichText::new(detail).small().weak()).truncate());
            });
        });
    });
}

fn optional<T: ToString>(value: Option<T>) -> String {
    value.map_or_else(|| format::MISSING.into(), |value| value.to_string())
}

/// Chooses a device, or `None` to follow whichever is busiest.
fn picker<'a>(
    ui: &mut Ui,
    label: &str,
    automatic: &str,
    devices: impl Iterator<Item = (&'a Arc<str>, &'a Arc<str>)>,
    chosen: &mut Option<Arc<str>>,
) {
    let devices: Vec<_> = devices.collect();
    let selected = match chosen {
        Some(id) => name_of(&devices, id),
        None => automatic.into(),
    };
    select(ui, label, selected, |ui| {
        ui.selectable_value(chosen, None, automatic);
        for (id, name) in devices {
            ui.selectable_value(chosen, Some(id.clone()), &**name);
        }
    });
}

fn device_picker<'a>(
    ui: &mut Ui,
    label: &str,
    devices: impl Iterator<Item = (&'a Arc<str>, &'a Arc<str>)>,
    chosen: &mut Arc<str>,
) {
    let devices: Vec<_> = devices.collect();
    let selected = name_of(&devices, chosen);
    select(ui, label, selected, |ui| {
        for (id, name) in devices {
            ui.selectable_value(chosen, id.clone(), &**name);
        }
    });
}

fn name_of(devices: &[(&Arc<str>, &Arc<str>)], chosen: &Arc<str>) -> String {
    devices
        .iter()
        .find(|(id, _)| *id == chosen)
        .map_or_else(|| chosen.to_string(), |(_, name)| name.to_string())
}
