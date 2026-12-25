# Security and dependency review

Reviewed on 24 December 2026 for version 0.1.0.

| Risk | Finding |
| --- | --- |
| Privileges | None requested. Protected Windows processes are read through a call that any user may make. |
| Network | The app opens no connection. |
| Files | Reads and writes one settings file, at a path from the system or from `RESOURCEMON_SETTINGS`. Nothing in the window accepts a path. |
| Ending processes | Only after a question that lists every process. The start time is checked on the open handle, so that a reused ID cannot end another program. |
| Private data | Process names are shown and kept in memory for the latest snapshot. Command lines, users and window titles are not read. Program paths, which can contain a user name, stay in memory and are shown only in Properties and in copied details. The names of pinned programs are saved with the settings. Logs contain counter names and errors, not process names. |
| Unsafe code | Only in `resourcemon-collectors/src/windows`, denied elsewhere by a lint. Six parts: performance counters, DXGI, the interface table, the process list, program files with their icons and windows, and ending a process. Sizes and pointers from Windows are checked against the buffer, and corrupt input is tested. |
| Overflow | Counter differences use checked arithmetic, and sizes from Windows have upper limits. |
| Unlimited growth | The queue holds 16 snapshots and history 7,200. Device and process tables drop entries that disappear. Memory was flat over a ten-minute run. |
| Races and deadlocks | One producer, one channel, no lock held while collecting or drawing. Shutdown during a long wait is tested. |
| Invalid values | Not-a-number and infinite values are dropped or sorted last; percentages are limited to 0–100. |
| Bad settings file | Values are checked, and an unreadable file is kept and reported. |

SQL injection and malformed MCP requests do not apply until those parts exist.

## Dependencies

`cargo audit` found no known vulnerability among 413 crates in `Cargo.lock`, which covers all platforms and tests. The
Windows program uses 157.

Four crates are marked unmaintained, all on Linux only. None has a known vulnerability. Each has a replacement, but the
libraries that bring them in have not switched yet:

| Crate | Used for | Replacement | Waiting for |
| --- | --- | --- | --- |
| `zvariant`, `zvariant_derive`, `zbus_names` | Screen reader support | `zbus` 6, which absorbed them | `accesskit_unix`, still on `zbus` 5 |
| `ttf-parser` | Window title on GNOME with Wayland | `skrifa` | `winit`, whose 0.30 version uses an older `sctk-adwaita` |

`deny.toml` lists them with reasons, so any new one fails CI. Remove an entry when its library has switched.

Licences are permissive, except one crate under MPL-2.0, which only asks that changes to its own files are shared. The
bundled fonts use the OFL and the Ubuntu font licence. A release must include these notices.

ResourceMon itself uses the MIT licence, as WinMon does.
