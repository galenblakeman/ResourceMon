# Themes

All 33 themes of ResourceMon, in the groups of "Choose a theme" in the app. Choose a picture to see it full size.

[Light](#light) · [Dark](#dark) · [Glass](#glass) · [Futuristic](#futuristic) · [Space](#space) · [Retro](#retro) · [Instrument dashboards](#instrument-dashboards) · [Gauge styles](#gauge-styles)

To use one, open Preferences, "Theme and charts" under "Appearance", and choose "Browse…". The theme System is Light or Dark, as your system is.
The chart palettes and gauges can be combined with every theme.

Many gauges show where almost full begins, at 85% and 95%, in two warning colors that stay quiet until the reading gets there. The
buttons, tabs and time ranges have the shapes and colors of their theme too.

## Light

Also in this group: [Airlock](#futuristic).

| | |
| --- | --- |
| [![Light](images/theme-light.png)](images/theme-light.png) **Light** | [![Candy](images/theme-candy.png)](images/theme-candy.png) **Candy** |
| [![Porcelain](images/theme-porcelain.png)](images/theme-porcelain.png) **Porcelain** | [![Polar Vector](images/theme-polarvector.png)](images/theme-polarvector.png) **Polar Vector** |
| [![Studio 84](images/theme-studio84.png)](images/theme-studio84.png) **Studio 84** |  |

**Candy** has cream buttons, and cherry pink for what is selected. In **Porcelain** the selection is blue.

[Back to the top](#themes)

## Dark

The Futuristic and Retro groups also include light themes.

| | |
| --- | --- |
| [![Dark](images/theme-dark.png)](images/theme-dark.png) **Dark** | [![Evergreen](images/theme-evergreen.png)](images/theme-evergreen.png) **Evergreen** |
| [![Gunmetal](images/theme-gunmetal.png)](images/theme-gunmetal.png) **Gunmetal** | [![Midnight](images/theme-midnight.png)](images/theme-midnight.png) **Midnight** |
| [![Wildberry](images/theme-wildberry.png)](images/theme-wildberry.png) **Wildberry** |  |

**Midnight** has a pair of curved scales on each gauge: the reading at the left, and its peak at the right. In
**Evergreen** the selection is green.

[Back to the top](#themes)

## Glass

All four are dark. The glass needs Windows 11 from version 22H2 on. Elsewhere they are dark themes without it, and
"Choose a theme" has no group for them.

| | |
| --- | --- |
| [![Crystal](images/theme-crystal.png)](images/theme-crystal.png) **Crystal** | [![Prism](images/theme-prism.png)](images/theme-prism.png) **Prism** |
| [![Sapphire](images/theme-sapphire.png)](images/theme-sapphire.png) **Sapphire** | [![Slate](images/theme-slate.png)](images/theme-slate.png) **Slate** |

[Back to the top](#themes)

## Futuristic

Also in this group: [Event Horizon](#space) and [Polar Vector](#light).

**Polar Vector** is a light theme with rings of raised keys around their values on both sides of a fine blue grid.

**Orbital** is a precision telemetry theme. Its live chart edge, quiet warning bands and fine instrument grid distinguish
the present from history, while each orbital gauge shows its recent trail, peak and warning sectors.

**Quantum Columns**, **Vector Cells** and **Pulse Ribbons** replace the usual dials with containment beams, a branching
computation lattice and folded signal paths. Their layouts put the instruments at the left, above the chart and on both sides.

Also in this group are the [Synapse](#synapse) and [Topograph](#topograph) instrument dashboards.

| | |
| --- | --- |
| [![Airlock](images/theme-airlock.png)](images/theme-airlock.png) **Airlock** | [![Helix](images/theme-helix.png)](images/theme-helix.png) **Helix** |
| [![LCARS](images/theme-lcars.png)](images/theme-lcars.png) **LCARS** | [![Orbital](images/theme-orbital.png)](images/theme-orbital.png) **Orbital** |
| [![Photon](images/theme-photon.png)](images/theme-photon.png) **Photon** | [![Singularity](images/theme-singularity.png)](images/theme-singularity.png) **Singularity** |
| [![Quantum Columns](images/theme-quantumcolumns.png)](images/theme-quantumcolumns.png) **Quantum Columns** | [![Vector Cells](images/theme-vectorcells.png)](images/theme-vectorcells.png) **Vector Cells** |
| [![Pulse Ribbons](images/theme-pulseribbons.png)](images/theme-pulseribbons.png) **Pulse Ribbons** |  |

[Back to the top](#themes)

## Space

The group also includes [Orbital, Singularity, Quantum Columns, Vector Cells and Pulse Ribbons](#futuristic) and the [Reactor](#reactor) instrument dashboard.

| | |
| --- | --- |
| [![Corona](images/theme-corona.png)](images/theme-corona.png) **Corona** | [![Event Horizon](images/theme-eventhorizon.png)](images/theme-eventhorizon.png) **Event Horizon** |
| [![Solar Storm](images/theme-solarstorm.png)](images/theme-solarstorm.png) **Solar Storm** |  |

**Event Horizon** gives the first gauge twice the width of the others, with scales on both sides of a ring.

[Back to the top](#themes)

## Retro

**Studio 84** puts analog meters on both sides of a green oscilloscope chart, with a cream background for the process table.

The group also includes [LCARS](#futuristic) and the [Forge](#forge) instrument dashboard.

| | |
| --- | --- |
| [![Copper](images/theme-copper.png)](images/theme-copper.png) **Copper** | [![Phosphor](images/theme-phosphor.png)](images/theme-phosphor.png) **Phosphor** |
| [![Phosphor Amber](images/theme-phosphoramber.png)](images/theme-phosphoramber.png) **Phosphor Amber** |  |

**Phosphor** and **Phosphor Amber** put the gauges at the bottom, as the status line of a terminal, and fill the selected button with
their green or amber. **Copper** has the same needles in sunken dials on brushed metal.

[Back to the top](#themes)

## Instrument dashboards

Synapse, Reactor, Forge, and Topograph each provide a view in the **Chart** menu. Choose any standard chart from the same menu.
The time range and Pause view controls also work in the instrument views. Hover for a sample, click to hold that time, or
Tab to the history region and use Left and Right to move between samples. The gauges keep showing live readings.
These views use the disk, network adapter, and GPU chosen under **Monitored devices**. A dash indicates a missing reading.

The instrument views are available on Windows, macOS, and Linux, with the same sensor availability as the standard
gauges. They use egui shapes and reuse the existing history. Each instrument view draws up to 40 time buckets and can
miss short peaks on long time ranges. The standard charts remain available for more detailed history and for layouts
with very little room. Screen readers can reach the history controls. The standard charts provide a fuller textual
description for some readings.

The native screenshots were checked at 1100 × 640 and 600 × 480 on Windows. See the
[CPU, GPU, and memory measurements](benchmarks/results.md#instrument-dashboards).

### Synapse

[![Synapse on Windows](images/theme-synapse.png)](images/theme-synapse.png)

Synapse maps the machine as a network. Up to 64 logical processors orbit the CPU. Node size and connection strength
follow utilization. A GPU cluster sits opposite eight memory segments, each representing one eighth of memory capacity.
The two paths for each device show read and write or receive and send. Their strength increases logarithmically with
throughput. They use the first monitored disk and the selected network adapter.

CPU, memory, and GPU history appear as separate ribbons. **Details** expands the current readings, including both
directions of disk and network throughput. Active connections request animation frames every 125 ms while
the window is focused and the history is live. Use **Animate instruments** under **Preferences → Appearance →
Theme and charts** to disable motion.

### Reactor

[![Reactor on Windows](images/theme-reactor.png)](images/theme-reactor.png)

The amber inner ring shows CPU utilization and the cyan ring nearest it shows GPU utilization. Two bands of radial
ticks show the same resources over time, from earliest at the lower left to latest at the lower right. The side banks
show temperatures, memory, power, and both directions of disk and network throughput.

The core labels warnings and critical readings with the affected resource. It uses the same utilization and temperature
thresholds as the standard gauges. Temperature bars use a 0–100 °C reference scale. Power uses watts where the sensor
reports them and a percentage for GPU power where only its share of the limit is reported. The CPU ring has a moving
marker while the dashboard is focused and live. **Animate instruments** also controls this marker.

### Forge

[![Forge on Windows](images/theme-forge.png)](images/theme-forge.png)

Forge uses mechanical needles and seven-segment readouts for CPU and GPU utilization. The capacity bank uses vertical
segments for system memory and GPU memory where the adapter reports capacity. The oscilloscope plots CPU and GPU
utilization on a common 0–100% scale and shows disk and network rates below it.

The scope and gauges update with the readings. Warning labels appear next to the needles when there's room. The
seven-segment displays round utilization to whole percentages and the smaller text shows the finer reading.

### Topograph

[![Topograph on Windows](images/theme-topograph.png)](images/theme-topograph.png)

Topograph maps time from left to right and plots each logical processor on its own terrain row. Elevation follows
utilization. Contours mark 25%, 50%, and 75%. Use **Previous** and **Next** to page through 12 processors at a time.
The GPU has its own profile below the CPU terrain. Hover over either plot to inspect the sample and its per-processor
readings.

The side of the map shows layered memory capacity, receive above and send below the network centerline, and separate
CPU and GPU temperature heat strips. Network heights use the largest displayed throughput. Thermal shading covers
25–100 °C, with readings beyond the ends retaining their numerical values. Choose **2D map** for a flat heatmap.
The flat view also appears automatically when the terrain gets too small. Topograph advances with the samples.

### Visual references

The designs draw on data-driven flow, spacecraft consoles, graticules, and contour maps. [Wind Map](https://www.moma.org/collection/works/163892?with_images=1) ·
[GMUNK](https://gmunk.com/TRON-Legacy) · [UISPACE](https://uispace.org/) ·
[Territory Studio](https://territorystudio.com/project/prometheus/) · [Cantina Creative](https://cantinacreative.com/series/falcon-winter-soldier) ·
[NASA Mission Control](https://www.nasa.gov/johnson/history/apollo-mcc-restoration/) · [Tektronix](https://www.tek.com/en/documents/primer/oscilloscope-basics) ·
[USGS](https://www.usgs.gov/faqs/what-a-topographic-map)

## Gauge styles

Choose **Chronos** or **Prism lens** in **Preferences → Appearance → Gauges**, or from a single gauge's menu. Both follow
the active theme and work with the existing chart, gauge positions, and details. They advance with each telemetry sample.

[![Chronos gauges with Midnight on Windows](images/gauge-chronos.png)](images/gauge-chronos.png)

**Chronos** uses engraved scales, analog needles, hollow peak markers, and a segmented memory reserve. The outer ticks on
the CPU dial show recent load, from oldest at lower left to latest at lower right. Separate tracks show network receive and send.

[![Prism lens gauges with Porcelain on Windows](images/gauge-prism-lens.png)](images/gauge-prism-lens.png)

**Prism lens** uses translucent-looking rings, a segmented memory band, and two illuminated throughput tracks. Layers and
edge highlights use simple geometry. High contrast uses flat instrument marks in the system colors.

[Windows performance measurements](benchmarks/results.md#gauge-styles)

[Back to the top](#themes)
