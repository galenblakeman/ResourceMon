# Readings and platforms

Rates use decimal units (MB/s), sizes binary ones (GiB). A dash means that the reading is unavailable, which is not
zero.

| Reading | Meaning | Windows | Linux | macOS |
| --- | --- | --- | --- | --- |
| CPU, total and per logical processor | Share of time not idle | yes | yes | yes |
| Process CPU | Share of the **whole machine**, as in Task Manager and WinMon | yes | yes | own processes |
| Process memory | Working set or resident memory, including shared pages | yes | yes | own processes |
| Memory | Total, in use, available | yes | yes | yes |
| Swap or page file | Bytes in use | yes | yes | yes |
| Disk capacity and throughput | Per volume | yes | yes | yes |
| Network throughput | Per interface; totals since the interface started | yes | yes | yes |
| GPU use | Busiest engine | yes | AMD, NVIDIA | yes |
| GPU memory in use | Whole adapter | yes | AMD, NVIDIA | no |

The Linux and macOS columns describe what the `sysinfo` 0.40 source supports. On Linux, everything except GPU readings
was checked on a real system. On macOS nothing was.

## Limits

- **GPU, Windows:** needs a WDDM 2 driver. An integrated GPU shows only its reserved memory, not shared memory.
- **GPU, Linux:** AMD through sysfs and NVIDIA through its management library. Intel adapters may be listed without
  use. The virtual GPU in WSL is not listed.
- **GPU, macOS:** use only. Memory is shared with the system.
- **Processes, macOS:** other users' processes are listed, but their readings need administrator rights.
- **Disks:** the overview adds up volumes. On macOS several APFS volumes may report the counters of the same disk, which
  would count activity more than once. Volumes without counters, such as network drives, show a dash.
- **Networks:** interfaces are not added up, because virtual switches, bridges and VPNs repeat traffic. The overview
  shows the busiest.
- **Not tested:** more than 64 logical processors, more than one physical GPU of the same model, and battery use.

## Platforms

Tested on 24 December 2026.

| Platform | Compiles without warnings | Core tests | Real readings | Desktop app |
| --- | --- | --- | --- | --- |
| Windows x64 | yes | pass | pass, Windows 11 | runs |
| Linux x64 | yes | pass | pass, Ubuntu 24.04 in WSL 2 | not run |
| Windows ARM64 | yes | not run | not run | not run |
| Linux ARM64 | yes | not run | not run | not run |
| macOS ARM64 | yes | not run | not run | not run |
| macOS x64 | yes | not run | not run | not run |

"Compiles" means that `cargo clippy` checked every crate for that target from Windows. It does not link a program. The
CI workflow builds, tests and takes real readings on all six, but it has not run yet because the repository has no
remote.
