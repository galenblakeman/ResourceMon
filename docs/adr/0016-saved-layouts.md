# 0016: Layouts that the user saves by name

Status: accepted, 29 December 2026.

## Context

The gauges, the chart, the lists and the two views can be set up in many ways, but only one setup was kept. Changing between
two of them, such as a strip for games and a large window for work, took many steps. Visual Studio solves the same with Save,
Apply, Manage and Reset Window Layout.

## Decision

The View menu has "Save layout…", "Apply layout", "Manage layouts…" and "Reset layout". `layouts.rs` has all of it.

- **A layout is where things are and what is shown**: the gauges, the view, the size of the window, "Keep on top", the chart with
  its resources and time, what is closed, and the open list. The gauges keep the style that all of them had, "Sync gauges" and
  the styles of their own. Layouts saved before 30 December 2026 lack the first two and leave them as they are. The order
  and filters of lists, the devices and all that is measured are not in it, so a layout never changes what the app records.
- **The log is in it**: whether it is open, how high and how wide. As high as the window, it shares the width of Ask AI, which
  is not in a layout. Older layouts leave the log as it is.
- **The theme is in it only with "Include the theme"**, which is off at first. Most layouts are about places, but one for games can
  want another look. The chart of the layout counts, not the one that the theme brings. A chart palette that was
  chosen apart from the theme stays, as with any change of theme.
- **It has no place for the window.** On another set of screens the window would be out of sight. A size larger than the screen is
  made smaller.
- **Nine layouts, with Ctrl+1 to Ctrl+9.** Visual Studio has Ctrl+Alt, which is AltGr on many keyboards, and Ctrl+0 resets the zoom
  here. The order in "Manage layouts…" gives the keys. Where digits need Shift, the place of the key counts.
- **Applying does not ask.** "Previous layout" goes back instead, also after a reset, until the app closes.
- **A layout stays as it was saved.** Changes in the window do not change it. Saving with its name replaces it.
- **They are in the settings file**, as `layouts`. A gauge of a device that is not there now stays in its layout. A missing key gets
  the value of new settings.

## Consequences

- A new setting of the main window needs a decision whether it belongs in `SavedLayout`.
- An older version forgets the layouts when it saves its settings.
- Layouts cannot be moved to another computer without the settings file.
