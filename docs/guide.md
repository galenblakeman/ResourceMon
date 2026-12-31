# ResourceMon guide

The app shows this text under Help, Guide. "Guided tour" in the same menu points at the parts of the window, with a tour for each: gauges, charts, history, automatic captures and the lists. A tour goes on by itself until you use the window. On Windows, a button on its card reads it aloud.

## Common tasks

### Find what caused a spike

Use History to see which programs were busy during a recent spike.

1. Open History, choose CPU or another resource, and choose "Find peak".
2. Look at the programs below the chart, and at the processes that started and ended then. Choose a different moment in the
   chart to see what changed.
3. "Compare periods" shows what changed around the moment, and "Windows events" lists what Windows wrote down then.
4. For an earlier day, open "Longer trends". Choose one of the "Kept moments", or a minute to see its busiest programs.

### See which app is using resources

Use Processes to see what a program uses now.

1. Open Processes and choose a resource under "Sort by", such as CPU or Memory.
2. Type a name or a PID in the search field. Choose "Grouped" to add up all processes of one program.
3. Choose a row, then "Properties", to learn what it is, who signed it and what started it.

### Find out why the computer is slow

Begin with what is busiest, then look for the program behind it.

1. Look at the gauges. Memory, the processor or a drive near 100% is the first hint.
2. Sort the processes by that resource.
3. Point at a peak in the chart to see that moment, and choose it to see which programs were busy then.

The command line says it in words: `resourcemon diagnose`, or `resourcemon diagnose --symptom crash` after a crash.

### Save an incident to share

Save the readings around a problem, so that someone else can look at them in ResourceMon.

1. Open History and choose the moment that you want to share.
2. Choose "Save incident…" and how much time to keep around it. Ctrl+S saves 30 seconds on each side.
3. Look at the file before you share it. It contains the names of programs, and on Windows what Windows wrote down in that time. "Open incident…" in the File menu opens it again.

### Try it: investigate a CPU spike

Follow a spike from the chart to the program behind it.

1. Choose the spike in the chart. The list below then shows that moment.
2. In Processes, choose CPU under "Sort by" and look at the first rows.
3. Choose "Resume live" when you are done.

### Try it: ask what was busy

Let Ask AI read the last minutes, and check its answer against the readings.

1. Turn on Ask AI in Preferences, under "Ask AI", and choose who answers. Then open "Ask AI" above the chart.
2. Choose "What was busy in the last 5 minutes?" under "Suggestions", and send it. An online provider gets readings
   only after you allow it.
3. Compare the answer with the charts below it. "ResourceMon data used" lists what the model read.
4. Use the buttons below the charts to see that moment in History, or a program that the answer names in Processes.

## Feature reference

### The window at a glance

The gauges show what is busy now. The mark on a gauge is the peak of the last two minutes. Pull the grip below the
gauges down for three more rows of readings each, such as the fan, the power and the latency of a disk. Rest the mouse
on one to see what it means. On Linux and on a Mac they are those of LnxMon and MacMon: time in programs and in the
system, memory pressure, compressed and cached memory, and what the graphics card draws. A Mac tells the fan and the
power of the GPU only with Apple silicon.

A gauge changes color when its reading is almost full, from 85% and again from 95%. In a low window, the gauges are only
numbers, so that the lists have more rows. In a lower one, only the chart or
the lists are open; the arrow at the right of the other one opens that instead.

Preferences, under "Appearance" and "Gauges", chooses which gauges there are, in which order and in which style. There can
be up to 12, such as the temperature of the CPU, the memory of the GPU or the power that each draws.

Drag a gauge in that list by its dots or its name to move it, or use its arrows. Escape during a drag puts it back.
"Reset to defaults" below the list brings back the gauges that were there at first, with their order, sizes, styles and
position.

A right click on a gauge sets its size. "Large" is twice as wide at the top and at the bottom, and twice as high beside
the chart, with its history below it. "A row of its own" gives it the whole width, also above gauges beside the chart.
With the keyboard, move to the gauge with Tab and press Enter or Shift+F10. The picture above the list in Preferences
shows the result. Where there is not enough room, the chart gets higher first, if the gauges are only beside it. Then
large gauges become normal one after the other, from the last one on, until the window is larger. Each theme keeps its
own sizes.

