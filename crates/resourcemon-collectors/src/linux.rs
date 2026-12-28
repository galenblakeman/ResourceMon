//! Readings that `sysinfo` leaves out on Linux, from the text files of the kernel. macOS has none of them, so there
//! every reading is missing.

use std::{
    fs,
    path::{Path, PathBuf},
};

use resourcemon_core::{BoardSensor, BoardSensorKind, GpuSample, RateTable};

use crate::DiskActivity;

/// Parts of the processors' time, counted by the kernel since the start.
#[derive(Default)]
pub struct ProcessorTime(RateTable);

impl ProcessorTime {
    /// The shares of programs and of the system itself since the last pass, in percent.
    pub fn shares(&mut self, stat: &str, seconds: f64) -> (Option<f32>, Option<f32>) {
        self.0.begin(seconds);
        let Some([user, kernel, total]) = processor_ticks(stat) else {
            return (None, None);
        };
        let (total, _) = self.0.update(&"total".into(), total, 0);
        let (user, kernel) = self.0.update(&"parts".into(), user, kernel);
        let share = |part: Option<f64>| {
            let total = total.filter(|total| *total > 0.0)?;
            Some((part? / total * 100.0).clamp(0.0, 100.0) as f32)
        };
        (share(user), share(kernel))
    }
}

/// Time in programs, in the kernel, and all of it, from `/proc/stat`.
pub fn processor_ticks(stat: &str) -> Option<[u64; 3]> {
    let line = stat.lines().find_map(|line| line.strip_prefix("cpu "))?;
    // Two more counters are for guests, whose time the first two have already.
    let ticks = line.split_ascii_whitespace().take(8).map(str::parse);
    let ticks: Vec<u64> = ticks.collect::<Result<_, _>>().ok()?;
    let [user, nice, system, _, _, interrupts, soft_interrupts, ..] = ticks[..] else {
        return None;
    };
    Some([
        user + nice,
        system + interrupts + soft_interrupts,
        ticks.iter().sum(),
    ])
}

/// How long each disk was busy, and how long its requests took.
#[derive(Default)]
pub struct DiskTimes {
    busy: RateTable,
    requests: RateTable,
}

impl DiskTimes {
    /// By the kernel's name of the device.
    pub fn activity<'a>(
        &mut self,
        diskstats: &'a str,
        seconds: f64,
    ) -> impl Iterator<Item = (&'a str, DiskActivity)> {
        self.busy.begin(seconds);
        self.requests.begin(seconds);
        disk_counters(diskstats).map(|(name, [busy, requests, milliseconds])| {
            let id = name.into();
            let (busy, _) = self.busy.update(&id, busy, 0);
            let (requests, milliseconds) = self.requests.update(&id, requests, milliseconds);
            // Without a request there is nothing to time.
            let response_ms = requests
                .filter(|requests| *requests > 0.0)
                .and_then(|requests| Some(milliseconds? / requests));
            let activity = DiskActivity {
                active: busy.map(|busy| (busy / 10.0).clamp(0.0, 100.0) as f32),
                response_ms,
                ..Default::default()
            };
            (name, activity)
        })
    }
}

/// The time each device was busy, its finished reads and writes, and the time that these took together.
fn disk_counters(diskstats: &str) -> impl Iterator<Item = (&str, [u64; 3])> {
    diskstats.lines().filter_map(|line| {
        let fields: Vec<&str> = line.split_ascii_whitespace().take(13).collect();
        let number = |at: usize| fields.get(at)?.parse::<u64>().ok();
        let requests = number(3)?.checked_add(number(7)?)?;
        let milliseconds = number(6)?.checked_add(number(10)?)?;
        Some((*fields.get(2)?, [number(12)?, requests, milliseconds]))
    })
}

/// Files that are kept in memory, from `/proc/meminfo`.
pub fn cached(meminfo: &str) -> Option<u64> {
    kibibytes(meminfo, "Cached:")
}

fn kibibytes(meminfo: &str, name: &str) -> Option<u64> {
    let value = meminfo.lines().find_map(|line| line.strip_prefix(name))?;
    let number: u64 = value.trim().strip_suffix("kB")?.trim().parse().ok()?;
    number.checked_mul(1024)
}

