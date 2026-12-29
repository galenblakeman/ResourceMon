# Readings and platforms

Rates use decimal units (MB/s), sizes binary ones (GiB). A dash means that the reading is unavailable, which is not
zero.

| Reading | Meaning | Windows | Linux | macOS |
| --- | --- | --- | --- | --- |
| CPU, total and per logical processor | Share of time not idle | yes | yes | yes |
| CPU clock | Effective speed, which rises above the rated one while boosting | yes | mean of all processors | Apple silicon, mean of the cores that work |
| CPU time in programs | Share of the whole machine | no | yes | yes |
| CPU time in the system | Share of the whole machine | yes | yes | yes |
| Committed memory | As Windows counts it | yes | no | no |
| Disk response time | Mean time of a request, on macOS over five seconds | yes | yes | yes |
| Memory pressure | How short memory is | no | share of the last ten seconds in which something waited | normal, warning or critical |
| Cached and compressed memory | Files kept at hand, and the memory that compressed pages take | see the next rows | yes | yes |
| Paging reads | How often in a second the disk was read to bring memory back. Files that programs map into memory count too | yes | no | no |
| Process CPU | Share of the **whole machine**, as in Task Manager and WinMon | yes | yes | own processes |
| Standby, modified, free memory and the compression store | As Windows counts them. The store is the memory that holds compressed pages, not their size before | yes | no | no |
| Process memory | Working set or resident memory, including shared pages | yes | yes | own processes |
| Memory | Total, in use, available | yes | yes | yes |
| Process I/O | Files, networks and devices on Windows; files elsewhere | yes | own processes | own processes |
| Process GPU use and memory | Its busiest engine with what that does, and dedicated memory | yes | no | no |
| Process threads and handles | Number open | yes | no | no |
| Process with a window | Has a visible window with a title, which is not read | yes | no | no |
| Program title, publisher, version and icon | From the program's file | yes, unless protected | file path only | file path only |
| Swap or page file | Bytes in use | yes | yes | yes |
| Disk capacity and throughput | Per volume | yes | yes | yes |
| Disk active time | Share of the time a volume was busy | yes | yes | no, its gauge shows throughput |
| Disk use by program | What reached each volume, from the disk events of the kernel. Without volumes that span several disks | with the service | no | no |
| Network throughput | Per interface; totals since the interface started | yes | yes | yes |
| GPU use | Busiest engine | yes | AMD, NVIDIA | yes |
| GPU memory in use | Whole adapter | yes | AMD, NVIDIA | Apple silicon, its part of the shared memory |
| GPU temperature and fan | What the driver reports, as in Task Manager | yes | AMD, the fan only | Apple silicon, the temperature only |
| GPU power | On Windows percent of the most that the card may draw, from the driver. Not in watts: only NVIDIA's own library tells those, and it takes 19 MB of memory | yes | AMD, in watts | Apple silicon, in watts |
| GPU clock | Of the busiest engine that draws, from the driver | yes | no | no |
| GPU engine | What the busiest engine does, such as "3D" or "VideoDecode", in the words of Windows. None at rest | yes | no | no |
| GPU at its temperature limit | From the temperature that the driver warns of, or else the highest one that it names | yes | no | no |
| Disk temperature | The sensor of the whole drive, on Windows every 30 seconds | yes | no | Apple silicon, the built-in disk |
| Disk health | Life used, spare blocks and warnings of NVMe drives | yes | no | no |
| CPU temperature | The warmest sensor of the processor | with the service and PawnIO, tested on one Ryzen 9 9950X3D | yes, tested on one Ryzen 7 5800U | Apple silicon, the mean of the sensors in the cores, tried on one M2 Pro |
| CPU package power | The energy counter of the processor, in watts | with the service and PawnIO. Read on one Ryzen 9 9950X3D, not compared with another program | no | no |
| Fans, temperatures and voltages of the main board | The monitoring chip, a Nuvoton NCT6683, NCT6686 or NCT6687, as on most MSI boards, or an NCT6779 or NCT679x, as on many of ASUS and ASRock, without voltages. A fan shows up once it has turned | with the service and PawnIO. The values of one board (PRO X870E-P WIFI) were checked, and arrive through the service. NCT6779 and NCT679x were never tried on a real board. A fan can differ by 30% for one reading | no | Apple silicon, the fans only |
| CPU performance limit | How fast Windows lets it run. Less than 100% is held back | yes | no | no |
| System zones | Thermal zones of the firmware. They are not the processor, and many computers have none | yes, not seen on a real computer | no | no |

Linux and macOS were checked on real systems, except NVIDIA GPUs on Linux. How the readings of macOS are taken is in
[ADR 0012](../adr/0012-readings-on-macos.md).

