# Security and dependency review

Reviewed on 24 December 2026 for version 0.1.0.

| Risk | Finding |
| --- | --- |
| Privileges | None requested, but for the optional service (below) and for services that the user starts or stops. Protected Windows processes are read through a call that any user may make. |
| Network | A released copy asks GitHub once a day for a new version, and again after an hour if that failed. This can be turned off. Nothing else by default. The network test sends and receives meaningless data with M-Lab or Cloudflare, which see the internet address. M-Lab also publishes it with the results. The test starts only after the user ticks what the chosen provider does with the address, and each provider needs its own yes, which is not saved. M-Lab names its servers in an answer of at most 64 KiB; only encrypted addresses with the expected paths are used, messages are at most 16 MiB, and a direction ends after 13 seconds. If the user turns on "Record network latency", one of at most three addresses that the user entered gets a ping every 5 seconds, and its name is looked up. The addresses stay in the app and its files: the command line and MCP server give numbers instead. Checking a signature uses no network. |
| Files | Reads and writes one settings file, at a path from the system or from `RESOURCEMON_SETTINGS`. Beside it are the history database, the folder of captures and the folder of logs: at most five files of 2 MiB. Other files are only those chosen in the system's own dialogs: a palette file of at most 1 MiB, CSV and incident files, and a picture of at most 100 MiB and 20,000 pixels a side. The picture is stored again as a new JPEG beside the settings, without its metadata. Only names made by the app are loaded or deleted there. |
| Shortcut | One combination of at least two modifier keys and one other key, asked from the system. The app does not see other keys pressed elsewhere. |
| Saved history | On by default: averages for each minute, without program names, for 7 days, and what each program used, for 35 days. Off by default: detailed samples of the last hour, and automatic captures. Both name the busiest programs, and the processes that started and ended. Turning the first off deletes it, and both kinds can be cleared in Preferences. Deleted data is also removed from the free parts of the database. Incident files are not encrypted; the menu that saves them says that they name programs. Incident files on Windows also keep the crashes, errors, updates and shutdowns of their time, with names and versions of programs, but no messages or paths. |
| Changes to Windows | All on request: the app ends processes, changes how they run (below), starts and stops services, and adds itself to or removes itself from what starts for this user at sign-in. |
| Untrusted incident files | At most 64 MiB packed, 256 MiB unpacked, 1 MiB for each line and 7,200 samples. Damaged and cut files are tested. Incidents of WinMon: 16 MiB packed, 64 MiB unpacked, and then the same checks. |
| SQL injection | All values are bound parameters. No text from a program or file becomes part of a statement. |
| Formulas in CSV files | A name that starts with `=`, `+`, `-` or `@` gets an apostrophe in front, so that a spreadsheet does not run it. |
| Damaged database | It is renamed to `history.invalid.db`, reported, and a new one starts. A second copy of the program does not write to it. On Linux and macOS, a second copy does not save settings and chats either, and says so. |
| Ending processes | Only after a question that lists every process. The start time is checked on the open handle, so that a reused ID cannot end another program. |
| Suspending and other controls | Windows only, for one process at a time, after the same checks. ResourceMon itself, processes that Windows depends on and the one that draws the screen are refused. Nothing outlasts the process. The app asks before it closes while a process that it suspended still stands still; after a crash of the app such a process stays suspended. |
| Services | Stopping asks first. The start time of the process that runs the service is checked just before. A copy of the program without a window does it, and asks Windows for administrator rights only if it is refused without them. The window never has those rights. On Linux `systemctl` asks systemd, and the desktop asks for a password. Descriptions that `systemd-run` makes from a command line are replaced by the name of the service. |
| Background service | Optional, Windows only, runs as the system account without most special rights. It accepts no requests: others can only read its pipe, and only the user who installed it. Readers check that the pipe belongs to the service, and the size and form of what they get. Its folder can be changed only by administrators, so nobody can swap its program. The program that is copied there is the one beside the app; it is not signed yet. |
| Ask AI | Off by default. Questions, the chat and allowed readings go to the chosen provider, over the system's TLS or only to this computer. Readings for an online provider are shown first unless the user turns that off. Keys are in the system's store for passwords. Answers are shown as text without links or pictures, so that text hidden in the name of a program cannot make the app fetch anything. The model has only the reading tools of the MCP server, and one that saves an incident on this computer, which asks the user each time. Chats and the readings that they used stay on this computer in plain files until the user deletes the chat. See [ADR 0009](../adr/0009-ask-ai.md). |
| Performance tests | They end at a chosen temperature, when the sensor for it is lost, when readings stay away for more than 4 seconds, or when the user stops them. The drive test writes one temporary file that the system deletes when it closes. The encryption of the network test is that of the system. |
| Memory files | Written only where the user says, after a warning that they can hold passwords. They are the only files with command lines in them. A file that was not finished is deleted. |
| Private data | Process names are shown and kept in memory for the latest snapshot. Window titles are not read. The command line and user of one process are read when someone opens its Properties or copies its details, and are never saved, logged or returned by the other programs. Program paths, which can contain a user name, stay in memory and are shown only in Properties and in copied details. The names of pinned programs are saved with the settings. Logs contain the app's own warnings and errors, with counter names but not process names; entries of libraries are left out, and the user's folder is written as `~`. The app sends them nowhere. |
| Connections and startup apps | Addresses are part of an answer only when a client asks for them. Commands of startup apps stay in the window, because they can hold private paths. |
| Event logs | Read only when asked. Of each event only its time, kind, source and number are kept, and for a failed app its name, version, module and code. Messages, paths and users are not read. Nothing is saved, except with a chat of Ask AI that used them. |
| Hardware | Serial numbers and hardware addresses are not read. |
| Saved usage | The names of programs with their totals by the hour, for 35 days, on this computer only. On by default as in WinMon; a preference turns it off, and another deletes it. |
| Saved memory lows | For memory growth: the number, the start time and the lowest memory of running processes by the hour, for 7 days, without names. Follows the preference for usage. |
| Unsafe code | Only in `resourcemon-collectors/src/windows`, denied elsewhere by a lint. Twenty-four parts: the title bar, performance counters, DXGI with the sensors of graphics cards, drive temperatures and health, the interface table, the connection tables, the service list, starting and stopping services, the Task Scheduler, the process list, the processor's rated speed, program files with their icons and windows, ending a process, changing how one runs and writing its memory, high contrast, notifications, bringing the window to the front, the event logs, hardware facts over WMI, signatures, pings, the background service, the load on graphics adapters, and keeping the computer awake during a test. Sizes and pointers from Windows are checked against the buffer, and corrupt input is tested. |
| Overflow | Counter differences use checked arithmetic, and sizes from Windows have upper limits. |
| Unlimited growth | The queue holds 16 snapshots and history 7,200. The database holds at most 256 MiB, and 200 automatic captures are kept. Device and process tables drop entries that disappear. Memory was flat over a ten-minute run. |
| Races and deadlocks | One producer, one channel, no lock held while collecting or drawing. Shutdown during a long wait is tested. |
| Invalid values | Not-a-number and infinite values are dropped or sorted last; percentages are limited to 0–100. |
| Bad settings file | Values are checked, and an unreadable file is kept and reported. |

