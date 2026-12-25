//! The dialog that exports readings as CSV.

use std::{
    path::{Path, PathBuf},
    time::SystemTime,
};

use eframe::egui::{Button, Context, Id, Modal, RichText, Ui, vec2};
use resourcemon_core::{History, ProcessSample, UsageMeter};
use resourcemon_monitor::csv;

use crate::{activity::Tab, background::Task, format, resources::Devices, settings, theme};
use crate::{
    lang::{self, tr},
    tf,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Data {
    Resources,
    Programs,
    /// What a list beside the processes shows.
    List(Tab),
}

/// The dialog that asks what to export.
pub struct Export {
    data: Data,
    /// Only what the chart shows, instead of everything in memory.
    chart: bool,
    task: Task<Option<PathBuf>>,
    message: Option<String>,
}

impl Export {
    /// Begins with the list that is shown.
    pub fn new(shown: Tab) -> Self {
        Self {
            data: Data::List(match shown {
                Tab::Startup => Tab::Processes,
                shown => shown,
            }),
            chart: false,
            task: Task::default(),
            message: None,
        }
    }
}

/// What there is to export. `chart` is the time that the chart shows.
pub struct Source<'a> {
    pub history: &'a History,
    pub devices: &'a Devices,
    pub processes: Option<&'a [ProcessSample]>,
    pub usage: &'a UsageMeter,
    pub chart: (f64, f64),
}

impl Export {
    /// Shows the dialog. Returns whether it stays open.
    pub fn show(&mut self, ctx: &Context, source: &Source<'_>) -> bool {
        match self.task.take() {
            Some(Ok(Some(_))) => return false,
            Some(Err(error)) => self.message = Some(tf!("Not exported: {error}", error)),
            Some(Ok(None)) | None => {}
        }
        let modal = Modal::new(Id::unique("export")).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(RichText::new(tr("Export CSV")).font(theme::semibold(18.0)));
            ui.add_space(8.0);
            self.contents(ui, source)
        });
        modal.inner && !modal.should_close()
    }

    fn contents(&mut self, ui: &mut Ui, source: &Source<'_>) -> bool {
        ui.label(RichText::new(tr("Data")).strong());
        for (tab, _) in Tab::available() {
            let name = match tab {
                Tab::Processes => tr("Processes now"),
                Tab::Services => tr("Services now"),
                Tab::Connections => tr("Connections now"),
                Tab::Usage => tr("Usage in this session"),
                Tab::Startup => continue,
            };
            ui.radio_value(&mut self.data, Data::List(tab), name);
        }
        for (data, name) in [
            (Data::Programs, tr("Busiest programs over time")),
            (Data::Resources, tr("Resource history")),
        ] {
            ui.radio_value(&mut self.data, data, name);
        }
        ui.add_space(8.0);
        ui.add_enabled_ui(!matches!(self.data, Data::List(_)), |ui| {
            ui.label(RichText::new(tr("Range")).strong());
            ui.radio_value(&mut self.chart, false, tr("Everything in memory"));
            ui.radio_value(&mut self.chart, true, tr("What the chart shows"));
        });
        ui.add_space(8.0);
        let note = match self.data {
            Data::Resources => None,
            Data::List(Tab::Connections) => Some(tr(
                "The file contains the names of programs and the addresses that they are connected to.",
            )),
            _ => Some(tr("The file contains the names of programs.")),
        };
        if let Some(note) = note {
            ui.label(RichText::new(note).small().weak());
        }
        if let Some(message) = &self.message {
            ui.label(RichText::new(message).color(theme::palette(ui).critical));
        }
        let mut open = true;
        ui.horizontal(|ui| {
            let size = vec2(96.0, 30.0);
            let ready = !self.task.running();
            let button = Button::new(tr("Export…")).min_size(size);
            if ui.add_enabled(ready, button).clicked() {
                self.start(ui.ctx(), source);
            }
            open = !ui.add(Button::new(tr("Cancel")).min_size(size)).clicked();
        });
        open
    }

    fn start(&mut self, ctx: &Context, source: &Source<'_>) {
        let (from, to) = if self.chart {
            source.chart
        } else {
            (f64::NEG_INFINITY, f64::INFINITY)
        };
        let latest = source.history.latest().and_then(|sample| sample.time);
        let processes = source.processes.unwrap_or_default();
        // The file is for other programs, whatever the language of the window is.
        let (text, name) = lang::in_english(|| match self.data {
            Data::Resources => {
                let text = csv::resources(source.history, source.devices, from, to);
                (Some(text), "ResourceMon resources")
            }
            Data::Programs => {
                let text = csv::programs(source.history, from, to);
                (Some(text), "ResourceMon programs")
            }
            Data::List(Tab::Usage) => {
                let text = csv::usage(&source.usage.totals, source.usage.since, latest);
                (Some(text), "ResourceMon usage")
            }
            // Reading these takes a while, so the window does not wait for it.
            Data::List(Tab::Services) => (None, "ResourceMon services"),
            Data::List(Tab::Connections) => (None, "ResourceMon connections"),
            Data::List(_) => (
                Some(csv::processes(processes, latest)),
                "ResourceMon processes",
            ),
        });
        let services = self.data == Data::List(Tab::Services);
        let processes = if text.is_none() {
            processes.to_vec()
        } else {
            Vec::new()
        };
        self.message = None;
        self.task.with_dialog(ctx, move || {
            let now = Some(SystemTime::now());
            let text = match text {
                Some(text) => Some(text),
                None if services => resourcemon_collectors::services()
                    .map(|found| csv::services(&found, &processes, now)),
                None => resourcemon_collectors::connections()
                    .map(|found| csv::connections(&found, &processes, now)),
            };
            let text = text.ok_or(tr("This list is not available right now."))?;
            let Some(path) = ask(name) else {
                return Ok(None);
            };
            write(&path, &text)?;
            Ok(Some(path))
        });
    }
}

/// Lets the user choose where a file goes.
pub fn ask(name: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(tr("Export CSV"))
        .set_file_name(format!(
            "{name} {stamp}.csv",
            stamp = format::stamp(SystemTime::now())
        ))
        .add_filter("CSV", &["csv"])
        .save_file()
}

pub fn write(path: &Path, text: &str) -> Result<(), String> {
    settings::replace(path, text.as_bytes()).map_err(|error| error.to_string())
}