"Position of the gauges" puts them at the top, at the bottom, or beside the chart: at the left, at the right, or at
both sides, with the first half of them at the left. Some themes have a place of their own for them, which "theme
default" follows. At the bottom, the grip for their details is above them. Beside the chart there is no grip, and with
too little room they go back to the top until the window is larger. With "Beside the chart only", they end with the
chart, and the lists below have the whole width.

To arrange the gauges where they are, choose "Arrange gauges" in the View menu. Drag a gauge to its new place, also
from one side to the other: that sets how many are at each side. Above or below the chart, drop it at the edge of a row
to begin a new row, and drag the edge between two gauges to change their widths. Escape ends a drag, and the next one
gives back what was there before. In Preferences, "Gauges at the left" sets the number too.

To keep how the window is set up, choose "Save layout…" in the View menu and give it a name. A layout has the gauges
with their own styles, the chart, the log, the open list, the view, "Keep on top" and the size of the window, but not
the place of the window. The theme is part of it only with "Include the theme". With the name of a saved one, "Replace"
puts the new one in its place.

"Apply layout" in the same menu shows a saved one again, and so do Ctrl+1 to Ctrl+9. "Previous layout" there goes back
to what was before, until the app closes. "Manage layouts…" renames, sorts and removes them, and their order sets the
keys. "Reset layout" brings back how the window was at first, and keeps the saved ones.

Up to four disks can be shown. Choose them in Preferences, under "Monitored devices". The alert "Any disk, free space"
watches every drive, also those without a gauge. It leaves out drives that are read-only or report no activity, such as the
drive of a cloud service, and those that are no larger than the limit.

"Sync gauges" gives every gauge the same style, which follows the theme unless you choose another. Turn it off to give each
gauge its own style. ResourceMon keeps those styles while it is on.

"Browse…" beside "Gauge style" opens pictures of all styles, with your own gauges above them in the style that you click.
With "Sync gauges" off, the button beside each gauge does the same for that one.

The style "Range" shows what is usual: a band from the lowest to the highest reading in the time of the peak, a tick
at the average, and a mark for now. Bars, needles and other gauges with a scale also show where almost full begins, in
the two colors that they change to.

Right-click the chart or the bar with the tabs of the lists to change the theme, or the style, the size and the position
of all gauges, or to arrange them. "Reset to defaults" there gives them the style, the size and the position of the theme
again, and keeps which gauges there are. A right click on a gauge changes only that gauge: its style, its size and its place, or
removes it. "Add a gauge" there, or in the menu of a right click on free room beside the gauges, adds another one after
the last. All of this applies at once. If "Sync gauges" is on, a style for one gauge turns it off, and the others keep
their look. "Use this style for all gauges" turns it on again with the style of that gauge. In the compact view, the menu
of a gauge also leads back to the full view. Rows of the lists have menus of their own. On Windows and Linux, a right click
on the title bar opens the menu of the chart too. On Windows, Alt+Space still opens the one of the system.

The chart shows the last minutes. The lists are below it. Their tabs are for processes, services, connections, usage and
startup apps.

On Windows, starting ResourceMon again brings the running window to the front, and it opens where you left it. The menus are
in the title bar there and on Linux; drag the window by the free room between them. On Linux you can turn that off under
"Appearance" in Preferences. On a Mac the menus are at the top of the screen. The menu ResourceMon there has "About
ResourceMon" and Preferences, which macOS calls Settings. Preferences are in the File menu too. In the title
bar, the palette lists the themes, and the small gauge beside it has the style, the size and the position of all gauges.

### Themes and colors

Choose how the window looks, in Preferences under "Appearance" and "Theme and charts".

1. Choose "Browse…" beside the theme to see a picture of each. Tabs such as "Space" and "Retro" show only those of one
   kind.
2. "Chart palette" gives the chart other colors, in any theme. Make colors of your own under "Custom palettes".
3. "Background picture" puts a picture of yours behind the window. Then save.

Under "Theme and charts", "Distinguish lines by pattern" gives the lines of the chart dashes and dots, besides their
colors. The themes Reactor and Synapse bring a chart of their own, and another theme brings back the one from before.
"Animate instruments" turns the motion in these charts on or off.

