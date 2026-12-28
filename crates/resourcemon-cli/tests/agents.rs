//! What `mcp add` and `mcp remove` ask of the agents, with scripts in place of Claude Code and Codex.
//! The only test in this program: on Linux, another thread could keep a new script from starting.

#![allow(clippy::unwrap_used)]

use std::{env, fs, path::Path, process::Command};

/// A program that writes down what it is asked, and then has the settings that the test gives it.
fn script(folder: &Path, name: &str, settings: &str) {
    if cfg!(windows) {
        let text = format!(
            "@echo off\r\necho %*>\"%~dp0asked\"\r\ncopy /y \"%~dp0next\" \"%~dp0{settings}\" >nul\r\n"
        );
        fs::write(folder.join(format!("{name}.cmd")), text).unwrap();
        return;
    }
    let text = format!(
        "#!/bin/sh\nfolder=${{0%/*}}\necho \"$@\" > \"$folder/asked\"\ncp \"$folder/next\" \"$folder/{settings}\"\n"
    );
    let path = folder.join(name);
    fs::write(&path, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn each_agent_is_asked_in_its_own_way() {
    let folder = tempfile::tempdir().unwrap();
    // The server only has to be there.
    let ending = env::consts::EXE_SUFFIX;
    let program = folder.path().join(format!("resourcemon{ending}"));
    fs::copy(env!("CARGO_BIN_EXE_resourcemon"), &program).unwrap();
    let server = folder.path().join(format!("resourcemon-mcp{ending}"));
    fs::write(&server, "").unwrap();
    // On a Mac, the folder for temporary files is behind a link.
    #[cfg(unix)]
    let server = server.canonicalize().unwrap();
    let server = server.to_str().unwrap();

    let path = env::var_os("PATH").unwrap_or_default();
    let folders = [folder.path().to_owned()];
    let path = env::join_paths(folders.into_iter().chain(env::split_paths(&path))).unwrap();
    let run = |arguments: &[&str]| {
        let output = Command::new(&program)
            .args(arguments)
            .env("PATH", &path)
            .env("CLAUDE_CONFIG_DIR", folder.path())
            .env("CODEX_HOME", folder.path())
            .output()
            .unwrap();
        let [text, error] =
            [output.stdout, output.stderr].map(|text| String::from_utf8(text).unwrap());
        (output.status.success(), text, error)
    };
    let next = |settings: &str| fs::write(folder.path().join("next"), settings).unwrap();
    let asked = || {
        let asked = fs::read_to_string(folder.path().join("asked")).unwrap();
        asked.trim().replace('"', "")
    };
    let entry = serde_json::json!({ "mcpServers": { "resourcemon": { "command": server } } });
    let claude = entry.to_string();
    let codex = format!("[mcp_servers.resourcemon]\ncommand = '{server}'\n");
    script(folder.path(), "claude", ".claude.json");
    script(folder.path(), "codex", "config.toml");

    for (agent, settings, add, remove) in [
        (
            "claude-code",
            &claude,
            "mcp add --scope user --transport stdio resourcemon --",
            "mcp remove --scope user resourcemon",
        ),
        (
            "codex",
            &codex,
            "mcp add resourcemon --",
            "mcp remove resourcemon",
        ),
    ] {
        next("");
        let (worked, _, error) = run(&["mcp", "add", agent]);
        assert!(!worked && error.contains("did not keep it"), "{error}");
        next(settings);
        let (worked, _, error) = run(&["mcp", "add", agent]);
        assert!(worked, "{error}");
        assert_eq!(asked(), format!("{add} {server}"));
        next("");
        let (worked, _, error) = run(&["mcp", "remove", agent]);
        assert!(worked, "{error}");
        assert_eq!(asked(), remove);
    }

    // One agent refuses, and the other is changed all the same.
    let other = "[mcp_servers.resourcemon]\ncommand = 'other'\n";
    fs::write(folder.path().join("config.toml"), other).unwrap();
    next(&claude);
    let (worked, _, error) = run(&["mcp", "add"]);
    assert!(!worked && error.contains("Claude Code: done."), "{error}");
    assert!(
        error.contains("This removes it: codex mcp remove"),
        "{error}"
    );
}
