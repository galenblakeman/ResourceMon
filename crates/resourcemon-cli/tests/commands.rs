//! The program itself, on this machine's readings but with settings, history and incidents of its own.
//! `update` is left out, because it asks the network and can install something.

#![allow(clippy::unwrap_used)]

use std::{
    fs,
    path::Path,
    process::{Command, Output},
    time::{Duration, SystemTime},
};

use resourcemon_core::{Probes, SystemSample, Trend, milliseconds};
use resourcemon_storage::{Header, Storage};
use serde_json::Value;
use tempfile::TempDir;

fn start(folder: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_resourcemon"))
        .args(arguments)
        .env("RESOURCEMON_SETTINGS", folder.join("settings.toml"))
        // Otherwise the history of the background service would be read too. Windows starts a program with the
        // second value for both.
        .env("ProgramFiles", folder)
        .env("ProgramW6432", folder)
        .output()
        .unwrap()
}

fn text(folder: &Path, arguments: &[&str]) -> String {
    let output = start(folder, arguments);
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{arguments:?}: {error}");
    String::from_utf8(output.stdout).unwrap()
}

fn json(folder: &Path, arguments: &[&str]) -> Value {
    let text = text(folder, &[arguments, &["--json"]].concat());
    serde_json::from_str(&text).unwrap()
}

/// What a command says when it fails, which it must.
fn error(folder: &Path, arguments: &[&str]) -> String {
    let output = start(folder, arguments);
    assert!(!output.status.success(), "{arguments:?}");
    assert!(output.stdout.is_empty(), "{arguments:?}");
    String::from_utf8(output.stderr).unwrap()
}

fn sample(ago: u64, now: SystemTime, cpu: f32) -> SystemSample {
    let mut sample = SystemSample {
        elapsed: 1_000.0 - ago as f64,
        time: now.checked_sub(Duration::from_secs(ago)),
        ..Default::default()
    };
    sample.cpu.total = Some(cpu);
    sample
}

/// Two minutes of processor use at 10%, but 99% a minute ago, as history and as the incident `a.rmincident`.
fn with_history() -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("settings.toml"), "keep_history = true").unwrap();
    let now = SystemTime::now();
    let samples: Vec<SystemSample> = (0..120)
        .rev()
        .map(|ago| sample(ago, now, if ago == 60 { 99.0 } else { 10.0 }))
        .collect();
    let header = Header {
        interval_ms: 1_000,
        reason: "CPU above 90%".into(),
        resource: "cpu".into(),
        moment: Some(940.0),
        ..Default::default()
    };
    let file = folder.path().join("captures").join("a.rmincident");
    header.save(&file, &samples).unwrap();
    let minute = milliseconds(now) / 60_000;
    let storage = Storage::open(folder.path(), None, || {});
    storage.record(header, samples);
    let trend = Trend {
        minute,
        device: "".into(),
        average: 12.0,
        least: 10.0,
        most: 99.0,
        peak: 0,
        seconds: 60.0,
    };
    storage.save_trends(vec![("cpu_percent", trend)]);
    storage.save_probes(vec![Probes {
        minute,
        target: "gateway.example".into(),
        replies: 3,
        timeouts: 1,
        total: 30.0,
        slowest: Some(20.0),
        ..Default::default()
    }]);
    // Everything is written once this returns.
    drop(storage);
    folder
}

#[test]
fn each_resource_has_its_part_of_the_readings() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    std::thread::scope(|scope| {
        for (command, part) in [
            ("cpu", "cpu"),
            ("memory", "memory"),
            ("gpu", "gpus"),
            ("disk", "disks"),
            ("network", "networks"),
        ] {
            scope.spawn(move || {
                let answer = json(folder, &[command]);
                assert!(!answer[part].is_null(), "{command}: {answer}");
                let others = ["cpu", "memory", "gpus", "disks", "networks"];
                let others = others.iter().filter(|other| **other != part);
                for other in others {
                    assert!(answer[*other].is_null(), "{command} has {other} too");
                }
            });
        }
        scope.spawn(move || {
            let status = json(folder, &["status", "--top", "1"]);
            assert!(status["memory"]["total_bytes"].as_u64().unwrap() > 0);
            assert_eq!(status["processes"].as_array().unwrap().len(), 1);
            let text = text(folder, &["status", "--top", "1"]);
            assert!(text.contains("Memory") && text.contains("1 of "), "{text}");
        });
    });
}