In the process list, CPU, GPU and I/O are means of the last five seconds, as in WinMon, because readings of one second
jump. The small charts show single readings of what the list is sorted by, all on one scale. A group adds up its
processes, except for GPU use, where it takes the busiest one.

## Limits

- **Ending a process:** on Windows it ends at once. On macOS and Linux it is asked to end and may refuse. Processes that
  Windows depends on, ResourceMon itself and processes that need administrator rights are refused, and then none of a
  tree or group ends.
- **GPU, Windows:** needs a WDDM 2 driver. An integrated GPU shows only its reserved memory, not shared memory.
- **GPU, Linux:** AMD through sysfs and NVIDIA through its management library. Intel adapters may be listed without
  use. The virtual GPU in WSL is not listed.
- **GPU, macOS:** memory is shared with the system. An Intel Mac tells only the use.
- **Rated clock, Linux:** only where the driver of the processor tells it, as Intel's does.
- **Names of processes, Linux:** the kernel cuts them after 15 characters. The rest comes from the program's file, which
  other users' processes and scripts do not show.
- **Processes, macOS:** other users' processes are listed, but their readings need administrator rights.
- **Disks:** the dashboard shows two volumes, or up to four that are chosen in Preferences. A third or fourth is never chosen by itself.
  See [ADR 0014](../adr/0014-four-disks.md). A read-only one, such as a mounted disk image, and one
  under `/boot` or `/efi` become the second only when they are chosen. On macOS the hidden volumes under `/System/Volumes` are left out, because they
  repeat the figures of the startup disk. That one counts as writable, although macOS mounts it read-only. Volumes without
  counters, such as network drives or the root disk of some cloud machines, show a dash.
- **Networks:** interfaces are not added up, because virtual switches, bridges and VPNs repeat traffic. The dashboard
  shows the busiest, or the one chosen in Preferences.
- **Memory, macOS:** available means total minus in use, because `sysinfo` also counts memory in active use as available.
- **Not tested:** more than 64 logical processors, more than one physical GPU of the same model, and battery use.

## Platforms

Tested on 24 December 2026, and again on the M2 Pro and on a laptop with Linux on 26 December 2026.

| Platform | Builds, lints and tests | Real readings | Desktop app |
| --- | --- | --- | --- |
| Windows x64 | pass | pass, Windows 11 and CI | runs, measured |
| Linux x64 | pass | pass, Ubuntu 26.04.1 on a Ryzen 7 5800U, Ubuntu 24.04 in WSL 2 and CI | runs under X11, measured |
| Linux ARM64 | pass | pass, CI | see below |
| macOS ARM64 | passed in CI on 25 December. A day later two tests failed on the M2 Pro; both are corrected and were not run there again | pass, M2 Pro with macOS 26.6.2 and CI | runs, measured |
| macOS x64 | passed in CI on 25 December, not run since | pass, CI | see below |
| Windows ARM64 | pass | pass, CI | not run |

The [CI workflow](../../.github/workflows/ci.yml) builds, tests and takes real readings on a machine of each kind, on
Macs only when it is started by hand. Its machines have no screen, so it tests the interface without opening a window.

On the M2 Pro the first version, which had pages instead of the dashboard, showed live data. That run found three faults, since corrected: disk activity counted twice,
available memory too high, and an empty GPU memory card.

On 26 December 2026 the whole app was tried there, in a package made for the test. Its readings agreed with those of macOS: the
processor within 0.6 points of `top`, memory within 5 MB of `vm_stat`, swap to the byte, and disks and networks within 3% of
`iostat` and `netstat`. The two older faults with disks and memory had not come back. With the window in sight it took 70 MB as
Activity Monitor counts, or 120 MB of resident memory, and 0.48% of the whole machine, which is 4.8% of one core. One sampling
pass over 717 processes took 36 ms. The faults found are corrected, but were not looked at there since: the processor's
temperature, two tests, the first row of the terminal monitor, Command+H, disk images and their long names, and the name in the menu.
The speed of Wi-Fi is what macOS tells for that moment, which can be far below what the connection reaches.

On the same day it was tried on Ubuntu 26.04.1 with a Ryzen 7 5800U and its Radeon graphics, in Xfce on X11 over remote desktop.
Memory, swap, free space, sockets and GPU memory were the same as the system's, processor use was within 1 point of `top`, and
disks and networks were within 4%. With the window in sight for a minute it took 83 MB of memory when shared pages are split between
programs, 147 MB of resident memory, and 0.63% of the whole machine, which is 10% of one thread. Remote desktop offers no
graphics card, so the processor did the drawing.

The faults found there are corrected. The use of each logical processor, which was always 0%, was seen to work in WSL since.
The rest was not looked at on a Linux desktop since: hiding in the notification area, the shortcut, dragging with menus in the
title bar, and whole names of programs. Not tried on Linux: Wayland, drawing with the graphics card, NVIDIA and Intel graphics, and swap in use.
