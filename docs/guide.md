# ResourceMon guide

The app shows this text under Help, Guide. "Guided tour" in the same menu points at the parts of the window, with a tour for each: gauges, charts, history, automatic captures and the lists.

## The window at a glance

The gauges at the top show what is busy now. The mark on a gauge is the peak of the last two minutes. The small gear
beside the chart type leads to the choices for the chart. Pull the grip below the gauges down for three more rows of
readings each, such as the fan, the power and the queue of a disk.

The chart shows the last minutes. Choose another kind of chart at its left, and a longer time below it. "Overlay" puts
everything in one chart, "Focus" shows one resource with its scale and temperature, and "Temperature" compares what the sensors say.

The list below the chart has tabs for processes, services, connections, usage and startup apps. Choose a column to
sort, or type in the search field. The pin before a process, service or program with connections keeps it at the top. "Export
CSV" in the File menu saves what a list shows; the file of the connections contains their addresses. Services
and connections can be saved as they are now or as kept for the last two minutes, and usage for the chart's time range too.

One search serves all lists, and stays when you change the tab. A double click or Enter opens Properties of a row. In
the menu of a process, "Show in Connections" and "Show in Usage" lead to the same program in another list, and "Show in
Processes" leads back. The menus of the other lists have "Pop-out monitor" too. The arrow at the end of the bar below a
list leaves only a line of it. Sorting, filters and the view of the processes are remembered.

Point at the title of a column to read what its numbers mean. "Apps only" leaves out programs that had no window. In
Services, the arrow before a row opens a process with several services or worker processes; Left and Right do that too.
Connections shows what each program received and sent, over a time you choose, if the background service is installed.
"Observed load" in Startup apps is what an app used in the first two minutes after ResourceMon started. If both start when
you sign in, that is what the app costs you then.

After you choose a moment in the chart, the lists show that moment: services and connections for the last two minutes, and
usage for as long as the chart is. History keeps only the busiest programs of each moment, so usage adds up the rest as
"Other programs".

Most things have a key: F7 opens History, Ctrl+F the search, Ctrl+Tab the next list, and F8 pauses the chart. Help,
Keyboard shortcuts lists them all. On Windows, starting ResourceMon again brings the running window to the front, and it
opens where you left it.

View, Compact view leaves only the gauges, and View, Keep on top keeps the window above others. On Windows the menus are in the title bar; drag the window by the free room
between them. On Linux you can turn that on under "Appearance" in Preferences.

## When the computer is slow

- Look at the gauges. Memory, the processor or a drive near 100% is the first hint.
- Sort the processes by that column. "Grouped" adds up all processes of one program.
- Point at a peak in the chart to see that moment, and choose it to see which programs were busy then.
- Look at Properties of a process to learn what it is, who signed it and what started it.
- The command line says it in words: `resourcemon diagnose`, or `resourcemon diagnose --symptom crash` after a crash.

## What happened earlier

View, History shows more than the chart. "Find peak" jumps to the highest moment, and "Compare periods" shows what
changed around it. "Windows events" lists the crashes, errors, updates and shutdowns that Windows wrote down in that
time, and marks them in the chart. Ctrl+Left and Ctrl+Right go from mark to mark, and Ctrl+S saves the minute around the
chosen moment. "Longer trends" has one-minute averages of seven days.

Detailed readings are lost when the app closes, unless you turn on "Keep history across restarts" in Preferences. They
name the programs that ran, so they are off at first.

In Preferences, "Automatic captures" saves an incident file when a limit is exceeded for some time, or only alerts you.
Under "Apps, services and probes" you can also watch one program. On Windows you can watch one service too, and one of
the addresses under "Monitored devices", whose answers are counted instead of seconds. "Alerts" only tell you: when a
drive runs low on space, a program ends or a service stops. A service that shares
its process with others can only be watched for stopping, and limits for the network need the background service. Incident files give an address a number, not its name.
You find the files in History, under "Saved incidents". "Save incidents to", under "Report options", chooses another folder, which the command line
and AI assistants then use too. "Add auto capture rule" in the menu of a program or service starts a rule about it.

On Windows the files also keep the crashes, errors, updates and shutdowns that Windows wrote down in that time, with the names of the programs.

With the background service, History also tells which programs used a disk: choose the disk, a moment, and then "Disk use by
program". Incident files keep it. Only what reached the disk counts. Windows often keeps what a program writes in memory and
writes it later, and that counts for "System".

## Slow memory growth

Tools, Memory growth lists running processes whose memory kept rising for hours, judged by the lowest amount of each
hour. ResourceMon must see a process for 14 hours to tell. A program that fills a cache looks the same as one with a
fault, so watch whether it stops. This works on Windows.

## Changing a process

Choose a process, then More, Control. This works on Windows, and lasts until the process ends.

- Suspend makes a program stand still, and Resume lets it go on. ResourceMon reminds you before it closes.
- Priority decides who comes first when the processor is busy.
- Efficiency mode runs a program slowly and with less power.
- "Choose processors" limits a program to some logical processors.
- "Save its memory to a file" is for finding faults with a debugger. The file can contain passwords and documents.

"End process" ends a program at once. Work that is not saved is lost.

## What is recorded

Everything stays on this computer, in the folder of the settings.

