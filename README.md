# ResourceMon

A small, fast system monitor for Windows, macOS and Linux, written in Rust. It is meant to replace
[WinMon](https://github.com/galenblakeman/WinMon).

![Dashboard with six gauges, a chart of the last two minutes and the tabs of the lists](docs/images/dashboard.png)

It shows CPU, memory, GPU, disk and network activity with live charts, and searchable lists of processes, services,
connections, usage and startup apps. It has WinMon's themes but one, its chart palettes and gauges, six themes with a design of their own (Orbital, Helix, Photon,
LCARS, Phosphor and Phosphor Amber), a compact view, and small windows that follow one program. A History window has longer trends, saved incidents, alerts and CSV export, and built-in tests measure the
hardware. The window and its guide are in 10 languages; nine of them were translated by a model and not checked by speakers.

It runs without administrator rights. Your readings stay on your computer: one-minute averages and what each program used are
saved there, and detailed readings only if you turn that on. It uses the internet for these things only:

- A released copy asks GitHub once a day whether a new version is out. You can turn that off.
- Ask AI, the network test and the network probes are off until you use them, and say what they send.

**Status:** version 8.0.0, the first release. Tests pass on Windows, macOS and Linux, on x64 and ARM64. The window was tried on
Windows 11 x64, on a Mac with an Apple processor and on Ubuntu under X11; see
[platforms](docs/architecture/metrics.md#platforms).

## Install

Download a package from the [latest release](https://github.com/galenblakeman/ResourceMon/releases/latest). Each has the app, the
command line and the MCP server.

| System | Package | Where the programs are |
| --- | --- | --- |
| Windows 10 and 11 | `ResourceMon-8.0.0-Setup-x64.exe` or `-arm64.exe` | `%LOCALAPPDATA%\Programs\ResourceMon` |
| macOS 11 or later | `ResourceMon-8.0.0-macos-arm64.zip` for Apple processors, or `-x64.zip` for Intel. Move the app to Applications | `/Applications/ResourceMon.app/Contents/MacOS` |
| Ubuntu 22.04 or Debian 12, and later | `ResourceMon-8.0.0-linux-x64.deb` or `-arm64.deb` | `/usr/bin` |
| Other Linux with glibc 2.35 and OpenSSL 3, or later | `ResourceMon-8.0.0-linux-x64.tar.gz` or `-arm64.tar.gz` | where you unpack it |

The Windows installers are signed, and the Mac apps are signed and notarized. Windows can still warn about a new installer until
enough people have used it. `SHA256SUMS.txt` has the checksums of all packages.

On Debian and Ubuntu, install the package with:

```sh
sudo apt install ./ResourceMon-8.0.0-linux-x64.deb
```

On Windows, the background service is optional: it counts the traffic of each program and records while the app is closed.
Choose it in the installer, or install it in Preferences, under "Background service".

## Build from source

Install [Rust](https://rustup.rs) 1.95 or later. Windows also needs the Visual Studio Build Tools with the C++
workload, and macOS the Xcode command line tools.

```sh
cargo run --release -p resourcemon-desktop
```

`cargo build --release` puts the programs in `target/release`: `resourcemon-desktop` is the app, `resourcemon` the
command line, `resourcemon-mcp` the server for AI agents, and `resourcemon-service` the background service for Windows.
A copy built from source never looks for updates by itself.

Settings are saved in `ResourceMon/settings.toml` in your configuration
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
resourcemon connections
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

An MCP client starts `resourcemon-mcp` itself and talks to it over standard input and output. Use the real path, from the table
under [Install](#install):

```json
{ "mcpServers": { "resourcemon": { "command": "/path/to/resourcemon-mcp" } } }
```

It has 31 tools for current readings, processes, memory growth, services, connections, startup apps, usage, hardware, history, trends,
incidents, capture rules, crashes, system events, recorded network probes and a diagnosis. Two of them, `record_incident` and `start_incident_watch`, write incident files when asked,
and never replace one. The others only read.
They never return command lines, user names or paths. The client passes the answers, which name running programs, to
its AI model.

## Documentation

- [Guide](docs/guide.md), also under Help in the app in 10 languages, with the setup for Claude Code and Codex
- [Architecture](docs/architecture/overview.md) and [decisions](docs/adr)
- [What each reading means, and platform limits](docs/architecture/metrics.md)
- [Review of the earlier programs, and feature comparison](docs/architecture/discovery.md)
- [Measurements](docs/benchmarks/results.md)
- [Security and dependencies](docs/architecture/security.md)
- [Making a release](docs/releasing.md)
- [Progress, roadmap and recommendation](docs/roadmap/roadmap.md)
- [Working on the code](AGENTS.md)

## Licence

[MIT](LICENSE), except [board.rs](crates/resourcemon-collectors/src/windows/background/board.rs), which is under the Mozilla Public License 2.0.
