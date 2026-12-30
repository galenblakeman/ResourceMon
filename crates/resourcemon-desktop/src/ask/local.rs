//! A small tool menu for local models and the checks that precede a read.

use resourcemon_monitor::measures::{self, MEASURES};
use serde_json::{Value, json};

use super::{
    provider::Call,
    talk::{DESKTOP_CONTEXT, INVESTIGATION_PEAK, PREVIOUS_MEASUREMENT, RECORD},
    tools::Tool,
};

const SNAPSHOT: &str = "get_system_snapshot";
const RECENT: &str = "get_performance_history";
const SUMMARY: &str = "get_resource_trend_summary";
const TRENDS: &str = "get_resource_trends";
const NETWORK: &str = "get_network_reliability";
const RECORDER: &str = "get_recorder_status";
const PROPOSE: &str = "propose_capture_rule";

const GENERAL: &[&str] = &[
    SNAPSHOT,
    "get_hardware_info",
    "list_processes",
    "get_process_details",
    "get_usage_history",
    "list_crashes",
    "diagnose_system",
    RECENT,
    SUMMARY,
    TRENDS,
    "get_history_sample",
    "compare_recent_performance",
    "get_port_owner",
    "get_network_connections",
    "list_services",
    "get_startup_apps",
    "list_incident_bundles",
    "read_incident_bundle",
    DESKTOP_CONTEXT,
    INVESTIGATION_PEAK,
    PREVIOUS_MEASUREMENT,
    RECORD,
    PROPOSE,
];

pub(super) struct Menu {
    names: Vec<&'static str>,
    seconds: Option<u32>,
}

