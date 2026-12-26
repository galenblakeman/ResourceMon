# 0011: Lists on macOS come from the system's own programs and files

Status: accepted, 26 December 2026.

## Context

macOS had none of the lists Services, Connections and Startup apps. `sysinfo` does not have them. MacMon reads sockets with
native calls and login items with a deprecated one. Here, unsafe code stays in the Windows collectors.

## Decision

- **Connections** come from `lsof`, which prints a format made for programs. It takes about 30 ms.
- **Jobs** are what services are to Windows, and take their place in the app. They come from `launchctl print`, for the user who is
  signed in and for the system. Those of the system have `system/` before their label, because many labels are there twice.
- **Startup apps** are the property lists of launchd, read with the crate `plist`. `launchctl` tells which of them are switched on.
- Each program gets three seconds and a limit for what it prints. Apple does not promise what `launchctl` prints, so any other
  layout means that nothing is known, never a part of the list.

## Consequences

- No unsafe code and no administrator rights. macOS then tells only about the connections of the user's own programs, and little
  about what processes of the system use. The app, the command line and the MCP server say so for connections.
- Apps under Login Items are missing: macOS has no list of them that a program may read without administrator rights, except for a
  deprecated one with the older kind only. The app says so and opens the settings.
- A new macOS can change what `launchctl` prints. Jobs, and whether something is switched on, are then missing until this is adapted.
- Jobs cannot be started or stopped here.
