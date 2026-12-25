# 0007: One set of answers for the command line and the MCP server

Status: accepted, 24 December 2026

## Context

The owner wants parity with WinMon's app, command line and MCP server. The three must not give different answers.

## Decision

- `resourcemon-monitor` holds what all three share: settings about monitoring, the choice of devices, names and units, capture
  rules, CSV and reports. The app keeps its own settings in the same file and flattens the shared ones into it, so the file
  stays as it was.
- `report` makes every JSON answer. The command line prints it, or text made from it; the MCP server returns it. Amounts are
  in the unit that their name ends with, `null` means unavailable, and `schema_version` goes up with a change that
  breaks readers.
- The command line program is `resourcemon`, as the brief asks. The app is now `resourcemon-desktop`.
- The MCP server uses the official SDK `rmcp` over standard input and output, on one thread. Its tools have WinMon's names
  where they do the same. All only read.
- It collects only while someone asks. The first request starts one sampler for all, and it stops after 30 idle
  seconds.
- Both open the database read-only, beside the app that writes it, and never create or repair it.

## Consequences

- Detailed history is only there if the app runs and "Keep history across restarts" is on. Without it, both say so.
- History can be a minute old, because the app saves once a minute.
- The start time of a process is text in JSON. It is too large for programs that read numbers as `double`.
