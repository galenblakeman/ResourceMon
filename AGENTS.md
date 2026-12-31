# Working on ResourceMon

For people and coding agents.

## Layout

| Crate | Purpose |
| --- | --- |
| `crates/resourcemon-core` | Metric models, rates, bounded history, process search and sorting, trends, capture rules, sampling thread. No platform or UI code. |
| `crates/resourcemon-collectors` | Reads the machine. Native Windows code is in `src/windows`, and `src/linux_processes.rs` reads the processes of Linux; most else uses `sysinfo`. |
| `crates/resourcemon-storage` | Saved history: the SQLite database on a thread of its own, and incident files. No UI code. |
| `crates/resourcemon-monitor` | What the three programs share: monitoring settings, devices, names and units, capture rules, CSV, and the JSON answers. No window code. |
| `crates/resourcemon-desktop` | The egui application, program name `resourcemon-desktop`. |
| `crates/resourcemon-cli` | The command line, program name `resourcemon`. |
| `crates/resourcemon-mcp` | The MCP server, program name `resourcemon-mcp`. A library too: the app runs it inside itself for Ask AI. |
| `crates/resourcemon-service` | The optional background service for Windows, program name `resourcemon-service`. Almost empty: its native half is in `resourcemon-collectors/src/windows/background`, its recording in `resourcemon-monitor`. |

`third-party/eframe` is a copy of eframe with a small patch, so that screen readers can read every window. Do not change it
otherwise. See [ADR 0013](docs/adr/0013-patched-eframe.md).

Packages are made by `packaging` and `.github/workflows/release.yml`. See [Making a release](docs/releasing.md).

## Checks

Run these before each commit. CI runs the same on Windows and Linux after each push, and on Macs too when it is started
by hand: `gh workflow run ci.yml`. Do that after changes that matter there, and before a release.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
```

To lint another platform's code without that machine: `rustup target add aarch64-apple-darwin`, then
`cargo clippy --workspace --all-targets --target aarch64-apple-darwin -- -D warnings`. Set `SQLITE3_LIB_DIR=/none` and
`LIBSQLITE3_SYS_USE_PKG_CONFIG=1` for it, because SQLite would otherwise need a C compiler for that platform. Linux needs the headers of OpenSSL too, so lint it there or in CI.
Windows on ARM (`aarch64-pc-windows-msvc`) leaves out some code for processors, so lint it after changes to `src/windows`.

| Kind of test | Where | Run |
| --- | --- | --- |
| Unit, with scripted collectors | beside the code | `cargo test --workspace` |
| Interface, without a window | `resourcemon-desktop/src/app.rs` | the same |
| The MCP server, with raw requests | `resourcemon-mcp/src/lib.rs` | the same |
| The command line as a program, with its own settings and history | `resourcemon-cli/tests/commands.rs` | the same |
| Real readings | `resourcemon-collectors/tests/native.rs` | the same |
| Cost of one sampling pass, and what it read | `resourcemon-collectors/examples/measure.rs` | `cargo run --release --example measure` |
| Cost of drawing the largest amounts | ignored test in `app.rs` | `cargo test --release -p resourcemon-desktop -- --ignored --nocapture` |
| How well a local model answers in Ask AI. See [the evaluation](docs/ask-ai-evaluation.md) | ignored test in `resourcemon-desktop/src/ask/eval.rs` | `cargo test -p resourcemon-desktop -- --ignored --nocapture a_local_model_answers` |
| The performance tests, on real hardware for half a minute | ignored test in `resourcemon-desktop/src/bench/mod.rs` | `cargo test --release -p resourcemon-desktop -- --ignored --nocapture all_tests` |
| Startup, processor time, memory, frames | `scripts/profile.ps1`, Windows | `cargo build --release; pwsh scripts/profile.ps1` |
| The pictures of the README | `scripts/screenshots.ps1`, Windows | `cargo build --release; pwsh scripts/screenshots.ps1` |

## Rules

- A missing reading is `None`, never zero. See [ADR 0004](docs/adr/0004-unavailable-is-not-zero.md).
- Unsafe code stays in `resourcemon-collectors/src/windows`. Each block has a `SAFETY` comment and a test.
- Everything that grows needs a limit: queues, history, buffers from the system, tables of devices.
- A reading that the app shows belongs in `resourcemon-monitor` too, so that the command line and the MCP server give the same answer.
- The window must not wait for a reading. Collect on the sampling thread.
- Wrap each text of the window in `tr`, `tf!` or `mark` from `resourcemon-monitor/src/lang.rs`, and add it to every file in
  `src/lang` there; a test fails on a missing one. The same goes for each paragraph of `docs/guide.md` and the files in
  `resourcemon-desktop/src/guide`. The CLI, the MCP server and files stay in English.
- The bundled fonts have few symbols. Draw shapes instead; a test fails on a missing glyph.
- Show command lines and user names only in a process's Properties and Copy details. Never save them, log them, or
  return them from the CLI or the MCP server. Do not read window titles. See [ADR 0006](docs/adr/0006-command-lines-and-users.md).
- Record a decision that is hard to reverse in `docs/adr`, and progress in `docs/roadmap/roadmap.md`.
- WinMon, MacMon and LnxMon are references. Do not change them from here.
