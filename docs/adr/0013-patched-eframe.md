# 0013: A patched copy of eframe, so that screen readers can read every window

Status: accepted, 26 December 2026

## Context

Preferences, History, the guide, the performance tests, Hardware Info and the pop-out monitors are windows of their own. To
Narrator and other screen readers they were empty: eframe 0.38.1, the newest version, connects only the first window to the
accessibility of the system. In WinMon all windows can be read. Nothing outside eframe can make that connection, because it needs
the window before it is shown for the first time.

## Decision

- **A copy of eframe 0.38.1 is in `third-party/eframe`**, and Cargo uses it instead of the published one. Its license, MIT or
  Apache 2.0, is beside it.
- **Only `src/native/glow_integration.rs` differs**, by the lines in `third-party/eframe.patch`. Each window is created hidden, is
  connected, and is then shown.
- **The copy is not checked, linted or changed otherwise**, so that it can be compared with the published one.

Moving everything into one window would have changed the app for everybody. A fork on GitHub would have been another repository
to look after.

## Consequences

- The repository has about half a megabyte of code from others.
- To update egui: copy the new eframe, apply the patch, and look whether it is still needed. Remove all of it once eframe
  connects every window itself.
- `cargo deny` may not warn about a flaw in eframe any more, as the copy does not come from crates.io. Look for advisories
  about it by hand before a release.
- Tried on Windows. macOS and Linux go through the same code, but nobody has listened to the other windows there.
