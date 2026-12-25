//! What the model can read: the tools of the MCP server, which runs inside the app while a question is answered.

use crate::lang::{self, tr};
use std::{path::PathBuf, time::Duration};

use resourcemon_core::{Collector, SystemSample};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream},
    runtime::{Builder, Runtime},
};

/// Longer than the longest reading takes.
const PATIENCE: Duration = Duration::from_secs(90);
/// More is slow to send, costly, and too much for many models.
const MAX_RESULT: usize = 48 << 10;
/// Small models get lost among all of them, and their context is short.
const FEW: [&str; 10] = [
    "get_system_snapshot",
    "list_processes",
    "get_process_details",
    "get_port_owner",
    "get_usage_history",
    "get_hardware_info",
    "list_crashes",
    "get_startup_apps",
    "get_resource_trend_summary",
    "diagnose_system",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    pub name: String,
    pub description: String,
    pub schema: Value,
}

pub struct Tools {
    runtime: Runtime,
    stream: BufReader<DuplexStream>,
    next: u64,
    pub list: Vec<Tool>,
}

impl Tools {
    /// `earlier` are the readings of the last minutes. `few` is for local models.
    pub fn start<C: Collector + 'static>(
        create: impl Fn() -> C + Clone + Send + Sync + 'static,
        settings: Option<PathBuf>,
        earlier: Vec<SystemSample>,
        few: bool,
    ) -> Result<Self, String> {
        let runtime = Builder::new_current_thread().enable_time().build();
        let runtime = runtime.map_err(|error| error.to_string())?;
        let (near, far) = tokio::io::duplex(64 << 10);
        let (input, output) = tokio::io::split(far);
        runtime.spawn(async move {
            let served = resourcemon_mcp::serve(input, output, create, settings, earlier).await;
            if let Err(error) = served {
                tracing::warn!("Ask AI readings ended: {error}");
            }
        });
        let mut tools = Self {
            runtime,
            stream: BufReader::new(near),
            next: 0,
            list: Vec::new(),
        };
        let hello = json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "ResourceMon", "version": env!("CARGO_PKG_VERSION") },
        });
        tools.request("initialize", hello)?;
        tools.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))?;
        let listed = tools.request("tools/list", json!({}))?;
        let listed = listed["tools"]
            .as_array()
            .ok_or(tr("There are no readings."))?;
        // Nothing here may change anything, and there are no watches.
        let usable = listed.iter().filter(|tool| {
            let name = tool["name"].as_str().unwrap_or_default();
            tool["annotations"]["readOnlyHint"] == true
                && name != "get_incident_watch_status"
                && (!few || FEW.contains(&name))
        });
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        tools.list = usable
            .map(|tool| Tool {
                name: text(&tool["name"]),
                description: text(&tool["description"]),
                schema: tool["inputSchema"].clone(),
            })
            .collect();
        Ok(tools)
    }

    fn send(&mut self, message: &Value) -> Result<(), String> {
        let line = format!("{message}\n");
        let sent = self.stream.get_mut().write_all(line.as_bytes());
        let sent = self.runtime.block_on(sent);
        sent.map_err(|_| tr("Readings ended unexpectedly.").into())
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next += 1;
        let id = self.next;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        let stream = &mut self.stream;
        // The model reads English, and the tools answer on this thread.
        let answer = lang::in_english(|| {
            self.runtime.block_on(async {
                tokio::time::timeout(PATIENCE, async {
                    loop {
                        let mut line = String::new();
                        let read = stream.read_line(&mut line).await;
                        if read.map_err(|error| error.to_string())? == 0 {
                            return Err("Readings ended unexpectedly.".to_owned());
                        }
                        let answer: Value =
                            serde_json::from_str(&line).map_err(|error| error.to_string())?;
                        if answer["id"] == id {
                            return Ok(answer);
                        }
                    }
                })
                .await
            })
        });
        let mut answer = answer.map_err(|_| tr("The reading took too long."))??;
        match answer["error"]["message"].as_str() {
            Some(error) => Err(error.into()),
            None => Ok(answer["result"].take()),
        }
    }

    pub fn call(&mut self, name: &str, arguments: &Value) -> Result<String, String> {
        if !self.list.iter().any(|tool| tool.name == name) {
            return Err("There is no such tool.".into());
        }
        let params = json!({ "name": name, "arguments": arguments });
        let result = self.request("tools/call", params)?;
        let text = result["content"][0]["text"].as_str().unwrap_or_default();
        if result["isError"] == true {
            return Err(text.into());
        }
        if text.len() > MAX_RESULT {
            return Err(
                "That is too much for one answer. Ask for fewer with limit, filter or a shorter time."
                    .into(),
            );
        }
        Ok(text.into())
    }
}

#[cfg(test)]
pub mod tests {
    use std::{
        sync::Arc,
        time::{Duration, SystemTime},
    };

    use resourcemon_core::{ProcessKey, ProcessSample, Snapshot, SystemInfo};

    use super::*;

    /// Always as busy, with one process.
    pub struct Busy(u32);

    impl Collector for Busy {
        fn collect(&mut self) -> Snapshot {
            self.0 += 1;
            Snapshot {
                info: Arc::new(SystemInfo::default()),
                system: sample(self.0.into(), SystemTime::now(), 95.0),
                processes: Some(vec![ProcessSample {
                    key: ProcessKey { pid: 7, started: 1 },
                    name: "busy.exe".into(),
                    ..Default::default()
                }]),
            }
        }
    }

    pub fn busy() -> Busy {
        Busy(0)
    }

    fn sample(elapsed: f64, time: SystemTime, cpu: f32) -> SystemSample {
        let mut sample = SystemSample {
            elapsed,
            time: Some(time),
            ..Default::default()
        };
        sample.cpu.total = Some(cpu);
        sample
    }

    #[test]
    fn the_app_reads_through_its_own_server() {
        let folder = tempfile::tempdir().unwrap();
        let settings = Some(folder.path().join("settings.toml"));
        let now = SystemTime::now();
        let earlier = (0..60).map(|second| {
            let time = now - Duration::from_secs(60 - second);
            sample(1_000.0 + second as f64, time, 11.0)
        });
        let mut tools = Tools::start(busy, settings, earlier.collect(), false).unwrap();
        let has = |name: &str| tools.list.iter().any(|tool| tool.name == name);
        assert!(has("list_processes") && has("get_performance_history"));
        assert!(!has("record_incident") && !has("start_incident_watch"));
        assert!(
            tools
                .list
                .iter()
                .all(|tool| tool.schema["type"] == "object")
        );
        let answer = tools
            .call("list_processes", &json!({ "limit": 5 }))
            .unwrap();
        assert!(answer.contains("busy.exe"), "{answer}");
        // What the app read before the question is there too.
        let history = json!({ "metric": "cpu", "seconds": 120 });
        let history = tools.call("get_performance_history", &history).unwrap();
        let history: Value = serde_json::from_str(&history).unwrap();
        assert!(history["observations"].as_u64().unwrap() >= 60, "{history}");
        let refused = tools.call("list_processes", &json!({ "limit": 0 }));
        assert!(refused.unwrap_err().contains("limit"));
        assert!(tools.call("record_incident", &json!({})).is_err());
    }

    #[test]
    fn local_models_get_few_tools() {
        let tools = Tools::start(busy, None, Vec::new(), true).unwrap();
        assert_eq!(tools.list.len(), FEW.len());
    }
}
