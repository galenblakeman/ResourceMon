# 0005: Save history in SQLite, and incidents as files

Status: accepted, 24 December 2026

## Context

Stage 5 brings WinMon's history: longer trends, history that survives a restart, and incidents that can be saved, opened
again and passed on. Readings name programs, so what is saved is also a question of privacy.

## Decision

`resourcemon-storage` holds both formats and has no UI code, so that a CLI and MCP server can use it.

| Data | Where | Kept | Default |
| --- | --- | --- | --- |
| One-minute averages with peaks, no program names | table `trends` in `history.db` | 7 days | on |
| The busiest programs of each minute, since version 9: [ADR 0018](0018-programs-by-minute.md) | table `programs` in `history.db` | 7 days | on, once the user has answered |
| What each program used by the hour, with their names | tables `hours` and `usage` in `history.db` | 35 days | on |
| Detailed samples with the busiest programs | table `recordings`, one packed block a minute | 1 hour | off |
| Incidents | `.rmincident` files, packed JSON lines | the newest 200 automatic ones, all saved by hand | captures off |

- One thread owns the connection. Work reaches it through a queue of 64. Write-ahead logging lets others read meanwhile.
- A lock file lets only one copy of the program save. Another one says so in its History window.
- Samples are stored in blocks, not as rows. They are only ever read back whole, and packed blocks are smaller.
- The database cannot grow beyond 256 MiB. A damaged one is renamed and reported, not deleted.
- SQLite is compiled in, so that every platform has the same version. This needs a C compiler to build.

## Consequences

- The program is 3 MB larger.
- A crash loses at most a minute of history.
- A new field in a sample needs a default, so that older files still open.
- Incident files are ResourceMon's own. WinMon cannot open them. Since 25 December 2026 ResourceMon reads those of WinMon.

## Addition, 24 December 2026: usage

Version 2 of the database adds what each program used in each hour, for 35 days. Hours, not days, because they answer both
"the last 12 hours" and "yesterday", and because the time zone can change. A file of version 1 is upgraded when the app opens
it, and keeps its contents. An older app then refuses the file and says why.

## Addition, 24 December 2026: network probes

Version 3 adds what the addresses that the user entered answered in each minute: replies, timeouts, unavailable attempts and
times. It is off at first, is kept for 7 days, and is cleared with the trends. Addresses are saved, because the app shows them.
Detailed readings and incident files have the answers too, but only with the number of the address.

## Addition, 25 December 2026: memory lows

Version 4 of the database adds the table `lows`: the least private memory of each running process in each hour, for 7 days.
It is on with the usage of programs. Processes that ended are forgotten at the next hour, because their memory was
returned. The rows have no names; those come from the processes that run when someone asks. 500 processes over 7 days take
about 1.5 MB.

## Addition, 27 December 2026: use that is unknown

Version 6 lets the processor time and the bytes of a program be unknown. They were saved as zero before, which
[ADR 0004](0004-unavailable-is-not-zero.md) rules out. Older rows keep their zeros, because nobody can tell them apart now.

## Addition, 28 December 2026: shorter times

The user can keep trends for 1, 3 or 7 days and usage for 7, 14 or 35 days. The longest are the default and stay the most, because
the charts, the command line and the MCP server ask for no more. Probes and memory lows keep their 7 days. A shorter time deletes
what is older at once, and the file is packed if a quarter of it is then unused. The app and the background service each
have their own times, because each has its own file.

## Addition, 28 December 2026: a clock that is wrong

A clock that is far ahead when the program starts would make all saved rows look old. Until the clock can be trusted,
their age is counted from the newest saved minute, if that is earlier than now. Detailed recordings are few and
still follow the clock.

## Addition, 30 December 2026: events of the log

Version 7 adds the table `events`: what the log beside the dashboard told, such as a high reading with the busiest programs, or
an address that did not answer. It is off at first, because it names programs and addresses, and turning it off deletes it. Events are
kept for 7, 14 or 35 days and are at most 5,000, which is also what the log holds, so that all of them can be seen. The text is
saved as it was shown, so it stays in the language of that time. An incident has only its file name, because the folder can name the
user. The averages of the log are not saved, because the trends have them.

## Addition, 30 December 2026: programs of spikes

Version 8 adds the table `spikes`: the seconds around each peak with the busiest programs, for up to 7 days. It was off at first, and is on since 31 December 2026. See
[ADR 0017](0017-programs-of-spikes.md).
