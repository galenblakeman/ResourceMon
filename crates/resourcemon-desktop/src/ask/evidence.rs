//! Previously approved readings used to resolve follow-up questions in the active conversation.

use serde_json::{Value, json};

use super::talk::{DESKTOP_CONTEXT, Reading};

#[derive(Clone, Default)]
pub struct Evidence {
    peak: Option<Value>,
    previous: Option<Value>,
    desktop: Option<Value>,
}

impl Evidence {
    /// Only completed, approved readings come here. Charts and comparisons can report additional peaks
    /// without changing the target of an investigation begun with a recent peak lookup.
    pub fn observe(&mut self, readings: &[Reading]) {
        for reading in readings {
            let Ok(value) = serde_json::from_str::<Value>(&reading.result) else {
                continue;
            };
            let measurement = match reading.tool.as_str() {
                DESKTOP_CONTEXT => {
                    self.desktop = (value["selection"]["kind"] == "process").then_some(value);
                    continue;
                }
                "get_performance_history" if value["peak_sample"]["at_utc"].is_string() => {
                    self.peak = Some(value["peak_sample"].clone());
                    json!({
                        "kind": "recent_peak",
                        "metric": value["metric"],
                        "at_utc": value["peak_utc"],
                        "value": value["peak"],
                    })
                }
                "compare_recent_performance" => json!({
                    "kind": "adjacent_intervals",
                    "metric": value["metric"],
                    "earlier": value["earlier"],
                    "later": value["later"],
                    "later_minus_earlier_average": value["later_minus_earlier_average"],
                    "later_minus_earlier_peak": value["later_minus_earlier_peak"],
                }),
                "get_system_snapshot" => json!({
                    "kind": "system_snapshot",
                    "at_utc": value["timestamp_utc"],
                    "cpu_percent": value["cpu"]["percent"],
                    "memory_used_gib": value["memory"]["used_gib"],
                    "memory_used_percent": value["memory"]["used_percent"],
                }),
                "get_history_sample" if value["at_utc"].is_string() => json!({
                    "kind": "history_sample",
                    "at_utc": value["at_utc"],
                    "cpu_percent": value["cpu_percent"],
                    "memory_used_percent": value["memory_used_percent"],
                }),
                "get_resource_trends" => json!({
                    "kind": "trend_interval",
                    "metric": value["metric"],
                    "from_utc": value["from_utc"],
                    "to_utc": value["to_utc"],
                    "average": value["average"],
                    "peak": value["peak"],
                    "coverage_percent": value["coverage_percent"],
                }),
                _ => continue,
            };
            self.previous = Some(measurement);
        }
    }

    pub fn peak(&self) -> String {
        self.peak.as_ref().map_or_else(
            || json!({ "sample": null, "note": "No investigation peak was retained in this conversation." }).to_string(),
            Value::to_string,
        )
    }

    pub fn previous(&self) -> String {
        self.previous.as_ref().map_or_else(
            || json!({ "measurement": null, "note": "No usable previous measurement was retained in this conversation." }).to_string(),
            Value::to_string,
        )
    }

    pub(super) fn earlier_desktop(&self) -> Option<&Value> {
        self.desktop.as_ref()
    }

    pub(super) fn is_live_snapshot(&self) -> bool {
        self.previous
            .as_ref()
            .is_some_and(|value| value["kind"] == "system_snapshot")
    }

    /// A small reminder for local models that cannot keep all earlier tool exchanges in context.
    pub fn local_summary(&self) -> Option<String> {
        let peak = self.peak.as_ref().map(|sample| {
            json!({
                "at_utc": sample["at_utc"],
                "metric": sample["metric"],
                "cpu_percent": sample["cpu_percent"],
                "leading_cpu_process": sample["cpu_process_leaders"][0],
            })
        });
        if peak.is_none() && self.previous.is_none() {
            return None;
        }
        Some(
            json!({
                "investigation_peak": peak,
                "previous_measurement": self.previous,
            })
            .to_string(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(tool: &str, result: Value) -> Reading {
        Reading {
            tool: tool.into(),
            arguments: "{}".into(),
            result: result.to_string(),
        }
    }

    #[test]
    fn a_comparison_updates_the_previous_measurement_and_preserves_the_investigation_peak() {
        let original = "2026-12-30T15:59:11.019Z";
        let later = "2026-12-30T16:03:37.019Z";
        let peak = json!({ "at_utc": original, "metric": "cpu_percent", "cpu_percent": 59.038 });
        let mut evidence = Evidence::default();
        evidence.observe(&[
            reading("get_performance_history", json!({
                "metric": "cpu_percent", "peak_utc": original, "peak": 59.038, "peak_sample": peak,
            })),
            reading("compare_recent_performance", json!({
                "metric": "cpu_percent", "earlier": {"peak_utc": original},
                "later": {"peak_utc": later}, "later_minus_earlier_average": 28.178,
            })),
        ]);
        let previous: Value = serde_json::from_str(&evidence.previous()).unwrap();
        assert_eq!(previous["kind"], "adjacent_intervals");
        assert_eq!(previous["later"]["peak_utc"], later);
        assert_eq!(previous["later_minus_earlier_average"], 28.178);
        assert_eq!(
            serde_json::from_str::<Value>(&evidence.peak()).unwrap(),
            peak
        );
    }
}