### Charts and history

Compare resources over time.

1. Choose a kind of chart at its left, and a longer time below it. The small gear leads to the choices for the chart.
2. Choose a moment in the chart to see what was busy then. Choose "Resume live" to return. Recording goes on meanwhile.

"Overlay" puts everything in one chart, "Focus" shows one resource with its scale and temperature, and "Temperature"
compares what the sensors say. In "Overlay", the network has a strip of its own below, because its speed is not a percentage.

"Load dial" shows the load of the processor and the GPU around a dial, with temperature and power beside it. "System map"
shows the computer as a network, where stronger connections mean more activity. Both work in every theme. Without enough
room, the chart shows "Overlay" instead.

"Program usage" leads from the processor, memory, disks and GPU to the programs that use most of them, up to ten if
the chart is tall enough: on average over the time shown, or at the moment that you chose. A full bar is all of a
resource. No system tells how busy a program keeps a disk, so that part is an estimate from what each program reads and
writes, also over the network. Nor does it tell which disk, so several disks are one bar, as full as the busiest one.

With the background service, "Program usage" shows the network too. A full bar is then the speed of its link, which an
internet connection may never reach.

After you choose a moment, the lists show that moment: services and connections for the last two minutes, and usage for as
long as the chart is. History keeps only the busiest programs of each moment, so usage adds up the rest as "Other
programs".

"Log" above the chart, or Ctrl+Shift+L, opens a log at the right. It has a line of averages every ten seconds, and what
happened between them: a reading above 90% and what was busy then, a rule that noticed something, a reading that is
missing, or an address that does not answer. "Events only" leaves out the averages. Scroll up to stay at older lines.
Choose a line to see its moment in the chart or, if it is too old for that, in History. Saved incidents have a line
too, whichever program saved them. Choose it to open the incident. "Show in log", under "Saved incidents" in History,
leads back to the line. Choose the pace of the log, its limits, what it tells and how new lines appear in Preferences,
under "Log". The log begins again with the app. "Keep events across restarts" saves its events for up to 35 days, but not
its averages.

Three buttons in the log set how high it is: as high as the gauges, as the chart, or as the window. Drag its left edge
to change its width. A height that has no room is gray, and the next higher one shows instead. While Ask AI is open, a
log as high as the window is below it.

### History

View, History shows more than the chart.

- "Find peak" jumps to the highest moment, and "Compare periods" shows what changed around it. Above that, it says which program
  used most then and which one rose most.
- Below the chart you see which processes started and ended since the reading before the moment. A process that ran
  only between two readings is missing.
- "Windows events" lists the crashes, errors, updates and shutdowns that Windows wrote down in that time, and marks them in
  the chart. Ctrl+Left and Ctrl+Right go from mark to mark.
- "Longer trends" has one-minute averages of seven days. Choose a minute to see its busiest programs, or
  "Open detailed history" to see its seconds, if they are still in memory or were kept.
- "Disk use by program" tells which programs used a disk, with the background service. Choose the disk and a moment first.
  Only what reached the disk counts. Windows often keeps what a program writes in memory and writes it later, and that
  counts for "System".

Detailed readings are lost when the app closes, unless you turn on "Keep history across restarts" in Preferences. They
name the programs that ran, so they are off at first.

"Keep programs of spikes" in Preferences, under History, saves the seconds around each time that the computer may have
felt slow, with the names of the busiest programs. That is when the processor, the memory, a disk or the GPU was at its
limit for three seconds, one program kept a processor busy for 30 seconds, an app did not respond (on Windows), or there
were no readings for three seconds though the computer was awake. In that last case either the whole computer
stood still or only ResourceMon did; it cannot tell which.

"Kept moments" under "Longer trends" lists them, also after a restart. This is on, unless you turned it off at the first
start, and keeps the newest 1,000 for 1, 3 or 7 days. It saves only while the app or `resourcemon watch --record` runs.

### Processes and pins

Find busy programs, and keep important ones in sight.

