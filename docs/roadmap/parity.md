# Parity with WinMon

What WinMon does, and where ResourceMon stands, separately for the desktop app, the command line and the MCP server.
Sources: WinMon's `docs/APP.md`, `docs/CLI.md`, `docs/MCP.md` and the names of its 35 MCP tools.

**done** works and has tests. **adapted** does the same job in another way, explained in the last column. **dropped** will
not come. **–** is not started. **n/a** means that WinMon does not have it there either.

A feature counts as finished only when all of this is true. Many answers were compared with WinMon's on one PC, see the
[roadmap](roadmap.md), and on 2026-12-26 the main windows of both were, see [Looks](#looks). The owner reported the time of
using both side by side as complete on 2026-12-27. The other windows were not compared, so none counts yet:

- App, command line and MCP server give the same answer.
- The answer was compared with WinMon's on the same PC.
- CI passes on all six platforms, and the owner has tried it on a Mac and on Linux.

| Feature | App | CLI | MCP | Phase | Notes |
| --- | --- | --- | --- | --- | --- |
| Live CPU, memory, GPU, disk and network readings | done | done | done | B | CLI `status`, `cpu`, `memory`, `gpu`, `disk`, `network`. MCP `get_system_snapshot` |
| Paging, commit and memory in reserve | adapted | adapted | adapted | B | Windows only. Also in the CSV file, with the shared memory of the GPU and the name of its busiest engine. That name is also in the app, in CLI `gpu` and in MCP `get_system_snapshot`. For each process it is in the hint of the GPU column, in Properties, and in the answers of the command line and the MCP server |
| Process list: sort, filter, limit | done | done | done | B | CLI `processes`. MCP `list_processes` |
| Process groups, tree and pins | done | done | n/a | B, D | Pins also in the monitor, apart from those of the app |
| Properties of a process | done | n/a | done | B | MCP `get_process_details`. Command line and user only in the app: [ADR 0006](../adr/0006-command-lines-and-users.md) |
| End a process | done | n/a | n/a | A | |
| Suspend, priority, affinity, efficiency mode, memory dumps | done | n/a | n/a | F | Windows only. In the menu More, Control |
| Signature of a program | done | n/a | done | E | Windows only. In Properties. MCP `get_process_signature`. Without a check whether a certificate was revoked, as that would need the network |
| Charts, gauges, themes and palettes | done | adapted | n/a | A, D | |
| Compact view, tray, shortcut, pop-out monitors | done | n/a | n/a | A | |
| Menus in the title bar | done | n/a | n/a | F | Windows. On Linux a preference, on at first and tried in Xfce on X11, where every second drag was ignored. That is corrected, but not tried again. A Mac keeps its own title, with the version in it, and has the menus at the top of the screen as MacMon does |
| Detailed history, across restarts | done | done | done | B | MCP `get_detailed_history`. The programs of spikes for up to 7 days: [ADR 0017](../adr/0017-programs-of-spikes.md) |
| Longer trends | done | done | done | B | MCP `get_resource_trends`, `get_resource_trend_summary`. The busiest programs of a minute in the app, and in a diagnosis of a past time: [ADR 0018](../adr/0018-programs-by-minute.md) |
| State of the recording | done | done | done | B | MCP `get_recorder_status` |
| Compare periods around a moment | done | done | done | B | CLI `moment`. MCP `compare_around_moment` |
| Saved incidents: list and read | done | done | done | B | MCP `list_incident_bundles`, `read_incident_bundle`. A format of its own. Files keep what Windows wrote down in that time, as kinds of events and names of programs, without the messages that WinMon saves. Files of WinMon bring theirs along, as far as ResourceMon knows the kind |
| Compare two incidents | n/a | done | done | D | In WinMon's app only through Ask AI. CLI `compare`. MCP `compare_incident_bundles` |
| Record an incident, watch for one | adapted | done | done | D | App: automatic captures. CLI `record`, `capture`. MCP `record_incident`, `start_`, `stop_incident_watch`, `get_incident_watch_status`. They watch what the rules of the app can, but only addresses that the user entered there, and give them a number |
| Capture rules and alerts | adapted | adapted | adapted | B | MCP `get_capture_rules`. Services, addresses and one program's network on Windows only. A program's network needs the service of ResourceMon |
| Tracing which program used a disk during an incident | adapted | adapted | adapted | F | Windows only. Tested through the installed service with a known amount. The background service counts it all the time, where WinMon does it for eight seconds after a disk rule, as administrator. App: History, "Disk use by program". CLI `disk`, `moment`, `incident`. MCP `get_system_snapshot`, `compare_around_moment` |
| Text reports of captures | dropped | n/a | dropped | | MCP `list_capture_reports`, `read_capture_report`. Incident files hold the same |
| CSV export | done | done | n/a | B | Also of services, connections and usage: in the app now or as kept, on the command line as they are now |
| Measure for a while, recent live history | done | done | done | D | CLI `sample`. MCP `sample_performance`, `get_performance_history` |
| Interactive terminal monitor | n/a | adapted | n/a | D | CLI `watch`: five tabs and 30 minutes of history. It remembers its settings and pins, and a pinned program that has ended stays in the list |
| Diagnosis of a symptom | n/a | done | done | D, E | CLI `diagnose`. MCP `diagnose_system`. Slow, freeze and crash; the last two on Windows only. It adds what addresses answered, without judging it |
| Services | done | done | done | C | Windows, the jobs of launchd on macOS, and Linux, where the list is called Jobs as in LnxMon. On Linux without the services of the user and the queue of systemd, which LnxMon has. MCP `list_services`. Private memory, as in WinMon. Pins in the app, and the last two minutes, every five seconds; WinMon keeps every second |
| Start, stop and restart a service | done | n/a | n/a | C | Windows and Linux, in the menu More of a service. Asks for administrator rights only when the system needs them. Not tried with a real service on Linux |
| Connections, owner of a port | done | done | done | C | On macOS only of the user's own programs. Pins in the app, and the last two minutes, every five seconds; WinMon keeps up to ten. MCP `get_network_connections`, `get_port_owner` |
| Usage by app, now and over days | done | done | done | C | By whole hours. MCP `get_usage`, `get_usage_history`, which also does the job of `get_rolling_usage` |
| Slow memory growth of a process | done | done | done | F | Windows only, with WinMon's rule. WinMon has it only in the app. CLI `memory-growth`. MCP `get_memory_growth` |
| Startup apps, start at sign-in | done | done | done | C | Windows, macOS without Login Items, and the autostart folders on Linux. MCP `get_startup_apps`. Starting at sign-in is a preference of the app |
| Network traffic by app | done | done | done | E | Needs the optional service, and was tested with it: 160 MiB sent at a known speed. Not compared with WinMon's, whose service had missed some traffic then. Column Network. CLI `processes --sort network`. MCP: in `list_processes` and `get_usage_history`, for WinMon's `get_process_network_traffic` and `get_background_app_traffic` |
| Temperatures, fans, disk health | adapted | adapted | adapted | E | GPU, disks and disk health on Windows without a service. CPU temperature needs the service and the PawnIO driver there. A chart of the temperatures, Fahrenheit, GPU power, CPU power (with the service), the performance limit, and rules for both limits. Fans, temperatures and voltages of MSI boards with a Nuvoton NCT668x (with the service); fans and temperatures of boards with an NCT6779 or NCT679x, not tried on a real one; no chips of other makers yet, and no hotspot of a GPU. On Apple silicon the processor, GPU and built-in disk. MCP `get_system_snapshot`, for WinMon's `get_live_resource_health` |
| Hardware info | done | done | done | E | Windows; elsewhere only what the readings have. CLI `hardware`, and `F5` in the monitor. MCP `get_hardware_info`. No serial numbers and no temperatures |
| Reliability, crashes, system events | done | done | done | E | Windows only. CLI `crashes`, `reliability`. MCP `list_crashes`, `get_system_events`. The History window lists and marks the events of the recording. Incident files keep them |
| Network probes | adapted | done | done | E | Windows only, off at first. In the trends of the network and in detailed history. CLI `network-reliability`. MCP `get_network_reliability`. In capture rules and in the diagnosis |
| Recording while the app is closed | done | done | done | E | Needs the optional service. Trends, usage and the last hour in detail were read from its history alone. It recorded ten hours of a night without a gap. It has saved the least memory of 434 processes in each of 13 hours, also across an update of the service. It takes 14 to tell growth |
| Guide, setup of MCP clients | adapted | done | n/a | F | The server adds itself to Claude Code, Codex, LM Studio and Jan: "AI agents" in Preferences, CLI `mcp add`, and a choice in the installer for Windows. [One guide](../guide.md), and WinMon's six tours, both under Help in the app. They show the chart and the list that a step is about, and then put back what was there. As in WinMon, they go on by themselves until someone uses the window. They open the History window for the steps about it. A card lets you try a gauge style, the time for the peak, and a capture rule for practice, and asks at the end whether the gauges should stay so. On Windows a button on the card reads them aloud with the voices of Windows |
| 10 languages | done | n/a | n/a | F | Those of WinMon. Translated by a model and not checked by a speaker. Files, the command line and the MCP server stay in English |
| Installers | adapted | adapted | adapted | F | One package with all programs: Windows installer, Debian package, Mac app. Built by the workflow "Packages" on 2026-12-26 for all six systems. The Windows and Debian packages were installed, run and removed there, and the Windows installers and Mac apps signed. 8.0.0 was the first published version, and 8.3.1 is the newest. The app of 8.0.0 for x64 Linux started from the archive in Ubuntu 24.04 under Wayland; under X11 it ends at once without `libxkbcommon-x11`, which the Debian package asks for. The owner installed the one for Windows on a real computer; the Debian package and the Mac app were not tried on one. `packaging/manifests.sh` writes the files for WinGet and Homebrew. Homebrew has 8.3.1 in the owner's tap; 8.1.0 was sent to WinGet and waits for approval |
| Updates | adapted | adapted | n/a | F | Windows and the Mac install; on Linux the app opens the page. CLI `update`. The MCP server is updated with the others. 8.0.0 found 8.1.0 on Windows and Linux, and 8.3.0 on Linux. 8.3.0 found 8.3.1 on Windows. 8.3.0 kept the settings and history of 8.1.0. The owner reported on 2026-12-27 that the updater installed 8.3.1 over 8.3.0 on Windows. On a Mac that was not tried, as 8.3.1 is the first version that can. See [ADR 0010](../adr/0010-packages-and-updates.md) |
| Import of WinMon's data | done | done | adapted | F | Incidents only, with their Windows events and disk traces. App: Open incident. CLI `import`. MCP reads them. No history. The one real file at hand has neither, so both were tested with made-up files |
| Hardware tests | done | n/a | n/a | F | CPU and GPU load, memory, disk and network speed. The GPU part is for Windows only, with a moving picture of its work. The network with M-Lab or Cloudflare. The owner confirmed the test with M-Lab |
| Ask AI | adapted | n/a | n/a | F | Seven providers, as in WinMon. A recording from the panel waits for the user, lasts up to five minutes and has no condition of its own; a suggested rule does that. Its limit and duration can be changed before it is turned on. Local models get 14 of the tools, with services, connections and incidents among them. Earlier chats keep their readings and charts, up to 2 MB for each chat. The automatic tests use stand-in servers. The owner confirmed it with a real provider; which of the seven was not noted |

## Looks

On 2026-12-26 the main windows of both apps were photographed at one size, in the dark theme and at the same time. For WinMon
that was the list Processes; its other lists were compared with the pictures in its documentation. The twelve themes with
names were compared with WinMon's own pictures of them, and light at 600 points. The colors of the other windows are from its code.
Preferences, the performance tests, Hardware Info, Memory growth, the guide, the shortcuts and About were photographed in
Slate, Light, Copper, Candy and Porcelain, and compared with WinMon's code and its pictures of Preferences. In the other
nine themes they were photographed, but not compared with pictures of WinMon. The side bars were too dark in the themes with glass, which
is corrected. Not looked at: these windows with a picture behind the main window.

| Area | WinMon | ResourceMon | Decision |
| --- | --- | --- | --- |
| Names in Top processes | Product names, and how many other programs there are | The same names, and how many other processes. A program that ended before the app started keeps its file name | match, new |
| Program usage chart | None | Bands from the processor, memory, disks and GPU to the busiest programs, up to ten if the chart is tall enough, on average over the time shown. The share of a disk is estimated from the I/O of each program, which does not tell the disk, so several disks are one bar with the level of the busiest one. With the background service also the network, as a part of the speed of its link | new |
| Names of protected programs | Known, such as Desktop Window Manager | The same, asked of Windows without opening the process | match, new |
| GPU gauge | Clock and temperature | The same. The memory shows there only without a clock, and always among the details. `status` has both | match, new |
| Temperature in Focus | A thin line with its own scale on the right, for CPU, disks and GPU (`CpuGraph.Temperature.cs`) | The same, with WinMon's color for it in each palette. The hint tells it too. Its scale follows at once, WinMon's shrinks in steps | match, new |
| Hardware Info | Sections that open, the first one open, with a summary; when it was read; Refresh, Copy, Close (`HardwareInfoWindow.xaml`) | The same | match |
| Memory growth | A window of its own with the text; Copy details, Close (`MemoryGrowthText.cs`) | The same | match |
| Performance tests | Pages at the left with their state; choices, tables and charts before a test (`PerformanceTestsWindow.xaml`) | The same layout, durations, providers and consents, and WinMon's ring at the start of the graphics test. The scores cannot be compared with WinMon's | adapted |
| Tools and Help | Hardware Info, Memory growth, Performance tests; Guided tour with six topics, Guide, Keyboard shortcuts, About (`MainWindow.xaml`) | The same order. Ask AI is no longer under Tools, only above the chart and on its key | match, new |
| Processor time without a process | "0.5% unattributed", above the list | At the end of the counts, over the same five seconds as the list | match, new |
| Pause, and the chevron of the chart | A drawing in the button; the chevron points up | The same. The areas of Top processes have edges too | match, new |
| Height of rows | 36 points | 40 points | keep ours: easier to hit |
| Network in Processes | Only in Connections | A column of its own | keep ours |
| GPU use of a process without any | "—" | "0.0%". Windows lists only processes that use a GPU, so the others use none | keep ours |
| Network among the details | Received in this session | The same. The hint also has what was sent, and both since the adapter started. The CLI and the MCP server give only the latter, as they have no session | match, new |
| Space left of the charts | As wide as the widest label of the scale (`CpuGraph.Plot`) | The same, also in Longer trends and the performance tests | match, new |
| Labels in Focus | In the color of the resource, Temperature in its own; the kernel's share is a filled band, dedicated GPU memory a dotted line (`CpuGraph.FocusDetails.cs`) | The same. The Temperature chart also has a short line before each name | match, new |
| State of a service | Accent color while it runs, quiet otherwise (`ServicesView.xaml:318`) | The same, and the badge with it in the bar below | match, new |
| Lines between rows | A thin line below each row of its lists, no shading (`ProcessRow.cs`, `ServicesView.xaml`) | The same, also in the tables of History, answers and capture rules. The line below a selected service, connection or usage row has the accent color | match, new |
| Pinned rows | Above the others on the color of a header, then a line "Ranked by CPU"; how many are pinned, and the unattributed processor time, beside the title of the first column (`ProcessesView.xaml.cs`, `ServicesView.xaml.cs`, `ConnectionsView.xaml.cs`) | The same in Processes, Services and Connections; in the tree, a pinned program leaves the branch it is in. Without room, the unattributed time is in the hint of the other note. Usage and Startup apps have no pins in either app. A pinned program without a process stays in the list of processes as "Not running"; WinMon keeps the one process that was pinned | adapted, new |
| Filters of the lists | "Sort by" in Processes, Services, Connections and Usage; the status of startup apps and "Windows tasks (n)" | The same. Our "Sort by" offers every column and the name | match, new |
| Bar below a list | Buttons with icons for Properties, Copy details and More | The same. "End process…" is only under More, as the user asked, although WinMon also has it on the bar of Processes. In a narrow window, the buttons show only the icon | match, new |
| History in rows | In Processes, of what the list is sorted by, in the color of that resource, on one scale for all rows; CPU for a name. Always CPU in Services, and traffic in Connections (`ProcessGraphData.cs`) | The same, also for "Network" | match, new |
| Long charts | More readings than pixels: a line along the highest of every two pixels, and a pale band down to the lowest (`CpuGraph.cs`) | The same limit, line and band | match, new |
| Guide window | A side bar with common tasks and a reference, numbered steps, and a button that leads there (`GuideWindow.xaml`) | The same, with more topics. A step has the drawing of the button that it names first. In all 10 languages, translated by a model and not checked by a speaker | adapted, new |
| Keyboard shortcuts | A window with groups, the keys at the right in a frame, and where to change the global one (`KeyboardShortcutsWindow.xaml`) | The same, with a few more keys. It opens in the compact view too | match, new |
| Colors of dialogs and footers | Dialogs and the footer of Preferences like the window; bars and tables of the performance tests like a button; Save only with a colored border | The same | match, new |
| Choices beside each other | The chosen one is filled, in a color of its own for each theme (`RangeChip` in `App.xaml`) | The same colors, also for the range of the chart | match, new |
| Bars | The bars below the chart, with the filters and of the selected process look like section headers | The same. The last one has no reflection | match, new |
| Names of lists that are not chosen | Brighter in four themes (`ThemeFinishes.cs`) | As bright as is needed to read them in every theme, which a test checks | match, new |
| Frost | A pale blue theme with blurred glass | Removed, as Light looks nearly the same. Settings with Frost open with Light | keep ours |
| Designs of themes | All themes have one font, one shape of corners and one gauge | The named themes have designs of their own: corners, a gauge, a font, glowing lines, dots instead of a grid or names at the ends of the lines. Light and Dark, and so System, only have round buttons with a tint. In all of them gauges change color from 85% and 95%. Any gauge can be chosen in every theme | keep ours |
| Colors of themes | Copper and Gunmetal have the CPU color as accent, Candy a mint choice, Dark a gray one, Cool tech a dark blue network | Accents of their own, raspberry, light gray, and a light blue that is easier to read. The empty part of gauges is darker in Copper, Evergreen, Prism and Wildberry, the chart of Copper is a warm black, the bars of Candy are a paler pink, and Porcelain has the palette Ocean, because three browns of Earth tones look alike | keep ours |
| Other windows | Their title and background have the surface color of the theme (`WindowTheme.cs`) | The same on Windows 11. Elsewhere the system draws the title | match, new |

## Interaction

How the two apps behave when they are used, compared on 2026-12-25. Every WinMon entry is **from code**, in `src/WinMon`:
WinMon was not looked at while it ran. **match** follows WinMon and has a test unless the row says otherwise. **keep ours** says why.

| Area | WinMon | ResourceMon | Decision |
| --- | --- | --- | --- |
| History key | F7 (`MainWindow.xaml`) | F7, and Ctrl+H as before, but not on a Mac, where Command+H hides the app. Keep on top has no key any more | match |
| Change list | Ctrl+Tab, Ctrl+Shift+Tab (`MainWindow.xaml`) | The same, and it opens a collapsed list | match |
| Search | Ctrl+F reveals the list, Esc clears before it returns to live (`MainWindow.ActivityPanel.cs`) | The same. One text for all lists, and a row of its own in a narrow window | match |
| Enter, double-click | Properties (`ConnectionsView.xaml.cs`, `ServicesView.xaml.cs`) | The same in every list | match |
| Process menu | Show in Connections, Show in Usage (`ProcessRow.cs`) | The same. Filters that would hide the program are cleared | match |
| Menus of the other lists | Pop-out monitor (`MainWindow.PopOutMonitor.cs`), Ask AI (`ServicesView.xaml.cs:706`) | The same. A service pops out as the process that runs it | match |
| More | Does not repeat the buttons beside it (`ServicesView.xaml.cs:718`) | The same in the lists after Processes | match |
| Action bar | Collapses, remembered for all lists (`ACTION-DRAWER.md`) | The same | match |
| Frozen program | "Not responding" (`ProcessRow.cs`) | The same | match |
| Order and filters of lists | Remembered (`MonitorPreferences.cs`) | The same. What was searched for is not | match |
| Startup filter | All, enabled, disabled, unknown; no "Top" there (`StartupAppsView.xaml:22`, `MainWindow.ActivityPanel.cs:93`) | The same | match |
| Narrow lists | Columns get narrower | The last ones are left out, never the one sorted by. Readings stay whole | keep ours |
| Chart keys | Home, End, arrows, Ctrl+arrows between marks (`CpuGraph.cs:1253`) | The same, in History too | match |
| Chart choices | Range and series for each view and each Focus resource (`MonitorPreferences.cs`) | The same. A reset is under Appearance | match |
| Click on a mark | Selects its moment (`CpuGraph.cs`) | The same | match |
| History files | Ctrl+S, Ctrl+O (`FlightRecorderWindow.xaml:11`) | The same | match |
| History tabs | Detailed, trends, incidents, reliability; only the buttons that apply (`FlightRecorderWindow.xaml:125`) | The same | match |
| Longer trends | Range and minute are kept, else the newest is selected (`FlightRecorderWindow.xaml.cs:584`) | The same | match |
| Events in History | Read when it opens, listed beside the tables (`FlightRecorderWindow.xaml.cs:1108`) | Read when it opens. A tab of their own, which fits narrow windows | match |
| Starts and stops in History | Processes that started and ended since the reading before (`FlightRecorderWindow.xaml.cs:392`) | The same, at most ten of each by name. Kept in saved readings and incident files since 8.3.1, and taken over from WinMon's incidents. CLI `moment` and `incident`, MCP `get_performance_history` and what answers about a moment | adapted |
| Copy readings | Resources, the processes that the list shows, and the connections of the busiest programs with their traffic (`MainWindow.Snapshot.cs:30`) | Resources, the busiest programs, and how many connections each program had in the last two minutes, with what it received and sent then if the background service counts it | match |
| User in Properties | Account, session and whether it is elevated; versions of the file and the product (`Monitoring/ProcessDetailsSnapshot.cs:136`) | The same. The version of the file shows where it differs | match |
| Another resource in History | Jumps to its peak | Keeps the moment, so that resources can be compared at it | keep ours |
| Save an incident | A dialog of its own | The dialog of the system, with less to learn | keep ours |
| Preferences keys | Ctrl+Tab changes the section, Enter saves (`SettingsWindow.cs:1062`, `:1558`) | The same | match |
| Preferences again | Opens at the last section; the key brings an open one forward (`MainWindow.xaml.cs:1011`) | The same. Coming forward was tried in the running app | match |
| Wrong entries | Saving is refused, with the reason (`SettingsWindow.cs:1613`) | The same for addresses, disks, a model and an unsaved key. Not for a missing key | match |
| Dialogs | Focus on the safe button, Esc closes (`MessageDialog.cs:36`) | The same. Resetting Usage asks first | match |
| Second start | Brings the running window forward (`App.xaml.cs:232`) | The same for copies with the same settings file. Windows only | match |
| Window position | Restored if it is on a screen (`MainWindow.xaml.cs:219`) | The same. Windows only | match |
| Place of the other windows | Over the app; Performance Tests in the middle of the screen | All over the app when they open, and whole on its screen. Wayland decides for itself. Pop-out charts as before | adapted |
| About, licenses | A window of its own, a list of components, "Open logs folder" (`Controls/AboutWindow.xaml`) | The same. The list comes from Cargo. Only packages contain the full texts, and copies built from source say so | match |
| Logs | Five files of 2 MB, repeated entries counted (`Diagnostics/DiagnosticLog.cs`) | The same for the app, beside the settings. The other programs write to the terminal | match |
| Order of the processes | By a reading, always highest first (`ProcessRanking.cs`) | The same: a second click changes nothing. Also by name, from A to Z | match |
| Pop-out monitor | F8 pauses, the time is shown (`PopOutMonitorWindow.xaml.cs:219`) | The same | match |
| Number of pop-outs | No limit found | 8. The oldest closes, because everything that grows has a limit | keep ours |
| Rows at first | Top 5 | All, as the list scrolls | keep ours |
| Gauges | Take the focus and show a tooltip (`MainWindow.Gauges.cs:136`) | No stop for Tab: six more stops would only repeat what the strip below shows | keep ours |
| Ask AI key | Saved with the settings | Saved at once by its own button. Preferences does not close over a typed key | keep ours |
| Pins | For one run of a process, or for a program | By name, which survives a restart of the program. Decided by the owner | keep ours |
| Past moment | Some actions still work on programs that run | All are off, as another program may have the number by then. Decided by the owner | keep ours |
| Connections | Columns and a graph for traffic over 1, 5 or 30 minutes or since the start, "App only", and a hint how to count traffic (`ConnectionsView.xaml.cs`) | The same. The time that was observed is told instead of "≈" | match |
| Traffic of 12 hours to 7 days | In Connections, from its service (`ConnectionsView.xaml.cs:252`) | In Connections too, from what the app and the service saved; also the column "Network" in Usage | done |
| Copy usage | In the menu | Export CSV, and Copy details for a row | keep ours |
| Copy traffic history | In the menu of Connections, with bytes for each address (`RowHistoryText.cs`) | The same, with the number of connections for each address, as only the traffic of whole programs is counted | match |
| Services | Several in one process can be expanded, and a CPU graph in each row (`ServicesView.xaml:140`, `:256`) | The same, also with Left and Right | match |
| Service that is changing | Says so in its row (`ServicesView.xaml.cs:641`) | The same, and other changes wait | match |
| Usage | "App only" and a field for the date (`UsageView.xaml:34`) | The same, and Earlier and Later. The date is typed, without a calendar to click | match |
| Startup load | Column "Observed load" (`StartupLoad.cs`) | The same. Only the app can tell, as it must run from the start; the command line cannot | match |
| Capture rule from a row | In the menu (`ServicesView.xaml.cs:706`) | The same. It fills in the form in Preferences and turns captures on there; Save decides | match |
| Help on columns | Tooltips say what a number means (`UsageView.xaml.cs:294`) | The same | match |
| Title bar and menus | Name, version, then the menus, also in the compact view. Compact and Keep on top are in View (`MainWindow.xaml`) | The same, in the title color of the theme (`ThemeFinishes.cs`), closer to the color of headers where the menus would be hard to read. On Linux the app draws a line around the window, as the desktop draws none. Its other windows there have a title and a line of the app too, tried in Xfce on X11. The compact window grows while a menu is open, as menus cannot leave it here | match |
| Details of the gauges | Three rows, pulled open by a handle | The same rows. Without a fan or watts: processes, threads, or the power of the GPU in percent. On Linux the rows of LnxMon (`MainWindow.Meters.cs`), without the fan and watts of NVIDIA cards. On a Mac the rows of MacMon (`GaugeDetailReadings.cs`), without choosing a fan for the GPU | match |
| Chart list and header | Focus by resource in the list; History, Auto captures, Ask AI and a chevron (`MainWindow.xaml`) | The same. Only the drawings show in a narrow window. Ask AI shows only while it is on | match |
| Preferences | Order, two columns, check boxes, tabs of Appearance (`Preferences/SettingsWindow.cs`) | The same, with the tabs of Automatic captures, On and Off in the list of pages, and a button beside what it clears. One page about the background service stands for three of WinMon, and "Celsius" for limits stays | match |
| History buttons | A drawing on each (`FlightRecorderWindow.cs`) | The same | match |
| First latency address | 8.8.8.8 | The same, filled in when recording is turned on. Nothing is asked before Save | match |
| Recommended models | Haiku and GPT mini, first in the list (`AiSettingsSection.xaml.cs`) | The same names | match |
| Ask AI panel | Cards with drawings, the readings used and the tokens under each answer; History, New chat (`AskAiPanel.xaml`) | The same. The model is chosen in Preferences, where the approval menu leads. Copy, Retry, and buttons to History and Processes as in WinMon. Up to three charts come below an answer by themselves, with their readings under View data; in WinMon the model chooses which. Retry reads again instead of using the readings of the first try. The owner chose to keep both as they are here | keep ours |
| Ask AI footer | Approval, suggestions by topic, Ask AI (`Ai/AiPromptSuggestions.cs`) | The same, with the 27 suggestions that need no blank filled in. A suggestion is added to a draft instead of asking to replace it | adapted |
| Capture folder, shortcut in use | Buttons for the folder; a conflict is told while recording (`AutoCaptureSection.cs:141`, `SettingsWindow.cs:983`) | The same. The other programs use the chosen folder too | match |

Seen in the running ResourceMon with real readings, at 600, 700, 900 and 1,300 to 1,400 points: the lists and their keys,
search, History, Preferences, the Startup filter, a second start and the window position. Screen readers: on 2026-12-26 the names that Windows gives them were read from the running app. All windows but the main one, pop-out monitors among them, were
empty, which is corrected, see [ADR 0013](../adr/0013-patched-eframe.md). Everything that takes keys in the windows seen has a name.
A row of a list is one item with its readings, as in WinMon, and can be selected by a screen reader. Since
2026-12-27 it can open and close the drop-down lists too. What is selected, a paused chart
and messages are announced when they change, and nothing is while no one does anything. Nobody has listened to Narrator yet.

## Command line

How the two command line programs behave, compared on 2026-12-25 by running both on one PC: WinMon 7.1.0 (`1b83b658`) and
ResourceMon 7.1.0 with the changes that were not committed then. The monitors were driven with keys in a console of 60, 80,
100 and 120 columns. Only read in the guide, help or code of WinMon, and not tried: starting and installing its service,
recording history from its monitor, other history files, its commands for settings, apps only outside Processes, and
sorting Connections. **match** and **keep ours** mean the same as above. **gap** means that WinMon does something useful
that is missing here. There are none left: those that lost data, hid traffic or left out something without saying so were
closed on the same day, and the other nine on 2026-12-26. These nine come first. They were tried in consoles of 80 and 130
columns and with the real service, except `background install` and `background remove`, which need an administrator.

| Area | WinMon | ResourceMon | Decision |
| --- | --- | --- | --- |
| Traffic as a command | `traffic`, and `history export --kind traffic` | `traffic`, with the same orders and the same 20 seconds. `export --kind usage` has received and sent by program, by whole hours | match |
| Service for traffic | `network start`, `network install` | `background` tells its state, `background install` installs, updates or starts it, and `background remove` removes it. Windows asks for permission | match |
| Esc while searching | Goes back to the search before | The same | match |
| Apps only | In Processes, Connections and Usage | The same, and each list remembers its own choice | match |
| Which disk and adapter | Named in the monitor | The same. The other disks of the app come too where there is room: a panel each from 144 columns, or a line each below 120 columns from 25 rows | match, more |
| Scale of the small charts | Told below each, such as "60s, 0–100%" | In the frame below each, such as "24s, 0–100%" | match |
| History without the app | `watch --keep-history`, `--record-trends`, in files of its own | `watch --record`, in the history of the app. The preferences of the app choose what is kept. Refused while the app records, so that nothing counts twice | adapted |
| Another history file | `--file` for history, trends and usage | `--file` for `history`, `moment`, `trends`, `usage-history` and `export`. Times count back from the newest reading in it | match |
| A minute back | Alt+Left, Alt+Right | The same, and `{` and `}` | match |
| Ctrl+C while an incident is recorded | `incident watch` saves what it has, and ends with code 130 | `capture` saves it too, and ends with code 0, as after its time. A second Ctrl+C ends it at once, without saving, with code 130 | match |
| Traffic by program in the monitor | Connections: receive and send, now and added up over 1, 5 or 30 minutes or since the start (`R`), and sorted by them | Connections: the same with the background service, with `U` for the time and `1` to `6` for the order | match |
| No service for traffic | Says so, and which command helps | A line below the list says so, in `processes`, `status`, `usage` and the monitor, and that `resourcemon background` helps | match |
| Filters in the monitor | A line shows the state of each: apps only, pinned only, grouped, Top | A line above the list has the key and state of each, and the line below the list says what they left out, such as "14 of 481 processes, only apps" | match |
| Nothing found in the monitor | "No matching processes." | "Nothing matches the search. Esc clears it.", or "Nothing to show." if something else leaves all out | match |
| Keys at the bottom, 80 columns | All fit | Those that fit, with `?` and `Q` first | match |
| Look of the monitor | Tabs at the top, filters between the meters and the list, keys in brackets and cyan, the selected row marked and dark blue | The same, with a light blue row | match |
| Columns that do not fit | Left and Right scroll to them, and a hint says so | The same since 8.3.1. The sorted column always stays, and in the tree Left and Right close and open a branch where they can. Enter still shows every column of a row | match |
| Sorting Connections | By traffic, TCP or UDP | The same. The same key again goes back to the number of connections | match |
| Saved settings of the monitor | `settings show`, `set`, `reset` | `watch --reset` | keep ours |
| Keys for Top and Tree | `T` is Top. There is no tree | `T` is Tree, `M` is Top | keep ours |
| Tabs, sorting, search, pins, pause, details, `[` and `]`, quit | F1 to F5, digits, `/`, `P`, `N`, Space, Enter, `Q` | The same | match |
| Details of a process | Path, start and product too | Parent, children and whether it responds instead | keep ours |
| Smallest terminal | 80 × 20, with 4 rows of processes | 60 × 14. At 80 × 20 there are 9 rows | keep ours |
| Paused | "PAUSED" | Also the time, and how long ago that was | keep ours |
| Names | Of the product, such as Google Chrome | Of the file, such as chrome.exe, as everywhere in ResourceMon | keep ours |
| JSON | `--format json` for each command | `--json` for all. Both have a version of the format and null for what is missing | keep ours |
| Text that is redirected | Frames in the code page of the console, wrapped at 80 columns | Plain columns in UTF-8 | keep ours |
| `trends` as text | A row for each minute: 2,886 lines for a day | About 20 rows, and a summary | keep ours |
| Wrong arguments | Code 1, and the whole help | Code 2, the values that are possible, and a guess for a mistyped command | keep ours |
| Output of `watch` redirected | Refused, with the command to use instead | The same | match |
| Services, crashes, hardware | | The same five largest services with the same private memory within 1%, the same five groups of failures, the same parts | match |
| Only here | | Tree, `diagnose`, `compare`, `port`, `startup`, `reliability`, `network-reliability`, `memory-growth`, `sample`, `rules`, `recorder` | keep ours |

Compared on 2026-12-27 with both apps recording on one PC: `moment` found the same peak at the same second as
`history investigate`. It compares 5 readings before, during and after, where WinMon takes 10. `export` of the same 12 minutes had nearly
the same readings. "Automatic" is the busiest network adapter of each reading, where WinMon had the virtual one of Windows, so
traffic of virtual machines counts here. In `trends` of a day, 1,439 minutes were in both, and the averages of memory, disk and GPU
were equal to two decimals; CPU was 9.05% and 8.82%. WinMon keeps no average of temperatures, but the peaks agree.

Not compared with WinMon's: installing an update; colors by eye; macOS and Linux.

## MCP server

How the two servers behave, compared on 2026-12-25 by calling both on one PC: WinMon 7.1.0 (`1b83b658`) and the branch
`mcp-parity`. Of WinMon's 35 tools, 29 are here under the same name. Two are only here: `compare_around_moment` and
`get_memory_growth`. WinMon's tools that ask for approval first were only read in its code and guide, not called: those for
incidents, recording, addresses and serial numbers. **match** and **keep ours** mean the same as above.

| Area | WinMon | ResourceMon | Decision |
| --- | --- | --- | --- |
| Live health | `get_live_resource_health` | `get_system_snapshot` has all of it but the clock of the GPU | keep ours |
| Traffic by program | `get_process_network_traffic`, `get_background_app_traffic` | `list_processes`, `get_usage` and `get_usage_history`, each sorted by `network` | keep ours |
| Traffic that is unknown | State of the service, and when to ask again | `traffic_note` says why, and when to ask again | match |
| Usage of 12 or 24 hours | `get_rolling_usage` | `get_usage_history` with `hours`, up to 35 days | keep ours |
| Text reports of captures | `list_capture_reports`, `read_capture_report` | There are no such files | keep ours |
| Intervals of a measurement | `outputIntervalSeconds`, always | `interval_seconds`, only when asked, as the answer gets long | match |
| Private memory in a measurement, start of a process, connections of one process, coverage of the last hour | Yes | The same | match |
| Diagnosis of a past time | Readings, captures, minutes, then the logs of Windows | The same. Of the captures only those in the folder of the app; another file with `file` | match |
| Diagnosis without names | `includeNames` | `include_names`. Versions and codes stay, as in WinMon | match |
| One program in history | By name, or one run of a process | By name, as history keeps programs and not processes. Only the eight busiest for each resource are kept | keep ours |
| Trends | Also CPU limit, GPU heat limit and CPU fan | The same, the limits as the share of the time | match |
| Starts and stops of processes in incidents | Yes | The same since 8.3.1, at most ten of each by name for a reading | match |
| Approval | A dialog of Windows before addresses, serial numbers, incidents and recording | The client asks. See [ADR 0007](../adr/0007-command-line-and-mcp-server.md) | keep ours |
| Serial numbers, labels of volumes | After approval | Never | keep ours |
| Recording that waits for a limit | `record_incident` with `threshold` | `start_incident_watch` with `max_captures` 1 | keep ours |
| Other history files | `filePath` | Only the history of the app. Incidents can be anywhere on a local drive | keep ours |
| Too long answers | Cut off, and marked | Refused, with the advice to ask for less | keep ours |
| Setup | The installer registers it with Claude Code and Codex. A plugin for Claude Code | One command for each, in the [guide](../guide.md) | keep ours |

The start and the private memory of one service were the same in both. The new trends were read live, but no saved minutes
of them were seen yet, because the app that was running then was an older one.
