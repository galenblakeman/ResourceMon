# 0006: Show command lines and user names only on request

Status: accepted by the owner, 24 December 2026

## Context

A command line tells identical processes apart, but it can hold passwords and private paths. WinMon shows it, and the
user name, only when someone opens a process's Properties or copies its details.

## Decision

The same as WinMon. The app reads the command line and the user of one process when the user opens its Properties or
chooses Copy details.

They are never saved: not in history, incidents, captures, CSV files or logs. The command line program and the MCP
server never return them.

The command of a startup app is treated the same: Properties and Copy details show it, and nothing else does.

This is about command lines and user names only. Window titles are still not read.

## Consequences

- They are not part of `ProcessSample`, so that nothing that stores or returns samples can include them by mistake.
- Copied details can contain a secret, and the clipboard is then the user's responsibility.
- A memory file that the user asks for holds everything the process knows, its command line too. The app says so first.
