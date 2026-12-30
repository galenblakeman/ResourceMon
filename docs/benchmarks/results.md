# Measurements

24 December 2026, version 0.1.0, release build. Windows 11 Pro 26300, Ryzen 9 9950X3D (32 logical processors), 128 GB,
RTX 5080 (driver 610.88) and an integrated AMD GPU, about 550 processes, 5 volumes. One machine, in normal use.

## Desktop

| Target | Result | Met |
| --- | --- | --- |
| Idle memory under 100 MB | first version: 82–92 MB private, 86–96 MB working set. After stage 5: 98 MB with a short history, 100.5 MB after ten minutes with the default one. Now: 100.2 MB after 140 seconds | **barely missed** |
| The same, on the first start after a build or driver change | about 128 MB private | **no** |
| Average CPU under 1% | 0.04–0.06% of the machine, or 1.3–1.8% of one processor | yes, as a share of the machine |
| Start under 2 s | first frame 0.22 s, first readings 0.51 s | yes |
| Frame rate follows activity | 2 frames a second for one snapshot a second, none when minimized. Since 27 December 2026 one frame for each snapshot | yes |

Start times are the median of five. The program had run before, so its files were cached; a start straight after
booting was not measured.

Ten minutes, 1-second sampling, 5-minute history, three copies side by side:

| Window | CPU ms/s | Working set MB | Private MB | Change in last 5 min | Frames/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| Overview | 15.4 | 95.6 | 92.1 | -1.5 MB | 2.0 |
| Processes | 17.6 | 92.9 | 87.7 | +0.9 MB | 2.0 |
| Minimized | 12.9 | 86.3 | 82.1 | +0.4 MB | 0 |

The table above is from the first version, which had pages. The dashboard that replaced them, measured for 15 seconds on
the same day, used 13 ms/s and 82 MB, and 134 MB on the first start after a build. Each further window of the
application, such as Preferences, adds 5 to 9 MB.

The process list with icons, small charts and more columns, measured for 25 seconds: 17.5 ms/s and 95 MB, against 15 ms/s and
85 MB for the version before it on the same day. With 5,000 processes, sorting and drawing takes 1.1 ms a frame in groups,
1.3 ms one by one and 2.2 ms as a tree.

With the window extras, over nine minutes with 30 minutes of history: 94 MB after one minute, then 97–98 MB without
further growth. That is close to the target. The program's own data is under 9 MB of it. A background picture adds
about 36 MB, so with one the target is missed. Hidden in the notification area, the window draws no frames.

With saved history, trends and capture rules (stage 5), ten minutes each:

| Copy | After 1 min | After 9–10 min | CPU ms/s |
| --- | ---: | ---: | ---: |
| 2 minutes of history, default settings | 95.6 MB | 98.1 MB | 15–17 |
| 2 minutes of history, history saved and one rule on | 96.1 MB | 98.2 MB | 16–19 |
| 30 minutes of history, trends off | 96.6 MB | **100.5 MB** | not recorded |
| 30 minutes of history, history saved and one rule on | 96.0 MB | **100.6 MB** | not recorded |

Saving and rules cost nothing measurable, and neither does the new build beside the one before it (15–18 against 17–19 ms/s).
With a short history memory levels off after about seven minutes. With the default 30 minutes it passes the
target slightly after nine minutes, and was still rising by about 0.3 MB a minute because the history was not full
yet. A run until it is full has not been made.

When several copies start within seconds of each other, the third and later ones used about 50 MB more, whatever their
settings. Started one at a time, the same settings used 88–93 MB. The likely cause is the graphics driver, as below.

The History window, with the largest recording (7,200 samples with 40 programs each): it opens in 5 ms, draws a frame in 2.3 ms, and compares
the periods around another moment in 7 ms. Ten minutes of saved history and trends took 0.5 MB on disk.

Runs longer than ten minutes have not been made.

### Where it goes

- **Processor time** is almost all sampling: the minimized window uses 12.9 ms/s. Listing processes takes 8–11 ms of a
  pass, about 15 ms in total.
- **Drawing** is cheap. With the largest history (7,200 samples) and 5,000 processes, preparing a frame took 0.43 ms for
  the overview and 0.35 ms for the process table. This excludes the graphics driver.
- **Memory** is mostly the graphics driver and fonts. When NVIDIA's driver has no cached shaders for the program it
  compiles them and keeps about 50 MB until the program ends. Three fresh copies of the program each used 128–129 MB on
  the first start and 74–76 MB on the next three.

### Threads that come and go

