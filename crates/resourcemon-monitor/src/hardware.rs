//! What the computer is built from: the answer, and the same as text for the window and the command line.

use resourcemon_core::{Hardware, SystemInfo, SystemSample};
use serde_json::{Value, json};

use crate::{format, report};
use crate::{lang::tr, tf};

/// `null` where the system does not tell. Serial numbers, labels of volumes and names of connections are left out.
pub fn answer(hardware: &Hardware, info: &SystemInfo, sample: &SystemSample) -> Value {
    let name = |text: &Option<String>| text.as_deref().map(report::name);
    let processors = hardware.processors.iter().flatten().map(|one| {
        json!({
            "name": name(&one.name),
            "socket": name(&one.socket),
            "cores": one.cores,
            "logical_processors": one.logical,
            "rated_mhz": one.mhz,
            "l2_bytes": one.l2_bytes,
            "l3_bytes": one.l3_bytes,
        })
    });
    let mut processors: Vec<Value> = processors.collect();
    if processors.is_empty() {
        processors.push(json!({
            "name": report::name(&info.cpu_model),
            "cores": info.physical_cores,
            "logical_processors": info.logical_processors,
            "rated_mhz": info.base_frequency_mhz,
        }));
    }
    let boards = hardware.boards.as_ref().map(|boards| {
        let boards = boards.iter().map(|board| {
            json!({
                "maker": name(&board.maker),
                "model": name(&board.model),
                "version": name(&board.version),
            })
        });
        boards.collect::<Vec<_>>()
    });
    let modules = hardware.modules.as_ref().map(|modules| {
        let modules = modules.iter().map(|module| {
            json!({
                "slot": name(&module.slot),
                "bytes": module.bytes,
                "type": module.kind,
                "configured_mhz": module.speed,
                "maker": name(&module.maker),
                "part_number": name(&module.part),
            })
        });
        modules.collect::<Vec<_>>()
    });
    let installed_bytes = hardware
        .modules
        .as_ref()
        .filter(|modules| !modules.is_empty())
        .and_then(|modules| {
            modules
                .iter()
                .try_fold(0_u64, |total, module| total.checked_add(module.bytes?))
        });
    let drives = hardware.drives.as_ref().map(|drives| {
        let drives = drives.iter().map(|drive| {
            let letters = drive.letters.iter().map(|letter| format!("{letter}:"));
            json!({
                "number": drive.number,
                "model": name(&drive.model),
                "bytes": drive.bytes,
                "type": drive.kind,
                "bus": drive.bus,
                "health": drive.health,
                "volumes": letters.collect::<Vec<_>>(),
            })
        });
        drives.collect::<Vec<_>>()
    });
    let adapters = hardware.adapters.as_ref().map(|adapters| {
        let adapters = adapters.iter().map(|adapter| {
            json!({
                "name": name(&adapter.name),
                "virtual": adapter.is_virtual,
                "connected": adapter.connected,
                "link_bits_per_second": adapter.bits_per_second,
            })
        });
        adapters.collect::<Vec<_>>()
    });
    let gpus = sample
        .gpus
        .iter()
        .map(|gpu| json!({ "name": report::name(&gpu.name), "memory_bytes": gpu.memory_total }));
    let volumes = sample.disks.iter().map(|disk| {
        json!({
            "mount": report::name(&disk.id),
            "total_bytes": disk.total,
            "available_bytes": disk.available,
            "used_percent": report::number(disk.used_percent()),
        })
    });
    let usable = Some(sample.memory.total).filter(|bytes| *bytes > 0);
    report::now(json!({
        "os": info.os,
        "architecture": info.architecture,
        "processors": processors,
        "motherboards": boards,
        "memory": {
            "installed_bytes": installed_bytes,
            "installed_gib": report::gibibytes(installed_bytes),
            "usable_bytes": usable,
            "usable_gib": report::gibibytes(usable),
            "slots": hardware.memory_slots,
            "modules": modules,
        },
        "gpus": gpus.collect::<Vec<_>>(),
        "drives": drives,
        "volumes": volumes.collect::<Vec<_>>(),
        "network_adapters": adapters,
    }))
}

/// One part of the answer as text: a title, a short summary, and lines with a name each.
#[derive(Debug, PartialEq)]
pub struct Section {
    pub title: &'static str,
    pub summary: String,
    pub lines: Vec<(String, String)>,
}

