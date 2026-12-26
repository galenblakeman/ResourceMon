# ResourceMon

A small, fast system monitor for Windows, macOS and Linux, written in Rust. It is meant to replace
[WinMon](https://github.com/galenblakeman/WinMon).

![Dashboard with six gauges and a chart of the last two minutes](docs/images/dashboard.png)

It shows CPU, memory, GPU, disk and network activity with live charts, and a searchable, sortable process list. It has
WinMon's themes, chart palettes and gauges, a compact view, and small windows that follow one program. It
has a History window with longer trends, saved incidents, alerts and CSV export. It runs without administrator rights and
sends nothing anywhere, unless you turn on the network probes, which ping up to three addresses that you enter. One-minute averages are kept for 7 days on your computer. Detailed readings, which name programs,
are only saved if you turn that on.

**Status:** version 7.1.0, not released. Tests and readings pass on Windows and Linux, on x64 and ARM64.
On Macs the tests last passed on 25 December 2026; two that failed there since are corrected, but not run there again. The window was measured on Windows 11, on a Mac and on Linux under X11; see
[platforms](docs/architecture/metrics.md#platforms).

## Build and run

Install [Rust](https://rustup.rs) 1.95 or later. Windows also needs the Visual Studio Build Tools with the C++
workload, and macOS the Xcode command line tools.

```sh
cargo run --release -p resourcemon-desktop
```

`cargo build --release` builds three programs in `target/release`: `resourcemon-desktop` is the app, `resourcemon` the
command line, and `resourcemon-mcp` the server for AI agents. Settings are saved in `ResourceMon/settings.toml` in your configuration
folder: `%APPDATA%`, `~/Library/Application Support` or `~/.config`. Set `RESOURCEMON_SETTINGS` to use another file, and
`RUST_LOG=debug` to log details to standard error. Saved history and incidents are in the same folder as the settings.

## Command line

```sh
resourcemon                # the interactive monitor; press ? there for its keys
resourcemon status
resourcemon diagnose           # what is at its limit now, and what uses it
resourcemon diagnose --symptom crash   # what the logs of Windows say about failed apps
resourcemon hardware
resourcemon reliability --days 30
resourcemon processes --sort memory --top 20
resourcemon trends --metric cpu --duration 7d
resourcemon history --metric disk --duration 1h
resourcemon incidents
resourcemon memory-growth      # running processes whose memory kept rising for hours
resourcemon services --state running
resourcemon import old.wmincident
resourcemon usage-history --days 7
resourcemon capture --metric cpu --limit 90 --hold 10 --duration 1h
resourcemon export --kind trends --duration 7d --output trends.csv
```

`resourcemon help` lists everything. `--json` prints JSON for other programs. Trends and history come from what the app
saved, so it must have run. The exit code is 0, 1 after a failure and 2 for wrong arguments.

## MCP server

An MCP client starts `resourcemon-mcp` itself and talks to it over standard input and output:

```json
{ "mcpServers": { "resourcemon": { "command": "/path/to/resourcemon-mcp" } } }
```

It has 31 tools for current readings, processes, memory growth, services, connections, startup apps, usage, hardware, history, trends,
incidents, capture rules, crashes, system events, recorded network probes and a diagnosis. Two of them, `record_incident` and `start_incident_watch`, write incident files when asked,
and never replace one. The others only read.
They never return command lines, user names or paths. The client passes the answers, which name running programs, to
its AI model.

## Documentation

- [Guide](docs/guide.md), also under Help in the app, with the setup for Claude Code and Codex
- [Architecture](docs/architecture/overview.md) and [decisions](docs/adr)
- [What each reading means, and platform limits](docs/architecture/metrics.md)
- [Review of the earlier programs, and feature comparison](docs/architecture/discovery.md)
- [Measurements](docs/benchmarks/results.md)
- [Security and dependencies](docs/architecture/security.md)
- [Progress, roadmap and recommendation](docs/roadmap/roadmap.md)
- [Working on the code](AGENTS.md)

## Licence

[MIT](LICENSE), except [board.rs](crates/resourcemon-collectors/src/windows/background/board.rs), which is under the Mozilla Public License 2.0.