#[test]
fn programs_can_be_found_and_measured() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    let pid = std::process::id();
    let own = pid.to_string();
    let own = own.as_str();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let found = json(folder, &["processes", "--filter", own, "--top", "0"]);
            let found = found["processes"].as_array().unwrap().clone();
            assert!(found.iter().any(|one| one["pid"] == pid));
        });
        scope.spawn(move || {
            let measured = json(folder, &["sample", "--seconds", "1", "--pid", own]);
            assert_eq!(measured["requested_seconds"], 1);
            let missing = ["sample", "--seconds", "1", "--pid", "4294967295"];
            assert!(error(folder, &missing).contains("no process with that number"));
        });
        scope.spawn(move || {
            let used = json(folder, &["usage", "--seconds", "1", "--top", "1"]);
            assert_eq!(used["programs"].as_array().unwrap().len(), 1);
            let wrong = error(folder, &["usage", "--sort", "size"]);
            assert!(wrong.contains("cpu-time"), "{wrong}");
        });
        scope.spawn(move || {
            let hardware = json(folder, &["hardware"]);
            // Windows and macOS have another name for it than Rust.
            let known = match std::env::consts::ARCH {
                "aarch64" => &["aarch64", "arm64"][..],
                other => &[other],
            };
            let found = hardware["architecture"].as_str().unwrap();
            assert!(known.contains(&found), "{found}");
        });
    });
}

#[test]
#[cfg(windows)]
fn windows_tells_about_services_connections_and_failures() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let port = port.as_str();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let running = ["services", "--state", "running", "--top", "3"];
            let running = json(folder, &running);
            let groups = running["groups"].as_array().unwrap();
            assert_eq!(groups.len(), 3);
            let mut services = groups
                .iter()
                .flat_map(|one| one["services"].as_array().unwrap());
            assert!(services.all(|one| one["state"] == "running"));
        });
        scope.spawn(move || {
            let own = std::process::id().to_string();
            assert!(text(folder, &["port", port]).contains(&own));
            let own = json(folder, &["connections", "--filter", &own]);
            assert!(own["matching"].as_u64().unwrap() >= 1, "{own}");
        });
        scope.spawn(move || {
            let none = "no program has this name";
            let startup = json(folder, &["startup", "--filter", none]);
            assert_eq!(startup["matching"], 0, "{startup}");
            let crashes = json(folder, &["crashes", "--days", "1", "--filter", none]);
            assert_eq!(crashes["matching"], 0, "{crashes}");
            let reliability = json(folder, &["reliability", "--days", "1"]);
            assert_eq!(reliability["logs"].as_array().unwrap().len(), 2);
            let failures = ["diagnose", "--symptom", "crash", "--app", none];
            assert_eq!(json(folder, &failures)["matching"], 0);
        });
    });
}