- One-minute averages for 7 days. They name no programs.
- What each program used, by the hour, for 35 days, and the lowest memory of running processes for 7 days.
- Detailed readings and incident files, only if you turn them on.
- Whether addresses answer, only if you turn on "Record network latency" under "Monitored devices" in Preferences. It
  begins with 8.8.8.8, a public name server of Google, if you have entered no address. Nothing is asked before you save.

Each of these can be turned off in Preferences, and cleared there under History. Command lines and user names are never
saved, except inside a memory file that you ask for.

## Performance tests

Tools > Performance tests has four pages. One test runs at a time, and F5 starts or stops it.

- CPU and GPU: full load on every logical processor and one graphics adapter, for 1 to 30 minutes. It can stop by
  itself at a temperature, under "Temperature limits". The GPU part is for Windows only.
- Memory: reading, writing, copying and latency, with 256 MiB.
- Disk: writing and reading a temporary file, which is deleted afterwards.
- Network: latency, download and upload with Cloudflare's speed test servers, which see your internet address.

Close other programs first, and compare only runs with the same choices.

## Background service

Windows only, and optional. Install it in Preferences under "Background service"; Windows asks for the permission of an
administrator. Then ResourceMon also shows what each program receives and sends, and the processor's temperature and power
and the sensors of many MSI boards, if the PawnIO driver is installed. The service records trends and usage while the app is closed, and the last hour in detail, which
fills the chart when you open the app. After an update of the app, it offers once to update the service. "Remove the service"
undoes it, and asks whether what it recorded should go too.

## Ask AI

Ask AI answers questions about this computer in a panel beside the dashboard. It is off until you turn it on in Preferences
under "Ask AI", where you choose who answers:

- Claude or OpenAI, with an API key from their site. They bill each question to that key.
- Ollama, LM Studio, Jan, Unsloth Desktop or llama.cpp, which run on this computer. Nothing leaves it.

Open the panel with Ctrl+Shift+A, "Ask AI" at the top, the menu of a process, or a chosen moment in History. With an online
provider you see the readings and allow them before they are sent. The list below the question changes that: "Send
readings" does not ask, and "No readings" sends none. Readings can contain names of programs, devices and network addresses, but
never command lines or user names.

The model can only read. If you ask it to watch for something, it can suggest a capture rule, which you turn on yourself.
Answers can be wrong, so check them against the readings listed below each one. Chats stay on this computer, and "History"
in the panel deletes them.

## Command line

`resourcemon` alone opens a monitor in the terminal. Press ? there for its keys, such as T for a tree of processes, and
F1 to F5 for its tabs. Tab changes them too, for terminals that keep F1 for their own help. With the background service, Connections shows what each program received and sent. When you quit, it remembers your pins and what you changed with a key, but not searches. `resourcemon
watch --reset` forgets them, and `resourcemon watch --record` saves history while the app is closed. `resourcemon help` lists the other commands, and `--json` gives answers for other programs.

`resourcemon traffic` adds up what each program receives and sends for 20 seconds. It needs the background service, which
`resourcemon background install` installs. `--file` lets `history`, `moment`, `trends`, `usage-history` and `export` read a
copy of `history.db` from another computer.

`resourcemon capture` watches for one thing, such as high CPU usage or the end of a program, and saves an incident file.
Ctrl+C stops it, and an incident that is still being recorded is saved with what there is. It only asks
addresses that you entered in Preferences.

## AI agents

`resourcemon-mcp` lets an AI agent read what ResourceMon knows. The client starts it by itself. It never tells command
lines, user names or paths, but it does tell the names of running programs, and the client passes them to its AI model.

For Claude Code, with the real path to the file:

`claude mcp add --scope user --transport stdio resourcemon -- "C:\Path\To\resourcemon-mcp.exe"`

For Codex:

`codex mcp add resourcemon -- "C:\Path\To\resourcemon-mcp.exe"`

Start a new session after that, and ask why the computer is slow. Trends, history and incidents come from what the app
saved, so the app must have run. `claude mcp remove resourcemon` or `codex mcp remove resourcemon` undoes it.

## Updates

A copy from a release asks GitHub once a day whether a new version is out, and shows "Update to" in the menu bar. Nothing is
installed before you press "Install and restart" under Help, "About ResourceMon". On Windows, the update is installed only if
ResourceMon signed it. On a Mac and Linux, the app opens the download page. Turn the daily question off under "Updates" in Preferences.
On the command line: `resourcemon update` and, on Windows, `resourcemon update --install`. Copies built from source never ask
by themselves.

## Logs

The app keeps its own warnings and errors in at most five small files. Under Help, "About ResourceMon", "Open logs folder" shows
them. They stay on this computer, and name no processes and no user folder.

## Language

The window follows the language of the system: English, German, Spanish, French, Japanese, Korean, Polish, Brazilian Portuguese,
Russian or Simplified Chinese. Choose another under "General" in Preferences. This guide, saved files, the command line and
the MCP server are in English.

## Why something is missing

- A dash means that the system does not tell, or that a reading is not there yet. It never means zero.
- Windows hides some facts about its own processes from programs without administrator rights.
- Services, startup apps, crashes and process controls are only there on Windows, and connections on Windows and Linux.
- On Windows, network traffic by program and the processor's temperature need the background service; see below.
- The fans, temperatures and voltages of the main board need the background service, the PawnIO driver and one of many MSI boards. They are in
  the details of the CPU gauge. A fan that has not turned since the service started is left out.
- Temperatures can be shown in Fahrenheit: Preferences, Appearance, Temperature units. Files and the limits of captures stay in Celsius.
