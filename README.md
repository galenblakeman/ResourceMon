# ResourceMon

A small, fast system monitor for Windows, macOS and Linux, written in Rust. It is a prototype that tests whether Rust
and egui can replace [WinMon](https://github.com/galenblakeman/WinMon),
[MacMon](https://github.com/galenblakeman/MacMon) and [LnxMon](https://github.com/galenblakeman/LnxMon).

![Dashboard with six gauges and a chart of the last two minutes](docs/images/dashboard.png)

It shows CPU, memory, GPU, disk and network activity with live charts, and a searchable, sortable process list. It has
WinMon's themes, chart palettes and gauges, a compact view, and small windows that follow one program. It
has a History window with longer trends, saved incidents, alerts and CSV export. It runs without administrator rights and
sends nothing anywhere. One-minute averages are kept for 7 days on your computer. Detailed readings, which name programs,
are only saved if you turn that on.

**Status:** version 0.1.0, not released. Tests and readings pass on Windows, macOS and Linux, on x64 and
ARM64. The window was measured on Windows 11 and tried on macOS and Linux; see
[platforms](docs/architecture/metrics.md#platforms).

## Build and run

Install [Rust](https://rustup.rs) 1.95 or later. Windows also needs the Visual Studio Build Tools with the C++
workload, and macOS the Xcode command line tools.

```sh
cargo run --release
```

The program is `target/release/resourcemon`. Settings are saved in `ResourceMon/settings.toml` in your configuration
folder: `%APPDATA%`, `~/Library/Application Support` or `~/.config`. Set `RESOURCEMON_SETTINGS` to use another file, and
`RUST_LOG=debug` to log details to standard error. Saved history and incidents are in the same folder as the settings.

## Documentation

- [Architecture](docs/architecture/overview.md) and [decisions](docs/adr)
- [What each reading means, and platform limits](docs/architecture/metrics.md)
- [Review of WinMon, MacMon and LnxMon, and feature comparison](docs/architecture/discovery.md)
- [Measurements](docs/benchmarks/results.md)
- [Security and dependencies](docs/architecture/security.md)
- [Progress, roadmap and recommendation](docs/roadmap/roadmap.md)
- [Working on the code](AGENTS.md)

## Licence

[MIT](LICENSE)