/// The memory that compressed pages take: those in front of swap, and disks in memory. `None` if there is neither.
pub fn compressed(meminfo: &str, block_devices: &Path) -> Option<u64> {
    let disks = entries(block_devices).into_iter().filter_map(|disk| {
        let name = disk.file_name()?.to_str()?;
        name.starts_with("zram").then_some(())?;
        // The third number is what it takes, with the room that is lost.
        let stat = text(&disk.join("mm_stat"))?;
        stat.split_ascii_whitespace().nth(2)?.parse().ok()
    });
    kibibytes(meminfo, "Zswap:")
        .into_iter()
        .chain(disks)
        .reduce(u64::saturating_add)
}

/// The share of the last ten seconds in which something waited for memory, from `/proc/pressure/memory`.
pub fn pressure(text: &str) -> Option<f32> {
    let line = text.lines().find_map(|line| line.strip_prefix("some "))?;
    let mut fields = line.split_ascii_whitespace();
    let share: f32 = fields
        .find_map(|field| field.strip_prefix("avg10="))?
        .parse()
        .ok()?;
    (0.0..=100.0).contains(&share).then_some(share)
}

/// The fans that the board's driver names after the processor, each with its file.
pub fn processor_fans(sensors: &Path) -> Vec<(String, PathBuf)> {
    let mut fans: Vec<_> = entries(sensors)
        .iter()
        .flat_map(|chip| fans(chip))
        .filter_map(|file| {
            let input = file.file_name()?.to_str()?.strip_suffix("_input")?;
            let label = text(&file.with_file_name(format!("{input}_label")))?;
            label
                .to_lowercase()
                .contains("cpu")
                .then_some((label, file))
        })
        .collect();
    fans.sort();
    fans.truncate(16);
    fans
}

pub fn read_fans(fans: &[(String, PathBuf)]) -> Vec<BoardSensor> {
    let readings = fans.iter().filter_map(|(name, file)| {
        let value = number(file)? as f32;
        let kind = BoardSensorKind::Fan;
        kind.allows(value).then(|| BoardSensor {
            kind,
            name: name.as_str().into(),
            value,
        })
    });
    readings.collect()
}

/// Adds what the driver of a card tells besides its use. NVIDIA's own driver has no such files.
pub fn read_card(device: &Path, gpu: &mut GpuSample) {
    // Reading the sensors would wake a card that sleeps to save power.
    let state = text(&device.join("power/runtime_status"));
    if state.is_some_and(|state| state != "active" && state != "unsupported") {
        return;
    }
    gpu.memory_shared = number(&device.join("mem_info_gtt_used"));
    for chip in entries(&device.join("hwmon")) {
        let power = ["power1_average", "power1_input"];
        let microwatts = power.iter().find_map(|name| number(&chip.join(name)));
        let watts = microwatts.map(|microwatts| (microwatts as f64 / 1e6) as f32);
        gpu.power = gpu.power.or(watts);
        let turning = fans(&chip).iter().filter_map(|file| number(file)).max();
        gpu.fan_rpm = gpu
            .fan_rpm
            .or(turning.and_then(|rpm| u32::try_from(rpm).ok()));
    }
}

fn fans(chip: &Path) -> Vec<PathBuf> {
    let mut files = entries(chip);
    files.retain(|file| {
        let name = file.file_name().and_then(|name| name.to_str());
        name.is_some_and(|name| name.starts_with("fan") && name.ends_with("_input"))
    });
    files
}

fn entries(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|entry| entry.path()).collect()
}

fn text(file: &Path) -> Option<String> {
    Some(fs::read_to_string(file).ok()?.trim().to_owned())
}