1. Choose a resource under "Sort by" or a column, search by name or PID, or choose "Grouped" or "Tree".
2. Choose the pin before a name to keep it at the top, above the line "Ranked by". A pinned program that is not
   running stays there too. Pinned rows do not count toward the number of rows. "Pinned only" leaves out the others.
3. Choose a row for what you can do with it. A double click or Enter opens its Properties. A right click or Shift+F10
   opens its menu.

One search serves all lists, and stays when you change the tab. Sorting, filters, pins and the view are remembered. Point at
the title of a column to read what its numbers mean. "Apps only" leaves out programs that had no window.

To search for several programs at once, put commas between their names, such as `chrome, code`.

"Unattributed" beside the title of the first column is processor time that no process in the list accounts for, such as that of the
system itself and of processes that ended.

In the menu of a process, "Show in Connections" and "Show in Usage" lead to the same program in another list, and "Show in
Processes" leads back. "Pop-out monitor" shows it in a window of its own. The arrow at the end of the bar below a list leaves
only a line of it.

### Changing a process

Choose a process, then More, Control. This works on Windows, and lasts until the process ends.

- Suspend makes a program stand still, and Resume lets it go on. ResourceMon reminds you before it closes.
- Priority decides who comes first when the processor is busy.
- Efficiency mode runs a program slowly and with less power.
- "Choose processors" limits a program to some logical processors.
- "Save its memory to a file" is for finding faults with a debugger. The file can contain passwords and documents.

"End process…", under More, asks first and then ends a program at once. Work that is not saved is lost.
Delete does the same for the chosen row.

### Services and jobs

See the services of Windows, of systemd on Linux, or the jobs of launchd on a Mac, and the processes that run them. On Linux
and on a Mac the tab is called Jobs.

1. Open Services and choose a status. The arrow before a row opens a process with several services or worker processes; Left
   and Right do that too.
2. "Workers" also counts what the processes use that a service started.
3. Choose a service, then "More", to start, stop or restart it. The system may ask for the permission of an administrator.

Services that share a process share its readings too. What each of them uses is not known.

On Linux, "exited" means that a service did its work and needs no process, and "failed" that it stopped with an error. The
services of your own session and the queue of systemd are not listed.

On a Mac the tab lists the jobs of the user who is signed in and, with "system/" before their names, those of
macOS. Many run only when they are needed. macOS does not tell what the processes of the system use, and ResourceMon cannot
start or stop jobs.

### Usage

See what each program used in total, also those that ended.

1. Open Usage and choose what to sort by, such as CPU time, GPU time or I/O.
2. Choose a period: since the app started, or whole days that are saved.
3. "Reset" begins to count again from now. What is saved stays.

### Connections

See which programs have TCP connections and UDP endpoints. A Mac tells only about your own programs.

1. Open Connections and search for a program or an address.
2. Choose "Properties" for the addresses and states.
3. Pin programs to follow them.
4. Right-click a program, or open "More", and choose "Copy traffic history" for its totals, a timeline and the remote
   addresses of the last two minutes. Look through it before you share it, as it contains addresses.

What each program received and sent, over a time you choose, needs the background service. The last 12 hours, 24 hours and
7 days show what was saved, also while ResourceMon was closed: received, sent, share, and a bar for each hour, or for each
six hours of 7 days. A gap means that nothing was recorded.

### Startup apps

See what starts when you sign in.

1. Choose a status to see only what is switched on or off. "Windows tasks" also lists what Windows runs for itself.
2. "Change in Windows" opens the settings where startup apps are switched on and off.

On Linux these are the files in the autostart folders of the desktop. One that is meant for another desktop is disabled.

On a Mac the list has the agents and daemons of launchd, and "Items of macOS" adds those of the system. macOS does not tell
programs which apps are in Login Items: "Open Login Items" opens the settings that show them.

"Observed load" is what an app used in the first two minutes after ResourceMon started. If both start when you sign in, that
is what the app costs you then.

### Captures and export

Copy a moment, or save readings to a file.

1. Choose a moment in the chart, then "Copy readings" in the box beside it. That includes the busiest programs, and for the
   last two minutes how many connections each program had.
2. "Export CSV…" in the File menu saves what a list shows.

The file of the connections contains their addresses. Services and connections can be saved as they are now or as kept for
the last two minutes, and usage for the time of the chart too.

