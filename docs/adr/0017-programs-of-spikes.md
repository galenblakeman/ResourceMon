# 0017: The programs of spikes are kept for days, unless the user does not want that

Status: accepted, 30 December 2026. Changed on 31 December 2026: it is on at first, see [below](#change-31-december-2026-on-at-first).

## Context

A spike of yesterday showed in "Longer trends" as a minute with a high value and nothing else. The averages name no programs, the use
by the hour cannot tell what one minute was, and the detailed history ends after an hour at most. So the question that people have the next
day, which program it was, had no answer unless a capture rule had been set up before.

Keeping all detailed readings for a week would answer it, but take gigabytes and record all that someone does.

## Decision

"Keep programs of spikes" in Preferences, under History, saves only the seconds around a peak. It was **off at first**, because it
names programs, as the detailed history does.

| Limit | Value |
| --- | --- |
| What counts as a peak | the processor, memory (also committed and paging), activity and response time of a disk, or the GPU at the limit of its default capture rule, for 3 seconds |
| What is saved | 20 seconds before it, until 15 after it was noticed. Peaks that overlap are one, of 2 minutes at most |
| Pause until the next one | 2 minutes |
| Kept for | 1, 3 or 7 days, 7 at first, as the averages |
| At most | the newest 1,000 |

- **In `history.db`, as table `spikes` of version 8.** A row has its first, last and highest time and one packed block, the same as in
  the table `recordings` and in incident files. So the window, the command line and the MCP server read it as they read an incident. Files
  beside the database would need a cleaning of their own, and an incident is something that the user can keep forever.
- **What it takes:** about 36 KB each on the computer of the owner, so 1,000 are 36 MB of the 256 MiB that the database may have.
- **Only what a detailed sample has**: the names of the busiest programs with their use. Never command lines, user names or titles.
- **Turning it off deletes what was saved.** Preferences also has a button to clear it.
- **The moment is the highest reading** of what was saved, not the one that fired.
- **Diagnosis tells which source it used**: `kept spike`, beside the detailed history, an incident and the averages. For a time
  without programs it names the nearest spikes that have some.

## Consequences

- An older version refuses the file of version 8 and says why, as with every step before.
- Only the app and `resourcemon watch --record` save spikes. The background service does not: it records the programs of everyone who
  uses the computer, and nobody has asked them.
- A peak of less than three seconds is not kept, and of one that lasts for long only its start.
- A busy computer can have more than 1,000 peaks in the days chosen. Then the oldest are gone sooner.

## Change, 31 December 2026: on at first

Off at first, the setting was found only after the spike that it was for. The history window then said that the programs were not kept, and
what to turn on for the next time. The use by the hour, which is on at first, already saves the names of programs for 35 days, so names alone
are no reason to differ.

- **The app asks once**, at the first start and after an update. The choice is ticked, and nothing of spikes is saved until a button is
  chosen. Escape does not answer it. The compact view has no room for the question, so it waits for the full one.
- **An answer of no is kept**, and so is an "off" in settings from before.
- **`resourcemon watch --record` does not ask.** It exists to record, and follows the setting, which is on in a file that does not name it.
- The same window says that nothing is recorded while the app is closed, and offers to start it at sign-in or to set up the service.