impl Menu {
    pub(super) fn new(question: &str) -> Self {
        let question = question.to_ascii_lowercase();
        let q = question.trim().trim_end_matches(['?', '.', '!']);
        let has = |words: &[&str]| words.iter().any(|word| q.contains(word));
        let seconds = relative_seconds(q);
        let mut names = Vec::new();
        if has(&[
            "stand for",
            "what is the difference between",
            "what's the difference between",
            "in general",
            "what does the term",
        ]) && !has(&[
            " my ",
            " this computer",
            " right now",
            " currently",
            " on my ",
        ]) {
            return Self {
                names,
                seconds: None,
            };
        }

        let historical = seconds.is_some()
            || has(&[
                "yesterday",
                " today",
                "this week",
                " days ago",
                " hours ago",
                "historical",
                "past ",
                " last hour",
                " last day",
                "that spike",
                "that peak",
                "at that time",
                " over the ",
            ]);
        let recorder = has(&[
            "recorded data",
            "background recorder",
            "been collecting history",
            "history being kept",
            "how far back",
        ]) || (has(&["exact", "sample"])
            && has(&[" days ago", " weeks ago", " months ago"]));
        let network_probes = has(&[
            "packet loss",
            "pings",
            "ping ",
            "jitter",
            "latency probe",
            "connection been stable",
            "rubber-band",
            "call kept cutting",
            "network reliability",
        ]);
        let system_events = has(&[
            "event log",
            "system log",
            "windows update",
            "restart on its own",
            "shut down unexpectedly",
            "computer crash",
            "display driver reset",
            "service stopped unexpectedly",
            "low virtual memory",
            "firmware been limiting",
        ]);
        let app_crashes = has(&[
            "crash",
            "quit on me",
            "falling over",
            "failing",
            "hang",
            "module is at fault",
        ]);
        let diagnosis = has(&[
            "slow",
            "stutter",
            "crawled",
            "froze",
            "what stands out",
            "rubber-band",
            "cutting out",
        ]);
        let history_metrics = has(&[
            "cpu",
            "processor",
            "gpu",
            "graphics card",
            "memory",
            "ram",
            "disk",
            "drive",
            "download",
            "upload",
            "temperature",
            "paging",
            "commit limit",
            "chart",
        ]);
        let app_usage = has(&[
            "processor time",
            "cpu time",
            "gpu time",
            "bandwidth",
            "megabytes",
            "cpu busy this week",
            "most over the last",
            "what did i use",
            "which program got the most",
        ]);
        let process = has(&[
            "process",
            "running",
            "threads",
            "handle count",
            "app ",
            ".exe",
            "signed",
            "publisher",
            "ports",
            "rendering",
            "by itself",
            "eating all",
            "biggest users",
        ]);
        let ports = has(&["port ", " ports", "tcp connections", "listening on"]);
        let signature = has(&[
            "signed",
            "publisher",
            "published",
            "trust the",
            "digital signature",
        ]);
        let services = has(&["service", "spooler"]);
        let sampling = has(&[
            "watch the system",
            "collect live",
            "keep an eye",
            "take fresh measurements",
            "observe process",
            "watch it for",
            "measure for",
        ]);
        let capture = has(&[
            "capture rule",
            "automatic capture",
            "captures i've",
            "capture by itself",
        ]);
        let hardware = has(&[
            "motherboard",
            "list the drives fitted",
            "built around",
            "installed",
            "hardware",
            "free space",
        ]);
        let desktop = has(&[
            "currently selected",
            "selected process",
            "in processes",
            "this app's pid",
            "winmon's pid",
        ]);
        let saved_peak = has(&[
            "that peak",
            "that spike",
            "exact timestamp",
            "that historical sample",
            "same sample",
        ]);
        let previous = has(&[
            "previous measurement",
            "what changed",
            "compare the last",
            "previous five",
        ]);
        let snapshot = has(&[
            "whole machine",
            "overall numbers",
            "refresh the",
            "current",
            "right now",
            "commit limit",
            "processor is in use",
            "short on memory",
            "system-wide",
            "shared gpu memory",
            "dedicated video memory",
            "at 100%",
            "fans are loud",
            "health",
            "free space",
            "do i have room",
        ]);

        if recorder {
            names.push(RECORDER);
        }
        if history_metrics && historical && !app_usage && !recorder && !saved_peak {
            if seconds.is_some_and(|s| s <= 900) {
                names.push(RECENT);
            } else {
                names.push(SUMMARY);
                if has(&[
                    "chart",
                    "plot",
                    "over time",
                    "come first",
                    "when was",
                    "at what point",
                ]) {
                    names.push(TRENDS);
                }
            }
        }
        if diagnosis {
            names.push("diagnose_system");
        }
        if network_probes {
            names.push(NETWORK);
        }
        if system_events {
            names.push("get_system_events");
        }
        if app_crashes {
            names.push("list_crashes");
        }
        if app_usage {
            names.push("get_usage_history");
            if !historical {
                names.push("get_usage");
            }
        }
        if process
            || sampling
            || app_usage
            || has(&["saturating", "uploading", "which app", "who used"])
        {
            names.extend(["list_processes", "get_process_details"]);
        }
        if ports {
            let specific_port = q.split_whitespace().any(|word| word.parse::<u16>().is_ok());
            names.push(if specific_port {
                "get_port_owner"
            } else {
                "get_network_connections"
            });
        }
        if signature {
            names.push("get_process_signature");
        }
        if services {
            names.push("list_services");
        }
        if sampling {
            names.push("sample_performance");
        }
        if capture {
            names.push("get_capture_rules");
        }
        if has(&["when does", "how far back", "how much history is retained"]) && capture {
            names.push(RECORDER);
        }
        if has(&[
            "start on login",
            "start-up",
            "startup",
            "sign-in",
            "signs in",
            "set to launch",
            "log in",
        ]) {
            names.push("get_startup_apps");
        }
        if hardware {
            names.push("get_hardware_info");
        }
        if desktop {
            names.push(DESKTOP_CONTEXT);
        }
        if saved_peak {
            names.extend([INVESTIGATION_PEAK, "get_history_sample"]);
        }
        if previous {
            names.extend([PREVIOUS_MEASUREMENT, "compare_recent_performance"]);
        }
        if snapshot && (!historical || system_events || saved_peak) {
            names.push(SNAPSHOT);
        }
        if has(&[
            "record an incident",
            "save an incident",
            "record a capture",
            "start a capture",
        ]) {
            names.push(RECORD);
        }
        if has(&[
            "draft a rule",
            "set a capture rule",
            "add a capture rule",
            "create a rule",
        ]) {
            names.push(PROPOSE);
        }
        if names.is_empty() {
            names.extend(GENERAL);
        }
        Self { names, seconds }
    }

    pub(super) fn tools(&self, all: Vec<Tool>) -> Vec<Tool> {
        all.into_iter().filter(|tool| self.names.contains(&tool.name.as_str())).map(|mut tool| {
            match tool.name.as_str() {
                SUMMARY | TRENDS | NETWORK => {
                    if let Some(fields) = tool.schema["properties"].as_object_mut() {
                        fields.remove("hours");
                    }
                    tool.description.push_str(" Use minutes for the lookback: 60 minutes is one hour.");
                }
                RECENT => tool.description.push_str(" Uses seconds, up to 900. For longer requests use the minute trend tools."),
                _ => {}
            }
            if let Some(fields) = tool.schema["properties"].as_object_mut() {
                let hint = "Use an exact metric key: cpu_percent, cpu_temperature_celsius, memory_used_percent, memory_committed_percent, memory_paging_reads_per_second, gpu_percent, gpu_temperature_celsius, gpu_hot_percent, cpu_limited_percent, disk_active_percent, disk_temperature_celsius, disk_read_bytes_per_second, disk_write_bytes_per_second, secondary_disk_active_percent, secondary_disk_temperature_celsius, secondary_disk_read_bytes_per_second, secondary_disk_response_milliseconds, network_receive_bytes_per_second or network_send_bytes_per_second.";
                for key in ["metric", "metrics"] {
                    if let Some(field) = fields.get_mut(key) {
                        // Capture-rule metrics have their own names and units.
                        if tool.name != PROPOSE {
                            field["description"] = json!(hint);
                        }
                    }
                }
            }
            tool
        }).collect()
    }
}

