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
9. **Appearance.** Custom chart palettes with import and export, compact view, background picture and pop-out
   windows. Use the system's font, the most visible difference left.

Small items: an application icon, a memory comparison of the `wgpu` renderer, and a table view of chart data for
screen readers.

## WinMon's look

Done on 24 December 2026: a trial with the Slate theme and Bowl gauge, then all 12 of WinMon's named themes, its Light and
Dark, its 19 chart palettes and its 10 gauge styles. Choose them under Settings.
"Match theme" picks the palette that belongs to the theme.

| Part | Result |
| --- | --- |
| Colors | WinMon's own values, in `finishes.rs`. Colors that are hard to see on a theme become lighter or darker by WinMon's rule. Tests check the contrast of text and of every palette in every theme. |
| Blurred window | Crystal and Prism use Mica; Frost, Sapphire and Slate use Acrylic. Windows draws it from one safe call in `winit`, so no unsafe code was needed. The blur was captured in title bars. The content is drawn with WinMon's opacities but was captured only from the app itself, because the display was off. |
| Metal and glass headers | Copper and Gunmetal have fine lines, Crystal and Prism a reflection. The reflection is weaker than WinMon's in Copper and Crystal, because page names cross it here. |
| Gauges | All styles have WinMon's shapes, peak marks and layout, and one height. Numbers shrink to fit a narrow window. WinMon's "None" is "Numbers only" here, because "None" hides the gauges. |
| Directions | Read and receive are solid lines, write and transmit dashed, in the color of the resource. |
| Cost | None measurable: 13 to 15 ms of processor time per second and 88 to 89 MB with the bowl and history gauges, against 14 ms and 87 MB without. Themes make no difference either. Measured with the display off, so the cost of blending in Windows itself is not included. |
| macOS, Linux, Windows before 11 22H2 | The same colors without transparency. Compiled, not looked at. |

Differences left: the font, and disk gauges that show throughput because active time is not collected yet. The high-contrast
mode of Windows is not followed.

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
