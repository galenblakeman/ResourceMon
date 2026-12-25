# 0003: Native Windows collectors beside sysinfo

Status: accepted, 24 December 2026

## Context

`sysinfo` 0.40 covers every target. Its source and its readings on a real Windows 11 machine showed four places where
it answers a different question than a monitor asks:

| Reading | What sysinfo does on Windows | What ResourceMon needs |
| --- | --- | --- |
| GPU use | Adds all engines of all processes, so it can pass 100% | The busiest engine, as Task Manager shows |
| GPU memory in use | Reports the calling process only | The whole adapter |
| Processes it may not open | Reports 0% and 0 bytes | Real values, which Windows gives without opening them |
| Page file in use | Commit charge minus RAM, 0 while the page file is in use | The page file itself |

Its network refresh also took about 16 ms a pass, mostly reading addresses nobody asked for.

## Decision

Keep `sysinfo` for processors, memory, volumes and system facts, and for everything on macOS and Linux. On Windows,
read these natively in `resourcemon-collectors/src/windows`:

- Processes: one `NtQuerySystemInformation(SystemProcessInformation)` call, as WinMon does.
- GPU: performance counters for engines and memory, DXGI for names and sizes.
- Page file: a performance counter.
- Interfaces: `GetIfTable2`.

`windows` and `ntapi` are the versions `sysinfo` already brings in, so no dependency is added.

## Consequences

- A pass on the test machine went from about 25 ms to about 15 ms.
- All unsafe code of the workspace is in that folder. The lint denies it elsewhere and every block states why it is
  sound.
- `NtQuerySystemInformation` is only partly documented. Its layout has been stable since Windows XP, and the reader
  checks every offset against the buffer before using it.
- A missing counter gives an unavailable reading, never a zero.