fn relative_seconds(question: &str) -> Option<u32> {
    let tail = ["last ", "past "]
        .into_iter()
        .filter_map(|word| question.split_once(word))
        .collect::<Vec<_>>();
    let [(_, tail)] = tail.as_slice() else {
        return None;
    };
    if tail.contains("last ") || tail.contains("past ") || tail.contains("previous ") {
        return None;
    }
    super::direct::duration(tail)
}

/// Only the offered tool can execute. A failed check is sent back as a tool error, so the
/// model can repair its call without reading anything.
pub(super) fn validate(
    call: &mut Call,
    offered: &[Tool],
    menu: Option<&Menu>,
) -> Result<(), String> {
    let tool = offered
        .iter()
        .find(|tool| tool.name == call.name)
        .ok_or_else(|| "That tool is not available for this question.".to_owned())?;
    let args = call
        .arguments
        .as_mut()
        .and_then(Value::as_object_mut)
        .ok_or_else(|| "The arguments are not a JSON object.".to_owned())?;
    if let Some(menu) = menu {
        normalize(&call.name, args, menu.seconds)?;
    }
    let properties = &tool.schema["properties"];
    for (name, value) in args {
        let schema = &properties[name];
        if schema.is_null() && tool.schema["additionalProperties"] == false {
            return Err(format!("Unknown argument {name}."));
        }
        if !valid_type(value, schema) {
            return Err(format!("Wrong type for {name}."));
        }
        if let Some(choices) = schema["enum"].as_array()
            && !choices.contains(value)
        {
            return Err(format!("Invalid choice for {name}."));
        }
    }
    for required in tool.schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if call
            .arguments
            .as_ref()
            .is_none_or(|args| args[required].is_null())
        {
            return Err(format!("Missing {required}."));
        }
    }
    Ok(())
}

fn valid_type(value: &Value, schema: &Value) -> bool {
    if let Some(types) = schema["anyOf"].as_array() {
        return types.iter().any(|schema| valid_type(value, schema));
    }
    if let Some(types) = schema["type"].as_array() {
        return types
            .iter()
            .filter_map(Value::as_str)
            .any(|kind| is_type(value, kind));
    }
    schema["type"]
        .as_str()
        .is_none_or(|kind| is_type(value, kind))
}

fn is_type(value: &Value, kind: &str) -> bool {
    match kind {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "number" => value.is_number(),
        "integer" => value.is_i64() || value.is_u64(),
        "boolean" => value.is_boolean(),
        "string" => value.is_string(),
        "null" => value.is_null(),
        _ => true,
    }
}

fn normalize(
    name: &str,
    args: &mut serde_json::Map<String, Value>,
    seconds: Option<u32>,
) -> Result<(), String> {
    if matches!(name, SUMMARY | TRENDS | NETWORK) {
        let hours = args.remove("hours").filter(|v| !v.is_null());
        if let Some(hours) = hours {
            if args.get("minutes").is_some_and(|value| !value.is_null()) {
                return Err("Use minutes or hours, not both.".into());
            }
            let minutes = hours
                .as_u64()
                .and_then(|h| h.checked_mul(60))
                .ok_or("hours must be a whole number.")?;
            args.insert("minutes".into(), json!(minutes));
        }
        let expected = seconds.filter(|s| *s % 60 == 0).map(|s| s / 60);
        window(args, "minutes", expected, 10_080)?;
    }
    if name == RECENT {
        if seconds.is_some_and(|s| s > 900) {
            return Err("Recent history covers at most 900 seconds. Use a minute trend reading for this range.".into());
        }
        window(args, "seconds", seconds, 900)?;
    }
    if name == "compare_recent_performance" {
        window(args, "seconds", None, 450)?;
    }
    if name == "sample_performance" {
        window(args, "duration_seconds", None, 60)?;
        window(args, "interval_seconds", None, 10)?;
    }
    if name == "get_port_owner" {
        window(args, "port", None, 65_535)?;
    }
    if name != PROPOSE {
        if let Some(metric) = args.get_mut("metric").filter(|v| !v.is_null()) {
            metric_key(metric)?;
        }
        if let Some(metrics) = args.get_mut("metrics").and_then(Value::as_array_mut) {
            if metrics.is_empty() || metrics.len() > MEASURES.len() {
                return Err(
                    "Request at least one metric and no more than the available metrics.".into(),
                );
            }
            for metric in metrics {
                metric_key(metric)?;
            }
        }
    }
    for key in ["end_utc", "start_utc", "before_utc", "at_utc"] {
        if let Some(value) = args.get(key).filter(|v| !v.is_null())
            && value
                .as_str()
                .is_none_or(|text| resourcemon_monitor::format::from_utc(text).is_err())
        {
            return Err(format!("{key} needs a timestamp with an offset."));
        }
    }
    Ok(())
}

