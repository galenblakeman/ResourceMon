# 0002: egui, drawn with OpenGL, on winit

Status: accepted, 24 December 2026

## Context

(Later: egui_plot was dropped on 24 December 2026, because WinMon's charts are simpler to draw directly.)

The brief preferred egui, eframe, egui_plot and egui_extras, unless something better supported existed. The current
applications use WPF on Windows and Avalonia on macOS and Linux.

## Decision

Use eframe 0.38 with its `glow` (OpenGL) renderer.

- All six target platforms are supported by one code base, and the crates are released together and often.
- egui redraws the window only when asked. The sampler asks once per snapshot and input asks by itself, so there is no
  frame timer to manage.
- `glow` needs far fewer dependencies than `wgpu` and starts no graphics compiler.
- `system_fonts` is on, because process names can be in any script and the bundled fonts cover few of them.
- AccessKit is on, so screen readers get names, values and actions for every control.

egui draws its own controls. They do not look native, and text rendering differs a little from the platform's. That is
accepted for a dashboard with its own visual style.

Alternatives were not built or measured. Tauri was left out because it needs a web view and a second language. The
others would have cost a second prototype, and egui met the targets.

## Consequences

- Minor egui releases contain breaking changes. Upgrades need a planned hour, not an automatic merge.
- OpenGL is deprecated on macOS but still works. If Apple removes it, the renderer changes to `wgpu` by one feature.
- Windows without an OpenGL 2 driver, such as some remote sessions and virtual machines, cannot open the window.
- Tray icons, global shortcuts and notifications need other crates later.
