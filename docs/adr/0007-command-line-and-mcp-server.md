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
  where they do the same. All only read, but for two that save incidents: see below.
- It collects only while someone asks. The first request starts one sampler for all, and it stops after 30 idle
  seconds.
- Both open the database read-only, beside the app that writes it, and never create or repair it.

## Addition, 24 December 2026: incidents and the monitor

- `record_incident` and `start_incident_watch` write files, because the owner wants WinMon's tools. They are marked as writing,
  their descriptions tell the agent to ask first, and they only create new `.rmincident` files, on a local drive. One watch and
  one recording run at a time, for at most an hour and five minutes. Files that someone asked for are never deleted.
- The monitor in the terminal uses `ratatui` with `crossterm`. Both are maintained and work on all three systems. Drawing it by
  hand would mean writing what they do about widths, colors and old Windows consoles.
- `diagnose` compares readings with the limits that capture rules have at first, and lists the programs that used most. It says
  what was busy, not why.
- For crashes and freezes it adds what the logs of Windows say, and what else happened within five minutes. Network addresses
  that the user chose are numbered in answers.
- A watch can ping an address, but only one that the user entered in the app. An agent can so never choose where something
  is sent, and learns only the number of the address.

## Addition, 25 December 2026: no approval of its own

- WinMon's server shows a dialog of Windows before it tells addresses or what is in an incident, and before it records. This
  server does not. The client asks its user, and the descriptions tell the agent to ask before addresses and
  recording. A dialog would exist on Windows only,
  and would interrupt each such call.
- The risk: a client that allows everything can get addresses and incidents without anyone noticing. Command lines, users,
  paths and serial numbers are therefore in no answer.
- `diagnose_system` can leave out the names of apps, modules and devices, for a report that is passed on.

## Addition, 27 December 2026: adding itself to Claude Code and Codex

- There is still one package. WinMon has an installer for the MCP server alone, which also adds the server to these agents. The owner
  wants only the second: in Preferences, with `resourcemon mcp add`, and as an unticked choice of the installer for Windows.
- ResourceMon only reads the agents' settings. Their own commands, `claude mcp` and `codex mcp`, change them, because the format is
  theirs. Without the command nothing is changed. On Windows it is also looked for in their desktop apps, at places that are
  not documented and can move.
- The entry is ours only if it starts the server beside the program that asks. Another one is never replaced or removed.
- The uninstaller for Windows removes our entry, because the agent would otherwise look for a server that is gone. A silent update
  does not add it again.

## Addition, 30 December 2026: LM Studio, Jan and Unsloth

- LM Studio and Jan have no command that adds a server, so ResourceMon changes their files: `mcp.json`, which LM Studio's guide
  tells people to edit, and Jan's `mcp_config.json`. Both hold the common `mcpServers`. Only our entry changes, the file is
  replaced in one step, and one that cannot be understood stays as it is.
- An open Jan keeps its servers in memory and would write them over ours, so the page asks to restart it.
- Unsloth keeps its servers in a database of its own, with commands encrypted, and lets no other program add one. The page copies
  the setup, which its own window takes when it is pasted. It cannot tell whether that was done, and the uninstaller cannot undo it.
- Ollama does not use MCP servers by itself.

## Addition, 30 December 2026: recent readings that were saved

- `get_performance_history` and `compare_recent_performance` read only what this server had collected itself, so a client that had just
  connected got an error or nothing. Where the server has no readings, they now take the saved ones, of the app or of its
  background service.
- Both tell the `source`, which is `collected_by_this_server`, `saved_by_app` (also for those of the background service) or both, and
  `coverage_percent`. Under 95% a note says that a part is missing, and why.
- Without any readings both are an error that says why and names the tools to try next. `compare_recent_performance` gave empty values
  before. Other fields stay, so `schema_version` stays too.

## Addition, 30 December 2026: arithmetic in the answers

- Models add, subtract and convert wrongly, so the answers have the results. All fields are new and none has another name, so
  `schema_version` stays.
- Processes have `program_totals` for each listed program that runs more than once, over all its processes. A total is `null` if the
  reading of one process is missing. Usage has `io_gib`, `received_gib` and `sent_gib`. Network reliability has
  `timeout_percent`.
- A trend summary that reaches until now has `now`, `now_minus_average` and `now_minus_peak`. Recent history has `last_minus_average` and
  `last_minus_peak`. The `trends` command of the command line reads only the saved history, so its summary lacks the present.
- Filters take several names with commas or bars between them, also in the app and the command line. Before, such a filter found
  nothing, which looked as if the programs had not run.

## Consequences

- Detailed history is only there if the app runs and "Keep history across restarts" is on. Without it, both say so.
- History can be a minute old, because the app saves once a minute.
- The start time of a process is text in JSON. It is too large for programs that read numbers as `double`.