fn window(
    args: &mut serde_json::Map<String, Value>,
    name: &str,
    expected: Option<u32>,
    max: u64,
) -> Result<(), String> {
    if let Some(value) = args.get(name).filter(|v| !v.is_null()) {
        let value = value
            .as_u64()
            .filter(|n| (1..=max).contains(n))
            .ok_or_else(|| format!("{name} must be a whole number from 1 to {max}."))?;
        if let Some(expected) = expected
            && value != u64::from(expected)
        {
            return Err(format!(
                "The question requests {name}={expected}. Use that exact range."
            ));
        }
    } else if let Some(expected) = expected {
        args.insert(name.into(), json!(expected));
    }
    Ok(())
}

fn metric_key(value: &mut Value) -> Result<(), String> {
    let raw = value.as_str().ok_or("The metric must be a name.")?;
    let name = raw.trim().to_ascii_lowercase();
    let alias = match name.as_str() {
        "cpu-temperature" | "cpu_temperature" => "cpu_temperature_celsius",
        "gpu-temperature" | "gpu_temperature" => "gpu_temperature_celsius",
        "disk-read" | "disk_read" => "disk_read_bytes_per_second",
        "disk-write" | "disk_write" => "disk_write_bytes_per_second",
        "network-in" | "network-received" | "network_receive" => "network_receive_bytes_per_second",
        "network-out" | "network-sent" | "network_send" => "network_send_bytes_per_second",
        _ => &name,
    };
    let index = measures::find(alias)?;
    *value = json!(MEASURES[index].0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(name: &str) -> Tool {
        Tool {
            name: name.into(),
            description: String::new(),
            schema: json!({
                "additionalProperties": false,
                "properties": {
                    "minutes": { "type": ["integer", "null"] },
                    "metric": { "type": "string" },
                },
            }),
        }
    }

    #[test]
    fn a_long_trend_gets_the_matching_tools_and_requires_the_exact_window() {
        let menu = Menu::new("How hot did the GPU get in the last 45 minutes?");
        let offered = menu.tools(vec![tool(SUMMARY), tool("list_services"), tool(RECENT)]);
        assert_eq!(
            offered
                .iter()
                .map(|tool| tool.name.as_str())
                .collect::<Vec<_>>(),
            [SUMMARY]
        );
        let mut call = Call {
            id: String::new(),
            name: SUMMARY.into(),
            arguments: Some(json!({ "metric": "gpu-temperature" })),
        };
        validate(&mut call, &offered, Some(&menu)).unwrap();
        assert_eq!(
            call.arguments,
            Some(json!({ "metric": "gpu_temperature_celsius", "minutes": 45 }))
        );
        call.arguments = Some(json!({ "metric": "gpu", "hours": 45 }));
        assert!(
            validate(&mut call, &offered, Some(&menu))
                .unwrap_err()
                .contains("minutes=45")
        );
        call.name = RECENT.into();
        assert!(validate(&mut call, &offered, Some(&menu)).is_err());
    }

    #[test]
    fn listed_trend_summary_accepts_the_exact_minute_window() {
        use super::super::tools::{Tools, tests::busy};

        let menu = Menu::new("How hot did the GPU get in the last 45 minutes?");
        let tools = Tools::start(busy, None, Vec::new(), false).unwrap();
        let offered = menu.tools(tools.list);
        let mut call = Call {
            id: String::new(),
            name: SUMMARY.into(),
            arguments: Some(json!({ "metrics": ["gpu-temperature"] })),
        };
        validate(&mut call, &offered, Some(&menu)).unwrap();
        assert_eq!(
            call.arguments,
            Some(json!({ "metrics": ["gpu_temperature_celsius"], "minutes": 45 }))
        );
    }
}
