# ResourceMon privacy policy

ResourceMon has no analytics, no advertising and no account. Its readings stay on your computer unless you choose to share
them, and its author receives none of them.

This describes the newest version. The [history of this file](https://github.com/galenblakeman/ResourceMon/commits/main/docs/PRIVACY.md)
shows what changed.

## When ResourceMon uses the internet

| What | When | What the other side gets |
| --- | --- | --- |
| Update check | Once a day in a released copy, and when you ask. Turn it off in Preferences, "Updates" | GitHub gets the version of ResourceMon. Nothing about the computer or its readings is sent |
| Update | Only when you choose to install one | The same |
| Network probes | Off until you turn on "Record network latency", or start a capture of an address yourself | The addresses that you entered get a ping. If you entered none, that is 8.8.8.8, a name server of Google |
| Network test | Only when you start it, after you agree | M-Lab or Cloudflare gets test data. M-Lab publishes your internet address with the results |
| Ask AI with Claude or OpenAI | Off until you set it up and ask | See [Ask AI](#ask-ai) |

Every service that is contacted also sees your internet address, as with any connection. What they do with it is up to them:
[GitHub](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement),
[M-Lab](https://www.measurementlab.net/privacy/), [Cloudflare](https://www.cloudflare.com/privacypolicy/),
[Anthropic](https://www.anthropic.com/legal/privacy), [OpenAI](https://openai.com/policies/privacy-policy/).
Links in the app open in your browser.

## What is saved on your computer

| What | Kept for | At first |
| --- | --- | --- |
| One-minute averages of the processor, memory, disks, network and GPU. They name no programs | 7 days, or 1 or 3 if you choose that | On |
| The five busiest programs of each minute for each kind of use, with their names and what they used. This shows when each was used | 7 days, or 1 or 3 if you choose that | On, after the app has told you and let you turn it off. `resourcemon watch --record` saves them too |
| What each program used by the hour, with its name | 35 days, or 7 or 14 if you choose that | On |
| The lowest memory of each running process by the hour | 7 days | On |
| Detailed readings, with the names of the busiest programs and of processes that started or ended | Up to 1 hour | Off |
| The seconds around times when the processor, the memory, a disk or the GPU was at its limit, one program kept a processor busy, an app did not respond or the readings stood still, with the names of the busiest programs and of those that did not respond | 7 days, or 1 or 3 if you choose that. The newest 1,000 | On, after the first start has told you and let you turn it off. `resourcemon watch --record` saves them too |
| Whether the addresses that you entered answered, with the addresses | 7 days | Off |
| Incident files from automatic captures | The newest 200 | Off |
| Incident files and exports that you save yourself | Until you delete them | |
| Ask AI chats, with the readings they used | The newest 100 | Off |
| Settings, such as pinned programs, probe addresses and a copy of your background picture | Until you delete them | |
| The app's own warnings and errors. They leave out process names and your user folder | At most five files of 2 MB | On |

These are in one folder, except for files that you save elsewhere:

- Windows: `%APPDATA%\ResourceMon`
- macOS: `~/Library/Application Support/ResourceMon`
- Linux: `~/.config/ResourceMon`

Keys for Ask AI are in the system's own store for passwords, not in that folder.

### The background service

The service for Windows is optional. While it is installed, it records the same averages and usage, also while the app is
closed, and always keeps the last hour in detail. It counts how much each program sends, receives, reads and writes. It does not
look at addresses, at the contents of traffic or at names of files. You can turn off the recording and each of the counts, and choose how long the recording is kept, in
Preferences, "Background service". Turning off the recording asks whether its history should go too.

The service keeps the busiest programs of each minute, and the seconds around spikes and freezes with the names of the busiest
programs, only if you turn that on there. Both are off at first, because those are the programs of everyone who uses the computer. They
stay as long as its averages, and turning one off deletes what it saved.

Its history is in `ResourceMon Background` below Program Files. Only Windows, administrators and the user who installed the
service can read it. It covers the programs of everyone who uses the computer.

## What is shown but not saved

- **Command lines and user names** can contain secrets. They appear only when you open the Properties of a process or choose
  "Copy details". History, incident files, CSV files, logs, the command line, the MCP server and Ask AI never get them.
- **Connections**, with the addresses that programs talk to, are kept in memory for a short time and forgotten when the app
  closes. They are saved only if you export or copy them, or if Ask AI reads them for a chat.
- **Serial numbers** of the hardware, titles of windows and the contents of network traffic are not read.

## Files that you share

Look at a file before you pass it on.

- **Incident files** contain the readings around a moment, the names of the busiest programs and of processes that started or
  ended, the kind of processor and system, and the names of drives and network adapters. On Windows they also list
  crashes and system events of that time, without their messages. Probe addresses appear only as numbers.
- **CSV files** contain what the list or chart shows. Those of the connections contain addresses.
- **Memory files** of a process, which you can save under "Control", can contain anything the program works with, such as passwords and
  documents.
- **Copied readings and details** go to the clipboard. Its history and synchronization follow the settings of your system.

## Ask AI

With a program on your own computer, such as Ollama, ResourceMon sends your questions and readings only to that program.

With Claude or OpenAI, the provider gets your question, the local time, the earlier messages of the chat and the readings that you
allow. At first, you see the readings and decide each time before they are sent. "Send readings" stops asking, and "No readings" sends
none. Readings can contain the names of programs, devices and services, and network addresses.

A chat goes to another online provider only after you agree.

## AI agents and the MCP server

The MCP server runs only when an AI client on your computer starts it, and it sends nothing over the internet itself. The client
passes its answers to its AI model, which may be online. They can contain the names of running programs, and the addresses
of connections if the agent asks for them. They never contain command lines, user names or the paths of programs.

To show whether Claude Code, Codex, LM Studio and Jan use the server, ResourceMon reads their settings files on your computer
when you open Preferences, "AI agents", or run `resourcemon mcp`. The installer and the uninstaller for Windows do that too, the first only if
you choose it there. Those files can hold details of your account. ResourceMon only looks for its own entry in them, and saves
and sends nothing from them. When you add or remove the server, it changes the file of LM Studio or Jan itself, and nothing but
its own entry in it.

## Delete what was saved

- **History:** Preferences, "History" has a button for each kind. Clearing the trends also clears the probes, and clearing usage
  also clears the memory of processes.
- **Chats:** "History" in the Ask AI panel. "Remove key" in Preferences deletes a key.
- **Background service:** "Remove the service" in Preferences asks whether its history should go too.
- **Everything else:** close ResourceMon and delete its folder. Uninstalling the app leaves that folder, and the service if it is
  installed.

## Questions

Ask in the [issues on GitHub](https://github.com/galenblakeman/ResourceMon/issues). They are public, so do not attach readings
that you want to keep private.
