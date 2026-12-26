//! What the computer is built from, as Windows Management Instrumentation tells. No serial numbers are asked for.
#![allow(unsafe_code)]

use std::collections::HashMap;

use resourcemon_core::{Adapter, Board, Drive, Hardware, MemoryModule, Processor};
use windows::{
    Win32::System::{
        Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoSetProxyBlanket, CoUninitialize, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
        },
        Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE},
        Variant::VARIANT,
        Wmi::{
            IWbemClassObject, IWbemLocator, IWbemServices, WBEM_FLAG_FORWARD_ONLY,
            WBEM_FLAG_RETURN_IMMEDIATELY, WbemLocator,
        },
    },
    core::{BSTR, HSTRING},
};

/// No computer that this is for has more of one thing.
const MAX_ROWS: usize = 256;
const MAX_TEXT: usize = 256;
/// For each row. A provider that hangs must not hang this program.
const WAIT_MS: i32 = 5_000;

/// The values of one thing, by the names that were asked for.
struct Row(HashMap<&'static str, String>);

impl Row {
    /// `None` for what a maker left at the text of the firmware's author.
    fn text(&self, name: &str) -> Option<String> {
        let text = self.0.get(name)?.trim();
        let empty = [
            "",
            "none",
            "unknown",
            "default string",
            "to be filled by o.e.m.",
        ];
        let known = !empty.contains(&text.to_lowercase().as_str());
        let text = text.chars().filter(|c| !c.is_control()).take(MAX_TEXT);
        known.then(|| text.collect())
    }

    fn number(&self, name: &str) -> Option<u64> {
        self.0.get(name)?.trim().parse().ok()
    }

    fn positive(&self, name: &str) -> Option<u64> {
        self.number(name).filter(|number| *number > 0)
    }

    fn kib(&self, name: &str) -> Option<u64> {
        self.positive(name)?.checked_mul(1_024)
    }

    fn truth(&self, name: &str) -> Option<bool> {
        match self.0.get(name)?.to_lowercase().as_str() {
            "true" | "-1" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        }
    }
}

type Rows = Option<Vec<Row>>;

/// Asks on a thread of its own, because COM belongs to a thread. Takes about a second.
pub fn read() -> Hardware {
    let found = std::thread::spawn(|| {
        // SAFETY: this thread is new, and what is called here is balanced below.
        if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
            return Hardware::default();
        }
        let hardware = all();
        // SAFETY: balances the call above. Everything that uses COM was dropped.
        unsafe { CoUninitialize() };
        hardware
    });
    found.join().unwrap_or_default()
}

