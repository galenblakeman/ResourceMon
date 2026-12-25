# 0004: An unavailable reading is not zero

Status: accepted, 24 December 2026

## Decision

A reading that may be missing is an `Option`. `None` means that the platform does not offer it, access was refused, or
two passes are needed and only one has happened. The interface shows a dash or says what is missing, and charts leave
a gap.

`Collector::collect` always returns a snapshot. One failed source makes its own readings `None` and is logged; the
others go on.

Rates come from `RateTable`. A counter that went backwards was reset or wrapped, and gives `None` for one pass instead
of a huge or negative rate.

Several interfaces are never added up, because virtual switches, bridges and VPNs repeat the traffic of the adapter
below them. The overview follows the busiest interface instead.

## Consequences

- Callers must handle a missing value; the compiler checks that they do.
- `sysinfo` reports some missing values as zero. The collectors translate the known cases: volumes that never counted
  a byte, and processes of other users on macOS.
