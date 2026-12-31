//! The tools as local models get them, and the checks that precede a read.

use resourcemon_monitor::measures::{self, MEASURES};
use serde_json::{Value, json};

use super::{provider::Call, tools::Tool};

const RECENT: &str = "get_performance_history";
const SUMMARY: &str = "get_resource_trend_summary";
const TRENDS: &str = "get_resource_trends";
const NETWORK: &str = "get_network_reliability";
const USAGE: &str = "get_usage_history";
const PROPOSE: &str = "propose_capture_rule";

/// Left out for local models: they can answer the same with another tool, or are rarely asked for this.
const LEFT_OUT: [&str; 4] = [
    "compare_around_moment",
    "compare_incident_bundles",
    "get_detailed_history",
    "get_usage",
];
/// Arguments that a short answer does not need.
const ADVANCED: [&str; 6] = [
    "offset",
    "start_token",
    "before_utc",
    "include_workers",
    "include_windows_tasks",
    "hours",
];
const METRICS: &str = "cpu_percent, cpu_temperature_celsius, cpu_limited_percent, memory_used_percent, \
    memory_committed_percent, memory_paging_reads_per_second, gpu_percent, gpu_temperature_celsius, gpu_hot_percent, \
    disk_active_percent, disk_read_bytes_per_second, disk_write_bytes_per_second, disk_response_milliseconds, \
    disk_temperature_celsius, secondary_disk_active_percent and so on for the second disk, network_receive_bytes_per_second \
    and network_send_bytes_per_second. For a named drive ask for the disk_ and the \
    secondary_disk_ metric, and use the one whose peak_device is that drive";

/// What a question says about the time that it is about. Every question gets the same tools, whatever its words and
/// language: a list of words once hid the right tool from every fourth question. It also stays in the model's cache.
pub(super) struct Local {
    seconds: Option<u32>,
}

impl Local {
    pub(super) fn new(question: &str) -> Self {
        Self {
            seconds: relative_seconds(&question.to_ascii_lowercase()),
        }
    }
}

/// The tools for local models, in fewer words.
pub(super) fn slim(mut tools: Vec<Tool>) -> Vec<Tool> {
    tools.retain(|tool| !LEFT_OUT.contains(&tool.name.as_str()));
    for tool in &mut tools {
        shorten(&mut tool.schema);
        let Some(fields) = tool.schema["properties"].as_object_mut() else {
            continue;
        };
        // Only this one reads whole hours. The others take minutes too.
        fields.retain(|name, _| {
            !ADVANCED.contains(&name.as_str()) || (name == "hours" && tool.name == USAGE)
        });
        // Capture rules have their own names.
        if tool.name == SUMMARY {
            fields["metrics"]["description"] = json!(METRICS);
        } else if tool.name != PROPOSE
            && let Some(metric) = fields.get_mut("metric")
        {
            metric["description"] = json!(format!("As in {SUMMARY}"));
        }
    }
    tools
}

