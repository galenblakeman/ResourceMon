# ResourceMon

**Your computer slowed down. See what was busy.**

Task Manager shows what is happening now. ResourceMon lets you go back to the slowdown and see which programs used the most.

Free and open source, for Windows, macOS and Linux. No account, no analytics.

**[Download](https://github.com/galenblakeman/ResourceMon/releases/latest)** · [Install](#install) ·
[Guide](docs/guide.md) · [Command line](#command-line) · [Ask AI](#ask-what-slowed-it-down) · [AI agents](#give-your-coding-agent-eyes-on-your-machine)

![The main window, with a chart of the last two minutes beside gauges for the processor, memory, disks, network and GPU](docs/images/theme-helix.png)

## What slowed my computer down?

1. Open **History** and choose **Find peak**.
2. Read the programs below the chart. Here, the processor went from 13% to 74%, and `rustc.exe` rose most.
3. Look at what started just before.

Was it yesterday? Open **Longer trends** there. It lists the spikes and freezes that were kept, and names the busiest programs of
each minute.

![The History window at a peak of the processor, with rustc.exe as the program that rose most](docs/images/history.png)

## What it does

- **Look back.** Compare the seconds before, during and after a spike, and see which processes started or ended.
- **Catch it while you're away.** Save an incident or get an alert when the processor, the memory or a disk stays busy.
- **Notice freezes too.** ResourceMon keeps the moments when its readings stood still or, on Windows, an app stopped responding.
  It shows what was busy around them, which is not always the cause.
- **See what is running now.** Processes, services, connections and startup apps, beside the processor, memory, disks, network
  and GPU.
- **Script it.** A [command line](#command-line) with JSON, and an [MCP server](#give-your-coding-agent-eyes-on-your-machine) for AI agents.

## What it remembers

| | At first |
| --- | --- |
| Detailed readings, with the busiest programs | The last 30 minutes, until the app closes |
| The seconds around spikes, freezes and apps that did not respond, with the busiest programs | 7 days, at most the newest 1,000 |
| One-minute averages, and the busiest programs of each minute | 7 days |
| What each program used, by the hour | 35 days |

Nothing is recorded while ResourceMon is closed, unless `resourcemon watch --record` runs or you install the optional background
service for Windows. The service records averages, usage and the last hour in detail. It keeps the spikes, freezes and programs by minute of
earlier days only if you turn that on, because it sees the programs of everyone who uses the computer. Change how long things are kept in
Preferences, under "History".

## Privacy

Your readings stay on your computer: one-minute averages and what each program used are
saved there, with the names of the busiest programs of each minute and around peaks and freezes. The first start tells you, and lets you turn the names off.
Detailed readings are saved only if you turn that on. Ask AI also keeps your chats there, with the readings that they used.
You can delete them in the panel. The background service, if you install it, also keeps the last
hour in detail. ResourceMon uses the internet for these things only:

- A released copy asks GitHub once a day whether a new version is out. You can turn that off.
- Ask AI, the network test and the network probes are off until you use them, and say what they send.

The [privacy policy](docs/PRIVACY.md) lists what is saved, for how long, and how to delete it.

## Install

Download a package from the [latest release](https://github.com/galenblakeman/ResourceMon/releases/latest). Each has the app, the
command line and the MCP server.

| System | Package that ends in | Where the programs are |
| --- | --- | --- |
| Windows 10 and 11 | `Setup-x64.exe` or `Setup-arm64.exe` | `%LOCALAPPDATA%\Programs\ResourceMon` |
| macOS 11 or later | `macos-arm64.zip` for Apple processors, or `macos-x64.zip` for Intel. Move the app to Applications | `/Applications/ResourceMon.app/Contents/MacOS` |
| Ubuntu 22.04 or Debian 12, and later | `linux-x64.deb` or `linux-arm64.deb` | `/usr/bin` |
| Other Linux with glibc 2.35 and OpenSSL 3, or later | `linux-x64.tar.gz` or `linux-arm64.tar.gz`. Under X11 the app also needs `libxkbcommon-x11` | where you unpack it |

The Windows installers are signed, and the Mac apps are signed and notarized. Windows can still warn about a new installer until
enough people have used it. `SHA256SUMS.txt` has the checksums of all packages.

On Debian and Ubuntu, install the package with:

```sh
sudo apt install ./ResourceMon-*-linux-x64.deb
```

On Windows, the background service is optional: it counts the traffic of each program and records while the app is closed.
Choose it in the installer, or install it in Preferences, under "Background service".

## Command line

```sh
resourcemon                                    # the interactive monitor; press ? there for its keys
resourcemon diagnose                           # what is at its limit now, and what uses it
resourcemon processes --sort memory --top 20
resourcemon processes --filter "chrome,code"   # several programs at once
resourcemon trends --metric cpu --duration 7d
```

<details>
<summary>More commands</summary>

```sh
resourcemon status
resourcemon diagnose --symptom crash   # what the logs of Windows say about failed apps
resourcemon recorder           # what is saved, and the newest spikes and freezes that were kept
resourcemon diagnose --at 2026-01-31T08:30:00Z   # what was busy then, in universal time
resourcemon hardware
resourcemon reliability --days 30
resourcemon connections
resourcemon history --metric disk --duration 1h
resourcemon moment --metric cpu   # what changed at the last hour's peak, and which processes started and ended
resourcemon incidents
resourcemon incident saved.rmincident   # the same for a saved incident
resourcemon memory-growth      # running processes whose memory kept rising for hours
resourcemon services --state running
resourcemon traffic            # what each program receives and sends; needs the background service
resourcemon import old.wmincident
resourcemon usage-history --days 7
resourcemon usage-history --hours 24 --filter "chrome,code"
resourcemon capture --metric cpu --limit 90 --hold 10 --duration 1h
resourcemon capture --metric any-disk-space --limit 10 --duration 1d   # tell when a drive is almost full
resourcemon export --kind trends --duration 7d --output trends.csv
```

</details>

`resourcemon help` lists everything. `--json` prints JSON for other programs. Trends and history come from what the app
saved, so it must have run. The exit code is 0, 1 after a failure and 2 for wrong arguments.

## Ask what slowed it down

*"What was busy when everything got slow at 3?"*

The optional [Ask AI](docs/guide.md#ask-ai) panel answers with the charts behind its answer. ResourceMon checks the model's numbers
against its readings and tells you what it could not verify. [How well that works](docs/ask-ai-evaluation.md)

Use a model on your own computer and nothing leaves it, or choose Claude or OpenAI. It is off until you choose one. Answers can still
be wrong, so compare them with the charts.

## Give your coding agent eyes on your machine

*"Why was my last build so slow?"*

With the MCP server, your agent can look up what the processor, memory, disks and other programs were doing at the time. Of its 31
tools, 29 only read, and the other two only write incident files.

Add it to Claude Code, Codex, LM Studio or Jan in Preferences, under "AI agents", in the installer for Windows, or with:

```sh
resourcemon mcp add      # to those that are there; or name one: claude-code, codex, lm-studio, jan
resourcemon mcp remove
```

<details>
<summary>Other clients, and what the tools return</summary>

Other clients, such as Unsloth, take this, with the real path from the table under [Install](#install). "Copy setup" on the same page copies it. They start `resourcemon-mcp` themselves and talk to it over standard input and output:

```json
{ "mcpServers": { "resourcemon": { "command": "/path/to/resourcemon-mcp" } } }
```

It has 31 tools for current readings, processes, memory growth, services, connections, startup apps, usage, hardware, history, trends,
incidents, capture rules, crashes, system events, recorded network probes and a diagnosis. Two of them, `record_incident` and `start_incident_watch`, write incident files when asked,
and never replace one. The others only read.
They never return command lines, user names or paths. The answers have totals for programs with several processes, and what changed since
the average and the peak, so that a model need not calculate them. The client passes the answers, which name running programs, to
its AI model.

</details>

## Make it yours

Choose among 31 themes and 34 gauge styles, and save your own layouts. [Browse the themes](docs/themes.md)

## Status

Version 8.7.0. Before each release, the tests run on Windows, macOS and Linux, on x64 and ARM64. The window was tried on
Windows 11 x64, on a Mac with an Apple processor and on Ubuntu under X11; see
[platforms](docs/architecture/metrics.md#platforms). The pictures above are from Windows 11.

In version 8.0.0, the window opened in 0.34 seconds on a fast desktop PC. [Benchmark results](docs/benchmarks/results.md)

The window and its guide are in 10 languages; nine of them were translated by a model and not checked by speakers.

ResourceMon is meant to replace [WinMon](https://github.com/galenblakeman/WinMon), and opens its incident files.

## Build from source

Install [Rust](https://rustup.rs) 1.95 or later. Windows also needs the Visual Studio Build Tools with the C++
workload, and macOS the Xcode command line tools.

```sh
cargo run --bin resourcemon-desktop --profile fast
```

The `fast` profile builds again in seconds after a change.

`cargo build --release` puts the programs in `target/release`: `resourcemon-desktop` is the app, `resourcemon` the
command line, `resourcemon-mcp` the server for AI agents, and `resourcemon-service` the background service for Windows.
A copy built from source never looks for updates by itself.

Settings are saved in `ResourceMon/settings.toml` in your configuration
folder: `%APPDATA%`, `~/Library/Application Support` or `~/.config`. Set `RESOURCEMON_SETTINGS` to use another file, and
`RUST_LOG=debug` to log details to standard error. Saved history and incidents are in the same folder as the settings.

## Documentation

- [Guide](docs/guide.md), also under Help in the app in 10 languages, with the setup for AI agents
- [Architecture](docs/architecture/overview.md) and [decisions](docs/adr)
- [What each reading means, and platform limits](docs/architecture/metrics.md)
- [Review of the earlier programs, and feature comparison](docs/architecture/discovery.md)
- [Measurements](docs/benchmarks/results.md), and [how well a local model answers](docs/ask-ai-evaluation.md)
- [Security and dependencies](docs/architecture/security.md)
- [Making a release](docs/releasing.md)
- [Progress, roadmap and recommendation](docs/roadmap/roadmap.md)
- [Working on the code](AGENTS.md)

## Licence

[MIT](LICENSE), except [board.rs](crates/resourcemon-collectors/src/windows/background/board.rs), which is under the Mozilla Public License 2.0.
