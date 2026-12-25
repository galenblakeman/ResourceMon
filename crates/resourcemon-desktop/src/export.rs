//! Readings as CSV for other programs: fixed English column names, universal time, plain numbers in base units, and
//! nothing where a reading is unavailable.

use std::{
    fmt::Write,
    path::{Path, PathBuf},
    time::SystemTime,
};

use eframe::egui::{Button, Context, Id, Modal, RichText, Ui, vec2};
use resourcemon_core::{History, ProcessSample, SortKey, SystemSample, Trend};

use crate::{
    background::Task,
    format,
    resources::{Devices, Resource},
    settings, theme,
    trends::time,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Data {
    Resources,
    Programs,
    Processes,
}

/// The dialog that asks what to export.
pub struct Export {
    data: Data,
    /// Only what the chart shows, instead of everything in memory.
    chart: bool,
    task: Task<Option<PathBuf>>,
    message: Option<String>,
}

impl Default for Export {
    fn default() -> Self {
        Self {
            data: Data::Processes,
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
    pub chart: (f64, f64),
}

impl Export {
    /// Shows the dialog. Returns whether it stays open.
    pub fn show(&mut self, ctx: &Context, source: &Source<'_>) -> bool {
        match self.task.take() {
            Some(Ok(Some(_))) => return false,
            Some(Err(error)) => self.message = Some(format!("Not exported: {error}")),
            Some(Ok(None)) | None => {}
        }
        let modal = Modal::new(Id::unique("export")).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(RichText::new("Export CSV").font(theme::semibold(18.0)));
            ui.add_space(8.0);
            self.contents(ui, source)
        });
        modal.inner && !modal.should_close()
    }

    fn contents(&mut self, ui: &mut Ui, source: &Source<'_>) -> bool {
        ui.label(RichText::new("Data").strong());
        for (data, name) in [
            (Data::Processes, "Processes now"),
            (Data::Programs, "Busiest programs over time"),
            (Data::Resources, "Resource history"),
        ] {
            ui.radio_value(&mut self.data, data, name);
        }
        ui.add_space(8.0);
        ui.add_enabled_ui(self.data != Data::Processes, |ui| {
            ui.label(RichText::new("Range").strong());
            ui.radio_value(&mut self.chart, false, "Everything in memory");
            ui.radio_value(&mut self.chart, true, "What the chart shows");
        });
        ui.add_space(8.0);
        if self.data != Data::Resources {
            let note = "The file contains the names of programs.";
            ui.label(RichText::new(note).small().weak());
        }
        if let Some(message) = &self.message {
            ui.label(RichText::new(message).color(theme::palette(ui).critical));
        }
        let mut open = true;
        ui.horizontal(|ui| {
            let size = vec2(96.0, 30.0);
            let ready = !self.task.running();
            let button = Button::new("Export…").min_size(size);
            if ui.add_enabled(ready, button).clicked() {
                self.start(ui.ctx(), source);
            }
            open = !ui.add(Button::new("Cancel").min_size(size)).clicked();
        });
        open
    }

    fn start(&mut self, ctx: &Context, source: &Source<'_>) {
        let (from, to) = if self.chart {
            source.chart
        } else {
            (f64::NEG_INFINITY, f64::INFINITY)
        };
        let (text, name) = match self.data {
            Data::Resources => {
                let text = resources(source.history, source.devices, from, to);
                (text, "ResourceMon resources")
            }
            Data::Programs => (programs(source.history, from, to), "ResourceMon programs"),
            Data::Processes => {
                let latest = source.history.latest().and_then(|sample| sample.time);
                let text = processes(source.processes.unwrap_or_default(), latest);
                (text, "ResourceMon processes")
            }
        };
        self.message = None;
        self.task.with_dialog(ctx, move || {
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
        .set_title("Export CSV")
        .set_file_name(format!("{name} {}.csv", format::stamp(SystemTime::now())))
        .add_filter("CSV", &["csv"])
        .save_file()
}

pub fn write(path: &Path, text: &str) -> Result<(), String> {
    settings::replace(path, text.as_bytes()).map_err(|error| error.to_string())
}

/// Rows of a table. The mark at the start tells Excel that the text is UTF-8.
struct Table(String);

impl Table {
    fn new(columns: &str) -> Self {
        Self(format!("\u{feff}{columns}\r\n"))
    }

    fn row(&mut self, cells: impl IntoIterator<Item = String>) {
        for (index, cell) in cells.into_iter().enumerate() {
            if index > 0 {
                self.0.push(',');
            }
            if cell.contains(['"', ',', '\r', '\n']) {
                // Writing to a string cannot fail.
                let _ = write!(self.0, "\"{}\"", cell.replace('"', "\"\""));
            } else {
                self.0.push_str(&cell);
            }
        }
        self.0.push_str("\r\n");
    }
}

fn number<T: ToString>(value: Option<T>) -> String {
    value.map_or_else(String::new, |value| value.to_string())
}

/// A name that a spreadsheet must not take for a formula.
fn safe(name: &str) -> String {
    if name.trim_start().starts_with(['=', '+', '-', '@']) {
        format!("'{name}")
    } else {
        name.to_owned()
    }
}

fn utc(time: Option<SystemTime>) -> String {
    time.map(format::utc).unwrap_or_default()
}

/// One row for each sample, and one before each sample that follows missing readings.
fn resources(history: &History, devices: &Devices, from: f64, to: f64) -> String {
    let columns = "timestamp_utc,is_gap,interval_seconds,cpu_percent,cpu_kernel_percent,\
        cpu_clock_mhz,memory_used_bytes,memory_total_bytes,memory_committed_bytes,gpu_name,\
        gpu_percent,gpu_memory_used_bytes,disk_name,disk_active_percent,\
        disk_read_bytes_per_second,disk_write_bytes_per_second,disk_response_milliseconds,\
        secondary_disk_name,secondary_disk_active_percent,\
        secondary_disk_read_bytes_per_second,secondary_disk_write_bytes_per_second,\
        secondary_disk_response_milliseconds,network_name,network_receive_bytes_per_second,\
        network_send_bytes_per_second";
    let width = columns.split(',').count();
    let mut table = Table::new(columns);
    let mut last: Option<f64> = None;
    for part in history.unbroken(from, to) {
        for (index, sample) in part.into_iter().enumerate() {
            let since = last.map(|last| format!("{:.3}", sample.elapsed - last));
            if index == 0
                && let Some(since) = &since
            {
                let mut gap = vec![String::new(); width];
                gap[0] = utc(sample.time);
                gap[1] = "true".into();
                gap[2] = since.clone();
                table.row(gap);
            }
            last = Some(sample.elapsed);
            table.row(resource_row(sample, devices, since.filter(|_| index > 0)));
        }
    }
    table.0
}

fn resource_row(sample: &SystemSample, devices: &Devices, since: Option<String>) -> Vec<String> {
    let (cpu, memory) = (&sample.cpu, &sample.memory);
    let gpu = devices.gpu(sample);
    let network = devices.network(sample);
    let mut row = vec![
        utc(sample.time),
        "false".into(),
        since.unwrap_or_default(),
        number(cpu.total),
        number(cpu.kernel),
        number(cpu.clock_mhz),
        number((memory.total > 0).then_some(memory.used)),
        number((memory.total > 0).then_some(memory.total)),
        number(memory.committed),
        gpu.map_or_else(String::new, |gpu| safe(&gpu.name)),
        number(gpu.and_then(|gpu| gpu.usage)),
        number(gpu.and_then(|gpu| gpu.memory_used)),
    ];
    for resource in [Resource::Disk, Resource::SecondDisk] {
        let disk = devices.disk(resource, sample);
        row.extend([
            disk.map_or_else(String::new, |disk| safe(&disk.id)),
            number(disk.and_then(|disk| disk.active)),
            number(disk.and_then(|disk| disk.read)),
            number(disk.and_then(|disk| disk.write)),
            number(disk.and_then(|disk| disk.response_ms)),
        ]);
    }
    row.extend([
        network.map_or_else(String::new, |network| safe(&network.id)),
        number(network.and_then(|network| network.receive)),
        number(network.and_then(|network| network.transmit)),
    ]);
    row
}

/// The busiest programs of each sample. The row without a name adds up all others.
fn programs(history: &History, from: f64, to: f64) -> String {
    let mut table = Table::new(
        "timestamp_utc,program,processes,cpu_percent,gpu_percent,memory_bytes,gpu_memory_bytes,\
        io_bytes_per_second",
    );
    for sample in history.between(from, to) {
        for app in sample.apps.top.iter().chain(&sample.apps.rest) {
            table.row([
                utc(sample.time),
                safe(&app.name),
                app.processes.to_string(),
                number(app.value(SortKey::Cpu)),
                number(app.value(SortKey::Gpu)),
                number(app.value(SortKey::Memory)),
                number(app.value(SortKey::GpuMemory)),
                number(app.value(SortKey::Io)),
            ]);
        }
    }
    table.0
}

fn processes(processes: &[ProcessSample], when: Option<SystemTime>) -> String {
    let mut table = Table::new(
        "timestamp_utc,pid,parent_pid,name,cpu_percent,gpu_percent,memory_bytes,gpu_memory_bytes,\
        read_bytes_per_second,write_bytes_per_second,threads,handles",
    );
    for process in processes {
        let usage = &process.usage;
        table.row([
            utc(when),
            process.key.pid.to_string(),
            number(process.parent),
            safe(&process.name),
            number(usage.cpu),
            number(usage.gpu),
            number(usage.memory),
            number(usage.gpu_memory),
            number(usage.read),
            number(usage.write),
            number(usage.threads),
            number(usage.handles),
        ]);
    }
    table.0
}

/// One row for each minute and measure.
pub fn trends(all: &[(&'static str, Vec<Trend>)]) -> String {
    let mut table =
        Table::new("minute_utc,resource,average,minimum,maximum,peak_utc,observed_seconds,device");
    for (measure, trends) in all {
        for trend in trends {
            table.row([
                format::utc(time(trend.minute * 60_000)),
                (*measure).into(),
                trend.average.to_string(),
                trend.least.to_string(),
                trend.most.to_string(),
                format::utc(time(trend.peak)),
                trend.seconds.to_string(),
                safe(&trend.device),
            ]);
        }
    }
    table.0
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use resourcemon_core::{Apps, ProcessKey, Usage};

    use super::*;

    fn process(name: &str) -> ProcessSample {
        ProcessSample {
            key: ProcessKey { pid: 7, started: 1 },
            name: name.into(),
            usage: Usage {
                cpu: Some(1.5),
                memory: Some(4_096),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn history() -> History {
        let mut history = History::new(Duration::from_secs(100));
        for second in [0_u32, 1, 20] {
            let mut sample = SystemSample {
                elapsed: second.into(),
                time: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(second.into())),
                apps: Apps::new(&[process("a,\"b\"")]),
                ..Default::default()
            };
            sample.cpu.total = Some(12.5);
            history.push(sample, Duration::from_secs(1));
        }
        history
    }

    /// The cells of each line, for texts without quotes.
    fn cells(text: &str) -> Vec<Vec<&str>> {
        let lines = text.trim_start_matches('\u{feff}').lines();
        lines.map(|line| line.split(',').collect()).collect()
    }

    #[test]
    fn missing_readings_are_empty_and_gaps_have_rows() {
        let text = resources(&history(), &Devices::default(), f64::MIN, f64::MAX);
        let rows = cells(&text);
        assert!(rows.iter().all(|row| row.len() == rows[0].len()));
        let column = |name| rows[0].iter().position(|column| *column == name).unwrap();
        let gaps: Vec<_> = rows[1..].iter().map(|row| row[column("is_gap")]).collect();
        assert_eq!(gaps, ["false", "false", "true", "false"]);
        assert_eq!(rows[3][column("interval_seconds")], "19.000");
        assert_eq!(rows[1][0], "1970-01-01T00:00:00.000Z");
        assert_eq!(rows[1][column("cpu_percent")], "12.5");
        for name in ["gpu_percent", "memory_used_bytes", "disk_active_percent"] {
            assert_eq!(rows[1][column(name)], "", "{name}");
        }
    }

    #[test]
    fn names_cannot_break_the_table_or_become_formulas() {
        let text = programs(&history(), 0.0, 0.5);
        assert_eq!(text.lines().count(), 2);
        assert!(text.contains(",\"a,\"\"b\"\"\",1,1.5,,4096,,"), "{text}");
        let text = processes(&[process("=cmd()"), process(" @x")], None);
        assert!(text.contains(",7,,'=cmd(),1.5,,4096"), "{text}");
        assert!(text.contains(",' @x,"), "{text}");
    }

    #[test]
    fn trends_have_their_peaks() {
        let trend = Trend {
            minute: 1,
            device: "C:\\".into(),
            average: 1.0,
            least: 0.5,
            most: 2.0,
            peak: 61_000,
            seconds: 60.0,
        };
        let text = trends(&[("disk_active_percent", vec![trend])]);
        let row =
            "1970-01-01T00:01:00.000Z,disk_active_percent,1,0.5,2,1970-01-01T00:01:01.000Z,60,C:\\";
        assert_eq!(text.lines().nth(1), Some(row));
    }
}