### Automatic captures

Save an incident file, or get an alert, while you are away.

1. In Preferences, "Automatic captures", turn on rules, and set their limits and how long they must be exceeded. Then save.
2. The button of the captures above the chart lists what the rules noticed last. The files are in History, under "Saved
   incidents".

Under "Apps, services and probes" you can also watch one program. On Windows you can watch one service too, and one of
the addresses under "Monitored devices", whose answers are counted instead of seconds. "Alerts" only tell you: when a
drive runs low on space, a program ends or a service stops. "Add auto capture rule…" in the menu of a program or service
starts a rule about it.

A service that shares its process with others can only be watched for stopping, and limits for the network need the background
service. Incident files give an address a number, not its name. "Save incidents to", under "Report options", chooses
another folder, which the command line and AI assistants then use too.

### Compact view and shortcuts

Keep the readings within reach.

1. View, "Compact view" leaves only the gauges. Choose it again for the whole window.
2. View, "Keep on top" keeps the window above others. In Preferences, "General" has a shortcut that shows and hides the
   window from anywhere.

The compact view follows "Position of the gauges". At the top and at the bottom it is a strip. At the left, at the right
and at both sides it is a narrow column for the edge of the screen. All menus are then behind the button at its top, and
you can drag the window by its gauges. Where the screen is too low for the gauges, it stays a strip.

Most things have a key: F7 opens History, Ctrl+F the search, Ctrl+Tab the next list, and F8 pauses the chart. Help,
Keyboard shortcuts lists them all.

### Slow memory growth

Tools, Memory growth lists running processes whose memory kept rising for hours, judged by the lowest amount of each
hour. ResourceMon must see a process for 14 hours to tell. A program that fills a cache looks the same as one with a
fault, so watch whether it stops. This works on Windows.

### What is recorded

Everything stays on this computer, in the folder of the settings.

- One-minute averages for 7 days. They name no programs.
- The busiest programs of each minute and what they used, for up to 7 days, unless you turned that off at the first start
  or in Preferences. This also shows when each program was used.
- What each program used, by the hour, for 35 days, and the lowest memory of running processes for 7 days.
- Detailed readings and incident files, only if you turn them on.
- Spikes and freezes with the names of the busiest programs, for up to 7 days, unless you turned that off at the first
  start or in Preferences.
- Events of the log for up to 35 days, only if you turn that on under "Log" in Preferences, where you can also clear them.
  They name programs and addresses.
- Whether addresses answer, only if you turn on "Record network latency" under "Monitored devices" in Preferences. It
  begins with 8.8.8.8, a public name server of Google, if you have entered no address. Nothing is asked before you save.

Each of these can be turned off in Preferences, and cleared there under History. Command lines and user names are never
saved, except inside a memory file that you ask for.

Under History you can also choose shorter times: 1, 3 or 7 days for the averages and the programs of each minute, and 7,
14 or 35 days for what each program used. When you save a shorter time, what is older is deleted. The background service keeps its own history, with the same
choices on its page.

### Performance tests

Tools > Performance tests has four pages. One test runs at a time, and F5 starts or stops it.

- CPU and GPU: full load on every logical processor and one graphics adapter, for 1 to 30 minutes. It can stop by
  itself at a temperature, under "Temperature limits". The GPU part is for Windows only.
- Memory: reading, writing, copying and latency, with 256 MiB.
- Disk: writing and reading a temporary file, which is deleted afterwards.
- Network: latency, download and upload. Choose M-Lab or Cloudflare under "Provider", and agree to what it does with
  your internet address: both see it, and M-Lab publishes it with the results.

Close other programs first, and compare only runs with the same choices.

### Background service

Windows only, and optional. Install it in Preferences under "Background service"; Windows asks for the permission of an
administrator. Then ResourceMon also shows what each program receives and sends, and the processor's temperature and power
and the sensors of many motherboards, if the PawnIO driver is installed. The service records trends and usage while the app is closed, and the last hour in detail, which
fills the chart when you open the app. After an update of the app, it offers once to update the service. "Remove the service"
undoes it, and asks whether what it recorded should go too.

