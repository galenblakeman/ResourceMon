# Progress, roadmap and recommendation

**Long-term goal, set by the owner on 24 December 2026:** full parity with WinMon, including its themes and
chart palettes.

## Progress

| Milestone | State on 24 December 2026 |
| --- | --- |
| Discovery and architecture | Done |
| Workspace and shared models | Done |
| Real readings | Done on all six platforms. GPU readings are checked only on Windows x64 and an M2 Pro |
| Desktop dashboard, process table, charts | Done. Run on Windows, and by the owner on macOS and Linux |
| Cross-platform verification | Done, except the measurements in step 1 below: see [platforms](../architecture/metrics.md#platforms) |
| Profiling | Done on Windows |
| Security and dependency review | Done |
| CI | Runs on all six platforms for each push |
| SQLite history | Done with stage 5 below |
| CLI, MCP server | Deferred by the owner until the framework is validated |

## Recommendation

**Continue with Rust and egui. Finish validating on macOS and Linux with measurements, then add storage.**

For it:

- Every performance target is met, except memory on the first start after a build or graphics driver change.
- Running side by side on one machine, the window used less than half the processor time of WinMon's and under a
  fifth of its memory. WinMon does far more, so this shows room to grow, not a finished comparison.
- One code base builds and passes its tests on all six targets, and the same window runs on Windows, macOS and Linux.
  Only four small adapters are native.
- Tests drive the real interface without a window, in under a second.

Against it, or unknown:

- On macOS and Linux the window has had one short trial, without measurements. Memory, processor time and long runs there
  are the largest open question.
- WinMon is about 259,000 lines. A rewrite is a long project, and most of its value is in history, incidents and
  per-app network data, which this prototype does not test.
- egui looks the same everywhere, not native, and its minor releases break code.
- Screen reader support works through UI Automation on Windows. It was checked with a script, not by a person using one.

Do not retire any current app on this evidence. Decide again after step 1 below.

## Next

The owner set this order on 24 December 2026: match WinMon's interface stage by stage, then retire nothing until the
validation below is done.

| Stage | Contents | State |
| --- | --- | --- |
| 1. Dashboard | One window as in WinMon: menus, gauges, one chart, activity tabs. System font, disk active time, CPU clock, Preferences in a window of its own | Done on Windows, not looked at on macOS or Linux |
| 2. Charts (done on Windows) | Overlay, small multiples, heatmap, focus, logical processors, top processes. Ranges, pause, inspect a moment | |
| 3. Processes (done on Windows) | GPU, I/O, threads and handles. Icons, history, Top N, pins, groups, tree, properties, end process | |
| 4. Window extras (done on Windows) | Compact view, keep on top, tray, shortcut, pop-out monitors, custom palettes, background picture, high contrast | |
| 5. History (done on Windows) | SQLite, History window with comparisons and longer trends, incidents, automatic captures, alerts, CSV export | |
| 6. Other tabs | Services, Connections, Usage, Startup, with a collector for each platform | |
| 7. The rest | Hardware info, sensors, guide and tour, languages, updates. Ask AI and performance tests only if the owner wants them | |

A stage is done when it matches WinMon side by side in a light, a dark and a translucent theme, stays under 100 MB and 1%
of the processor when idle, and passes CI on all six platforms.

Needs a decision by the owner: showing command lines and user names in process properties. They are left out so far.

Left out of stage 3 for now: suspending a process, its processor affinity, efficiency mode and memory dumps.

Left out of stage 4 for now: starting at sign-in, which belongs to the Startup tab of stage 6. The shortcut is
Ctrl+Alt+Shift+M and not WinMon's Ctrl+Shift+M, so that both programs can run. Change it when WinMon retires. It does
not work under Wayland. High contrast was checked with made-up colors, not by turning on that mode in Windows, and
keeps the colors of resources where WinMon uses only the text color.

Left out of stage 5 for now: the Reliability tab with the Windows event log, network probes, disk tracing, and rules for
paging and for one program's network traffic. Rules for temperatures and services come with stages 6 and 7. Notifications
use the icon in the notification area on Windows. Elsewhere the program asks for attention in the Dock or task bar.
Memory passes the 100 MB target by about 0.5 MB after ten minutes with the default 30 minutes of history. See the
[measurements](../benchmarks/results.md).

Beside the stages: the CLI and MCP server from the brief. Measurements on a Mac, on Linux under
X11 and Wayland, and on a Windows laptop with an integrated GPU. A run of a full day. A look at the blurred themes on a
lit display.

Small items: a memory comparison of the `wgpu` renderer, and a table view of chart data for
screen readers.

## WinMon's look

Done on 24 December 2026: a trial with the Slate theme and Bowl gauge, then all 12 of WinMon's named themes, its Light and
Dark, its 19 chart palettes and its 10 gauge styles. Choose them in Preferences.
"Match theme" picks the palette that belongs to the theme.

| Part | Result |
| --- | --- |
| Colors | WinMon's own values, in `finishes.rs`. Colors that are hard to see on a theme become lighter or darker by WinMon's rule. Tests check the contrast of text and of every palette in every theme. |
| Blurred window | Crystal and Prism use Mica; Frost, Sapphire and Slate use Acrylic. Windows draws it from one safe call in `winit`, so no unsafe code was needed. The blur was captured in title bars. The content is drawn with WinMon's opacities but was captured only from the app itself, because the display was off. |
| Metal and glass headers | Copper and Gunmetal have fine lines, Crystal and Prism a reflection. The reflection is weaker than WinMon's in Copper and Crystal, to keep text on it readable. |
| Gauges | All styles have WinMon's shapes, peak marks and layout, and one height. Numbers shrink to fit a narrow window. |
| Directions | Read and receive are solid lines, write and transmit dashed, in the color of the resource. |
| Cost | None measurable: 13 to 15 ms of processor time per second and 88 to 89 MB with the bowl and history gauges, against 14 ms and 87 MB without. Themes make no difference either. Measured with the display off, so the cost of blending in Windows itself is not included. |
| macOS, Linux, Windows before 11 22H2 | The same colors without transparency. Compiled, not looked at. |

Differences left: the menus have a row of their own instead of sharing the title bar, which keeps the system's own title
bar with its snap layouts and accessibility.

## Distribution

Nothing is published in this phase. Before a first release: include the notices of the dependencies and fonts, and
sign the programs.

| Channel | Needs |
| --- | --- |
| GitHub releases | CI artifacts, checksums, build provenance |
| WinGet | A signed installer or portable package at a stable address |
| Homebrew | A signed and notarized app, in the owner's existing tap |
| Linux | A Debian package first, as LnxMon has; then Flatpak, which must be tested because its sandbox hides processes |
| crates.io | Probably not. The crates serve this app and have no stable interface. |
