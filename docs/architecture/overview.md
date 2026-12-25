# Architecture

```mermaid
flowchart LR
    OS[Operating system] --> C[SystemCollector<br>resourcemon-collectors]
    C -->|Snapshot| S[Sampler thread<br>resourcemon-core]
    S -->|queue of 16| A[App<br>resourcemon-desktop]
    S -.->|repaint request| A
    A --> H[History<br>bounded]
    A --> D[Dashboard and Preferences]
```

**Collecting.** `Collector::collect` returns a `Snapshot`: system readings, processes and fixed facts about the
machine. `SystemCollector` is the real one; tests use scripted ones. It is created on the sampling thread, because
opening counters takes about 0.3 s and must not delay the window.

**Sampling.** `Sampler` owns one thread. It collects, puts the snapshot in a queue of 16, asks for a repaint and waits.
If the reader stops reading, new snapshots are dropped and counted, so memory cannot grow. Changing the interval or
closing the app interrupts the wait at once. If the collector panics, the app says that collection stopped.

**Showing.** Before each frame the app moves waiting snapshots into `History`, which is limited by time (30 minutes by
default, 1 hour at most) and by count (7,200). This also happens while the window is minimized, when nothing is drawn.
Of processes, history keeps the busiest programs of each sample, at most 40, and the sum of the others. While the chart
is paused, the samples it shows are kept beyond the time limit, but not beyond the count. egui draws a frame when a snapshot
arrives or on input, and otherwise the app sleeps.

**Windows.** The main window is WinMon's dashboard: gauges, one chart and the activity panel. `Devices` decides which
disk, network interface and GPU stand for each resource. Preferences is a second window in the same process; it edits a
copy of the settings, which the app takes over on Save. Each pop-out monitor is a window too, at most eight, with its own
history of one process or program. When the main window hides in the notification area, readings go on and nothing is
drawn, unless one of the other windows is open.

**Outside the window.** `Tray` has the icon and the shortcut that works everywhere. Their events come through a channel
and are handled before the next frame. File dialogs run on a thread of their own, except on macOS, which only allows
them on the main thread.

**Charts** are drawn directly, without a chart library, so that they can look like WinMon's. They reduce long histories to about the number of pixels, keeping the lowest and highest value of each step so
that spikes stay visible.

**Processes** are identified by PID and start time. A reused PID is therefore a new process, and a selection follows
its process when rows move. Only visible rows are drawn. The files of new programs are read on the sampling thread, at
most 12 in a pass, so icons can follow a moment later.

**Settings** are a TOML file, written to a temporary file and then renamed. A file that cannot be read is kept as
`settings.invalid.toml` and reported in the window, and the app starts with defaults.

## Adding a client

The CLI, MCP server and storage will depend on `resourcemon-core` and `resourcemon-collectors`, not on the desktop. A
one-off reading calls `collect` twice, because rates need two passes. A long-running client uses `Sampler`.