You choose what the service does: count network use, count disk use, read the sensors, and record history while the app is
closed. Changes count once you choose "Apply". "Stop the service" and "Start the service" work at any time. Without "Start the
service with Windows" it runs only when you start it. Updates keep these choices.

The service can keep the programs of each minute, and those of spikes and freezes, for as long as the averages. Both are
off until you turn them on, because they name the programs of everyone who uses the computer. It cannot see which apps do not respond.

### Ask AI

Ask AI answers questions about this computer in a panel beside the dashboard. It is off until you turn it on in Preferences
under "Ask AI", where you choose who answers:

- Claude or OpenAI, with an API key from their site. They bill each question to that key.
- Ollama, LM Studio, Jan, Unsloth Desktop or llama.cpp, which run on this computer. Nothing leaves it.

A model needs a context of at least 16,000 tokens. With less, it can lose your question or stop early. ResourceMon asks for
that itself in Ollama, and in LM Studio if the model is not loaded there yet. In Jan and Unsloth Desktop, look in the
settings of the program. Start llama.cpp with `-c 16384`: by itself it can take so much that the graphics card is full and
answers take minutes. In LM Studio and Jan, also turn on the local server.

Open the panel with Ctrl+Shift+A, "Ask AI" at the top, the menu of a process, or a chosen moment in History. With an online
provider you see the readings and allow them before they are sent. The list below the question changes that: "Send
readings" does not ask, and "No readings" sends none. Readings can contain names of programs, devices and network addresses, but
never command lines or user names.

Below an answer are charts of the readings that it used, and buttons that show their moment in History or a program that it
names in Processes. A moment that is no longer in the detailed history opens in Longer trends. The drawing at the top of
each question and answer copies it. "Retry" asks again when an answer stopped or was cut off, and the old answer stays
until there is a new one. Earlier chats keep their charts and readings; a very long chat keeps only the newest.

Ask for totals, changes and shares too, for example:

- "How much memory do chrome and code use together?"
- "How far is the processor below its peak of the last hour?"
- "What percentage of the memory in use belongs to chrome?"

A model can calculate wrongly, so ResourceMon compares the numbers in its answer with the readings. It also looks whether a
number belongs to the program, device, resource and time that the answer gives it, and whether a peak is told as the present
value. A model on this computer gets one chance to correct its answer. Claude and OpenAI are not asked again, because that would
send and cost more. Lines below the answer name the numbers that were corrected, those that could not be checked, and what
the readings give instead. A number that could not be checked can still be right, and one without a note can be wrong.

The model changes nothing by itself. Ask it to record, and once you agree it saves an incident of up to five minutes, which a button
below the answer opens. Ask it to watch for something, and it can suggest a capture rule. You can change its limit and
duration, and you turn it on yourself. Answers can be wrong, so check them against the readings listed below each one. Chats stay on this computer with
their readings, and "History" in the panel deletes both.

### Command line

`resourcemon` alone opens a monitor in the terminal. Press ? there for its keys, such as T for a tree of processes, and
F1 to F5 for its tabs. Tab changes them too, for terminals that keep F1 for their own help. With the background service, Connections shows what each program received and sent. When you quit, it remembers your pins and what you changed with a key, but not searches. `resourcemon
watch --reset` forgets them, and `resourcemon watch --record` saves history while the app is closed. `resourcemon help` lists the other commands, and `--json` gives answers for other programs.

In the monitor, Left and Right show the columns that do not fit. In the tree they first close and open a branch. A pinned
program stays in the list when it is not running.

`resourcemon moment --metric cpu` tells what changed around the peak of the last hour, and which processes started and ended
then. It needs detailed history that was saved. `resourcemon incident` with a file tells the same about a saved incident.

`resourcemon diagnose --at` with a past time looks at that time, and tells how much of it was recorded. With too few readings
it says that the evidence is insufficient, not that all was normal.

For example, `resourcemon diagnose --at 2026-01-31T08:30:00Z` looks at 08:30 in universal time. `resourcemon recorder` lists the
newest kept moments, in the time of this computer.

The installer for Windows offers to let you run `resourcemon` in any folder, and the Debian package always does. On a Mac it is
inside the app: `/Applications/ResourceMon.app/Contents/MacOS/resourcemon`.