fn all() -> Hardware {
    let service = |space: &str| {
        connect(space)
            .inspect_err(|error| tracing::warn!("{space} unavailable: {error}"))
            .ok()
    };
    let general = service(r"root\cimv2");
    let ask = |class, names: &[&'static str]| rows(general.as_ref()?, class, names);
    let processors = ask(
        "Win32_Processor",
        &[
            "Name",
            "SocketDesignation",
            "NumberOfCores",
            "NumberOfLogicalProcessors",
            "MaxClockSpeed",
            "L2CacheSize",
            "L3CacheSize",
        ],
    );
    let boards = ask("Win32_BaseBoard", &["Manufacturer", "Product", "Version"]);
    let modules = ask(
        "Win32_PhysicalMemory",
        &[
            "DeviceLocator",
            "Capacity",
            "SMBIOSMemoryType",
            "ConfiguredClockSpeed",
            "Manufacturer",
            "PartNumber",
        ],
    );
    let arrays = ask("Win32_PhysicalMemoryArray", &["MemoryDevices", "Use"]);
    let storage = service(r"root\Microsoft\Windows\Storage");
    let ask = |class, names: &[&'static str]| rows(storage.as_ref()?, class, names);
    let disks = ask(
        "MSFT_Disk",
        &["Number", "UniqueId", "FriendlyName", "Size", "BusType"],
    );
    let physical = ask(
        "MSFT_PhysicalDisk",
        &["UniqueId", "MediaType", "HealthStatus"],
    );
    let partitions = ask("MSFT_Partition", &["DiskNumber", "DriveLetter"]);
    let network = service(r"root\StandardCimv2");
    let adapters = network.and_then(|network| {
        let names = [
            "InterfaceDescription",
            "Virtual",
            "MediaConnectState",
            "ReceiveLinkSpeed",
            "InterfaceType",
            "State",
            "InterfaceOperationalStatus",
        ];
        rows(&network, "MSFT_NetAdapter", &names)
    });
    Hardware {
        processors: processors.map(|rows| rows.iter().map(processor).collect()),
        boards: boards.map(|rows| rows.iter().map(board).collect()),
        modules: modules.map(|rows| {
            // An empty slot has no capacity.
            let filled = rows.iter().filter(|row| row.number("Capacity") != Some(0));
            filled.map(module).collect()
        }),
        memory_slots: arrays.and_then(|rows| {
            // Only what is used as the main memory.
            let main = rows.iter().filter(|row| row.number("Use") == Some(3));
            let slots = main.map(|row| row.positive("MemoryDevices"));
            slots.sum::<Option<u64>>().filter(|slots| *slots > 0)
        }),
        drives: disks.map(|disks| {
            let drives = disks
                .iter()
                .map(|disk| drive(disk, &disks, &physical, &partitions));
            let mut drives: Vec<Drive> = drives.collect();
            drives.sort_by_key(|drive| drive.number);
            drives
        }),
        adapters: adapters.map(|rows| {
            let shown = rows.iter().filter(|row| {
                // Not the loopback, and none that is taken out or switched off.
                let there = matches!(row.number("State"), Some(1..=3))
                    && row.number("InterfaceOperationalStatus") != Some(6);
                row.number("InterfaceType") != Some(24) && there
            });
            shown.map(adapter).collect()
        }),
    }
}

fn processor(row: &Row) -> Processor {
    Processor {
        name: row.text("Name"),
        socket: row.text("SocketDesignation"),
        cores: row.positive("NumberOfCores"),
        logical: row.positive("NumberOfLogicalProcessors"),
        mhz: row.positive("MaxClockSpeed"),
        l2_bytes: row.kib("L2CacheSize"),
        l3_bytes: row.kib("L3CacheSize"),
    }
}

fn board(row: &Row) -> Board {
    Board {
        maker: row.text("Manufacturer"),
        model: row.text("Product"),
        version: row.text("Version"),
    }
}

fn module(row: &Row) -> MemoryModule {
    MemoryModule {
        slot: row.text("DeviceLocator"),
        bytes: row.positive("Capacity"),
        kind: row.number("SMBIOSMemoryType").and_then(memory_kind),
        speed: row.positive("ConfiguredClockSpeed"),
        maker: row.text("Manufacturer"),
        part: row.text("PartNumber"),
    }
}

/// From the standard SMBIOS 3.7, section 7.18.2.
fn memory_kind(number: u64) -> Option<&'static str> {
    match number {
        20 => Some("DDR"),
        21 => Some("DDR2"),
        24 => Some("DDR3"),
        26 => Some("DDR4"),
        27 => Some("LPDDR"),
        28 => Some("LPDDR2"),
        29 => Some("LPDDR3"),
        30 => Some("LPDDR4"),
        34 => Some("DDR5"),
        35 => Some("LPDDR5"),
        _ => None,
    }
}

fn drive(disk: &Row, disks: &[Row], physical: &Rows, partitions: &Rows) -> Drive {
    let number = disk.number("Number");
    // Some USB bridges give the same ID to all their drives, and then it says nothing.
    let id = disk.text("UniqueId");
    let same = |row: &&Row| id.is_some() && row.text("UniqueId") == id;
    let only = |rows: &[Row]| rows.iter().filter(same).count() == 1;
    let known = physical.as_deref().filter(|rows| only(rows) && only(disks));
    let known = known.and_then(|rows| rows.iter().find(same));
    let ours = partitions
        .iter()
        .flatten()
        .filter(|row| row.number("DiskNumber") == number);
    let mut letters: Vec<char> = ours
        .filter_map(|row| u32::try_from(row.number("DriveLetter")?).ok())
        .filter_map(char::from_u32)
        .filter(char::is_ascii_alphabetic)
        .collect();
    letters.sort_unstable();
    Drive {
        number,
        model: disk.text("FriendlyName"),
        bytes: disk.positive("Size"),
        kind: match known.and_then(|row| row.number("MediaType")) {
            Some(3) => Some("HDD"),
            Some(4) => Some("SSD"),
            _ => None,
        },
        bus: disk.number("BusType").and_then(bus),
        health: match known.and_then(|row| row.number("HealthStatus")) {
            Some(0) => Some("healthy"),
            Some(1) => Some("warning"),
            Some(2) => Some("unhealthy"),
            _ => None,
        },
        letters,
    }
}

fn bus(number: u64) -> Option<&'static str> {
    match number {
        1 => Some("SCSI"),
        3 => Some("ATA"),
        7 => Some("USB"),
        8 => Some("RAID"),
        9 => Some("iSCSI"),
        10 => Some("SAS"),
        11 => Some("SATA"),
        12 => Some("SD"),
        14 | 15 => Some("virtual"),
        16 => Some("Storage Spaces"),
        17 => Some("NVMe"),
        _ => None,
    }
}

