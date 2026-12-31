# 0017: The programs of spikes are kept for days, unless the user does not want that

Status: accepted, 30 December 2026. Changed on 31 December 2026: it is on at first, see
[below](#change-31-december-2026-on-at-first), and freezes count too, see [below](#change-31-december-2026-freezes-count-too), and come
first, see [the end](#change-31-december-2026-freezes-come-first).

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

## Change, 31 December 2026: freezes count too

The README promises to explain why a computer froze for ten seconds. The limits above missed exactly that: a freeze often leaves the
processor idle, and when the readings themselves stood still, the rules began to count again. An app that did not respond was never saved, and
one busy thread on a processor with 16 is 6% of the machine.

| Also kept | When |
| --- | --- |
| The readings stood still | the sampling thread went on 3 seconds or more too late while the computer was awake |
| An app does not respond | Windows says so, which it does after 5 seconds. Only on Windows |
| One program keeps a processor busy | above 90% of one processor for 30 seconds, as in the capture rule. A shorter time would keep each compiler |

- **The sampling thread measures the pause**, because gaps in the history also come from a window that did not take a reading, and from
  another interval. On Windows its clock runs during sleep, so the time asleep is taken off.
- **A pause of more than 2 minutes is no freeze.** It is a computer whose sleep Windows does not count, or a debugger.
- **It claims no more than it knows.** The whole computer may have stood still, or only ResourceMon. The texts say both.
- **The moment of a freeze is the first reading after it.** Diagnosis of a time inside the pause finds it.
- **"Kept moments" in "Longer trends" lists them**, the newest 200, because a freeze does not show in averages. `resourcemon recorder` and the MCP
  server tell the newest 10.
- **The background service keeps them too, if the user turns that on.** It is off at first and says that it names the programs of everyone.
  Turning it off deletes them. It has no desktop, so it cannot see which apps do not respond. If both kept the same moment, within
  20 seconds, that of the app counts.

This replaces two consequences above: that the service keeps none, and that only limits count.

## Change, 31 December 2026: freezes come first

On the computer of the owner, 8 moments were kept in 46 minutes of compiling. Five of the newest 10 had paging reads in them, and none was a freeze.
A freeze of the morning would have been out of sight by noon.

- **Paging counts after 30 seconds**, as in its capture rule, not after 3. Its limit of 100 reads a second is low for a fast drive, and files that
  programs map into memory count too, so nearly every start of a large program was a peak.
- **Freezes and apps that did not respond are listed first**, each kind newest first, in the window, `resourcemon recorder` and the MCP server. All
  1,000 are looked through for them, not only the newest 200.
- **What was kept before stays** until it is too old, also the short paging.