Measured on 30 December 2026 with NVIDIA driver 610.88. Its OpenGL library, `nvoglv64.dll`, reserves memory whenever a thread
starts in the program, and does not give all of it back when the thread ends.

| What ran | Growth of the driver's memory |
| --- | --- |
| Version 8.5.0 in use, 21:00 to 07:00 | 157 MB an hour in total, up to 2.1 GB |
| Before, default settings, 45 minutes | 55 MB an hour |
| Before, minimized, 10 minutes | 62 MB an hour |
| After, minimized, 10 minutes | 3 MB an hour |
| Before, window shown, 5 minutes | 64 MB an hour, and 196 MB with the list of connections open |
| After, window shown, 5 minutes | 10 MB an hour, and 9 MB with that list open |
| 200 more empty threads within a minute | 14 MB |
| The sampling alone, without a window, 9 minutes | none: 13 to 14 MB in total |

It did not depend on drawing, vertical sync, the theme or the length of history. So work that returns must keep its thread, as
`Task` in `background.rs` does. An open list would explain why the installed copy grew faster than most test copies, but what it showed that night is not
known. The first minutes after a start add a little by themselves, so the shorter runs show more growth. The new version has not
run for hours yet. The list of startup apps still starts a thread every 30 seconds while it is shown, because of COM.

### What was changed because of measurements

- Interfaces are read natively: about 14 ms less in each pass. See
  [ADR 0003](../adr/0003-native-windows-collectors.md).
- Volume lists and capacity are read every 10 seconds, activity in every pass.

## Instrument dashboards

Version 8.4.0, release build, Windows 11 build 26300 on a Ryzen 9 9950X3D and RTX 5080. Each run opened one
1100 × 640 dashboard with the activity panel collapsed, 1-second collection and the 2-minute chart range.
After seven seconds of warmup, Windows process and per-process GPU counters were sampled 16 times at one-second
intervals. GPU engine use is the mean sum of the process's engine percentages. Frame counts came from application
trace events. Orbital was measured before and after the new themes and averaged.

| View | CPU ms/s | Working set MiB | Private MiB | GPU engine % | GPU dedicated MiB | Frames/s |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Orbital | 33.79 | 110.20 | 97.20 | 0.0194 | 20.29 | 1.62 |
| Synapse | 44.77 | 114.19 | 100.73 | 0.0512 | 20.30 | 4.02 |
| Reactor | 42.87 | 112.76 | 100.94 | 0.0548 | 21.80 | 4.15 |
| Synapse, motion off | 31.43 | 112.32 | 100.16 | 0.0179 | 21.80 | 1.52 |
| Reactor, motion off | 36.17 | 108.67 | 95.63 | 0.0183 | 20.29 | 1.52 |

Focus events were sent to the test window without moving keyboard focus. Windows reset that state partway through
the first pass, so the averages for the moving views include both active animation and sample-driven drawing.
Disabling motion brought both views back to the ordinary frame rate.

A second pass renewed test focus between counter samples to keep animation active. It used ten samples per window.

| View | CPU ms/s | Working set MiB | GPU engine % | Frames/s |
| --- | ---: | ---: | ---: | ---: |
| Orbital | 40.99 | 109.76 | 0.0197 | 1.94 |
| Synapse | 48.72 | 113.76 | 0.1166 | 8.96 |
| Reactor | 47.25 | 111.20 | 0.1168 | 8.88 |
| Synapse, minimized | 27.47 | 109.54 | 0.0000 | 0.00 |
| Reactor, minimized | 30.49 | 107.51 | 0.0000 | 0.00 |

With motion active, Synapse and Reactor used an extra 7.73 and 6.26 ms of CPU time per second, respectively.
GPU engine use increased by about 0.10 percentage points. Both stopped drawing when minimized and continued
collecting readings. These short runs describe one Windows machine.

Reactor got larger history charts after these runs. The builds before and after that change ran together for 35 seconds,
without focus and so without motion, and used 30–33 and 31–34 ms/s of CPU time, with Orbital at 34 in both.

## Gauge styles

Version 8.4.0, Windows release build, Ryzen 9 9950X3D and GeForce RTX 5080. Each view ran in a separate 1100 × 640 window
with the activity panel collapsed, a 1-second collection interval, and the 2-minute chart range. Both use the
same theme and chart.

After seven seconds of warmup, 12 samples were taken around one second apart. CPU is process time per second of elapsed
time, working set is the mean, and GPU use is the mean sum of the process's GPU engine counters. Frame counts come from
application trace events.