#[test]
fn saved_history_is_shown() {
    let folder = with_history();
    let folder = folder.path();
    let history = json(folder, &["history", "--metric", "cpu", "--duration", "5m"]);
    assert_eq!(history["peak"], 99.0);
    let moment = json(folder, &["moment"]);
    assert_eq!(moment["value"], 99.0, "the peak, without a time");
    let trends = json(folder, &["trends", "--duration", "1h"]);
    assert_eq!(trends["points"][0]["average"], 12.0);
    let answers = json(folder, &["network-reliability"]).to_string();
    assert!(answers.contains(r#""timeouts":1"#), "{answers}");
    let recorder = json(folder, &["recorder"]);
    assert_eq!(recorder["saves_detailed_history"], true);
    assert!(!recorder["newest_detail_utc"].is_null());
    let growth = json(folder, &["memory-growth"]);
    assert_eq!(growth["processes"].as_array().unwrap().len(), 0);
    let usage = json(folder, &["usage-history", "--hours", "2"]);
    assert_eq!(usage["programs"].as_array().unwrap().len(), 0);
    assert!(text(folder, &["usage-history", "--days", "2"]).contains("0 programs"));
    assert!(error(folder, &["history", "--duration", "2h"]).contains("at most one hour"));
}

#[test]
fn another_history_is_read_from_its_end() {
    let folder = tempfile::tempdir().unwrap();
    let copy = folder.path().join("copy.db");
    let own = tempfile::tempdir().unwrap();
    let own = own.path();
    {
        // As if it came from a computer that was last on two days ago.
        let old = folder.path().join("old");
        let then = SystemTime::now() - Duration::from_secs(172_800);
        let storage = Storage::open(&old, None, || {});
        let minute = milliseconds(then) / 60_000 - 1;
        let trend = Trend {
            minute,
            device: "".into(),
            average: 12.0,
            least: 10.0,
            most: 99.0,
            peak: 0,
            seconds: 60.0,
        };
        storage.save_trends(vec![("cpu_percent", trend)]);
        drop(storage);
        fs::copy(old.join("history.db"), &copy).unwrap();
        let folder = [
            "trends",
            "--duration",
            "1h",
            "--file",
            old.to_str().unwrap(),
        ];
        assert_eq!(json(own, &folder)["points"][0]["average"], 12.0);
    }
    let file = ["--file", copy.to_str().unwrap()];
    fn joined<'a>(one: &[&'a str], two: &[&'a str]) -> Vec<&'a str> {
        [one, two].concat()
    }
    let with = |arguments: &[&'static str]| joined(arguments, &file);
    let trends = json(own, &with(&["trends", "--duration", "1h"]));
    assert_eq!(trends["points"][0]["average"], 12.0);
    let usage = json(own, &with(&["usage-history", "--hours", "1"]));
    let end = usage["end_utc"].as_str().unwrap();
    let today = json(own, &with(&["usage-history"]));
    assert!(today["end_utc"].as_str().unwrap() >= end, "{today}");
    assert!(error(own, &with(&["history"])).contains("no detailed history"));
    let output = own.join("trends.csv");
    let output = output.to_str().unwrap();
    text(
        own,
        &joined(&["export", "--kind", "trends", "-o", output], &file),
    );
    assert!(fs::read_to_string(output).unwrap().contains("cpu_percent"));
    let live = joined(
        &["export", "--kind", "processes", "-o", output, "--force"],
        &file,
    );
    assert!(error(own, &live).contains("not from a file"));
    let missing = ["trends", "--file", "none.db"];
    assert!(error(own, &missing).contains("There is no history file"));
    fs::write(&copy, "something else").unwrap();
    assert!(error(own, &with(&["trends"])).contains("could not be read"));
}

#[test]
fn the_service_and_traffic_tell_whether_they_are_there() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    let wrong = error(folder, &["traffic", "--sort", "size"]);
    assert!(wrong.contains("received, sent, receive, send"), "{wrong}");
    if cfg!(windows) {
        let traffic = json(folder, &["traffic", "--seconds", "1"]);
        // Only a computer with the service counts it.
        let counted = traffic["observed_seconds"].as_f64().unwrap() > 0.0;
        assert_eq!(traffic["traffic_note"].is_null(), counted, "{traffic}");
        let service = json(folder, &["background"]);
        assert!(service["state"].is_string(), "{service}");
        assert!(text(folder, &["background"]).starts_with("The background service"));
    } else {
        assert!(error(folder, &["background"]).contains("only on Windows"));
        assert!(error(folder, &["traffic"]).contains("only on Windows"));
    }
}

#[test]
fn an_agent_with_another_server_keeps_it() {
    let folder = tempfile::tempdir().unwrap();
    let run = |arguments: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_resourcemon"))
            .args(arguments)
            .env("CLAUDE_CONFIG_DIR", folder.path())
            .env("CODEX_HOME", folder.path())
            .env("HOME", folder.path())
            .env("USERPROFILE", folder.path())
            .env("JAN_DATA_ROOT", folder.path())
            .output()
            .unwrap();
        let [text, error] =
            [output.stdout, output.stderr].map(|text| String::from_utf8(text).unwrap());
        (output.status.success(), text, error)
    };
    let (worked, text, _) = run(&["mcp", "--json"]);
    let answer: Value = serde_json::from_str(&text).unwrap();
    assert!(worked);
    assert_eq!(answer["agents"][0]["server"], "missing", "{answer}");
    let settings = "[mcp_servers.resourcemon]\ncommand = 'other'\n";
    let file = folder.path().join("config.toml");
    fs::write(&file, settings).unwrap();
    // The server is beside the program only after a build of everything, and then this is refused for its own reason.
    assert!(!run(&["mcp", "add", "codex"]).0);
    let (worked, _, error) = run(&["mcp", "remove", "codex"]);
    assert!(!worked && error.contains("another server"), "{error}");
    let (worked, text, _) = run(&["mcp", "remove"]);
    assert!(worked && text.contains("uses another copy"), "{text}");
    assert_eq!(fs::read_to_string(&file).unwrap(), settings);
    assert!(
        run(&["mcp", "add", "emacs"])
            .2
            .contains("claude-code, codex, lm-studio or jan")
    );
}

#[test]
fn without_history_a_command_says_so() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    for command in [
        "trends",
        "usage-history",
        "network-reliability",
        "memory-growth",
    ] {
        let error = error(folder, &[command]);
        assert!(error.contains("not saved any history"), "{command}");
    }
    assert!(error(folder, &["moment"]).contains("does not save detailed history"));
    assert_eq!(json(folder, &["rules"])["watching"], false);
    assert!(error(folder, &["watch", "--json"]).contains("status --json"));
    assert!(error(folder, &["watch"]).contains("needs a terminal"));
}