/// Only what is known, so nothing here says that something is missing but a whole section.
pub fn sections(answer: &Value) -> Vec<Section> {
    let text = |value: &Value| value.as_str().map(str::to_owned);
    let bytes = |value: &Value| value.as_u64().map(|bytes| format::bytes(Some(bytes)));
    let some = |value: &Value, unit: &str| value.as_u64().map(|count| format!("{count}{unit}"));
    let either = |value: &Value, yes: &str, no: &str| {
        let known = value.as_bool();
        known.map(|known| if known { yes } else { no }.to_owned())
    };
    let section = |title, list: &Value, line: &dyn Fn(&Value) -> (String, Parts)| {
        let Some(list) = list.as_array() else {
            let summary = tr("not available on this system").to_owned();
            return Section {
                title,
                summary,
                lines: Vec::new(),
            };
        };
        let lines = list.iter().map(|one| {
            let (name, parts) = line(one);
            (
                name,
                parts.into_iter().flatten().collect::<Vec<_>>().join(", "),
            )
        });
        let lines: Vec<(String, String)> = lines.collect();
        let summary = match &lines[..] {
            [] => tr("none found").to_owned(),
            [(name, _)] => name.clone(),
            [(first, _), rest @ ..] if rest.iter().all(|(name, _)| name == first) => {
                format!("{} × {first}", lines.len())
            }
            [(first, _), ..] => tf!("{first} and {count} more", first, count = lines.len() - 1),
        };
        Section {
            title,
            summary,
            lines,
        }
    };
    let known = |name: Option<String>| name.unwrap_or_else(|| tr("Unknown").into());
    let memory = &answer["memory"];
    let mut modules = section(tr("Memory"), &memory["modules"], &|module| {
        let name = text(&module["part_number"]).or_else(|| text(&module["maker"]));
        let speed = some(&module["configured_mhz"], " MHz");
        let slot = text(&module["slot"]).map(|slot| tf!("in {slot}", slot));
        (
            known(name),
            vec![bytes(&module["bytes"]), text(&module["type"]), speed, slot],
        )
    });
    let slots = memory["slots"].as_u64().map(|slots| {
        tf!(
            ", {count} of {slots} slots used",
            count = modules.lines.len(),
            slots
        )
    });
    let usable = format::bytes(memory["usable_bytes"].as_u64());
    modules.summary = tf!(
        "{usable} usable{slots}",
        usable,
        slots = slots.unwrap_or_default()
    );
    vec![
        section(tr("Processor"), &answer["processors"], &|one| {
            let l2 = bytes(&one["l2_bytes"]).map(|size| format!("{size} L2"));
            let l3 = bytes(&one["l3_bytes"]).map(|size| format!("{size} L3"));
            let socket = text(&one["socket"]).map(|socket| tf!("socket {socket}", socket));
            let parts = vec![
                some(&one["cores"], tr(" cores")),
                some(&one["logical_processors"], tr(" logical processors")),
                some(&one["rated_mhz"], tr(" MHz rated")),
                l2,
                l3,
                socket,
            ];
            (known(text(&one["name"])), parts)
        }),
        section(tr("Motherboard"), &answer["motherboards"], &|board| {
            let version = text(&board["version"]).map(|version| tf!("version {version}", version));
            (
                known(text(&board["model"])),
                vec![text(&board["maker"]), version],
            )
        }),
        modules,
        section(tr("Graphics"), &answer["gpus"], &|gpu| {
            let memory = bytes(&gpu["memory_bytes"]).map(|size| tf!("{size} dedicated", size));
            (known(text(&gpu["name"])), vec![memory])
        }),
        section(tr("Drives"), &answer["drives"], &|drive| {
            let volumes = drive["volumes"].as_array().into_iter().flatten();
            let volumes: Vec<&str> = volumes.filter_map(Value::as_str).collect();
            let parts = vec![
                bytes(&drive["bytes"]),
                text(&drive["type"]),
                text(&drive["bus"]),
                text(&drive["health"]).map(|health| tr(&health).into()),
                (!volumes.is_empty()).then(|| volumes.join(" ")),
            ];
            (known(text(&drive["model"])), parts)
        }),
        section(tr("Volumes"), &answer["volumes"], &|volume| {
            let total = bytes(&volume["total_bytes"]);
            let free = bytes(&volume["available_bytes"]).map(|size| tf!("{size} free", size));
            (known(text(&volume["mount"])), vec![total, free])
        }),
        section(
            tr("Network adapters"),
            &answer["network_adapters"],
            &|adapter| {
                let speed = &adapter["link_bits_per_second"];
                let parts = vec![
                    either(&adapter["connected"], tr("connected"), tr("not connected")),
                    speed.as_u64().map(|speed| format::link_speed(Some(speed))),
                    adapter["virtual"]
                        .as_bool()
                        .filter(|made| *made)
                        .map(|_| tr("virtual").into()),
                ];
                (known(text(&adapter["name"])), parts)
            },
        ),
    ]
}

type Parts = Vec<Option<String>>;

/// Everything as plain text, for the clipboard and the terminal.
pub fn as_text(sections: &[Section]) -> String {
    let mut text = String::new();
    for section in sections {
        text += &format!("{}: {}\n", section.title, section.summary);
        for (name, line) in &section.lines {
            text += &format!("  {name}");
            if !line.is_empty() {
                text += &format!(": {line}");
            }
            text.push('\n');
        }
    }
    // Names come from firmware, and control characters in them could change a terminal.
    text.retain(|c| c == '\n' || !c.is_control());
    text
}

#[cfg(test)]
mod tests {
    use resourcemon_core::{Drive, MemoryModule, MemorySample};

    use super::*;

    #[test]
    fn says_what_is_missing_and_what_is_there() {
        let module = MemoryModule {
            part: Some("ABC".into()),
            bytes: Some(1 << 34),
            kind: Some("DDR5"),
            ..Default::default()
        };
        let hardware = Hardware {
            modules: Some(vec![module.clone(), module]),
            memory_slots: Some(4),
            drives: Some(vec![Drive::default()]),
            ..Default::default()
        };
        let sample = SystemSample {
            memory: MemorySample {
                total: 31 << 30,
                ..Default::default()
            },
            ..Default::default()
        };
        let answer = answer(&hardware, &SystemInfo::default(), &sample);
        assert_eq!(answer["motherboards"], Value::Null);
        assert_eq!(answer["drives"][0]["health"], Value::Null);
        assert_eq!(answer["memory"]["installed_gib"], 32.0);
        assert_eq!(answer["memory"]["usable_gib"], 31.0);
        let sections = sections(&answer);
        let find = |title| {
            sections
                .iter()
                .find(|section| section.title == title)
                .unwrap()
        };
        assert_eq!(find("Motherboard").summary, "not available on this system");
        assert_eq!(find("Graphics").summary, "none found");
        assert_eq!(find("Memory").summary, "31.0 GiB usable, 2 of 4 slots used");
        assert_eq!(find("Memory").lines[0].1, "16.0 GiB, DDR5");
        assert!(as_text(&sections).contains("  ABC: 16.0 GiB, DDR5\n"));
    }
}
