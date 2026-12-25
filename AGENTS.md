# Working on ResourceMon

For people and coding agents.

## Layout

| Crate | Purpose |
| --- | --- |
| `crates/resourcemon-core` | Metric models, rates, bounded history, process search and sorting, trends, capture rules, sampling thread. No platform or UI code. |
| `crates/resourcemon-collectors` | Reads the machine. Native Windows code is in `src/windows`; everything else uses `sysinfo`. |
| `crates/resourcemon-storage` | Saved history: the SQLite database on a thread of its own, and incident files. No UI code. |
| `crates/resourcemon-desktop` | The egui application, program name `resourcemon`. |

## Checks

Run these before each commit. CI runs the same on every platform.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
```

To lint another platform's code without that machine: `rustup target add aarch64-apple-darwin`, then
`cargo clippy --workspace --all-targets --target aarch64-apple-darwin -- -D warnings`. Set `SQLITE3_LIB_DIR=/none` and
`LIBSQLITE3_SYS_USE_PKG_CONFIG=1` for it, because SQLite would otherwise need a C compiler for that platform.

| Kind of test | Where | Run |
| --- | --- | --- |
| Unit, with scripted collectors | beside the code | `cargo test --workspace` |
| Interface, without a window | `resourcemon-desktop/src/app.rs` | the same |
| Real readings | `resourcemon-collectors/tests/native.rs` | the same |
| Cost of one sampling pass, and what it read | `resourcemon-collectors/examples/measure.rs` | `cargo run --release --example measure` |
| Cost of drawing the largest amounts | ignored test in `app.rs` | `cargo test --release -p resourcemon-desktop -- --ignored --nocapture` |
| Startup, processor time, memory, frames | `scripts/profile.ps1`, Windows | `cargo build --release; pwsh scripts/profile.ps1` |

## Rules

- A missing reading is `None`, never zero. See [ADR 0004](docs/adr/0004-unavailable-is-not-zero.md).
- Unsafe code stays in `resourcemon-collectors/src/windows`. Each block has a `SAFETY` comment and a test.
- Everything that grows needs a limit: queues, history, buffers from the system, tables of devices.
- The window must not wait for a reading. Collect on the sampling thread.
- The bundled fonts have few symbols. Draw shapes instead; a test fails on a missing glyph.
- Do not record command lines, user names or window titles without a decision about privacy.
- Record a decision that is hard to reverse in `docs/adr`, and progress in `docs/roadmap/roadmap.md`.
- WinMon, MacMon and LnxMon are references. Do not change them from here.