/// Takes out what only a program needs to know.
fn shorten(schema: &mut Value) {
    match schema {
        Value::Object(fields) => {
            fields.retain(|name, value| {
                let notes = [
                    "$schema",
                    "additionalProperties",
                    "format",
                    "minimum",
                    "title",
                ];
                let is_note = notes.contains(&name.as_str());
                !is_note || value.is_object()
            });
            let kinds = fields.get("type").and_then(Value::as_array);
            let kind = kinds.and_then(|kinds| kinds.iter().find(|kind| *kind != "null"));
            if let Some(kind) = kind.cloned() {
                fields.insert("type".into(), kind);
            }
            fields.values_mut().for_each(shorten);
        }
        Value::Array(list) => list.iter_mut().for_each(shorten),
        _ => {}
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
    if ["last ", "past ", "previous ", "before"]
        .iter()
        .any(|word| tail.contains(word))
    {
        return None;
    }
    let tail = tail.split([',', '?', '.', ';']).next()?;
    super::direct::duration(tail)
}

/// Only the offered tool can execute. A failed check is sent back as a tool error, so the
/// model can repair its call without reading anything.
pub(super) fn validate(
    call: &mut Call,
    offered: &[Tool],
    local: Option<&Local>,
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
    if let Some(local) = local {
        normalize(&call.name, args, local.seconds)?;
    }
    let properties = &tool.schema["properties"];
    for (name, value) in args {
        let schema = &properties[name];
        if schema.is_null() && (local.is_some() || tool.schema["additionalProperties"] == false) {
            return Err(format!("Unknown argument {name}."));
        }
        let is_left_out = value.is_null() && !is_required(tool, name);
        if !is_left_out && !valid_type(value, schema) {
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

fn is_required(tool: &Tool, name: &str) -> bool {
    let required = tool.schema["required"].as_array();
    required.is_some_and(|required| required.iter().any(|one| one == name))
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
        minutes(name, args, seconds)?;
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
        metric_keys(args)?;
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

/// Turns hours into minutes, and refuses a range that the question does not ask for or that averages cannot answer.
fn minutes(
    name: &str,
    args: &mut serde_json::Map<String, Value>,
    seconds: Option<u32>,
) -> Result<(), String> {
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
    let minutes = args.get("minutes").and_then(Value::as_u64);
    let until_now = args.get("end_utc").is_none_or(Value::is_null);
    // TRENDS stays open, for a time that has only averages.
    if name == SUMMARY
        && until_now
        && let Some(minutes @ 1..=15) = minutes
    {
        return Err(format!(
            "Averages of minutes are too coarse for this. Call {RECENT} with seconds={} and overview=true.",
            minutes * 60
        ));
    }
    Ok(())
}

fn metric_keys(args: &mut serde_json::Map<String, Value>) -> Result<(), String> {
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
                    "metrics": { "type": "array" },
                    "minutes": { "type": ["integer", "null"] },
                    "metric": { "type": "string" },
                },
            }),
        }
    }

    #[test]
    fn a_trend_requires_the_exact_window() {
        let local = Local::new("How hot did the GPU get in the last 45 minutes?");
        let offered = slim(vec![tool(SUMMARY), tool(RECENT)]);
        let mut call = Call {
            id: String::new(),
            name: SUMMARY.into(),
            arguments: Some(json!({ "metric": "gpu-temperature" })),
        };
        validate(&mut call, &offered, Some(&local)).unwrap();
        assert_eq!(
            call.arguments,
            Some(json!({ "metric": "gpu_temperature_celsius", "minutes": 45 }))
        );
        call.arguments = Some(json!({ "metric": "gpu", "hours": 45 }));
        assert!(
            validate(&mut call, &offered, Some(&local))
                .unwrap_err()
                .contains("minutes=45")
        );
        call.name = RECENT.into();
        assert!(validate(&mut call, &offered, Some(&local)).is_err());
    }

    #[test]
    fn the_last_minutes_are_read_by_the_second() {
        let offered = slim(vec![tool(SUMMARY), tool(TRENDS)]);
        let mut call = Call {
            id: String::new(),
            name: SUMMARY.into(),
            arguments: Some(json!({ "metric": "cpu", "minutes": 8 })),
        };
        let local = Local::new("");
        let problem = validate(&mut call, &offered, Some(&local)).unwrap_err();
        assert!(problem.contains("seconds=480"), "{problem}");
        call.name = TRENDS.into();
        validate(&mut call, &offered, Some(&local)).unwrap();
    }

    #[test]
    fn arguments_that_no_reading_has_are_explained() {
        let compare = "compare_recent_performance";
        for (name, seconds, args, problem) in [
            (
                TRENDS,
                None,
                json!({ "hours": 1, "minutes": 5 }),
                "not both",
            ),
            (TRENDS, None, json!({ "hours": 1.5 }), "whole number"),
            (TRENDS, None, json!({ "hours": 169 }), "from 1 to 10080"),
            (RECENT, Some(901), json!({}), "at most 900 seconds"),
            (compare, None, json!({ "seconds": 451 }), "from 1 to 450"),
            (
                "sample_performance",
                None,
                json!({ "duration_seconds": 61 }),
                "duration_seconds must be a whole number from 1 to 60",
            ),
            (
                "sample_performance",
                None,
                json!({ "interval_seconds": 0 }),
                "from 1 to 10",
            ),
            ("get_port_owner", None, json!({ "port": 65_536 }), "65535"),
            (TRENDS, None, json!({ "metrics": [] }), "at least one"),
            (TRENDS, None, json!({ "metrics": [7] }), "must be a name"),
            (
                TRENDS,
                None,
                json!({ "end_utc": "yesterday" }),
                "end_utc needs a timestamp",
            ),
            (TRENDS, None, json!({ "at_utc": 7 }), "at_utc needs"),
        ] {
            let mut given = args.as_object().unwrap().clone();
            let refused = normalize(name, &mut given, seconds).unwrap_err();
            assert!(refused.contains(problem), "{name} {args}: {refused}");
        }
        for (name, args, meant) in [
            (TRENDS, json!({ "hours": 2 }), json!({ "minutes": 120 })),
            (
                compare,
                json!({ "seconds": 450, "metrics": ["disk-read", "GPU"] }),
                json!({ "seconds": 450, "metrics": ["disk_read_bytes_per_second", "gpu_percent"] }),
            ),
            (
                RECENT,
                json!({ "end_utc": "2026-12-30T20:32:00Z" }),
                json!({ "end_utc": "2026-12-30T20:32:00Z" }),
            ),
            // The user sees the rule, so what it watches is checked there.
            (PROPOSE, json!({ "metric": "x" }), json!({ "metric": "x" })),
        ] {
            let mut given = args.as_object().unwrap().clone();
            normalize(name, &mut given, None).unwrap();
            assert_eq!(Value::Object(given), meant, "{name}");
        }
    }

    #[test]
    fn listed_trend_summary_accepts_the_exact_minute_window() {
        use super::super::tools::{Tools, tests::busy};

        let local = Local::new("How hot did the GPU get in the last 45 minutes?");
        let tools = Tools::start(busy, None, Vec::new()).unwrap();
        let offered = slim(tools.list);
        let mut call = Call {
            id: String::new(),
            name: SUMMARY.into(),
            arguments: Some(json!({ "metrics": ["gpu-temperature"] })),
        };
        validate(&mut call, &offered, Some(&local)).unwrap();
        assert_eq!(
            call.arguments,
            Some(json!({ "metrics": ["gpu_temperature_celsius"], "minutes": 45 }))
        );
    }
    #[test]
    fn every_question_gets_the_same_tools_in_fewer_words() {
        use super::super::{
            talk::offered,
            tools::{Tools, tests::busy},
        };

        let tools = Tools::start(busy, None, Vec::new()).unwrap().list;
        let size = |tools: &[Tool]| -> usize {
            let sizes = tools.iter().map(|tool| {
                tool.name.len() + tool.description.len() + tool.schema.to_string().len()
            });
            sizes.sum()
        };
        let local = offered(tools.clone(), true);
        // Ollama and LM Studio read 16,384 tokens, with the instructions, the readings and the answer.
        assert!(size(&local) < 15_500, "{}", size(&local));
        assert!(size(&local) < size(&offered(tools, false)));
        let text = json!(local.iter().map(|tool| &tool.schema).collect::<Vec<_>>()).to_string();
        assert!(
            !text.contains("null") && !text.contains("$schema"),
            "{text}"
        );
        for name in LEFT_OUT {
            assert!(local.iter().all(|tool| tool.name != name));
        }
        assert_eq!(
            relative_seconds("the highest of the past 8 minutes, and when"),
            Some(480)
        );
        assert_eq!(
            relative_seconds("the last two minutes with the two before"),
            None
        );
    }

    #[test]
    fn an_argument_that_is_left_out_can_be_null() {
        let offered = slim(vec![tool(RECENT)]);
        let mut call = Call {
            id: String::new(),
            name: RECENT.into(),
            arguments: Some(json!({ "metric": "cpu", "minutes": null })),
        };
        validate(&mut call, &offered, Some(&Local::new(""))).unwrap();
        call.arguments = Some(json!({ "minutes": "8" }));
        assert!(validate(&mut call, &offered, Some(&Local::new(""))).is_err());
    }
}