#[test]
fn incidents_are_listed_compared_and_explained() {
    let folder = with_history();
    let folder = folder.path();
    let file = folder.join("captures").join("a.rmincident");
    let file = file.to_str().unwrap();
    let missing = folder.join("none");
    let missing = missing.to_str().unwrap();
    let listed = json(folder, &["incidents"]);
    assert_eq!(listed["incidents"].as_array().unwrap().len(), 1);
    assert!(error(folder, &["incidents", missing]).contains("There is no folder"));

    let incident = json(folder, &["incident", file]);
    assert_eq!(incident["moment"]["value"], 99.0);
    let compared = text(folder, &["compare", file, file]);
    assert!(compared.contains("99.0%") && compared.contains("+0.0 points"));
    let slow = json(folder, &["diagnose", "--file", file]);
    assert_eq!(slow["source"], "incident");
    let with_app = ["diagnose", "--file", file, "--app", "a"];
    assert!(error(folder, &with_app).contains("only for freeze and crash"));
    let crash = ["diagnose", "--symptom", "crash", "--file", file];
    assert!(error(folder, &crash).contains("An incident has no logs"));
    assert!(error(folder, &["incident", missing]).contains("could not be opened"));
    assert!(!start(folder, &["import", missing]).status.success());
}

#[test]
fn a_recording_becomes_an_incident_that_is_never_replaced() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    let file = folder.join("new.rmincident");
    let arguments = ["record", file.to_str().unwrap(), "--seconds", "2"];
    assert_eq!(json(folder, &arguments)["observations"], 2);
    let saved = fs::read(&file).unwrap();
    error(folder, &arguments);
    assert_eq!(fs::read(&file).unwrap(), saved);
    // Without a name it goes to the folder of the app.
    text(folder, &["record", "--seconds", "1"]);
    assert_eq!(fs::read_dir(folder.join("captures")).unwrap().count(), 1);
}

