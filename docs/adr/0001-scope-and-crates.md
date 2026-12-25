# 0001: Validate the framework with three crates

Status: accepted, 24 December 2026. [ADR 0005](0005-saved-history.md) adds the storage crate

## Context

ResourceMon is meant to replace WinMon (WPF), MacMon and LnxMon (Avalonia) one day. The brief listed six crates.
During the work the owner narrowed the first prototype to the core framework and desktop UI. The CLI, MCP server and
SQLite storage wait until the framework is validated.

## Decision

| Crate | Holds | Must not contain |
| --- | --- | --- |
| `resourcemon-core` | Metric models, rates, bounded history, process search and sorting, the sampling thread | Operating system readings, UI types |
| `resourcemon-collectors` | Readings from the machine | UI types, history |
| `resourcemon-desktop` | egui application, settings | Operating system readings |

No crate exists yet for the CLI, MCP server or storage. They will use `Collector`, `Sampler` and `Snapshot` as the
desktop does. SQLite would add a C build and a file format to keep compatible before anything depends on them.

Tokio is not used. Sampling is one blocking loop, and one thread with a bounded channel is enough. The MCP server will
bring Tokio with it because `rmcp` needs it.

## Consequences

- Charts lose their history when the app closes.
- The settings page has a chart duration but no stored-data retention.