Beside the app:

| Risk | What is done |
| --- | --- |
| Malformed MCP requests | Unknown fields, wrong types and values out of range are refused, and tested with raw requests. A line is at most 1 MiB. The server goes on after each. |
| Large answers | Every list has a limit, and an answer is at most 256 KiB. |
| Paths from an MCP client | Only incident files, by name in the app's folder or by an absolute path on a local drive. Network and device paths are refused, because Windows would sign in to that computer. |
| Text that instructs an AI agent | Names of processes and programs come from other software. The server tells clients to treat them as data. |
| Private data | Answers have no command lines, users or program paths. They do name running programs, and an MCP client passes them to its model. The server does not ask before it tells addresses or incidents; that is up to the client. |
| Changes | Two MCP tools write: new incident files on a local drive, never in place of another. They need no approval by this program, so the client should ask. The others only read. The command line writes only incidents and the file that `export` names, and replaces that one only with `--force`. |
| Long work | One recording and one watch at a time, at most four samples, each with a limit of time. A watch stops after its number of captures. |
| Text in the terminal | Control characters in names are replaced, in the monitor too. |

## Dependencies

`cargo audit` found no known vulnerability among 512 crates in `Cargo.lock`, which covers all platforms and tests. The
Windows app uses 181.

Four crates are marked unmaintained, all on Linux only. None has a known vulnerability. Each has a replacement, but the
libraries that bring them in have not switched yet:

| Crate | Used for | Replacement | Waiting for |
| --- | --- | --- | --- |
| `zvariant`, `zvariant_derive`, `zbus_names` | Screen reader support | `zbus` 6, which absorbed them | `accesskit_unix`, still on `zbus` 5 |
| `ttf-parser` | Window title on GNOME with Wayland | `skrifa` | `winit`, whose 0.30 version uses an older `sctk-adwaita` |

`deny.toml` lists them with reasons, so any new one fails CI. Remove an entry when its library has switched.

Licences are permissive or public domain, except one crate under MPL-2.0, which only asks that changes to its own files are shared. The
bundled fonts use the OFL and the Ubuntu font licence. The packages include all notices in `THIRD-PARTY.html`.

ResourceMon itself uses the MIT licence, as WinMon does. One file, `board.rs` of the background service, is adapted from others and
stays under MPL-2.0: anyone who passes on a changed version of that file must share it. The three PawnIO modules are LGPL-2.1.

That file reads the monitoring chip of the main board with system rights. Its only writes choose which register to read. It never sets
a fan or anything else, takes turns with other monitoring tools, and gives up while the board's firmware is using the chip.