#[test]
fn a_capture_ends_after_its_time() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    let limit = ["--limit", "100", "--hold", "60"];
    let arguments = [
        &["capture", "--metric", "memory", "--duration", "2s"][..],
        &limit,
    ]
    .concat();
    let ended = json(folder, &arguments);
    assert_eq!(ended["saved"], 0, "{ended}");
    assert!(!ended["state"].is_null());
    let missing = folder.join("none");
    let missing = [&arguments[..], &["--folder", missing.to_str().unwrap()]].concat();
    assert!(error(folder, &missing).contains("There is no folder"));
}

#[test]
fn a_capture_that_cannot_be_saved_is_a_failure() {
    use std::io::{BufRead, BufReader};

    let folder = tempfile::tempdir().unwrap();
    // Memory is always above this.
    let arguments = "capture --metric memory --limit 1 --hold 1 --duration 4s";
    let mut capture = Command::new(env!("CARGO_BIN_EXE_resourcemon"))
        .args(arguments.split(' '))
        .env("RESOURCEMON_SETTINGS", folder.path().join("settings.toml"))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(capture.stderr.take().unwrap()).lines();
    assert!(lines.next().unwrap().unwrap().starts_with("Watching"));
    // Nothing can be saved into a file.
    let captures = folder.path().join("captures");
    let _ = fs::remove_dir(&captures);
    fs::write(&captures, "").unwrap();
    let rest: Vec<String> = lines.map(Result::unwrap).collect();
    assert_eq!(capture.wait().unwrap().code(), Some(1), "{rest:?}");
    let last = rest.last().unwrap();
    assert!(last.contains("An incident was not saved"), "{rest:?}");
}

#[test]
fn readings_go_to_csv_files() {
    let folder = with_history();
    let folder = folder.path();
    let export = |kind: &str| -> String {
        let file = folder.join(format!("{kind}.csv"));
        let output = file.to_str().unwrap();
        let arguments = ["export", "--kind", kind, "--output", output];
        assert!(text(folder, &arguments).starts_with("Saved "));
        fs::read_to_string(file).unwrap()
    };
    let resources = export("resources");
    assert_eq!(resources.lines().count(), 121, "a head and each sample");
    assert!(resources.contains("99"));
    assert!(export("trends").contains("cpu_percent"));
    assert!(export("processes").contains(&std::process::id().to_string()));
    assert_eq!(export("programs").lines().count(), 1, "only the head");
    let usage = export("usage");
    assert_eq!(
        usage.lines().count(),
        2,
        "the head and the time of no program"
    );
    assert!(usage.contains(",false,0,"), "{usage}");
    if cfg!(windows) {
        assert!(export("services").lines().count() > 10);
        export("connections");
    }

    let file = folder.join("trends.csv");
    fs::write(&file, "kept").unwrap();
    let output = file.to_str().unwrap();
    let arguments = ["export", "--kind", "trends", "--output", output];
    assert!(error(folder, &arguments).contains("Add --force"));
    assert_eq!(fs::read_to_string(&file).unwrap(), "kept");
    text(folder, &[&arguments[..], &["--force"]].concat());
    assert!(fs::read_to_string(&file).unwrap().contains("cpu_percent"));
}

