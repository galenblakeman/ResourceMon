# 0008: One optional background service on Windows

Status: accepted by the owner, 25 December 2026

## Context

Three things that WinMon does need more than an ordinary program may do: traffic by program (the network events of
Windows are for administrators), the processor's temperature (a driver), and recording while nobody is signed in. WinMon
has three services for them. The owner wants all three things, and ResourceMon must keep working without them.

## Decision

- One service, `ResourceMonBackground`, from one small program without a window, `resourcemon-service`. It is off until the
  user installs it in Preferences or chooses it in the installer, where it is not chosen at first, and Windows then asks an
  administrator. A silent installation or update never installs it.
- It takes **no requests**. It writes what it knows to a named pipe that others can only read, and to its own history
  database. So nobody can make it do anything, and there is no protocol to attack.
- The app, the command line and the MCP server read the pipe through the same collector as everything else. A missing service
  means missing readings, as for any other reading.
- History of the service is in the same format as that of the app, in a file of its own. For each minute and each hour,
  the one that observed more counts. Nothing is added up twice.
- Its program and history are in `ResourceMon Background` below Program Files, where only administrators can change
  something. Only Windows, administrators and the user who installed it can read the history and the pipe.
- It also keeps the last hour in detail, a reading every two seconds, with the names of the busiest programs but no command
  lines or users. That is what its usage by program says too, and the same one user can read it. Installing the service is the
  consent: the app shows this hour even if its own "Keep history across restarts" is off, and copies none of it.
- It runs as the system account, because reading the driver and the network events needs that, and gives up all special
  rights but two.
- It works out traffic from sizes and process numbers only. Addresses and contents are not looked at.
- It counts which program reads from and writes to which volume, all the time. WinMon starts such a trace when a disk rule
  fires, for eight seconds, and needs an administrator then. Counting all the time needs no request from the app, so the service
  still takes none, and the seconds before the rule are known too. It uses places on the disk and thread numbers only, never
  names of files. If Windows had to throw events away, there is no answer instead of a wrong one.
- The temperature and the power come from the PawnIO driver if that is installed. ResourceMon does not install it. The three signed modules
  that the driver runs are part of the program; see [their note](../../crates/resourcemon-collectors/src/windows/background/modules/README.md).

- Since 28 December 2026 the user chooses what it does: count network use, count disk use, read sensors, record history and for
  how long, and start with Windows. Windows keeps the choices as words in the command line of the service, which only administrators can
  change. So there is still no request to the running service and no file of settings to protect. "Apply" installs it again with
  the new words, with one question of Windows for all of them. An update or repair keeps them. Without a recording, everything is
  read only every ten seconds, to forget the processes that ended.
- Since 31 December 2026 it can keep the seconds around spikes and freezes for as long as the averages, and
  the busiest programs of each minute. These two choices are off at first, because they name the programs of every user for days. See
  [ADR 0017](0017-programs-of-spikes.md) and [ADR 0018](0018-programs-by-minute.md).

## Consequences

- Another user of the same computer who wants this must install it again, and then the first one cannot read it any more.
- What one user's programs do is recorded for the user who installed the service, as with any administrator's tool.
- The service is not updated by itself. It tells its version, and an app that is newer offers the update once. After "Not now",
  the installed one goes on working, and "Update or repair" in Preferences replaces it at any time. Both sides leave out what
  they do not know, so versions can differ. The first version of the pipe, which was never released, did not have this.
- Since 31 December 2026 the app offers the update only if the service is older than the last version with a change worth asking an
  administrator for, not after each release. [Each release](../releasing.md#each-time) decides that by hand. Preferences names
  any older service.
- Reading every two seconds takes about 0.8% of one processor and 12 MB on the test computer, instead of 0.4% and 11 MB for a
  reading every five seconds without the detail.
- Sensors of the main board need code for each kind of monitoring chip. At first only the kind that most MSI boards have
  was read, because it is the only one there was a computer to try on. Since 29 December 2026 Nuvoton's NCT6779 and NCT679x are read
  too, as on many boards of ASUS and ASRock. They follow LibreHardwareMonitor and were only tried on a simulated chip. The
  firmware can lock them. ResourceMon does not unlock them, as other tools do, because that changes a setting of the chip.
  Boards that cannot be read say so in Preferences.
- Version 5 of the database adds received and sent bytes to the usage of programs.
