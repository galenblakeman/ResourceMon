//! Readings as CSV for other programs: fixed English column names, universal time, plain numbers in base units, and
//! nothing where a reading is unavailable.

use std::{collections::HashMap, fmt::Write, time::SystemTime};

use resourcemon_core::{
    Connections, DiskSample, History, Moment, ProcessSample, Service, SortKey, StartMode,
    SystemSample, Trend, UsageTotals, service_groups,
};

use crate::{
    devices::{Devices, Resource},
    format,
    measures::time,
};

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
pub fn resources(history: &History, devices: &Devices, from: f64, to: f64) -> String {
    let columns = "timestamp_utc,is_gap,interval_seconds,cpu_percent,cpu_kernel_percent,\
        cpu_clock_mhz,memory_used_bytes,memory_total_bytes,memory_committed_bytes,gpu_name,\
        gpu_percent,gpu_memory_used_bytes,disk_name,disk_active_percent,\
        disk_read_bytes_per_second,disk_write_bytes_per_second,disk_response_milliseconds,\
        secondary_disk_name,secondary_disk_active_percent,\
        secondary_disk_read_bytes_per_second,secondary_disk_write_bytes_per_second,\
        secondary_disk_response_milliseconds,network_name,network_receive_bytes_per_second,\
        network_send_bytes_per_second,cpu_temperature_celsius,gpu_temperature_celsius,\
        disk_temperature_celsius,secondary_disk_temperature_celsius,cpu_package_power_watts,\
        cpu_performance_limit_percent,gpu_power_percent,memory_paging_reads_per_second,\
        gpu_clock_mhz,memory_standby_bytes,memory_modified_bytes,memory_free_bytes,\
        memory_compression_store_bytes,gpu_memory_shared_bytes,\
        third_disk_name,third_disk_active_percent,third_disk_read_bytes_per_second,\
        third_disk_write_bytes_per_second,third_disk_response_milliseconds,\
        third_disk_temperature_celsius,\
        fourth_disk_name,fourth_disk_active_percent,fourth_disk_read_bytes_per_second,\
        fourth_disk_write_bytes_per_second,fourth_disk_response_milliseconds,\
        fourth_disk_temperature_celsius,gpu_busiest_engine";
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
    let disk = |at| devices.disk(Resource::Disk(at), sample);
    let cells = |disk: Option<&DiskSample>| {
        [
            disk.map_or_else(String::new, |disk| safe(&disk.id)),
            number(disk.and_then(|disk| disk.active)),
            number(disk.and_then(|disk| disk.read)),
            number(disk.and_then(|disk| disk.write)),
            number(disk.and_then(|disk| disk.response_ms)),
        ]
    };
    let warmth = |disk: Option<&DiskSample>| number(disk.and_then(|disk| disk.temperature));
    row.extend([0, 1].into_iter().flat_map(|at| cells(disk(at))));
    row.extend([
        network.map_or_else(String::new, |network| safe(&network.id)),
        number(network.and_then(|network| network.receive)),
        number(network.and_then(|network| network.transmit)),
        number(cpu.temperature),
        number(gpu.and_then(|gpu| gpu.temperature)),
    ]);
    row.extend([0, 1].map(|at| warmth(disk(at))));
    row.extend([
        number(cpu.power),
        number(cpu.performance_limit),
        number(gpu.and_then(|gpu| gpu.power_percent)),
        number(memory.paging),
        number(gpu.and_then(|gpu| gpu.clock_mhz)),
        number(memory.standby),
        number(memory.modified),
        number(memory.free),
        number(memory.compressed),
        number(gpu.and_then(|gpu| gpu.memory_shared)),
    ]);
    // Later than the others, so that columns stay where they were.
    for at in [2, 3] {
        row.extend(cells(disk(at)));
        row.push(warmth(disk(at)));
    }
    let engine = gpu.and_then(|gpu| gpu.engine.as_deref());
    row.push(engine.map_or_else(String::new, safe));
    row
}

/// The busiest programs of each sample. The row without a name adds up all others.
pub fn programs(history: &History, from: f64, to: f64) -> String {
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

pub fn processes(processes: &[ProcessSample], when: Option<SystemTime>) -> String {
    let mut table = Table::new(
        "timestamp_utc,pid,parent_pid,name,cpu_percent,gpu_percent,memory_bytes,gpu_memory_bytes,\
        read_bytes_per_second,write_bytes_per_second,threads,handles,received_bytes_per_second,\
        sent_bytes_per_second",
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
            number(usage.received),
            number(usage.sent),
        ]);
    }
    table.0
}

