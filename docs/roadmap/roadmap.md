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
| SQLite history, CLI, MCP server | Deferred by the owner until the framework is validated |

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

In order. Each step starts only when the one before it holds.

1. **Finish validating the framework.** Measure startup, memory and processor time on a Mac and on Linux, under both X11
   and Wayland, and on a Windows laptop with an integrated GPU. Run it for a full day.
2. **Confirm WinMon's look on screen.** The [trial](#trial-of-winmons-look) works except for one check: nobody has seen the
   blurred content area on a lit display yet.
3. **Storage.** SQLite with batched writes, retention and time-range queries. It needs one decision first: which process
   writes when several clients run. One shared collector is better than one per client, as the current products have.
4. **CLI.** `status`, `cpu`, `memory`, `processes`, `disk`, `network` and `history`, as text and JSON.
5. **MCP server.** The nine read-only tools from the brief, with limits on time ranges and result sizes.
6. **Process depth.** GPU, disk and thread columns, then grouping by program.
7. **Incidents and alerts,** built on storage.
8. **Per-app network data, services, sensors.** Each differs on every platform and may need more rights.
9. **Appearance.** WinMon's other eleven finishes, its chart palettes with import and export, custom palettes, gauge styles,
   compact view, background picture and pop-out windows. Use the system's font, the most
   visible difference left.

Small items: an application icon, a memory comparison of the `wgpu` renderer, and a table view of chart data for
screen readers.

## Trial of WinMon's look

Done on 24 December 2026 with the parts expected to be hardest: the Slate theme, its Ocean palette and the Bowl gauge.
Choose them under Settings.

| Part | Result |
| --- | --- |
| Blurred window | Windows draws it from one safe call in `winit`, so no unsafe code was needed. The title bar was captured with real blur. The content is drawn with WinMon's opacities, 190 to 255, but was captured only from the app itself, because the display was off. |
| Theme and palette | WinMon's own color values. A test checks text contrast over the brightest and darkest blur. |
| Gauge | Matches WinMon's shape, peak mark, dividers and small text in narrow windows. |
| Cost | None measurable: 12 to 13 ms of processor time per second and 87 MB, against 14 to 15 ms and 86 MB in Dark. Measured with the display off, so the cost of blending in Windows itself is not included. |
| macOS, Linux, Windows before 11 22H2 | The same colors without transparency. Compiled, not looked at. |

Differences left: the font, one color per direction in disk and network charts, and disk gauges that show throughput
because active time is not collected yet. High-contrast mode is not handled.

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