fn number(file: &Path) -> Option<u64> {
    text(file)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(folder: &Path, files: &[(&str, &str)]) {
        for (name, text) in files {
            let file = folder.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
    }

    #[test]
    fn processor_time_is_split_between_programs_and_the_system() {
        let mut time = ProcessorTime::default();
        // Programs, nice ones, system, idle, waiting, two kinds of interrupts, stolen, and guests.
        let first = "cpu  100 10 50 800 10 5 5 20 90 0\ncpu0 1 1 1 1 1 1 1 1 0 0\n";
        assert_eq!(time.shares(first, 0.0), (None, None), "it needs two passes");
        let second = "cpu  120 20 55 850 15 6 9 25 95 0\n";
        assert_eq!(time.shares(second, 1.0), (Some(30.0), Some(10.0)));
        assert_eq!(time.shares(second, 1.0), (None, None), "no time passed");
        assert_eq!(time.shares(first, 1.0), (None, None), "it went back");
        for broken in [
            "",
            "cpu0 1 2 3 4 5 6 7 8",
            "cpu  1 2 3",
            "cpu  1 2 x 4 5 6 7 8",
        ] {
            assert_eq!(time.shares(broken, 1.0), (None, None), "{broken}");
        }
    }

    #[test]
    fn a_disk_tells_how_busy_it_was_and_how_long_requests_took() {
        let mut times = DiskTimes::default();
        let mut read = |text: &str, seconds| -> Vec<_> {
            let found = times.activity(text, seconds);
            found
                .map(|(name, one)| (name.to_owned(), one.active, one.response_ms))
                .collect()
        };
        let name = || "nvme0n1".to_owned();
        let first = " 259 0 nvme0n1 100 0 0 200 50 0 0 100 0 1000 0 0 0\n 7 0 loop0 1 2\nbroken";
        assert_eq!(read(first, 0.0), [(name(), None, None)]);
        let second = "259 0 nvme0n1 106 0 0 210 54 0 0 115 0 1500 0";
        assert_eq!(read(second, 1.0), [(name(), Some(50.0), Some(2.5))]);
        assert_eq!(read(second, 1.0), [(name(), Some(0.0), None)], "no request");
    }

    #[test]
    fn memory_tells_what_is_cached_and_compressed() {
        let folder = tempfile::tempdir().unwrap();
        let text = "MemTotal: 100 kB\nCached:   20 kB\nSwapCached: 5 kB\n";
        assert_eq!(cached(text), Some(20 * 1024));
        assert_eq!(cached("SwapCached: 5 kB"), None);
        assert_eq!(compressed(text, folder.path()), None, "there is neither");
        let zswap = "Zswap: 3 kB\nZswapped: 9 kB\n";
        assert_eq!(compressed(zswap, folder.path()), Some(3 * 1024));
        write(
            folder.path(),
            &[("zram0/mm_stat", "  900 300 512 0 600 0 0 0\n")],
        );
        write(folder.path(), &[("sda/mm_stat", "1 1 1")]);
        assert_eq!(compressed(text, folder.path()), Some(512));
        assert_eq!(compressed(zswap, folder.path()), Some(3 * 1024 + 512));
    }

    #[test]
    fn pressure_is_that_of_the_last_ten_seconds() {
        let text = "some avg10=1.25 avg60=9.00 avg300=9.00 total=27\nfull avg10=7.00 avg60=0.00\n";
        assert_eq!(pressure(text), Some(1.25));
        for broken in [
            "",
            "full avg10=1.00",
            "some avg60=1.00",
            "some avg10=101",
            "some avg10=NaN",
        ] {
            assert_eq!(pressure(broken), None, "{broken}");
        }
    }

    #[test]
    fn only_fans_of_the_processor_are_read() {
        let folder = tempfile::tempdir().unwrap();
        write(
            folder.path(),
            &[
                ("hwmon0/fan1_input", "1240\n"),
                ("hwmon0/fan1_label", "CPU Fan\n"),
                ("hwmon0/fan2_input", "800\n"),
                ("hwmon0/fan2_label", "Chassis\n"),
                ("hwmon0/fan3_input", "700\n"),
                ("hwmon1/fan1_input", "99999\n"),
                ("hwmon1/fan1_label", "cpu_opt\n"),
            ],
        );
        let fans = processor_fans(folder.path());
        assert_eq!(fans.len(), 2);
        let read = read_fans(&fans);
        assert_eq!(read.len(), 1, "one tells an impossible speed");
        assert_eq!((&*read[0].name, read[0].value), ("CPU Fan", 1_240.0));
    }

    #[test]
    fn a_card_tells_its_fan_and_power_unless_it_sleeps() {
        let folder = tempfile::tempdir().unwrap();
        let read = || {
            let mut gpu = GpuSample::default();
            read_card(folder.path(), &mut gpu);
            (gpu.fan_rpm, gpu.power, gpu.memory_shared)
        };
        assert_eq!(read(), (None, None, None));
        write(
            folder.path(),
            &[
                ("mem_info_gtt_used", "4096\n"),
                ("hwmon/hwmon4/power1_input", "13500000\n"),
            ],
        );
        assert_eq!(read(), (None, Some(13.5), Some(4_096)));
        write(
            folder.path(),
            &[
                ("power/runtime_status", "active\n"),
                ("hwmon/hwmon4/power1_average", "20000000\n"),
                ("hwmon/hwmon4/fan1_input", "0\n"),
            ],
        );
        assert_eq!(read(), (Some(0), Some(20.0), Some(4_096)));
        write(folder.path(), &[("power/runtime_status", "suspended\n")]);
        assert_eq!(read(), (None, None, None));
    }
}