/// One row for each service. Services in one process repeat what it uses, so those rows must not be added up.
pub fn services(
    services: &[Service],
    processes: &[ProcessSample],
    when: Option<SystemTime>,
) -> String {
    let mut table = service_table();
    add_services(&mut table, services, processes, when);
    table.0
}

/// The same for each of several moments.
pub fn past_services<'a>(moments: impl Iterator<Item = &'a Moment>) -> String {
    let mut table = service_table();
    for moment in moments {
        if let Some(services) = &moment.services {
            add_services(&mut table, services, &moment.processes(), moment.time);
        }
    }
    table.0
}

fn service_table() -> Table {
    Table::new(
        "timestamp_utc,service,title,state,start,started_by_events,pid,shared_process,process,\
        process_cpu_percent,process_private_memory_bytes,process_read_bytes_per_second,\
        process_write_bytes_per_second",
    )
}

fn add_services(
    table: &mut Table,
    services: &[Service],
    processes: &[ProcessSample],
    when: Option<SystemTime>,
) {
    // macOS does not tell it. There the usage has all memory of the processes, which is something else.
    let private = processes.iter().any(|process| process.private.is_some());
    for group in service_groups(services, processes, false) {
        let host = group.processes.first().map(|at| &processes[*at]);
        for service in &group.services {
            table.row([
                utc(when),
                safe(&service.name),
                safe(&service.title),
                service.state.into(),
                service
                    .start
                    .map(StartMode::name)
                    .unwrap_or_default()
                    .into(),
                number(service.start.map(|_| service.triggered)),
                number(service.pid),
                (group.services.len() > 1).to_string(),
                host.map_or_else(String::new, |host| safe(&host.name)),
                number(group.usage.cpu),
                number(group.usage.memory.filter(|_| private)),
                number(group.usage.read),
                number(group.usage.write),
            ]);
        }
    }
}

/// One row for each connection, or one without a connection if there is none, which tells what could be read.
pub fn connections(
    connections: &Connections,
    processes: &[ProcessSample],
    when: Option<SystemTime>,
) -> String {
    let mut table = connection_table();
    add_connections(&mut table, connections, processes, when);
    table.0
}

/// The same for each of several moments.
pub fn past_connections<'a>(moments: impl Iterator<Item = &'a Moment>) -> String {
    let mut table = connection_table();
    for moment in moments {
        if let Some(connections) = &moment.connections {
            add_connections(&mut table, connections, &moment.processes(), moment.time);
        }
    }
    table.0
}

fn connection_table() -> Table {
    Table::new(
        "timestamp_utc,ipv4_available,ipv6_available,pid,process,protocol,local_address,local_port,\
        remote_address,remote_port,tcp_state",
    )
}

fn add_connections(
    table: &mut Table,
    connections: &Connections,
    processes: &[ProcessSample],
    when: Option<SystemTime>,
) {
    let names: HashMap<u32, &str> = processes
        .iter()
        .map(|process| (process.key.pid, &*process.name))
        .collect();
    let known = [
        utc(when),
        connections.ipv4.to_string(),
        connections.ipv6.to_string(),
    ];
    for one in &connections.list {
        let name = one.pid.and_then(|pid| names.get(&pid));
        table.row(known.clone().into_iter().chain([
            number(one.pid),
            name.map_or_else(String::new, |name| safe(name)),
            one.protocol.name().into(),
            one.local.ip().to_string(),
            one.local.port().to_string(),
            number(one.remote.map(|remote| remote.ip())),
            number(one.remote.map(|remote| remote.port())),
            one.state.unwrap_or_default().into(),
        ]));
    }
    if connections.list.is_empty() {
        let nothing = std::iter::repeat_n(String::new(), 8);
        table.row(known.into_iter().chain(nothing));
    }
}

