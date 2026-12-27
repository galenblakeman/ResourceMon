# 0012: Readings on macOS come from its own programs and two libraries

Status: proposed, 26 December 2026.

## Context

The drawer below the gauges shows on a Mac what MacMon shows. `sysinfo` lacks most of it. MacMon uses native calls, some of them
private to Apple. Here, unsafe code stays in the Windows collectors.

## Decision

- **Memory** comes from the crate `systemstat`, and how short it is from the crate `macmon`. Without an answer of `macmon`, as on an
  Intel Mac, `sysctl` tells the latter.
- **The latency of disks** comes from `ioreg`, as in [ADR 0011](0011-lists-on-macos.md). It looks through all devices of the Mac, so it
  is asked in the first two passes and then every five seconds. The latency is the average over that time, and stays until the next
  answer. `ioreg` and `mount` tell every 30 seconds which volume is on which disk.
- **Time in programs and in the system** comes from the crate `systemstat`. Its average over the processors counts the last ones
  more, so the average is ours.
- **The fans, the temperatures of the processor and GPU, the speed of the processor, and the power and memory of the GPU** come from the crate `macmon`. It opens the sensors in half a second, so it has a
  thread of its own, and a pass takes the last answer without waiting. It is asked every two seconds.
- **The temperature of the built-in disk** comes from its sensor "NAND", which `sysinfo` lists. MacMon asks the disk itself with a native
  call. On an M2 Pro, idle and while writing, both were less than one degree apart.
- **Free space** is what `statfs` calls available, read through the crate `rustix`. `sysinfo` adds what macOS could delete, 3 GiB on the
  Mac of the test, so an alert about a full disk would come late.

## Consequences

- No unsafe code of ours and no administrator rights, but these crates have some. `macmon` uses interfaces that Apple does not
  document. After a new macOS, these readings can be missing.
- An Intel Mac has no fans, no temperatures, no speed of the processor, and neither power nor memory of the GPU. Other disks have no temperature.
- Starting programs costs processor time. With `vm_stat`, `sysctl` and `ioreg` in every pass, `resourcemon sample` took 6.4% of a core on
  an M2 Pro, and 4.2% as it is now, both measured side by side for 45 seconds.
- A short rise in the latency of a disk is less visible, as each value covers five seconds.
