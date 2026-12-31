# ResourceMon

**Task Manager with history.** ResourceMon is a free, open-source system monitor for Windows, macOS and Linux. If your
computer slows down and recovers before you can check, click back to that moment to see which processes were busy.

**[Download](https://github.com/galenblakeman/ResourceMon/releases/latest)** · [Install](#install) ·
[Guide](docs/guide.md) · [Command line](#command-line) · [AI agents](#ai-agents)

![The History window at a peak of the processor, with rustc.exe as the program that rose most](docs/images/history.png)

## Why ResourceMon

- **See what's running now.** Watch CPU, memory, GPU, disks and network together. Search, group and pin processes, or check
  services, connections and startup apps. A chart shows which programs are using each resource.
- **Look back at a spike.** Find a peak, compare readings before and after it, and see which processes started or stopped.
  Review up to seven days of system trends and 35 days of per-app usage.
- **Catch a problem while you're away.** Set alerts or save incidents automatically, for example when CPU usage stays high.
  The optional Windows service can keep recording while the app is closed and track disk and network activity by program.
- **Keep the readings you care about in view.** Monitor up to four disks, save dashboard layouts, switch to a compact view,
  or open a small window that follows one process.
- **Read what happened as a log.** Beside the chart, the log writes a line of averages every ten seconds and tells what was busy
  above 90%, which rules noticed something and which addresses did not answer. Choose a line to go to its moment, or to
  open the incident that was saved then.
- **Investigate, export or script it.** Check hardware, run performance tests and export readings to CSV. On Windows, review
  crashes and system events or find processes whose memory keeps growing. Monitor from the terminal or get JSON for scripts
  with the [command line](#command-line). [Ask AI](#ask-what-was-busy) and [MCP](#ai-agents) are optional.

Monitoring history stays on your computer. You can choose how long to keep it and whether to save detailed history across
restarts. Everyday monitoring runs without administrator rights. Guided tours are under Help and can read themselves aloud
on Windows.

## Make it yours

![ResourceMon in the theme Helix: six gauges beside a chart of the last two minutes, with a spike of the processor](docs/images/theme-helix.png)

Eighteen themes have a design of their own, with their own font, gauges and way to draw the chart. Another 13 go from plain Light and
Dark to Candy and Midnight. Choose up to 12 gauges and drag them into your order. Their 34 styles and the 37 chart palettes work
in every theme. Many of the styles mark where almost full begins.

Put the gauges at any side of the chart, make single ones larger, and save the whole arrangement as a
[layout](docs/guide.md#the-window-at-a-glance). Ctrl+1 to Ctrl+9 switch between saved layouts.

| | |
| --- | --- |
| [![Orbital](docs/images/theme-orbital.png)](docs/images/theme-orbital.png) **Orbital** | [![Helix](docs/images/theme-helix.png)](docs/images/theme-helix.png) **Helix** |
| [![Photon](docs/images/theme-photon.png)](docs/images/theme-photon.png) **Photon** | [![LCARS](docs/images/theme-lcars.png)](docs/images/theme-lcars.png) **LCARS** |
| [![Phosphor](docs/images/theme-phosphor.png)](docs/images/theme-phosphor.png) **Phosphor** | [![Phosphor Amber](docs/images/theme-phosphoramber.png)](docs/images/theme-phosphoramber.png) **Phosphor Amber** |
| [![Singularity](docs/images/theme-singularity.png)](docs/images/theme-singularity.png) **Singularity** | [![Corona](docs/images/theme-corona.png)](docs/images/theme-corona.png) **Corona** |
| [![Solar Storm](docs/images/theme-solarstorm.png)](docs/images/theme-solarstorm.png) **Solar Storm** | [![Airlock](docs/images/theme-airlock.png)](docs/images/theme-airlock.png) **Airlock** |
| [![Quantum Columns](docs/images/theme-quantumcolumns.png)](docs/images/theme-quantumcolumns.png) **Quantum Columns** | [![Vector Cells](docs/images/theme-vectorcells.png)](docs/images/theme-vectorcells.png) **Vector Cells** |
| [![Pulse Ribbons](docs/images/theme-pulseribbons.png)](docs/images/theme-pulseribbons.png) **Pulse Ribbons** | [![Reactor](docs/images/theme-reactor.png)](docs/images/theme-reactor.png) **Reactor** |
| [![Synapse](docs/images/theme-synapse.png)](docs/images/theme-synapse.png) **Synapse** | [![Studio 84](docs/images/theme-studio84.png)](docs/images/theme-studio84.png) **Studio 84** |

**[Browse the themes](docs/themes.md)**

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

## Ask what was busy

![Ask AI beside the chart, with the question what was busy in the last five minutes, an answer that names two compilers, and charts of the processor and the memory](docs/images/ask-ai.png)

Ask in your own words. The optional [Ask AI](docs/guide.md#ask-ai) panel answers from your readings, shows the charts behind its
answer, and leads to the moment or the program. Claude, OpenAI or a model on your own computer answers, and it is off until
you choose one. The readings in this picture are real, and the answer is an example.
[Try it](docs/guide.md#try-it-ask-what-was-busy) in four steps.

Ask for totals, changes and shares too, such as "How much memory do chrome and code use together?" Small models calculate
wrongly at times, so ResourceMon compares the numbers of a model on your computer with the readings, lets it correct
itself once, and names what it could not check. [How well that works](docs/ask-ai-evaluation.md)

## AI agents

Let Claude Code, Codex, LM Studio, Jan or another MCP client find out why your computer is slow. Add ResourceMon to these four in
Preferences, under "AI agents", in the installer for Windows, or with:

```sh
resourcemon mcp add      # to those that are there; or name one: claude-code, codex, lm-studio, jan
resourcemon mcp remove
```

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

## Privacy

Your readings stay on your computer: one-minute averages and what each program used are
saved there, and detailed readings only if you turn that on. Ask AI also keeps your chats there, with the readings that they used.
You can delete them in the panel. The background service, if you install it, also keeps the last
hour in detail. ResourceMon uses the internet for these things only:

- A released copy asks GitHub once a day whether a new version is out. You can turn that off.
- Ask AI, the network test and the network probes are off until you use them, and say what they send.

The [privacy policy](docs/PRIVACY.md) lists what is saved, for how long, and how to delete it.

## Status

Version 8.6.0. Before each release, the tests run on Windows, macOS and Linux, on x64 and ARM64. The window was tried on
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