fn adapter(row: &Row) -> Adapter {
    let connected = match row.number("MediaConnectState") {
        Some(1) => Some(true),
        Some(2) => Some(false),
        _ => None,
    };
    Adapter {
        name: row.text("InterfaceDescription"),
        is_virtual: row.truth("Virtual"),
        connected,
        // Without a connection Windows tells an old or invented speed.
        bits_per_second: row
            .positive("ReceiveLinkSpeed")
            .filter(|_| connected == Some(true)),
    }
}

fn connect(space: &str) -> windows::core::Result<IWbemServices> {
    let none = BSTR::new();
    // SAFETY: COM is ready on this thread, and the arguments outlive the calls.
    unsafe {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let space = BSTR::from(space);
        let service = locator.ConnectServer(&space, &none, &none, &none, 0, &none, None)?;
        // Lets the providers read as the user who runs this program, and no more.
        CoSetProxyBlanket(
            &service,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )?;
        Ok(service)
    }
}

/// `None` if not everything could be read. Class and names are constants of this file.
fn rows(service: &IWbemServices, class: &str, names: &[&'static str]) -> Rows {
    let query = BSTR::from(format!("SELECT {} FROM {class}", names.join(",")));
    let flags = WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY;
    // SAFETY: the texts outlive the call.
    let found = unsafe { service.ExecQuery(&BSTR::from("WQL"), &query, flags, None) };
    let found = found
        .inspect_err(|error| tracing::warn!("{class} unavailable: {error}"))
        .ok()?;
    let mut rows = Vec::new();
    while rows.len() < MAX_ROWS {
        let (mut object, mut count) = ([None], 0);
        // SAFETY: the array takes the one object that its length allows.
        let result = unsafe { found.Next(WAIT_MS, &mut object, &mut count) };
        match object {
            [Some(object)] => rows.push(values(&object, names)),
            // The end is a success that has no object. A provider that did not answer in time has a code of its own.
            [None] if result.0 == 1 => return Some(rows),
            [None] => {
                tracing::warn!("{class} could not be read completely: {result:?}");
                return None;
            }
        }
    }
    Some(rows)
}

fn values(object: &IWbemClassObject, names: &[&'static str]) -> Row {
    let values = names.iter().filter_map(|name| {
        let mut value = VARIANT::default();
        // SAFETY: the name ends with a zero, and both outlive the call. The value frees itself.
        unsafe { object.Get(&HSTRING::from(*name), 0, &mut value, None, None) }.ok()?;
        // Fails for what the provider does not know.
        Some((*name, BSTR::try_from(&value).ok()?.to_string()))
    });
    Row(values.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(values: &[(&'static str, &str)]) -> Row {
        let values = values
            .iter()
            .map(|(name, value)| (*name, (*value).to_owned()));
        Row(values.collect())
    }

    #[test]
    fn reads_this_computer() {
        let hardware = read();
        let processors = hardware
            .processors
            .expect("every Windows tells its processors");
        assert!(processors.iter().all(|one| one.cores <= one.logical));
        assert!(processors.iter().any(|one| one.name.is_some()));
        // A virtual machine can lack the rest, but what is there must make sense.
        for module in hardware.modules.unwrap_or_default() {
            assert!(
                module.bytes.is_none_or(|bytes| bytes >= 1 << 20),
                "{module:?}"
            );
        }
        for drive in hardware.drives.unwrap_or_default() {
            assert!(drive.letters.is_sorted(), "{drive:?}");
        }
    }

    #[test]
    fn drives_with_the_same_id_tell_no_health() {
        let disk = |number, id| row(&[("Number", number), ("UniqueId", id), ("BusType", "7")]);
        let disks = [disk("0", "a"), disk("1", "same"), disk("2", "same")];
        let physical = [("a", "0"), ("same", "2")].map(|(id, health)| {
            row(&[
                ("UniqueId", id),
                ("HealthStatus", health),
                ("MediaType", "4"),
            ])
        });
        let physical = Some(physical.into());
        let letter = row(&[("DiskNumber", "0"), ("DriveLetter", "67")]);
        let hidden = row(&[("DiskNumber", "0"), ("DriveLetter", "0")]);
        let partitions = Some(vec![letter, hidden]);
        let first = drive(&disks[0], &disks, &physical, &partitions);
        assert_eq!((first.health, first.kind), (Some("healthy"), Some("SSD")));
        assert_eq!((first.letters, first.bus), (vec!['C'], Some("USB")));
        assert_eq!(
            drive(&disks[1], &disks, &physical, &partitions).health,
            None
        );
    }

    #[test]
    fn numbers_of_windows_become_names() {
        let kinds = [20, 21, 24, 26, 27, 28, 29, 30, 34, 35, 2].map(memory_kind);
        let names = "DDR DDR2 DDR3 DDR4 LPDDR LPDDR2 LPDDR3 LPDDR4 DDR5 LPDDR5";
        assert_eq!(
            kinds.map(|kind| kind.unwrap_or("")).join(" "),
            format!("{names} ")
        );
        let buses = [1, 3, 7, 8, 9, 10, 11, 12, 14, 15, 16, 17, 0].map(bus);
        let names = "SCSI,ATA,USB,RAID,iSCSI,SAS,SATA,SD,virtual,virtual,Storage Spaces,NVMe";
        assert_eq!(
            buses.map(|bus| bus.unwrap_or("")).join(","),
            format!("{names},")
        );
        let stick = module(&row(&[
            ("DeviceLocator", "DIMM 1"),
            ("Capacity", "17179869184"),
            ("SMBIOSMemoryType", "34"),
        ]));
        assert_eq!(stick.slot.as_deref(), Some("DIMM 1"));
        assert_eq!((stick.bytes, stick.kind), (Some(16 << 30), Some("DDR5")));
    }

    #[test]
    fn invented_texts_and_speeds_are_not_shown() {
        let board = board(&row(&[
            ("Manufacturer", "To Be Filled By O.E.M."),
            ("Product", " X1 "),
        ]));
        assert_eq!(board.maker, None);
        assert_eq!(board.model.as_deref(), Some("X1"));
        let tunnel = [
            ("MediaConnectState", "2"),
            ("ReceiveLinkSpeed", "100000000000"),
        ];
        assert_eq!(adapter(&row(&tunnel)).bits_per_second, None);
    }
}