`resourcemon traffic` adds up what each program receives and sends for 20 seconds. It needs the background service, which
`resourcemon background install` installs. `--file` lets `history`, `moment`, `trends`, `usage-history` and `export` read a
copy of `history.db` from another computer.

`resourcemon capture` watches for one thing, such as high CPU usage or the end of a program, and saves an incident file.
Ctrl+C stops it, and an incident that is still being recorded is saved with what there is. It only asks
addresses that you entered in Preferences.

### AI agents

`resourcemon-mcp` lets an AI agent read what ResourceMon knows. The client starts it by itself. It never tells command
lines, user names or paths, but it does tell the names of running programs, and the client passes them to its AI model.

Under "AI agents" in Preferences, a button adds it to Claude Code, Codex, LM Studio or Jan, and another removes it again. The
installer for Windows offers it too. On the command line, `resourcemon mcp add` and `resourcemon mcp remove` do the same. For
Unsloth, "Copy setup" there gives what to paste in its own settings. For another agent, or to do it by hand:

The file is beside the app. On Windows that is `%LOCALAPPDATA%\Programs\ResourceMon\resourcemon-mcp.exe`, on Linux
`/usr/bin/resourcemon-mcp`, and on a Mac `/Applications/ResourceMon.app/Contents/MacOS/resourcemon-mcp`.

For Claude Code, with the real path to the file:

`claude mcp add --scope user --transport stdio resourcemon -- "C:\Path\To\resourcemon-mcp.exe"`

For Codex:

`codex mcp add resourcemon -- "C:\Path\To\resourcemon-mcp.exe"`

Start a new session after that, and ask why the computer is slow. Trends, history and incidents come from what the app
saved, so the app must have run. `claude mcp remove resourcemon` or `codex mcp remove resourcemon` undoes it.

Before you remove ResourceMon from a Mac or a Linux computer, remove it from the agents too, because they would go on looking
for it. The uninstaller for Windows does that by itself.

### Updates

A copy from a release asks GitHub once a day whether a new version is out, and shows "Update to" at the top of the window. Nothing is
installed before you press "Install and restart" under Help, "About ResourceMon". On Windows and a Mac, the update is installed only if
ResourceMon signed it. On Linux, and on a Mac if the app is in a folder that you may not change, it opens the download page.
Turn the daily question off under "Updates" in Preferences. On the command line: `resourcemon update` and, on Windows and a Mac,
`resourcemon update --install`. Copies built from source never ask by themselves.

### Logs

The app keeps its own warnings and errors in at most five small files. Under Help, "About ResourceMon", "Open logs folder" shows
them. They stay on this computer, and name no processes and no user folder.

### Language

The window follows the language of the system: English, German, Spanish, French, Japanese, Korean, Polish, Brazilian Portuguese,
Russian or Simplified Chinese. Choose another under "General" in Preferences. Saved files, the command line and
the MCP server are in English.

### Why something is missing

- A dash means that the system does not tell, or that a reading is not there yet. It never means zero.
- Windows hides some facts about its own processes from programs without administrator rights.
- Crashes and process controls are only there on Windows.
- macOS tells little about programs of other users and of the system, so their readings and connections are missing.
- On Windows, network traffic by program and the processor's temperature need the background service.
- The fans, temperatures and voltages of the main board need the background service, the PawnIO driver and a supported
  monitoring chip from Nuvoton, as on many boards of MSI, ASUS and ASRock. Only an MSI board was tried so far. They are in
  the details of the CPU gauge. A fan that has not turned since the service started is left out.
- On Linux, the fan and power of a graphics card come from its driver in the kernel, such as AMD's. NVIDIA's own driver does
  not tell them there. A CPU fan shows if the board's driver names it so, and the number of processes otherwise.
- On a Mac, the free space of a disk is what is free now, as in MacMon. Finder shows more, because it counts what macOS can delete when
  it needs room.
- A Mac with Apple silicon tells the speed of the processor, and the temperature of the processor, the GPU and its built-in disk, but not of other disks.
- Temperatures can be shown in Fahrenheit: Preferences, Appearance, Temperature units. Files and the limits of captures stay in Celsius.
