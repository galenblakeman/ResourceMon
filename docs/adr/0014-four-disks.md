# 0014: Up to four disks, by their place

Status: accepted, 27 December 2026

## Context

Every volume is read and is in every sample, but the dashboard, trends, CSV files and capture rules knew only two, as in WinMon. A
third drive could fill up without an alert.

## Decision

- **A disk is a volume in one of four places.** The first two keep their names in settings, history and files: `disk` and
  `second-disk`, and `secondary_disk_` for measures. The others are `third-disk` and `fourth-disk`, and `third_disk_` and
  `fourth_disk_`. Names of the volumes themselves would have made measures and rules without a fixed number.
- **Only the user chooses the third and the fourth.** Otherwise a USB drive or the drive of a cloud service would take a gauge.
  Until then no list, rule or answer mentions them.
- **One alert watches the free space of all volumes**, shown or not. It leaves out read-only ones, and those that report no
  activity, because the drive of a cloud service shows the space of an account. It also leaves out `/boot` and `/efi`, and
  volumes that are no larger than the limit, which would always be low.
- **The background service keeps every volume**, under names of its own such as `volume_active_percent`, because it does not know
  which ones the user chose. A reader takes the volume that the app showed as that disk at that time.
- **An incident file holds which volumes were shown**, so that a rule about the third disk opens with that disk.
- **New CSV columns are the last ones.** Palettes keep two colors for disks, so that files still work in WinMon. The other two are
  mixed from them, and have their own patterns of lines.

## Consequences

- Versions before this one cannot read settings that were saved by it, because they do not know the new rules. They keep the
  file, report it and use the defaults. The app, the command line, the MCP server and the service must be updated together.
- A fifth disk needs new names, measures and rules. A list of all drives would be better for so many.
- Older incident files do not say which volumes were shown, and open with the first two.
