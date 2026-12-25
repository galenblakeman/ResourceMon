# Parity with WinMon

What WinMon does, and where ResourceMon stands, separately for the desktop app, the command line and the MCP server.
Sources: WinMon's `docs/APP.md`, `docs/CLI.md`, `docs/MCP.md` and the names of its 35 MCP tools.

**done** works and has tests. **adapted** does the same job in another way, explained in the last column. **dropped** will
not come. **–** is not started. **n/a** means that WinMon does not have it there either.

A feature counts as finished only when all of this is true. None is yet, because no one has compared them side by side:

- App, command line and MCP server give the same answer.
- The answer was compared with WinMon's on the same PC.
- CI passes on all six platforms, and the owner has tried it on a Mac and on Linux.

| Feature | App | CLI | MCP | Phase | Notes |
| --- | --- | --- | --- | --- | --- |
| Live CPU, memory, GPU, disk and network readings | done | done | done | B | CLI `status`, `cpu`, `memory`, `gpu`, `disk`, `network`. MCP `get_system_snapshot` |
| Paging, commit and memory in reserve | adapted | adapted | adapted | B | Windows only. Standby, modified, free memory and the compression store are not in the CSV file |
| Process list: sort, filter, limit | done | done | done | B | CLI `processes`. MCP `list_processes` |
| Process groups, tree and pins | done | done | n/a | B, D | Pins also in the monitor, apart from those of the app |
| Properties of a process | done | n/a | done | B | MCP `get_process_details`. Command line and user only in the app: [ADR 0006](../adr/0006-command-lines-and-users.md) |
| End a process | done | n/a | n/a | A | |
| Suspend, priority, affinity, efficiency mode, memory dumps | done | n/a | n/a | F | Windows only. In the menu More, Control |
| Signature of a program | done | n/a | done | E | Windows only. In Properties. MCP `get_process_signature`. Without a check whether a certificate was revoked, as that would need the network |
| Charts, gauges, themes and palettes | done | adapted | n/a | A, D | |
| Compact view, tray, shortcut, pop-out monitors | done | n/a | n/a | A | |
| Menus in the title bar | done | n/a | n/a | F | Windows. On Linux a preference, off at first and never tried on a real desktop. A Mac keeps its own title |
| Detailed history, across restarts | done | done | done | B | MCP `get_detailed_history` |
| Longer trends | done | done | done | B | MCP `get_resource_trends`, `get_resource_trend_summary` |
| State of the recording | done | done | done | B | MCP `get_recorder_status` |
| Compare periods around a moment | done | done | done | B | CLI `moment`. MCP `compare_around_moment` |
| Saved incidents: list and read | done | done | done | B | MCP `list_incident_bundles`, `read_incident_bundle`. A format of its own |
| Compare two incidents | n/a | done | done | D | In WinMon's app only through Ask AI. CLI `compare`. MCP `compare_incident_bundles` |
| Record an incident, watch for one | adapted | done | done | D | App: automatic captures. CLI `record`, `capture`. MCP `record_incident`, `start_`, `stop_incident_watch`, `get_incident_watch_status`. They watch what the rules of the app can, but only addresses that the user entered there, and give them a number |
| Capture rules and alerts | adapted | adapted | adapted | B | MCP `get_capture_rules`. Services, addresses and one program's network on Windows only. A program's network needs the service of ResourceMon |
| Tracing which program used a disk during an incident | – | n/a | – | | WinMon does it for eight seconds after a disk rule, as administrator. Needs those rights to build and try |
| Text reports of captures | dropped | n/a | dropped | | MCP `list_capture_reports`, `read_capture_report`. Incident files hold the same |
| CSV export | done | done | n/a | B | Also of services, connections and usage: in the app now or as kept, on the command line as they are now |
| Measure for a while, recent live history | done | done | done | D | CLI `sample`. MCP `sample_performance`, `get_performance_history` |
| Interactive terminal monitor | n/a | adapted | n/a | D | CLI `watch`: five tabs and 30 minutes of history. It remembers its settings and pins |
| Diagnosis of a symptom | n/a | done | done | D, E | CLI `diagnose`. MCP `diagnose_system`. Slow, freeze and crash; the last two on Windows only. It adds what addresses answered, without judging it |
| Services | done | done | done | C | Windows only. MCP `list_services`. Private memory, as in WinMon. Pins in the app, and the last two minutes, every five seconds; WinMon keeps every second |
| Start, stop and restart a service | done | n/a | n/a | C | Windows only, in the menu More of a service. Asks for administrator rights only when Windows needs them |
| Connections, owner of a port | done | done | done | C | Windows and Linux. Pins in the app, and the last two minutes, every five seconds; WinMon keeps up to ten. On macOS `sysinfo` does not tell. MCP `get_network_connections`, `get_port_owner` |
| Usage by app, now and over days | done | done | done | C | By whole hours. MCP `get_usage`, `get_usage_history`, which also does the job of `get_rolling_usage` |
| Slow memory growth of a process | done | done | done | F | Windows only, with WinMon's rule. WinMon has it only in the app. CLI `memory-growth`. MCP `get_memory_growth` |
| Startup apps, start at sign-in | done | done | done | C | Windows only. MCP `get_startup_apps`. Starting at sign-in is a preference of the app |
| Network traffic by app | done | done | done | E | Needs the optional service, and is not tested with it yet. Column Network. CLI `processes --sort network`. MCP: in `list_processes` and `get_usage_history`, for WinMon's `get_process_network_traffic` and `get_background_app_traffic` |
| Temperatures, fans, disk health | adapted | adapted | adapted | E | GPU, disks and disk health on Windows without a service. CPU temperature needs the service and the PawnIO driver there. A chart of the temperatures, Fahrenheit, GPU power, CPU power (with the service), the performance limit, and rules for both limits. Fans, temperatures and voltages of MSI boards with a Nuvoton NCT668x (with the service); no other boards yet, and no hotspot of a GPU. MCP `get_live_resource_health` |
| Hardware info | done | done | done | E | Windows; elsewhere only what the readings have. CLI `hardware`, and `F5` in the monitor. MCP `get_hardware_info`. No serial numbers and no temperatures |
| Reliability, crashes, system events | done | done | done | E | Windows only. CLI `crashes`, `reliability`. MCP `list_crashes`, `get_system_events`. The History window lists and marks the events of the recording. Incident files do not contain them, WinMon's do |
| Network probes | adapted | done | done | E | Windows only, off at first. In the trends of the network and in detailed history. CLI `network-reliability`. MCP `get_network_reliability`. In capture rules and in the diagnosis |
| Recording while the app is closed | done | done | done | E | Needs the optional service, and is not tested with it yet. Trends, usage and memory growth, not detailed history |
| Guide, setup of MCP clients | adapted | done | done | F | [One guide](../guide.md), and a tour of the main window, both under Help in the app. WinMon has six tours, plays them by itself and reads them aloud |
| 10 languages | done | n/a | n/a | F | Those of WinMon. Translated by a model and not checked by a speaker. The guide, files, the command line and the MCP server stay in English |
| Installers | adapted | adapted | adapted | F | One package with all programs: Windows installer, Debian package, Mac app. Written, but first built and tried by the workflow "Packages", which has not run yet. `packaging/manifests.sh` writes the files for WinGet and Homebrew, which are not submitted |
| Updates | adapted | adapted | n/a | F | Windows only installs; elsewhere the app opens the page. CLI `update`. The MCP server is updated with the others. Not tried with a real release, as none is published. See [ADR 0010](../adr/0010-packages-and-updates.md) |
| Import of WinMon's data | done | done | adapted | F | Incidents only. App: Open incident. CLI `import`. MCP reads them. No history |
| Hardware tests | done | n/a | n/a | F | CPU and GPU load, memory, disk and network speed. The GPU part is for Windows only, with a small moving picture of its work. Cloudflare only, not M-Lab, which publishes addresses |
| Ask AI | done | n/a | n/a | F | Seven providers, as in WinMon. Tested against stand-in servers only, not with a real model |
