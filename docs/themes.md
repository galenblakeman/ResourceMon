# Themes

All 31 themes of ResourceMon, by their style. Choose a picture to see it full size.

[Classic](#classic) · [Futuristic](#futuristic) · [Space](#space) · [Retro](#retro) · [Instrument dashboards](#instrument-dashboards) · [Gauge styles](#gauge-styles)

To use one, open Preferences, "Theme and charts" under "Appearance", and choose "Browse…". The theme System is Light or Dark, as your system is.
The chart palettes and gauges can be combined with every theme.

"Distinguish lines by pattern" in the same place gives the lines of the chart dashes and dots, besides their colors. Phosphor,
Phosphor Amber and Polar Vector always have them.

Many gauges show where almost full begins, at 85% and 95%, in two warning colors that stay quiet until the reading gets there. The
buttons, tabs and time ranges have the shapes and colors of their theme too. In a light theme, the number of a warning is on amber.
A gauge whose scale follows its readings, such as that of the network, tells the scale beside its name where there is room.

"Choose a theme" has a tab for each of these four styles, and every theme is in one of them. The tabs Light, Dark and Glass show
the same themes in another way. System is only in "All".

- **Light** has Light, Airlock, Candy, Polar Vector, Porcelain and Studio 84. All others are **Dark**.
- **Glass** has Crystal, Prism, Sapphire and Slate, which are dark. The glass needs Windows 11 from version 22H2 on. Elsewhere
  they are dark themes without it, and there is no such tab.

## Classic

| | |
| --- | --- |
| [![Light](images/theme-light.png)](images/theme-light.png) **Light** | [![Dark](images/theme-dark.png)](images/theme-dark.png) **Dark** |
| [![Candy](images/theme-candy.png)](images/theme-candy.png) **Candy** | [![Crystal](images/theme-crystal.png)](images/theme-crystal.png) **Crystal** |
| [![Evergreen](images/theme-evergreen.png)](images/theme-evergreen.png) **Evergreen** | [![Gunmetal](images/theme-gunmetal.png)](images/theme-gunmetal.png) **Gunmetal** |
| [![Midnight](images/theme-midnight.png)](images/theme-midnight.png) **Midnight** | [![Porcelain](images/theme-porcelain.png)](images/theme-porcelain.png) **Porcelain** |
| [![Prism](images/theme-prism.png)](images/theme-prism.png) **Prism** | [![Sapphire](images/theme-sapphire.png)](images/theme-sapphire.png) **Sapphire** |
| [![Slate](images/theme-slate.png)](images/theme-slate.png) **Slate** | [![Wildberry](images/theme-wildberry.png)](images/theme-wildberry.png) **Wildberry** |

**Candy** has cream buttons, and cherry pink for what is selected. In **Porcelain** the selection is blue, and in **Evergreen**
it is green. **Midnight** has a pair of curved scales on each gauge: the reading at the left, and its peak at the right.
**Sapphire** has rings of glass at both sides of the chart.

[Back to the top](#themes)

## Futuristic

Also in this group are the instrument dashboards [Synapse](#system-map-the-chart-of-synapse) and [Reactor](#load-dial-the-chart-of-reactor).

| | |
| --- | --- |
| [![Airlock](images/theme-airlock.png)](images/theme-airlock.png) **Airlock** | [![Helix](images/theme-helix.png)](images/theme-helix.png) **Helix** |
| [![Photon](images/theme-photon.png)](images/theme-photon.png) **Photon** | [![Polar Vector](images/theme-polarvector.png)](images/theme-polarvector.png) **Polar Vector** |
| [![Pulse Ribbons](images/theme-pulseribbons.png)](images/theme-pulseribbons.png) **Pulse Ribbons** | [![Quantum Columns](images/theme-quantumcolumns.png)](images/theme-quantumcolumns.png) **Quantum Columns** |
| [![Vector Cells](images/theme-vectorcells.png)](images/theme-vectorcells.png) **Vector Cells** |  |

**Polar Vector** is a light theme with rings of raised keys around their values on both sides of a fine blue grid.

**Quantum Columns**, **Vector Cells** and **Pulse Ribbons** replace the usual dials with containment beams, a
computation lattice and ribbons of the recent readings, which are wider where the load was higher. Their layouts put the instruments at the left, above the chart and on both sides.

[Back to the top](#themes)

## Space

| | |
| --- | --- |
| [![Corona](images/theme-corona.png)](images/theme-corona.png) **Corona** | [![Event Horizon](images/theme-eventhorizon.png)](images/theme-eventhorizon.png) **Event Horizon** |
| [![Orbital](images/theme-orbital.png)](images/theme-orbital.png) **Orbital** | [![Singularity](images/theme-singularity.png)](images/theme-singularity.png) **Singularity** |
| [![Solar Storm](images/theme-solarstorm.png)](images/theme-solarstorm.png) **Solar Storm** |  |

**Event Horizon** gives the first gauge twice the width of the others, with the same scale on both sides of a core that grows with it.

**Orbital** is a precision telemetry theme. Its live chart edge, quiet warning bands and fine instrument grid distinguish
the present from history, while each orbital gauge shows its recent trail, peak and warning sectors.

[Back to the top](#themes)

## Retro

| | |
| --- | --- |
| [![Copper](images/theme-copper.png)](images/theme-copper.png) **Copper** | [![LCARS](images/theme-lcars.png)](images/theme-lcars.png) **LCARS** |
| [![Phosphor](images/theme-phosphor.png)](images/theme-phosphor.png) **Phosphor** | [![Phosphor Amber](images/theme-phosphoramber.png)](images/theme-phosphoramber.png) **Phosphor Amber** |
| [![Studio 84](images/theme-studio84.png)](images/theme-studio84.png) **Studio 84** |  |

**Phosphor** and **Phosphor Amber** put the gauges at the bottom, as the status line of a terminal, and fill the selected button with
their green or amber. **Copper** puts precise dials on brushed metal at both sides of the chart.

**Studio 84** puts analog meters on both sides of a green oscilloscope chart, with a cream background for the process table.

[Back to the top](#themes)

## Instrument dashboards

Load dial and System map are in the **Chart** menu of every theme, and take the colors of the theme. Choosing the Reactor or
Synapse theme also chooses its chart, and the last standard chart returns with another theme. Choose any other chart from the
same menu.
The time range and Pause view controls also work in the instrument views. Hover for a sample, click to hold that time, or
Tab to the history region and use Left and Right to move between samples. The view then shows the readings of that time,
and the gauges stay live.
These views use the disk, network adapter, and GPU chosen under **Monitored devices**. A dash indicates a missing reading.

The instrument views are available on Windows, macOS, and Linux, with the same sensor availability as the standard
gauges. They use egui shapes and reuse the existing history. System map draws up to 40 time buckets and can miss short peaks
on long time ranges, while Load dial keeps them. The standard charts remain available for more detailed
history and for layouts with very little room. Screen readers can reach the history controls. The standard charts
provide a fuller textual description for some readings.

The native screenshots were checked at 1100 × 640 and 600 × 480 on Windows. See the
[CPU, GPU, and memory measurements](benchmarks/results.md#instrument-dashboards).

### System map, the chart of Synapse

[![Synapse on Windows](images/theme-synapse.png)](images/theme-synapse.png)

System map shows the machine as a network. Up to 64 logical processors orbit the CPU. Node size and connection strength
follow utilization. A GPU cluster sits opposite eight memory segments, each representing one eighth of memory capacity.
The two paths for each device show read and write or receive and send. Their strength increases logarithmically with
throughput. They use the first monitored disk and the selected network adapter.

CPU, memory, and GPU history appear as separate ribbons.
Active connections request animation frames every 125 ms while the window is focused and the history is live. Use
**Animate instruments** under **Preferences → Appearance → Theme and charts** to disable motion.

### Load dial, the chart of Reactor

[![Reactor on Windows](images/theme-reactor.png)](images/theme-reactor.png)

The dial shows load over time, clockwise from the earliest reading at the lower left to the latest at the lower right. Its
wide outer band is CPU utilization and the thin inner one is GPU utilization. Bars have the warning or critical color
where the load reached it, a dot is zero, and a missing reading leaves a gap. The ring in the middle shows CPU utilization
now.

The charts beside the dial show the temperature and power of the processor at the left and of the graphics card at the
right, with the same time from left to right. A moment that you hover over or click is marked in all of them. Sensors
that the computer does not have are left out. A low window has one chart on each side, and a narrow one only the dial.

The core labels warnings and critical readings with the affected resource. It uses the same utilization and temperature
thresholds as the standard gauges. Temperature charts use a 0–100 °C scale. Power uses watts where the sensor
reports them, on a scale that follows the highest reading in view, and a percentage for GPU power where only its share of
the limit is reported. The CPU ring has a moving marker while the dashboard is focused and live. **Animate instruments**
also controls this marker.

### Visual references

The designs draw on data-driven flow and spacecraft consoles. [Wind Map](https://www.moma.org/collection/works/163892?with_images=1) ·
[GMUNK](https://gmunk.com/TRON-Legacy) · [UISPACE](https://uispace.org/) ·
[Territory Studio](https://territorystudio.com/project/prometheus/) · [Cantina Creative](https://cantinacreative.com/series/falcon-winter-soldier) ·
[NASA Mission Control](https://www.nasa.gov/johnson/history/apollo-mcc-restoration/)

## Gauge styles

Choose **Chronos**, **Prism lens** or **Double bar** in **Preferences → Appearance → Gauges**, or from a single gauge's
menu. They follow the active theme and work with the existing chart, gauge positions, and details. They advance with each
telemetry sample.

[![Chronos gauges with Midnight on Windows](images/gauge-chronos.png)](images/gauge-chronos.png)

**Chronos** uses engraved scales, analog needles, hollow peak markers, and a segmented memory reserve. The outer ticks on
the CPU dial show recent load, from oldest at lower left to latest at lower right. Separate tracks show network receive and send.

[![Prism lens gauges with Porcelain on Windows](images/gauge-prism-lens.png)](images/gauge-prism-lens.png)

**Prism lens** is a ring of glass with the name, value, detail and peak inside it. The arc of the value is brighter at its
ends and tints the lens. High contrast uses a flat arc in the system colors.

[![Double bar gauges with Light on Windows](images/gauge-double-bar.png)](images/gauge-double-bar.png)

**Double bar** compares two readings of each device: receive and send for the network, read and write for a disk, usage and
temperature for the CPU, used and committed for memory, and usage and memory for a GPU. A gauge of a single measure, such as a
fan, has its current value and its average, and so has a device without the second reading. Bars with the same unit have the
same scale, and a hollow marker below a bar shows its peak. An outline without a bar means that the reading is missing. Chronos
has the same bars for the network.

[Windows performance measurements](benchmarks/results.md#gauge-styles)

[Back to the top](#themes)
