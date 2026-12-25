# Review of WinMon, MacMon and LnxMon

Reviewed on 24 December 2026: WinMon 7.1.0 (`2feda141`), MacMon 7.1.0 (`58952fd`) and LnxMon 6.3.0 (`1367cb8`). They
were read only.

## How they are built

- About 259,000 lines in WinMon, 84,000 in MacMon and 52,000 in LnxMon, all C# on .NET 10. WinMon uses WPF; the others
  use Avalonia.
- WinMon's portable `MonCore` library holds models, session, history and analysis. MacMon and LnxMon use it as a
  package. Each platform supplies its own collectors.
- `MonitorSession` samples on its own thread and hands frames to a bounded queue. ResourceMon keeps this design.
- Optional services collect in the background and read sensors, on Windows with more rights than the app.
- Each product has a desktop app, a CLI and an MCP server. Each MCP server and window collects by itself.

## Where the cost is

- WinMon's own history of measurements names the live process grid, chart redraws and per-frame allocation as the main
  costs of the window.
- The .NET runtime, WPF and retained history set a floor for memory. See the [comparison](../benchmarks/results.md).
- Three interfaces, two toolkits and platform collectors must be kept in step by hand.

## Features

| Area | WinMon | MacMon | LnxMon | ResourceMon now | Plan |
| --- | --- | --- | --- | --- | --- |
| CPU, memory, GPU, disk, network with charts | yes | yes | yes | yes | Keep |
| Per-logical-processor view | yes | yes | yes | yes | Keep |
| Processes: search, sort | yes | yes | yes | yes | Keep |
| Process GPU, disk and thread columns | yes | yes | yes | yes | Keep |
| Process grouping, tree, pinning, actions | yes | yes | yes, tree not checked | yes | Keep |
| History after closing | yes | yes | yes | yes | Keep |
| CLI and MCP server | yes | yes | yes | yes | See the [parity checklist](../roadmap/parity.md) |
| Incidents and capture rules | yes | yes | yes | yes, without rules for temperature, services and paging | Keep |
| Alerts | yes | yes | not checked | yes | Keep |
| Connections and traffic per app | yes | yes | yes | Connections | Traffic is deferred: it differs on every platform |
| Services or jobs, startup apps | yes | yes | yes | no | Deferred: differs on every platform |
| Temperatures and fans | yes | yes | some processors and GPUs | no | Deferred: needs drivers or more rights |
| Background collection | yes | yes | yes | no | Redesign: one collector shared by all clients |
| Ask AI, performance tests | yes | yes | yes | no | Deferred; may stay separate tools |
| Themes | many | many | yes | WinMon's 14 | Custom chart palettes later |
| Compact view, pop-outs, tray | yes | yes | yes | no | Deferred |
| Display languages | 10 | not checked | yes | English | Deferred |
| Signed installers and updates | yes | yes | yes | no | Deferred |

"Not checked" means that the README did not settle it.

## Acceptance criteria

| Criterion | Target | Result |
| --- | --- | --- |
| Every resource shows real readings | required | met on Windows |
| Unsupported readings differ from zero | required | met, tested |
| Selection survives refresh, sorting and PID reuse | required | met, tested |
| Runs without administrator rights | required | met on Windows and Linux |
| Closes cleanly at any time | required | met, tested |
| Private memory when idle | under 100 MB | met, except on the first start after a build or driver change |
| Average CPU use | under 1% | met |
| Start to first readings | under 2 s | met |
| Formatting, lints, tests | no failures | met on Windows |

Numbers are in [measurements](../benchmarks/results.md).
