# Architecture

```mermaid
flowchart LR
    OS[Operating system] --> C[SystemCollector<br>resourcemon-collectors]
    C -->|Snapshot| S[Sampler thread<br>resourcemon-core]
    S -->|queue of 16| A[App<br>resourcemon-desktop]
    S -.->|repaint request| A
    A --> H[History<br>bounded]
    A --> D[Dashboard, History and Preferences]
    A -->|queue of 64| T[Storage thread<br>resourcemon-storage]
    T --> F[(history.db)]
```

**Collecting.** `Collector::collect` returns a `Snapshot`: system readings, processes and fixed facts about the
machine. `SystemCollector` is the real one; tests use scripted ones. It is created on the sampling thread, because
opening counters takes about 0.3 s and must not delay the window.

**Sampling.** `Sampler` owns one thread. It collects, puts the snapshot in a queue of 16, asks for a repaint and waits.
If the reader stops reading, new snapshots are dropped and counted, so memory cannot grow. Changing the interval or
closing the app interrupts the wait at once. If the collector panics, the app says that collection stopped.

**Showing.** Before each frame the app moves waiting snapshots into `History`, which is limited by time (30 minutes by
default, 1 hour at most) and by count (7,200). This also happens while the window is minimized, when nothing is drawn.
Of processes, history keeps the busiest programs of each sample, at most 48, and the sum of the others. While the chart
is paused, the samples it shows are kept beyond the time limit, but not beyond the count. egui draws a frame when a snapshot
arrives or on input, and otherwise the app sleeps.

**Windows.** The main window is WinMon's dashboard: gauges, one chart and the activity panel. `Devices` decides which
disk, network interface and GPU stand for each resource. Preferences is a second window in the same process; it edits a
copy of the settings, which the app takes over on Save. Each pop-out monitor is a window too, at most eight, with its own
history of one process or program. When the main window hides in the notification area, readings go on and nothing is
drawn, unless one of the other windows is open.

**The lists beside the processes** (services, connections, startup apps) are read on a thread of their own, and only while someone
looks at them. They are not part of a snapshot or of history. Usage is different: `UsageMeter` adds up every sample, also
while its list is hidden.

**Saving.** `Keeper` hands these to the storage thread: finished one-minute averages, the busiest programs of each finished minute, once a minute what each program
used in the present hour, once a minute the new samples if the user wants history to survive a restart, and the finished minutes of network probes if they are on. The thread owns the SQLite connection, so the window never waits
for the disk. If the disk does not answer, the queue fills and new work is dropped and reported. See
[ADR 0005](../adr/0005-saved-history.md).

**The background service** is optional and only for Windows. It publishes traffic and disk use by process and the processor's temperature on
a pipe, which `SystemCollector` reads in each pass, and it records trends and usage with the same `Recorder` as the app. Whoever
reads history gets both files as one. See [ADR 0008](../adr/0008-background-service.md).

**Memory growth** needs the least private memory of each process and hour. The app looks once a minute, hands a finished
hour to the storage thread and asks it which processes grew. The command line and the MCP server ask the same of the file.

**Read on request.** Event logs, hardware facts and signatures take up to a second, so each is read on a thread of its own when someone
opens its view. **Network probes** also have their own thread, which exists only while they are on.

**Rules.** `Captures` checks each sample against the rules, also while the window is hidden. A rule that holds long enough
is noted, announced if wanted, and written as an incident file 15 seconds later on a thread of its own.

**The History window** works on a frozen copy of the recording, so that nothing moves while someone looks. An opened
incident takes the place of that copy.

**Outside the window.** `Tray` has the icon and the shortcut that works everywhere. Their events come through a channel
and are handled before the next frame. File dialogs run on a thread of their own, except on macOS, which only allows
them on the main thread.

**Charts** are drawn directly, without a chart library, so that they can look like WinMon's. They reduce long histories to about the number of pixels, keeping the lowest and highest value of each step so
that spikes stay visible.

**Processes** are identified by PID and start time. A reused PID is therefore a new process, and a selection follows
its process when rows move. Only visible rows are drawn. The files of new programs are read on the sampling thread, at
most 12 in a pass, so icons can follow a moment later.

**Settings** are a TOML file, written to a temporary file and then renamed. A file that cannot be read is kept as
`settings.invalid.toml` and reported in the window, and the app starts with defaults. If only some values are unknown,
such as a theme of a newer version, only those get their defaults, and `settings.invalid.toml` is a copy.

## The other programs

`resourcemon-monitor` holds what the three programs share. Its `report` makes every JSON answer; see
[ADR 0007](../adr/0007-command-line-and-mcp-server.md).

**The command line** calls `collect` twice for a reading of now, a second apart, because rates need two passes. For the past it
opens the database read-only. Text output is made from the same answer that `--json` prints. Control characters in names
are replaced, so that a program's name cannot change the terminal.

**The monitor** (`resourcemon watch`) has a `Sampler` like the app, draws only after a new sample or a key, and makes its
rows from the same answers as the other commands. `Recent` keeps what it and the MCP server remember: 30 and 5 minutes.

**The MCP server** starts one `Sampler` with the first request about now, and stops it after 30 idle seconds. Requests are
handled on one thread. A request is at most 1 MiB and an answer 256 KiB.
