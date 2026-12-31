# 0018: The busiest programs of every minute are kept for days

Status: accepted, 31 December 2026

## Context

"Longer trends" shows every minute of seven days, but only minutes near a kept spike could name programs. A computer that was merely slow
yesterday, without anything at its limit, left averages without names. The use by the hour does not tell what one minute was. Other programs
for Windows answer this question for days.

Keeping all detailed readings for a week would take gigabytes. [ADR 0017](0017-programs-of-spikes.md) ruled that out, and it still is.

## Decision

"Keep programs by minute" in Preferences, under History, saves for each minute the five programs that used most of each: processor, memory,
reads and writes, network, GPU and memory of the GPU. It keeps what they used on average, for 1, 3 or 7 days, 7 at first.

- **In `history.db`, as table `programs` of version 9.** One row for each program and minute. An older version refuses the file and says why, as
  with every step before.
- **The averages come from the busiest programs of each sample**, which every sample has already. Walking through all processes again would
  cost time each second. So a program counts only while it is among the eight busiest of a sample, and one that is so for part of the
  minute shows less than it used.
- **A reading that nobody could take is unknown, not zero**, and an average covers only the time in which it was known.
- **If a minute was recorded in two parts, or by the app and the background service, the part that observed more of it counts.** Averages of two lists of
  the busiest cannot be joined correctly, because each leaves out different programs.
- **Only names of programs with their use.** Never command lines, user names or titles.
- **On at first, but the app asks once more.** Who agreed to spikes agreed to the seconds around problems. This shows when each program was used, all
  day. The first-start window asks again after the update, with the choice ticked, and the app saves nothing of it before a button is chosen.
  The answer about spikes stays as it was.
- **`resourcemon watch --record` does not ask**, as with spikes, and follows the setting.
- **The background service keeps them only if the user turns that on**, because it sees the programs of everyone. See
  [ADR 0008](0008-background-service.md).
- **Turning it off deletes what was saved.** Preferences also has a button to clear it.
- **Diagnosis of a past time names them** beside what was at its limit, where neither detailed readings nor a spike cover that time. So the
  command line, the MCP server and Ask AI do too, without a tool of their own.

## Consequences

- About 19 programs a minute on the computer of the owner, which is 17 MiB for 7 days of the 256 MiB that the database may have. Extrapolated
  from two whole minutes. It cost no processor time or memory that could be measured beside a copy without it.
- They are averages of a minute. A burst of two seconds hardly shows, and spikes begin at three seconds.
- For a disk, programs are ranked by all that they read and wrote, also with networks and devices, as elsewhere. The texts say so.
- Thirty days would need more than the averages of the trends do now, and charts, command line and MCP server end at seven.