| View | CPU ms/s | Working set MiB | GPU engine % | Frames/s |
| --- | ---: | ---: | ---: | ---: |
| Porcelain | 30.09 | 111.24 | 0.0618 | 1.39 |
| Porcelain with Prism lens | 26.87 | 110.08 | 0.0379 | 1.31 |

Both drew at the ordinary sample-driven rate. Each row is one short run on the same machine, so small differences can
vary with the workload. Prism lens was measured before it was redrawn on 29 December 2026.

## Compared with WinMon

### Version 0.1.0

WinMon 7.1.0 was already running, with its window open, for 24 minutes. Its counters were read for 60 seconds during
the ten-minute run above.

| | ResourceMon overview | WinMon window |
| --- | ---: | ---: |
| CPU ms/s | 15.4 | 41.4 |
| Private memory MB | 92 | 476 |
| Working set MB | 96 | 626 |

The method and machine are the same, but the work is not. WinMon also keeps long history, per-app network traffic,
sensors and incident capture, and its settings were left as the owner has them. WinMon's own records list 53–415 MB
private for different builds and workloads. The numbers show that ResourceMon starts from a low base. They do not show
that it would stay there with the same features.

### Version 8.0.0

26 December 2026: ResourceMon 8.0.0 and WinMon 7.1 (`1b83b658`), both built from source, on the PC described at the top
with about 575 processes. For memory and processor time, both windows had the same size, new settings and a reading each
second, and all copies ran at the same time for 60 seconds after a warm-up of 30 to 60 seconds. "Busy" is a run while
another program was compiling: 32% of the processor in use, against 5% in the quiet one. Memory is from the quiet run.
Startup was measured in turn, with 12 to 23% in use.

| Desktop | ResourceMon | WinMon |
| --- | ---: | ---: |
| Start to a visible window, median of 6 | 0.34 s | 1.11 s |
| Private memory MB, window open | 105 | 177 |
| Private memory MB, minimized | 104 | 132 |
| CPU ms/s, window open, quiet | 25.4 | 29.4 |
| CPU ms/s, window open, busy | 29.8 | 50.3 |
| CPU ms/s, minimized, quiet | 22.9 | 23.9 |
| CPU ms/s, minimized, busy | 24.9 | 31.7 |
| Program file MB | 27 | 310 as installed, with its services |

| Installed background services, quiet | ResourceMon | WinMon, three services |
| --- | ---: | ---: |
| Private memory MB | 31 | 401 |
| CPU ms/s | 9.5 | 17.4 |

| Command line, median | ResourceMon | WinMon |
| --- | ---: | ---: |
| `--version` | 32 ms | 81 ms |
| Resources and busiest processes | 1.40 s | 1.67 s |
| Services | 1.49 s | 1.68 s |
| Crashes of 30 days | 147 ms | 165 ms |
| Hardware | 0.56 s | 0.60 s |

| MCP server | ResourceMon | WinMon |
| --- | ---: | ---: |
| Ready after the start | 28 ms | 259 ms |
| First live answer | 1.37 s | 1.15 s |
| `list_processes`, later answers | 0.6 ms | 0.9 ms |
| `get_system_snapshot`, later answers | 0.5 ms | 0.3 ms |
| CPU ms/s while asked | 27.1 | 89.3 |
| Private memory MB while sampling | 14.1 | 45.9 |
| Private memory MB at rest | 9.6 | 40.3 |

- `hardware` first took 1.62 s here, because it waited for a second reading that only rates need. The table has the time
  after that was changed (`3b60651`), measured again beside WinMon.
- At 105 MB the app is above its limit of 100 MB, and its memory was still rising slightly after two minutes.
- WinMon allows one copy, and the owner's was in use. So its window was opened by its own `WinMon.Performance`, whose
  start is not quite that of the app. A start straight after booting was not measured.
- The copy in use had run for two days with the owner's settings: 635 MB and 67.6 ms/s. ResourceMon has not been measured
  for that long, or with full history here, so the two cannot be compared.

## Collectors on Linux

Ubuntu 24.04 in WSL 2, 24 processes: open 20 ms, one pass 2.1 ms (median of 5). During a disk write test the last
reading was 261 MB/s, and the kernel's own counter averaged 236 MB/s over the run.

27 December 2026, Ubuntu 26.04 under X11 through xrdp, 16 logical processors, about 430 processes. Without a graphics driver, the
processor also draws (llvmpipe). Release builds before and after two changes, side by side for 30 seconds with default settings:

