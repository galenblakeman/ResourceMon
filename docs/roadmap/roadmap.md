# Progress, roadmap and recommendation

## Progress

| Milestone | State on 24 December 2026 |
| --- | --- |
| Discovery and architecture | Done |
| Workspace and shared models | Done |
| Real readings | Done on Windows and Linux. macOS compiles but has not run. |
| Desktop dashboard, process table, charts | Done on Windows |
| Cross-platform verification | Partly: see [platforms](../architecture/metrics.md#platforms) |
| Profiling | Done on Windows |
| Security and dependency review | Done |
| CI | Written, never run: the repository has no remote |
| SQLite history, CLI, MCP server | Deferred by the owner until the framework is validated |

## Recommendation

**Continue with Rust and egui, and make the next step a macOS and Linux trial of the same window.**

For it:

- Every performance target is met, except memory on the first start after a build or graphics driver change.
- Running side by side on one machine, the window used less than half the processor time of WinMon's and under a
  fifth of its memory. WinMon does far more, so this shows room to grow, not a finished comparison.
- One code base compiles for all six targets. Only four small adapters are native.
- Tests drive the real interface without a window, in under a second.

Against it, or unknown:

- The window has not run on macOS or Linux, where the current apps have real users. This is the largest open risk.
- WinMon is about 259,000 lines. A rewrite is a long project, and most of its value is in history, incidents and
  per-app network data, which this prototype does not test.
- egui looks the same everywhere, not native, and its minor releases break code.
- Screen reader support works through UI Automation on Windows. It was checked with a script, not by a person using one.

Do not retire any current app on this evidence. Decide again after step 2 below.

## Next

In order. Each step starts only when the one before it holds.

1. **Run CI.** Push to a remote, get all six targets green, and correct the platform table.
2. **Validate the framework.** Use the window on a real Mac, a Linux desktop on both X11 and Wayland, and a Windows
   laptop with an integrated GPU. Repeat the measurements there. Run it for a full day.
3. **Storage.** SQLite with batched writes, retention and time-range queries. It needs one decision first: which process
   writes when several clients run. One shared collector is better than one per client, as the current products have.
4. **CLI.** `status`, `cpu`, `memory`, `processes`, `disk`, `network` and `history`, as text and JSON.
5. **MCP server.** The nine read-only tools from the brief, with limits on time ranges and result sizes.
6. **Process depth.** GPU, disk and thread columns, then grouping by program.
7. **Incidents and alerts,** built on storage.
8. **Per-app network data, services, sensors.** Each differs on every platform and may need more rights.

Small items: an application icon, a memory comparison of the `wgpu` renderer, and a table view of chart data for
screen readers.

## Distribution

Nothing is published in this phase. Before a first release: choose a licence, include the notices of the dependencies
and fonts, and sign the programs.

| Channel | Needs |
| --- | --- |
| GitHub releases | CI artifacts, checksums, build provenance |
| WinGet | A signed installer or portable package at a stable address |
| Homebrew | A signed and notarized app, in the owner's existing tap |
| Linux | A Debian package first, as LnxMon has; then Flatpak, which must be tested because its sandbox hides processes |
| crates.io | Probably not. The crates serve this app and have no stable interface. |