/// Only here, because Windows needs unsafe code to interrupt another program.
#[cfg(unix)]
#[test]
fn an_interrupted_capture_keeps_its_incident() {
    use std::io::{BufRead, BufReader};

    let folder = tempfile::tempdir().unwrap();
    let limit = ["--metric", "memory", "--limit", "1", "--hold", "1"];
    let mut capture = Command::new(env!("CARGO_BIN_EXE_resourcemon"))
        .arg("capture")
        .args(limit)
        .env("RESOURCEMON_SETTINGS", folder.path().join("settings.toml"))
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(capture.stderr.take().unwrap()).lines();
    lines.next().unwrap().unwrap();
    let noticed = lines.next().unwrap().unwrap();
    assert!(!noticed.starts_with("Saved"), "{noticed}");
    let interrupt = ["-INT", &capture.id().to_string()].map(str::to_owned);
    assert!(
        Command::new("kill")
            .args(interrupt)
            .status()
            .unwrap()
            .success()
    );
    // Read on, so that it can write.
    let rest: Vec<String> = lines.map(Result::unwrap).collect();
    assert!(capture.wait().unwrap().success(), "{rest:?}");
    let captures = fs::read_dir(folder.path().join("captures")).unwrap();
    assert_eq!(captures.count(), 1, "{rest:?}");
}

#[test]
fn an_unrecorded_minute_is_not_called_normal() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    let minute = milliseconds(SystemTime::now()) / 60_000 - 30;
    let storage = Storage::open(folder, None, || {});
    let trend = Trend {
        minute: minute + 1,
        device: "".into(),
        average: 3.0,
        least: 2.0,
        most: 4.0,
        peak: 0,
        seconds: 4.0,
    };
    storage.save_trends(vec![("cpu_percent", trend)]);
    drop(storage);
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(minute as u64 * 60 + 20);
    let at = resourcemon_monitor::format::utc(at);
    let asked = ["diagnose", "--at", &at];
    let answer = json(folder, &asked);
    assert_eq!(answer["evidence"], "insufficient");
    assert_eq!(answer["normal"].as_array().unwrap().len(), 0, "{answer}");
    let cpu = &answer["insufficient_evidence"][0];
    assert_eq!(cpu["observed_seconds"], 4.0);
    assert_eq!(cpu["requested_time"]["observed_seconds"], 0.0);
    let told = text(folder, &asked);
    assert!(told.contains("Too little evidence: CPU"), "{told}");
    assert!(!told.contains("Normal") && !told.contains("Nothing that was measured"));
}

/// The fixture of the review of 8.6.0: five programs of the background went from 1% to 2%, and one without readings
/// before the peak used 80%.
#[test]
fn a_program_that_was_not_there_before_is_among_the_first() {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("settings.toml"), "keep_history = true").unwrap();
    let now = SystemTime::now();
    let process = |name: String, cpu: f32| {
        let mut process = resourcemon_core::ProcessSample {
            name: name.as_str().into(),
            ..Default::default()
        };
        process.usage.cpu = Some(cpu);
        process
    };
    let samples = (0..120).rev().map(|ago| {
        let during = (56..=64).contains(&ago);
        let cpu = if ago == 60 { 91.0 } else { 90.0 };
        let mut sample = sample(ago, now, if during { cpu } else { 5.0 });
        let small = if during { 2.0 } else { 1.0 };
        let mut processes: Vec<_> = (0..5)
            .map(|at| process(format!("background{at}.exe"), small))
            .collect();
        if during {
            processes.push(process("renderer.exe".into(), 80.0));
        }
        sample.apps = resourcemon_core::Apps::new(&processes);
        sample
    });
    let header = Header {
        interval_ms: 1_000,
        ..Default::default()
    };
    let storage = Storage::open(folder.path(), None, || {});
    storage.record(header, samples.collect());
    drop(storage);
    let answer = json(folder.path(), &["moment"]);
    let programs = answer["programs"].as_array().unwrap();
    assert_eq!(programs.len(), 5);
    assert_eq!(programs[0]["name"], "renderer.exe", "{answer}");
    assert!(programs[0]["before"]["average"].is_null(), "{answer}");
    assert!(programs[0]["change"].is_null(), "{answer}");
    let told = text(folder.path(), &["moment"]);
    let row = told.lines().find(|line| line.contains("renderer.exe"));
    assert!(
        row.unwrap().contains("80.0%") && row.unwrap().contains('–'),
        "{told}"
    );
}