/// One row for each program, those with the most processor time first, and one for the time that belongs to none.
pub fn usage(totals: &UsageTotals, from: Option<SystemTime>, to: Option<SystemTime>) -> String {
    let mut table = Table::new(
        "start_utc,end_utc,observed_seconds,program,attributed,cpu_seconds,cpu_share_percent,io_bytes,\
        received_bytes,sent_bytes,gpu_seconds,processes,last_active_utc",
    );
    let period = [utc(from), utc(to), totals.seconds.to_string()];
    let mut programs: Vec<_> = totals.programs.iter().collect();
    let spent = |used: &resourcemon_core::Used| used.cpu.unwrap_or(-1.0);
    programs.sort_by(|(a, x), (b, y)| spent(y).total_cmp(&spent(x)).then_with(|| a.cmp(b)));
    for (name, used) in programs {
        table.row(period.clone().into_iter().chain([
            safe(name),
            true.to_string(),
            number(used.cpu),
            number(totals.share(used)),
            number(used.io),
            number(used.received),
            number(used.sent),
            number(used.gpu),
            used.processes.to_string(),
            utc(used.last.map(time)),
        ]));
    }
    let rest = totals.unattributed();
    let share = (totals.busy > 0.0).then_some(rest / totals.busy * 100.0);
    let row = [
        String::new(),
        false.to_string(),
        rest.to_string(),
        number(share),
    ];
    let nothing = std::iter::repeat_n(String::new(), 6);
    table.row(period.into_iter().chain(row).chain(nothing));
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

    use resourcemon_core::{Apps, Connection, ProcessKey, Protocol, Usage, Used};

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
            sample.memory.standby = Some(4_096);
            sample.gpus = vec![resourcemon_core::GpuSample {
                engine: Some("VideoDecode".into()),
                ..Default::default()
            }];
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
        assert_eq!(rows[1][column("memory_standby_bytes")], "4096");
        assert_eq!(rows[1][column("memory_free_bytes")], "");
        assert_eq!(rows[1][column("gpu_busiest_engine")], "VideoDecode");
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
    fn past_lists_have_the_rows_of_every_moment_under_one_head() {
        let mut moments: Vec<Moment> = [0, 5]
            .map(|second| {
                let time = SystemTime::UNIX_EPOCH + Duration::from_secs(second);
                Moment::new(second as f64, Some(time), &[process("a.exe")])
            })
            .into();
        // A moment whose services could not be read has no rows, but its connections do.
        moments[1].services = Some([].into());
        for moment in &mut moments {
            moment.connections = Some(Connections::default());
        }
        assert_eq!(cells(&past_services(moments.iter())).len(), 1);
        let text = past_connections(moments.iter());
        let rows = cells(&text);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[2][0], "1970-01-01T00:00:05.000Z");
    }

    #[test]
    fn the_lists_have_a_row_for_each_service_connection_and_program() {
        let service = |name: &str, pid| Service {
            name: name.into(),
            title: "=title".into(),
            state: "running",
            pid,
            start: None,
            triggered: true,
            stoppable: false,
        };
        let mut host = process("host");
        host.private = Some(7);
        let pid = Some(host.key.pid);
        let all = [service("a", pid), service("b", pid), service("c", None)];
        let text = services(&all, &[host.clone()], None);
        let rows = cells(&text);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[1][2], "'=title");
        assert_eq!(rows[1][5], "", "not known is not false");
        assert_eq!((rows[2][7], rows[2][8], rows[2][10]), ("true", "host", "7"));
        assert_eq!((rows[3][7], rows[3][8], rows[3][10]), ("false", "", ""));
        (host.private, host.usage.memory) = (None, Some(9));
        let text = services(&all, &[host.clone()], None);
        assert_eq!(cells(&text)[1][10], "", "all memory is not private memory");

        let mut open = Connections {
            ipv4: true,
            ..Default::default()
        };
        let text = connections(&open, &[], None);
        assert_eq!(cells(&text)[1][..4], ["", "true", "false", ""]);
        open.list.push(Connection {
            protocol: Protocol::Tcp,
            local: ([127, 0, 0, 1], 80).into(),
            remote: Some(([10, 0, 0, 1], 443).into()),
            state: Some("established"),
            pid,
        });
        let text = connections(&open, &[host], None);
        let rows = cells(&text);
        assert_eq!(
            rows[1][4..],
            [
                "host",
                "TCP",
                "127.0.0.1",
                "80",
                "10.0.0.1",
                "443",
                "established"
            ]
        );

        let mut totals = UsageTotals {
            seconds: 10.0,
            busy: 4.0,
            ..Default::default()
        };
        let used = |cpu| Used {
            cpu: Some(cpu),
            io: Some(0.0),
            ..Default::default()
        };
        totals.programs.insert("less".into(), used(1.0));
        totals.programs.insert("more".into(), used(2.0));
        let text = usage(&totals, None, None);
        let rows = cells(&text);
        assert_eq!(rows[1][2..8], ["10", "more", "true", "2", "50", "0"]);
        assert_eq!(rows[1][8], "", "nobody counted the network");
        assert_eq!(rows[3][3..7], ["", "false", "1", "25"]);
        for text in [services(&all, &[], None), text] {
            let rows = cells(&text);
            assert!(rows.iter().all(|row| row.len() == rows[0].len()));
        }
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