| | Before | After |
| --- | ---: | ---: |
| One pass, median of 10 | 27.6 ms | 17.8 ms |
| Sampling thread, CPU ms/s | 27.9 | 18.4 |
| Whole app, CPU ms/s | 98 | 65 |
| Frames for 30 readings | 73 | 44 |

- Processes are read from `/proc` directly. `sysinfo` also read `status` of each, the slowest of these files, and `statm` was read
  twice.
- A reading asks for one frame. egui draws two when it is asked for one at once.
- With a graphics card the second change saves less. That was not measured.

## Command line and MCP server

Measured on the same Windows PC with release builds, on 24 December 2026.

| MCP server | Private MB | Working set MB |
| --- | --- | --- |
| Started, nothing asked yet | 1.9 | 10.3 |
| While it samples for a client | 11.8 | 27.2 |
| After the last request, sampler stopped | 8.2 | 24.3 |

The target is 25 MB when idle, which it meets by both counts. It is ready 23 ms after the start. The first live answer
takes 1.4 s, because rates need two readings, and others 0 to 4 ms. The first request reads about 460 processes.

Readings were compared with WinMon 7 on the same PC, two to three seconds apart. Memory in use was the same to 0.01%, the
GPU memory to 0.05%, and the six largest processes had the same order, with memory, threads and handles equal or nearly
so. Processor and disk use differed as much as they change in that time. WinMon chose the virtual switch as the network
adapter where ResourceMon chose the Ethernet port behind it; both carry the same traffic.

Moving code into a shared crate did not change the app: 89 MB private for the build before and after, started alone and
in turn. The first start of the new file used 142 MB, as every new build does.

## Lists beside the processes

On Windows, 24 December 2026, with 332 services and 79 startup entries.

| Reading | Time | How often while the list is open |
| --- | --- | --- |
| Connections | 0.6 ms | each sample |
| Services | 90 ms at first, then 2 ms | each sample; how they start is read again after a minute |
| Startup apps | 290 ms | every 30 seconds |

With one of these lists open the app used 11 to 20 ms of processor time per second and 90 to 95 MB, the same as with the
processes. The first run of a new program file with the startup apps used 148 MB, as noted for other first runs above; two
more runs did not.

The MCP server with all 17 tools: 2.1 MB private memory before the first request, 14.2 MB while sampling, 9.6 MB after it stops.

With phase D, on the same day: the MCP server used 14.5 MB while sampling and 11.3 MB after it, of which 5 minutes of history
are a part. The monitor in the terminal used 9.4 ms of processor time per second and 12.0 MB private memory in its first 20
seconds. It was not measured with its full 30 minutes of history.

With phase E and 30 tools, on the same day: 2.6 MB before the first request, 11.6 MB while sampling, 14.0 MB after each new tool
was used once, 14.6 MB after 20 more requests, and 11.3 MB at rest. Reading 30 days of event logs takes 0.1 seconds, the
hardware 0.3 seconds, and a signature from 10 milliseconds to 0.3 seconds, by the size of the file.

With phase F, on 25 December 2026: the app used 13 to 17 ms of processor time per second and 88 to 93 MB of private memory.
Saving an hour of 500 processes takes 17 ms and finding growth in 7 days of them 6 ms, once an hour, on the storage thread.
The MCP server has 31 tools. It used 2.6 MB before the first request, at most 14.3 MB, and 9.9 MB at rest.

With power and limits of processor and graphics card, on the same day: the app used 94.9 MB, the MCP server at most 14.1 MB
and 10.7 MB at rest. Reading watts from NVIDIA's library instead added 19 MB to the MCP server, so it was left out.

With the lists of the last two minutes, on the same day, beside the build before it and after a first start of each: 96.7 MB
after 30 seconds and 103.9 MB after 140, against 95.4 and 99.4 MB, and 22.9 ms of processor time per second against 20.9.
So the app passes its limit of 100 MB by 4 MB once those lists are full. About 540 processes and 400 connections were open. Reading
the services takes 19 ms and the connections 0.6 ms, every five seconds.

Later that day, each started alone after a first start: 102.1 MB private memory after 140 seconds, and 100.2 MB since the two
font files of Windows are mapped instead of read into memory. Both used 18 to 23 ms of processor time per second and closed
in 0.1 seconds. In both, memory was still rising by about 1.4 MB in the last 20 seconds. Moving the pointer over the window
draws frames as fast as the screen shows them, so a run in which that happened was not counted.

## Method

`scripts/profile.ps1` starts its own copies with temporary settings, reads process counters once a second and closes
them. Startup and frame counts come from trace events in the program. AGENTS.md lists the other commands. Close other
programs first, and compare only results from the same machine.
