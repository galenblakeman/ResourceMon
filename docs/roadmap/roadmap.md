# Progress, roadmap and recommendation

**Goal, set by the owner on 24 December 2026:** parity with WinMon's app, command line and MCP server. ResourceMon is no
longer a prototype. The [parity checklist](parity.md) shows each feature.

## Fewer questions about the background service · 31 December 2026

- **The app offers to update the service only for a change that is worth asking an administrator for**, not after each release.
  [Each release](../releasing.md#each-time) decides that. See [ADR 0008](../adr/0008-background-service.md#consequences).

## Freezes come first · 31 December 2026

Ten kept moments of a day of compiling had no freeze among them, and five were about paging.

- **"Kept moments" lists freezes and apps that did not respond first**, also in `resourcemon recorder` and the MCP server.
- **Paging counts after 30 seconds** instead of 3. See [ADR 0017](../adr/0017-programs-of-spikes.md#change-31-december-2026-freezes-come-first).

What remains: a compiler that fills the processor for 3 seconds is still kept.

## Every minute names its programs · 31 December 2026

A comparison with similar programs found that others name what was busy at any minute of the last days, while ResourceMon did so only near a spike.

- **"Keep programs by minute"** saves the five busiest programs for each kind of use, for up to 7 days. "Longer trends" shows them below the
  graph, and a diagnosis of a past time names them, also in the command line and the MCP server. See
  [ADR 0018](../adr/0018-programs-by-minute.md).
- **The app asks once more** after the update, because this shows when each program was used. The background service keeps them only if the
  user turns that on.

What remains:

- The size on disk is extrapolated from a few minutes on one computer.
- Nobody who speaks the other languages has read the new texts.
- More than 7 days. The charts, the command line and the MCP server end there.

## Freezes are kept, and a pause for looks · 31 December 2026

A review of the features found that the app could miss the very freeze that its README begins with.

- **Freezes, apps that do not respond and one busy thread are kept** as spikes are, with the readings around them. See
  [ADR 0017](../adr/0017-programs-of-spikes.md#change-31-december-2026-freezes-count-too).
- **"Kept moments" in "Longer trends"** lists them, and diagnosis, the command line and the MCP server tell them.
- **The first start on Windows shows what went wrong before**: shutdowns that were not expected and apps that crashed or did not respond in the
  last 30 days, from the logs of Windows.
- **The background service can keep them too**, off at first.
- **`dwm.exe` is no longer blamed** when another app does not respond. Windows draws a copy over such a window, and that copy counted too.

**No new themes, gauges, layouts or features of Ask AI until five people who are not the owner have each explained a real slowdown with the
app.** Mistakes in them are still corrected. They were most of the recent work, and nobody outside has said yet whether the main job is done.

What remains:

- How often a real freeze stops the readings is not known. It was tried with scripted readings and one process that was stopped on purpose.
- Whether the whole computer stood still or only ResourceMon cannot be told apart.
- Nobody who speaks the other languages has read the new texts.

## A first start that keeps its promise · 31 December 2026

A review of the interface found that a new user could not see which program caused a spike of yesterday, and was told so only then.

- **The first start tells what is recorded**, also after an update from an older version. It offers to keep the programs of spikes, which
  is ticked, to start at sign-in and to set up the background service. Nothing of spikes is saved in the app before the answer. See
  [ADR 0017](../adr/0017-programs-of-spikes.md).
- **History names a program.** A sentence above "Compare periods" says which one used most and which one rose most. The command line and the
  MCP server tell the same two. It claims no cause, because readings of the same time prove none.
- **The network has a strip of its own** in "Overlay" and in History. On the scale of the percentages, 235 KB/s looked like a load of 47%. So has
  a disk whose activity is not known.
- **A low window has numbers instead of gauges**, and the lists get the height. At 1280 x 680, the process list had four rows. A log beside
  the gauges, a tour and closed lists keep the drawings.
- **Delete asks whether to end the chosen process**, as "End process…" does. The choice "All" is now "All rows", and a change between
  percentages is in points.

Nobody who speaks the other languages has read the new texts. The pictures of the README are from before this.

## What a past spike was, and how sure that is · 30 December 2026

A review of version 8.6.0 found that a click on a past spike could name the wrong programs, the wrong drive, or call it normal.

- **Large programs stay in the comparison.** A program that was not there before a peak has no change, so small changes pushed it out of the
  first rows. Now it is ranked by what it used, and the largest is always among the first. Its change stays unknown.
- **A drive gets the programs that used it.** Diagnosis takes the readings of that volume, if the background service has them. Otherwise it says that
  the numbers are of all files, networks and devices, and that nobody knows which volume it was. Drives stay apart in the averages.
- **Diagnosis tells how much was observed**, for each resource and apart from readings nearby. Too few are "insufficient evidence", not normal.
- **"Keep programs of spikes"** keeps them for up to 7 days, across restarts. It was off at first; see the entry above and
  [ADR 0017](../adr/0017-programs-of-spikes.md).
- **Ask AI looks at what a number is about**, also in answers of Claude and OpenAI, and works out totals, differences and shares itself. See
  [ADR 0009](../adr/0009-ask-ai.md).

What remains:

- The background service keeps spikes only since 31 December 2026, and only if the user turns that on.
- Peaks of less than three seconds, and what happens later in a long one, are not kept. The limits cannot be changed.
- Without the background service nobody knows which program used which drive.
- The check of Ask AI finds only what a sentence says plainly, with a list of words for each language. It was tried with scripted answers. Neither
  the local nor the online models were measured again.

## Memory that grew by the hour with NVIDIA · 30 December 2026

Version 8.5.0 used 2.1 GB after 14.5 hours on a computer with an NVIDIA card: 157 MB more each hour of the night. NVIDIA's OpenGL
driver keeps memory for threads that start and end, and the app started one for each list of services and connections and for the
temperatures of drives. These now keep their thread. See the [measurements](../benchmarks/results.md#threads-that-come-and-go).

## LM Studio, Jan and Unsloth under AI agents · 30 December 2026

"AI agents" in Preferences, `resourcemon mcp` and the installer for Windows add the MCP server to LM Studio and Jan too. For Unsloth, which
lets no other program add one, the page copies the setup. Each app has one row now, with its button on the right. See
[ADR 0007](../adr/0007-command-line-and-mcp-server.md).

## Lists with the whole width in themes with both sides · 30 December 2026

Airlock, Copper, Orbital, Polar Vector, Pulse Ribbons, Sapphire and Studio 84 have "Beside the chart only" on by default now, and
their pictures show it. Settings and layouts that were saved with it on or off keep that. "Reset to defaults" follows the theme.

## D-Bus dependency fixes · 30 December 2026

The Linux desktop app now uses zbus 5.19.2 and zvariant 5.15.2, which fix
[RUSTSEC-2026-0740](https://github.com/RustSec/advisory-db/blob/main/crates/zbus/RUSTSEC-2026-0740.md) and
[RUSTSEC-2026-0741](https://github.com/RustSec/advisory-db/blob/main/crates/zvariant/RUSTSEC-2026-0741.md).
The zbus update also fixes RUSTSEC-2026-0724, so its exception is gone.

## A brown chart in Studio 84 · 29 December 2026

The chart of Studio 84 has a dark brown background and a bronze grid. The green ones clashed with its cream and tan window. The
lines keep their colors.

## Without Chronos · 29 December 2026

The gauge style Chronos is gone. Its dials were too fine for their size and suited no theme. No release had it. Copper has Geiger again,
still at both sides, and settings that name Chronos get Geiger.

Later that day Copper got Segmented arc instead, still at both sides. Both of Phosphor keep Geiger. They have their gauges at the
right now instead of the bottom.

## One size for each gauge · 29 December 2026

The menu of a gauge has "Size" with Normal, Large and "A row of its own" in every position, instead of a width at the top and a height
beside the chart. See [ADR 0015](../adr/0015-gauge-layouts.md).

- Beside the chart, a gauge with a row of its own is above all others, as wide as the window. Dragging it to a side undoes that.
- Without room for all sizes, the chart grows first, and then the gauges shrink one by one. Before, all sizes were dropped without a word.
- Both sides are about as high, and each fills its height. Rows at the top are about as long as each other.
- A new row begins only by dragging, with "Arrange gauges".
- Full-width gauges can be reordered above the side columns. Large gauges span both columns when they need two, including when every gauge
  is large. Themes remember sizes for readings outside the active layout, and switching themes keeps unsaved size edits in Preferences.
- With "Beside the chart only", Quantum Columns keeps its bank, for which the chart grows. With gauges at both sides, either both have
  histories or neither has. Taking back the look of a theme also takes back how many gauges are at the left.

Nobody who speaks the other languages has read the new texts.

## Gauges that are easier to read · 29 December 2026

After a review of all themes and gauges:

- The last blade, cell or block of Turbine, Honeycomb, Blocks and Cockpit fills in part, so that a load near zero does not look like one of 10%.
- The gauges of 13 more themes show where a warning begins. In Vector Cells and Quantum Columns these parts are quieter.
- Pulse ribbon draws the recent readings. Before, its shape was nearly the same at every load. Reactor core has the value on its wings
  and in its core only, with one mark for the peak.
- A gauge whose scale follows its readings tells the scale. Without room for both, it takes the place of the peak, which is in the hint.
- In a column, a gauge has its history below it where there is room. All gauges have the same size in every theme,
  and each theme keeps the sizes that are chosen in it.
- Sapphire and Studio 84 name the lines of the chart. "Distinguish lines by pattern" gives them dashes and dots in every theme.
- The light Colorblind palette has new colors: memory and the first disk looked the same with red-green color blindness.
- Chronos has the color of its resource, and brass only in Copper. In light themes, the number of a warning is on amber.

Nobody who speaks the other languages has read the two new texts.

## The menu of the title bar · 29 December 2026

A right click on the name or the free room in the title bar opens the menu of the chart, with the theme, the style and the position,
on Windows and where the app draws its title on Linux. In the compact view it has "Full view" too. The menu of the system still opens
with Alt+Space, and with a right click on the three buttons of the window.

The palette lists the themes, with "Browse…" for their pictures. The narrow column has "Theme" in its one menu. The small gauge
beside the palette has what that menu has for all gauges. It took the place of the button for Preferences, which are in the File menu.
"Size" there and in the menu of the chart gives all gauges one size at once. Quantum Columns offers it too, where its bank then ends.
"Reset to defaults" in both menus takes back the style, the size, the position and new rows of all gauges, also their own styles that
"Sync gauges" keeps. It leaves which gauges there are and their order, which "Reset layout" in the View menu brings back.
A Mac has neither, as its menus are at the top of the screen.
The same button below "Shown gauges" in Preferences brings those back too, but leaves the gauge style and "Sync gauges" above it.
Nobody who speaks the other languages has read the new
sentences of the guide.

## Menus of rows · 29 December 2026

- "Show in Processes" selects the one process that a row is about, such as the `svchost.exe` of a service. Before, it selected all
  processes of that name. Without such a process, or once it has ended, it still selects the program.
- Shift+F10 or the menu key opens the menu of the selected row, or of the row that has the focus. The menu key works on gauges too.
- What asks first or opens an editor ends in "…". "End group…" is only for a program with several processes.
- Items that cannot be chosen in the menu of a process say why. "Open file location" is in the menu of every row.

Nobody who speaks the other languages has read the new texts.

## Gauges apart from the chart · 29 December 2026

- With gauges at a side, every theme has a gap of 8 points and a line between them and the chart. Before, only LCARS and the nine themes
  with panels had the gap, and Sapphire, Photon, Synapse, Studio 84 and the two of Phosphor had no line either.
- Copper has the gauge style Chronos instead of Geiger, which both of Phosphor have, and Sapphire has Prism lens instead of Bottom
  bar. Both themes put the gauges at both sides, for those who follow the theme.
- Looked at on Windows only, in English: all 31 themes with gauges at both sides, and some at one side or beside the chart only.

## Load dial and System map in every theme · 29 December 2026

The views of Reactor and Synapse are the charts [Load dial and System map](../themes.md#instrument-dashboards) now, in every theme.
Each keeps its own time range and is part of a saved layout. The two themes still bring their charts, also from settings and
layouts of before. A chart too low for them shows Overlay instead. Nobody who speaks the other languages has read the new texts.

## Charts in Reactor · 29 December 2026

[Reactor](../themes.md#load-dial-the-chart-of-reactor) has charts now. The history of its dial was a few pixels high, and most of its cards repeated
the gauges. Its dial shows CPU and GPU load over time in two bands, with the history of temperature and power beside it. Drawing
it with an hour of history takes 1.0 ms a frame, no more than the standard charts of most themes.

## Saved layouts · 29 December 2026

View has "Save layout…", "Apply layout", "Manage layouts…" and "Reset layout", as Visual Studio has them for its windows. Ctrl+1 to
Ctrl+9 apply the saved ones, and "Previous layout" goes back. [ADR 0016](../adr/0016-saved-layouts.md) says what a layout has.
WinMon does not have this.

- Since 30 December a layout also has the style of all gauges and "Sync gauges". Before, only the styles of single gauges were saved.
- Looked at on Windows only, in English and in Dark. The menu of a Mac has the same items, but nobody has tried it there.
- Nobody who speaks the other languages has read the new texts.

## Double bar · 29 December 2026

Double bar is a [gauge style](../themes.md#gauge-styles) with two bars that belong together, such as receive and send or usage
and temperature, each with its peak. Readings without a partner have their average instead. The network gauge
of Chronos has the same bars: its own had no scale and no peak, and little traffic could not be seen.

Synapse and Reactor no longer repeat their name above the chart, and show the readings of the moment that one clicks.

## Gauge styles by their look · 29 December 2026

The styles are in the groups Dials, Bars, History and Illustrated (`Gauges::GROUPS`). Before, one of the four groups had almost
half of them, another only Mirror, and similar styles were apart. Each group is a submenu, in the menus of a right click and
in the list of Preferences. In the narrow column of the compact view it opens below its name. A single gauge is no longer offered
Core map or Mirror where it would draw another style instead. Three styles had the name of a theme and are now Reactor core
(Event Horizon), VU meter (Studio 84) and Segmented ring (Polar Vector). Settings keep their values. Nobody who speaks the other
languages has read the new names.

## Chronos and Prism lens · 28 December 2026

Chronos and Prism lens are individual [gauge styles](../themes.md#gauge-styles) that users can combine with their existing
theme and charts.

## Gauges with depth · 28 December 2026

Gauges that look like real instruments are shaded now, with light from the upper left as Orbit has it. They are still drawn with
plain shapes.

- Turbine has twisted blades, a round hub and a duct around it. Studio 84 has a frame that casts a shadow on the face, a shadow
  below the needle and a reflection in the glass, below the scale so that it stays readable. Thermometer is a round tube
  with a ball, and Event Horizon has a glowing ball in the middle.
- Bowl, Segmented arc, Needle and Geiger belong to several themes, so they follow the reflection of the theme. Their lit part is a
  round tube of metal in Gunmetal and of glass in Crystal and Prism, and Geiger is a sunken dial in Copper. In themes without a
  reflection, such as Phosphor, Light and Dark, they are as flat as before, and in high contrast too.
- Only what is lit is raised, or it would be hard to see where the value ends.

## Quieter zones and buttons in the colors of their theme · 28 December 2026

- Bowl shows where warning and critical load begin too, on a thin line outside, as Needle does. Of the styles without zones,
  those that draw a history and most round ones are left.
- Geiger dims the zones that the value has not reached, which looked lit. Segmented bar and Segmented arc mix them with the
  color of an empty segment, and that color is darker in Crystal, Gunmetal and Slate, where the zones were hard to see.
- High contrast has no zones, as it has no colors for them.
- The selected button is filled with amber in Phosphor Amber, copper in Copper, green in Evergreen and blue in Porcelain. Dark,
  Gunmetal and Slate give tabs and time ranges the corners of their other buttons.

The pictures of [themes](../themes.md) and the README are new, and show the controls and gauges of the sections below too.

## Dashboard controls in every theme · 28 December 2026

The remaining themes repeat details from their gauges and charts in their time ranges and activity tabs. Light, Dark,
Gunmetal and Sapphire put the ranges in a shared recess. LCARS keeps its wide rail and gives its selected block a dark
label window. Selection and keyboard focus each have their own cue.

## Candy controls · 28 December 2026

Candy uses cream for resting buttons and cherry pink for selections. The selected time range, activity tab and filter
choices each have a small inset yellow indicator.

## Solar Storm and Corona controls · 28 December 2026

Solar Storm puts a violet-to-teal edge on the active activity tab. Corona uses a narrow green halo on the selected time
range and activity tab, with a separate inner outline for keyboard focus.

## Orbital and Helix controls · 28 December 2026

Orbital repeats the chart's amber live edge on the selected time range and activity tab. Helix has recessed circular
bezels around its button icons and an arc of gauge ticks on each range and tab, lit while selected.

## Vector Cells and Quantum Columns controls · 28 December 2026

Vector Cells joins the time ranges with a rail and puts a hexagon at the end of each key and activity tab. Quantum
Columns gives each of these controls a vertical track and a diamond. Selection lights the marker in both themes.

## Studio 84 and Pulse Ribbons controls · 28 December 2026

The main chart's time ranges and the activity tabs now use cream keys and an amber lamp in Studio 84, and a cyan band
with a bright endpoint in Pulse Ribbons. Studio 84's Pause view and Resume live share a rocker that stays recessed and
lit while paused. Keyboard focus has its own outline.

## Seven gauges with depth · 28 December 2026

Orbit, Rings, Cockpit, Black hole, Corona, Ribbon and Polar Vector are larger in tiles of the same size and are shaded as
bodies in light from the upper left. Light and shadow are meshes whose color changes from point to point, without textures
or shaders, and nothing moves between two readings.

- Orbit has a planet and a moon, Black hole a disc whose light bends over the hole and is brighter on one side, and Corona
  long streamers among short rays. The curtain of Ribbon is taller, and its far folds are narrower.
- Rings and Polar Vector have a groove. The value of Polar Vector is inside it, and the peak of both outside, where it no
  longer covers the value.
- Cockpit shows where warning and critical load begin.
- In the four with text beside them, the drawing is half as wide as the tile, up to 80 points, and the details are in two rows.

## Checking and choosing gauges · 28 December 2026

Gauge peaks now use the same reading as the instrument. A whole network gauge leads with the busier direction, and Mirror
has separate readings and peaks for each direction. Narrow tiles reserve space for their values and details. All gauges
have a keyboard-accessible Details menu, unavailable readings have a name, and hollow peak markers are easier to tell apart
from live readings. The style chooser groups gauges by purpose and explains when another drawing will be used.

A review of all styles followed. Turbine, Honeycomb, Core map and Thermometer put a detail that is too long in two rows, and
Needle keeps a short one in one row. A low value lights one segment of Segmented bar and Segmented arc, and Numbers only
shows the peak.

## Zones and Range · 28 December 2026

- Needle, Geiger, Thermometer, Tape, Left bar, Bottom bar, Segmented bar and Segmented arc show where warning and critical load
  begin, as Orbit, Cockpit, Quantum column, Vector cells, Pulse ribbon and Studio 84 did. Rates, fans and watts have no such level.
- The new style Range shows what is usual: a band from the lowest to the highest reading in the time of the peak, a tick at the
  average, and the current value. WinMon does not have it. No theme begins with it.
- Tape keeps a detail that fits in one row, away from its pointer.

Not done: zones for the styles that draw a history. Nobody who speaks the other languages has read the new paragraph of the guide.

## Themes after a review · 28 December 2026

- Warning and critical differ in brightness by at least 1.5 to 1 in every theme, not only in hue. A gauge that is almost
  full has a triangle after its name, an outline for a warning and filled for a critical one. High contrast has it too.
- The lines around controls have a contrast of 3 to 1 (`edge`), empty gauges one of 1.5 to 1, and a selected row stands out
  in Airlock, Polar Vector, Orbital and Studio 84. Polar Vector gives each line a width and dashes of its own.
- The frame of a theme no longer turns red for memory, which stays almost full on many computers.
- "Choose a theme" offers "With its chart palette and gauges" to whoever chose those apart from the theme. From Preferences
  its button says "Choose", because the theme is only used after "Save". The Glass group is hidden where there is no glass.
- In the lists of themes, each style is a submenu since 29 December 2026. The small colors beside the names went on
  31 December 2026, because most dark themes looked the same there; "Browse…" shows pictures.

## Gauges beside the chart only · 28 December 2026

- With the gauges at the left, at the right or at both sides, "Beside the chart only" ends them with the chart, so that the lists
  have the whole width below. It is in Preferences and in the menu of a right click, below the positions, and is off at first.
- The handle between the chart and the lists stops where the gauges would no longer fit.
- Nobody who speaks the other languages has read the new texts.

## Twice as high beside the chart · 28 December 2026

- A gauge that is twice as wide at the top or bottom is twice as high at the left, at the right and at both sides. Its drawing
  keeps its height and has the history of its reading below it. History line, History bars, History backdrop, Mirror and
  Light trail grow instead. In two columns at one side, such a gauge and one with a row of its own have both columns.
- The menu of a right click and Preferences say "Height" and "Twice as high" there. Where the window is too low for it, all
  gauges are as high until it is higher.

Not done: the compact column, where all gauges stay as high. The edge of a gauge cannot be dragged to change its height.
At both sides, the half at the left is counted in gauges, not in places. Not looked at in the app: each style twice as high.

## Wide gauges use their width · 28 December 2026

Every style was looked at twice as wide and in a row of its own. Before, 20 of the 31 only had empty space around them.

- From 305 points on, a dial keeps its size and has the history of its reading beside it. Needle and Tape show their detail
  there too. This is by the width alone, so few gauges of the normal width have it as well.
- Vector cells, Segmented bar, Event Horizon, Mirror and History bars repeat their parts more often instead of stretching
  them. A bar never covers less than two samples.
- Light trail runs only along the bottom of a wide gauge. Around it, 42% filled nine tenths of the lower edge.
- The dot and the peak of Pulse ribbon are exactly at their levels. They were at the nearest of 32 steps.
- Left bar, Bottom bar and Segmented bar write the peak beside their name, as the others do.

## A menu for the right mouse button · 28 December 2026

A right click anywhere on the chart or on the bar with the tabs of the lists opens a menu (`quick.rs`) with the theme, the style
and the position of all gauges, and "Arrange gauges". WinMon does not have this. At first it opened on any free room and had
the two views, "Keep on top" and Preferences too, which the menus above have.

- A gauge has a menu of its own, below its name: style, width, details, a new row and removing it. At first it had the other menu
  below that, which was too long, and "Style of Network" and "Gauge style" were hard to tell apart.
- "Add a gauge" is in the menu of a gauge, and alone in that of the free room around the gauges.
- "Use this style for all gauges" is in the menu of a gauge, because the way back to "Sync gauges" is now in the other one.
- Gauges fill the compact view, so their menu has "Full view" there. The theme and the position are in Preferences then.
- The title bar kept the menu of the system, until 29 December 2026.
- What is chosen applies and is saved at once. An open Preferences window takes it over, except what was changed there too.
- A style for one gauge turns "Sync gauges" off. The others then follow the general style, so styles they had before are gone:
  gauges that nobody touched would otherwise change as well.
- Rows of lists keep their own menus. There is no menu during the tour and while gauges are arranged.
- The compact view takes its shape from the position, also from that of a theme: a strip for the top and the bottom, and a column for
  the sides. Its own setting for that is gone. Its column opens lists below their names.
- Nobody who speaks the other languages has read the new paragraph of the guide.

## Precision telemetry · 28 December 2026

Orbital now treats visual effects as monitoring state: only the primary live trace glows, the chart marks its live edge
and warning ranges without motion, and the orbital gauges show a thirty-second trail, recent peak and threshold sectors.
Fine grids and quieter chart textures keep the denser treatment legible. Paused charts have no live-edge treatment.

## Quantum Columns, Vector Cells and Pulse Ribbons · 27 December 2026

Added three high-tech themes and three gauge families designed independently of the existing arcs and rings. Quantum Columns
puts containment beams at the left, Vector Cells gives the lead gauge a row of its own above a branching lattice, and Pulse
Ribbons frames the chart with signal paths on both sides. Each remains available as a gauge style and chart palette in every
theme.

On 28 December the three gauges were refined against the mockups. Pulse Ribbons gained filled bands and calibrated scales,
Vector Cells gained a branched lead instrument, and Quantum Columns gained a tall bank where there is room beside the chart.

## Event Horizon · 27 December 2026

Added a double-width lead gauge, mirrored reactor meters and pulse charts to the desktop theme gallery.

## Polar Vector and Studio 84 · 27 December 2026

Both light themes put gauges on both sides by default. Polar Vector uses segmented arcs and Studio 84 pairs analog meters with a dark green chart.

## The first prototype

| Milestone | State on 24 December 2026 |
| --- | --- |
| Discovery and architecture | Done |
| Workspace and shared models | Done |
| Real readings | Done on all six platforms. GPU readings are checked only on Windows x64 and an M2 Pro |
| Desktop dashboard, process table, charts | Done. Run on Windows, and by the owner on macOS and Linux |
| Cross-platform verification | Done, except the measurements in step 1 below: see [platforms](../architecture/metrics.md#platforms) |
| Profiling | Done on Windows |
| Security and dependency review | Done |
| CI | Runs on all six platforms for each push |
| SQLite history | Done with stage 5 below |
| CLI, MCP server | Deferred at first; now phase B |

## Recommendation

**Continue with Rust and egui. Finish validating on macOS and Linux with measurements, then add storage.**

For it:

- Every performance target is met, except memory on the first start after a build or graphics driver change.
- Running side by side on one machine, the window used less than half the processor time of WinMon's and under a
  fifth of its memory. WinMon does far more, so this shows room to grow, not a finished comparison.
- One code base builds and passes its tests on all six targets, and the same window runs on Windows, macOS and Linux.
  Only four small adapters are native.
- Tests drive the real interface without a window, in under a second.

Against it, or unknown:

- On a Mac and on Linux under X11 the window was tried and measured on 26 December 2026:
  see [platforms](../architecture/metrics.md#platforms). Long runs on both, and Wayland, are the largest open question.
- WinMon is about 259,000 lines. A rewrite is a long project, and most of its value is in history, incidents and
  per-app network data, which this prototype does not test.
- egui looks the same everywhere, not native, and its minor releases break code.
- Screen reader support works through UI Automation on Windows. It was checked with a script, not by a person using one.

Do not retire any current app on this evidence. Decide again after step 1 below.

## Plan

Each feature ships in the app, the command line and the MCP server before the next one starts.

| Phase | Contents | State |
| --- | --- | --- |
| A. History | Stages 1 to 5 below | Done on Windows |
| B. CLI and MCP foundation | Shared logic moves out of the window code. CLI: snapshots, processes, history, trends, incidents, export, as text and JSON. MCP: the same and capture rules, read-only | Done on Windows |
| C. Activity | Services, Connections, Usage and Startup in all three, and the owner of a port in MCP | Done on Windows, Linux and macOS |
| D. Live terminal and recording | CLI: interactive monitor, incident watch. MCP: record, watch and compare incidents, diagnose | Done on Windows |
| E. Deep Windows data | Hardware info, Reliability, network probes, signatures, crashes and system events. With an optional service: network traffic by app, sensors, recording while the app is closed | Done on Windows. The service was tested installed, except for disk use by program |
| F. Replacing WinMon | Memory growth, process controls. Guide, 10 languages, updates. CLI install and update. MCP guides for Claude Code and Codex | Started: what needs no decision of the owner is done on Windows |

Limits: the app under 100 MB and 1% of the processor when idle, the MCP server under 25 MB. WinMon retires only after a
run of a full day and a time of using both side by side. The owner reported both as complete on 27 December 2026. Whether
WinMon retires is still to be decided.

Decided by the owner on 24 December 2026:

- **Command lines and user names** as in WinMon: only in Properties and Copy details, never saved, never returned by the
  CLI or MCP server. See [ADR 0006](../adr/0006-command-lines-and-users.md).
- **Background services** in phase E are optional: for network traffic by app, for temperatures and fans, and for recording while
  the app is closed. Everything else works without them and without administrator rights.
- **WinMon's data:** history is not imported. Saved incidents are, if there are any worth keeping when phase F starts.
- **Ask AI and hardware tests:** left open here, and wanted since 25 December 2026.

## Phase C

- **Checked against Windows and WinMon on one PC:** the numbers of services, of TCP and UDP endpoints and of startup apps
  were equal. Processor time added up over 20 seconds was within 5% of Windows' own counters for the programs it tells about.
- **Added later:** pins, CSV files, the control of services, and looking at these lists at a moment of the past. That
  history is short on purpose, because whole lists are large.
- The Connections interface tests use scripted socket tables so they can run when Windows denies access to IP Helper.
  The native collector test still checks real loopback sockets.
- **Saved usage** is kept by the hour, so that days follow the local calendar. Where a time zone is not a whole hour
  from universal time, a day begins up to 45 minutes off.
- **macOS** has all four since 26 December 2026: Services lists the jobs of launchd there, without starting or stopping them. On
  one Mac there were as many connections as `lsof` lists. See [ADR 0011](../adr/0011-lists-on-macos.md). Linux has Usage and Connections, which had as many
  sockets as `ss`.

## Phase D

- **Checked on one PC:** a sample of 20 seconds beside one of WinMon gave the same averages for the processor and memory
  within 0.1 points. Both found nothing at its limit. No real slowdown was at hand, so a diagnosis with findings was only
  tested with made-up readings. The monitor was driven with keys in a real Windows console.
- **Compared again on 25 December 2026**, a second apart: memory, committed memory, free space, temperatures, and the five
  largest processes with their threads and handles were the same as WinMon's. So were the groups of services, and since they count private
  memory as WinMon does, the six largest had the same amounts too. Both diagnoses found nothing at its limit.
- **Checked on a Mac** on 26 December 2026: all five lists of the monitor in a real terminal. It opened at the end of the
  processes, which is corrected.
- **Checked on Linux** on the same day, in Xfce's terminal: tabs, tree, search, details, pause and help. That terminal keeps F1
  for itself.

## Phase E

- **Checked against WinMon on one PC:** the same groups of app failures with the same counts and times, the same numbers of
  shutdowns and updates in 7 days, and the same processor, board, memory, graphics, drives and network adapters. The signers
  of 15 running programs were those that PowerShell names.
- **Compared again on 25 December 2026:** the same five groups of failed apps in 30 days, the same startup apps (31 on, 7 off,
  1 unknown), and the same updates and shutdowns in 7 days. An incident saved over the time of a real crash kept that crash.
- **One difference on purpose:** WinMon counts event 129 of the Hyper-V hypervisor, which only says that it started, as a disk
  error. ResourceMon counts that number only from drivers of drives.
- **Network probes** ran for 24 seconds in the real app, against this computer and an address that never answers. Both were
  recorded as they should be.
- **Added later:** what an address answered is in detailed history and incident files, under its number.
- **Left out:** whether a certificate was revoked.
- **Needs the optional service, and the owner's consent to install it:** traffic by app, temperatures, fans, disk health,
  and recording while the app is closed.
- **macOS and Linux** have none of this but a short Hardware Info. It was looked at on both.

## Phase F

- **Done:** slow memory growth in all three programs; suspending a process, its priority, processors and efficiency mode,
  and saving its memory; the guide, in the app and as a file, with the setup for Claude Code and Codex.
- **Checked:** each change was made to a process of the tests and read back from Windows, and a suspended one was resumed
  before closing. Memory growth was tested with made-up hours. By 2026-12-26 the app had looked at 406 real processes
  for 17 hours and found none that kept growing.
- **The MCP server with a real client:** on 26 December 2026 the client of the official Rust SDK connected and listed all 31 tools. It
  called those that only read, except the two for incident files that need a file name, and got an answer from each. No model has used the server yet.
- **Not checked:** the dialog that chooses where a memory file goes.
- **MCP server compared with WinMon's** on 25 December 2026, tool by tool: see [parity](parity.md#mcp-server). What was worth
  having was added.
- **Decided by the owner on 25 December 2026:** Ask AI and hardware tests: yes. All 10 languages of WinMon. Installers and
  updates: yes. Starting and stopping services: yes. The background service of phase E: yes, also on the owner's computer.
  WinMon's incidents: only one was found, a CPU temperature capture of 1 December. ResourceMon opens it, and shows the same
  processor use at the same moment.
- **Ask AI** ran in the real app against a stand-in for a model server, with real readings. The owner then
  confirmed it with a real provider; which of the seven was not noted.
  Copy, Retry, charts and buttons to History and Processes came on 26 December 2026, checked in tests and drawn images only.
  Recording from the panel and changing a suggested rule came later that day, and were tried in the real app with a stand-in for a
  local model. On 29 December 2026 `gemma4:12b` in Ollama answered 10 of 10 questions with real readings, on a card with 16 GB
  and with Ollama's own settings. It chose fitting tools, but gave the use of a whole day as that of one hour. Before
  that day's changes it answered none of four; see [ADR 0009](../adr/0009-ask-ai.md). On 30 December 2026
  the same model answered 8 of 8 questions in LM Studio and in llama.cpp with 16,384 tokens. With their own settings LM Studio
  failed at 2 of 3, and llama.cpp filled the card and took 90 seconds for one. Unsloth Desktop chose 76,288 tokens for
  `Qwen3.5-9B` and answered all 14, but called a disk 30% full that was at 76%, so readings of disks now have that
  percentage. Jan was not tried.
- The [Ask AI live regression checklist](../ASK-AI-LIVE-REGRESSION.md) covers 20 prompts in one conversation, including
  follow-ups about the same CPU peak and checks for the charts and desktop actions. On 30 December 2026, a live
  OpenAI `gpt-5.4-mini` run improved from 4 to 16 passes after adding exact observations, a longer recent-history
  window, and verified desktop selection. The remaining failures were two memory-unit errors and two follow-ups
  that chose the wrong observation. A second run passed all 20 after supplying GiB values directly and retaining
  the original peak and the latest structured measurement for follow-ups.
  The same checklist with `gemma-4-12b-it` in LM Studio at 12,288 tokens produced 6 passes, 13 failures, and 1 cutoff.
  The desktop selection and Processes action worked. The local tool set exposed hourly summaries but lacked exact
  history and trend series, and the model lost the peak reference in later turns.
  After adding the history tools and bounding local conversation context, Gemma passed 12 prompts, failed 8, and
  completed every turn. It drew both CPU charts and opened the original sample in History. A separate run of
  `resourcemon-4b-v2-Q4_K_M.gguf` at the same context passed 6, failed 6, and returned no answer to 8.
  At 16,384 tokens the same GGUF passed 6, failed 4, and returned no answer to 10. The ten-minute chart and
  Processes action passed, while the selection and exact-peak follow-ups returned empty replies.
  A portable WinMon 7.1.0 run with the same GGUF and context passed 4, failed 7, and was blocked on 9. WinMon
  answered the current CPU and selected-process questions and opened the exact peak in History despite its reply
  claiming the sample was unavailable. ResourceMon had more passes overall, including the exact PID and Processes action.
  Rerunning WinMon with the same GGUF in Unsloth Desktop at its defaults gave 5 passes, 6 failures, and 9 blocked.
  The Processes and exact-peak History actions passed, and the 90-day missing-data question returned no usable answer.
  ResourceMon now answers explicit readings, selection, and exact-peak follow-ups directly. It builds JSON, comparisons,
  and native actions from the same structured readings. The trained GGUF live run with llama.cpp passed 19 prompts and
  failed 1. The only model reply correctly reported missing old history and made an unsupported 90-day retention claim.
  The separate 302-case evaluation passed 38–40 of 100 development read choices and 30 of 66 held-out read choices.
  Direct routing handled three distinct benchmark cases. All three also passed before the change.
  Local models now see tools suited to the current question. ResourceMon checks tool arguments before reading and
  uses exact minute windows for longer trends. When a model stops without a usable reply, the turn keeps the recorded
  values, any chart and the History or Processes actions that the readings support. The turn distinguishes an empty
  reply, a provider or parsing error, rejected tool calls and unavailable readings.
  A fresh live run with the same GGUF passed 19 prompts and failed prompt 15. The model again said the reading was
  unavailable and added an unsupported 90-day retention claim.
  In the 302-case evaluation, correct read choices rose to 57–59 of 100 on development and 42 of 66 on held-out.
  Development answers based on supplied readings scored 60–64 of 71, and the held-out score stayed at 31 of 35.
  The [Ask AI evaluation](../ask-ai-evaluation.md) is now in this repository: 68 development and 45 held-out questions about scripted
  readings. After local models got the same tools for every question, with clearer texts, `gemma4:12b` chose the right reading
  in 135 of 135 held-out questions, before in 102, and answered 131 right, before 104. It still added up two numbers wrongly
  once. The MCP tools for recent history now read what was saved, so a client that has just connected gets an answer.
  Since then totals, differences, percentages and GiB are in the shared results, filters take several names, and the numbers of a
  local model are compared with its readings. On 54 new held-out questions about numbers, asked three times, right answers rose from 140 to
  150 of 162, and answers with a number that is in no reading fell from 12 to 3. The check first questioned 4.7% of the right
  answers. Since it also uses the earlier answers of a chat, it was 1 of 81 in 30 newer questions. Asked again, the finished app answered 146 of the 162 right. Open: questions
  that need several readings and long chats did not get better, and one in Chinese got worse. Right numbers about rates are still questioned at times.
- **Hardware tests** ran on one PC: the processor and graphics adapter stayed at 100%, and the app still got a reading every
  second. Results were not compared with WinMon's side by side. On an M2 Pro and on a laptop with Linux the processor, memory,
  drive and network tests ran; the one for graphics is for Windows only.
- **Languages:** the window is in the 10 languages of WinMon. A test finds texts that a language lacks. A model made the
  translations from WinMon's words, and no speaker has read them. German, Russian and Japanese were looked at in the real app,
  the others not. The guide is in the same languages since 26 December 2026. A test finds paragraphs without a translation,
  changed commands and names that differ from the window's. One page of it was looked at in the app in each language. Messages of the operating system and
  numbers keep their form.
- **Menus in the title bar:** measured in the real window on Windows: size, edges, room to drag and the three buttons, also maximized
  and in the compact view. To try by hand: dragging, snapping, the menu of snap layouts, screens with different scaling, high
  contrast. In Xfce on X11 edges, corners, double-click and buttons worked. Every second drag was ignored, which is corrected but
  not tried again there. Snapping on Linux, and Wayland, were not tried.
- **Installers and updates** are written. The check of signatures has tests with a key made for them. The workflow
  "Packages" passed on 2026-12-26 on all six systems: it installed, ran and removed the Windows and Debian packages, and signed
  the Windows installers and the Mac apps. On 2026-12-27 the owner reported that the
  updater installed 8.3.1 over 8.3.0 on Windows. The Debian package and an update on a Mac were not tried on a real computer. 8.0.0 is the first published version. See [Making a release](../releasing.md).
- **The background service, installed on one PC** on 25 December 2026, in a build from before it counted disk use:
  - Two programs sent 160 MiB to each other at 3.9 MB/s. The list showed 3.9 MB/s, and once 4.9. Usage kept 296 of 320 MiB
    after two such runs, as the first and last seconds of a program are not seen.
  - The processor's temperature was within a degree or two of WinMon's and of the board's own sensor.
  - With settings that had no history, `trends`, `usage-history` and `history` showed what the service had recorded.
  - Two faults were found. One temperature in eight was missing, because the service waited 100 ms for its turn and another
    program kept it for 220. That wait also came between the clock and the counters, which made speeds wrong by up to a
    tenth.
- **The corrected service,** installed over it on 26 December 2026:
  - None of 47 temperatures was missing.
  - It kept the history, and all minutes of the night were there, also the one of the update.
  - **Disk use by program:** one program read 419,430,400 bytes past the cache, and all were counted. It wrote 905,969,664,
    and 0.2% more were counted, which are its other files. Windows threw no events away.
  - It took 10 ms of processor time per second and 27 MB of private memory, with disk use counted.
  - **Speeds were uneven:** a steady 21 MB/s was shown as 3 to 41, and traffic of 4 MB/s once as 2. Totals and averages are
    right. Windows hands events over up to 2.2 seconds late, so they counted in the wrong second.
  - A second build asked for the events before each reading. They then came at most 0.95 seconds late, and 21 MB/s was shown as 8
    to 35. That was not enough.
  - A third build sorts events by the time when they happened and publishes a second once it is complete, about one second
    later. The same 21 MB/s was then shown as 20.8 to 21.4, and 4.2 MB/s of traffic as 4.0 to 4.4, with the same totals. It took
    11 ms of processor time per second and 27 MB of private memory. None of 40 temperatures was missing.
- **Choices for the background service and how long history is kept** on 28 December 2026: tested without the installed
  service. Not tried yet on a real one: stopping, starting, applying changes, and starting only by hand after a restart.

## The stages of phase A

| Stage | Contents | State |
| --- | --- | --- |
| 1. Dashboard | One window as in WinMon: menus, gauges, one chart, activity tabs. System font, disk active time, CPU clock, Preferences in a window of its own | Done on Windows, looked at on a Mac and on Linux |
| 2. Charts (done on Windows) | Overlay, small multiples, heatmap, focus, logical processors, top processes, program usage. Ranges, pause, inspect a moment | |
| 3. Processes (done on Windows) | GPU, I/O, threads and handles. Icons, history, Top N, pins, groups, tree, properties, end process | |
| 4. Window extras (done on Windows) | Compact view, keep on top, tray, shortcut, pop-out monitors, custom palettes, background picture, high contrast | |
| 5. History (done on Windows) | SQLite, History window with comparisons and longer trends, incidents, automatic captures, alerts, CSV export | |

A stage is done when it matches WinMon side by side in a light, a dark and a translucent theme, stays under 100 MB and 1%
of the processor when idle, and passes CI on all six platforms.

The shortcut is
Ctrl+Alt+Shift+M and not WinMon's Ctrl+Shift+M, so that both programs can run. Change it when WinMon retires. It does
not work under Wayland. High contrast was checked with made-up colors, not by turning on that mode in Windows, and
keeps the colors of resources where WinMon uses only the text color.

Notifications
use the icon in the notification area on Windows. Elsewhere the program asks for attention in the Dock or task bar.
Memory passes the 100 MB target by about 0.5 MB after ten minutes with the default 30 minutes of history. See the
[measurements](../benchmarks/results.md).

Beside the phases: measurements on Linux under
Wayland and with a graphics card that draws, and on a Windows laptop with an integrated GPU. A look at the blurred themes on a
lit display.

Small items: a memory comparison of the `wgpu` renderer, and a table view of chart data for
screen readers.

## WinMon's look

Done on 24 December 2026: a trial with the Slate theme and Bowl gauge, then all 12 of WinMon's named themes, its Light and
Dark, its 19 chart palettes and its 10 gauge styles. Choose them in Preferences.
"Match theme" picks the palette that belongs to the theme.

| Part | Result |
| --- | --- |
| Colors | WinMon's own values, in `finishes.rs`. Colors that are hard to see on a theme become lighter or darker by WinMon's rule. Tests check the contrast of text and of every palette in every theme. |
| Blurred window | Crystal and Prism use Mica; Sapphire and Slate use Acrylic. Windows draws it from one safe call in `winit`, so no unsafe code was needed. The blur was captured in title bars. The content is drawn with WinMon's opacities but was captured only from the app itself, because the display was off. |
| Metal and glass headers | Copper and Gunmetal have fine lines, Crystal and Prism a reflection. The reflection is weaker than WinMon's in Copper and Crystal, to keep text on it readable. |
| Gauges | All styles have WinMon's shapes, peak marks and layout, and one height. Numbers shrink to fit a narrow window. |
| Directions | Read and receive are solid lines, write and transmit dashed, in the color of the resource. |
| Cost | None measurable: 13 to 15 ms of processor time per second and 88 to 89 MB with the bowl and history gauges, against 14 ms and 87 MB without. Themes make no difference either. Measured with the display off, so the cost of blending in Windows itself is not included. |
| macOS, Linux, Windows before 11 22H2 | The same colors without transparency. On a Mac, System, Light, Dark and seven of the named themes were looked at. Copper, Evergreen, Gunmetal, Porcelain and Slate were not. On Linux, Light, Dark, Crystal, Frost, Midnight and Porcelain were. |

The menus share the title bar on Windows, and on Linux unless that is turned off in Preferences. On a Mac they are at the top of the screen.

Since 26 December 2026 the drawer below the gauges has the rows of LnxMon on Linux. Looked at there with an AMD card. The fans
of a card and of a processor were only tested with made-up files.

On the same day it got the rows of MacMon on a Mac, see [ADR 0012](../adr/0012-readings-on-macos.md). Looked at on a Mac mini with
an M2 Pro. An Intel Mac, a Mac without a fan and one with several are untested.

## Themes with a design of their own

Done on 26 December 2026: Orbital, Helix, Photon, LCARS, Phosphor and Phosphor Amber. WinMon does not have them. Besides colors, each has a `Design` in
`finishes.rs`: a font, the shape of corners, a gauge, and how the chart's lines and the panels are drawn.

| Theme | Design |
| --- | --- |
| Orbital | Saira Semi Condensed, cut corners, the gauge Orbit, crosses instead of a grid, names at the ends of the lines |
| Helix | Exo 2, round buttons, the gauge Rings, lines that glow, light from above |
| Photon | Oxanium, square corners, the gauge Light trail, lines in steps |
| LCARS | Antonio, buttons in blocks of color, the gauge Blocks, small multiples as columns. In windows of at least 860 points, the ranges of the chart and the names of the lists are blocks on the left |
| Phosphor, Phosphor Amber | An old terminal in one color: Share Tech Mono, square corners, the gauge Geiger, faint lines of a screen behind everything, a line that wraps around the chosen tab |

In the two of Phosphor one hue has to do for all resources, so each has its own brightness and most have dashes of their own, with
names at the ends of the lines. The lines of the screen are a whole number of pixels apart, which was measured at 125, 150, 175 and
200%, and are never drawn over text. They cost 22 to 23 ms of processor time per second and 109 MB, against 24 ms and 104 MB with Dark.

"Browse…" beside the theme in Preferences opens a window with a picture of every theme (`gallery.rs`). The pictures are drawn from
the themes themselves, with made-up readings and each theme's own gauge, palette and font. A click shows that window alone in the
colors of the theme. In high contrast it keeps the colors of the system, which was not looked at.
Since 27 December 2026 it has tabs that show themes by their style, beside Light, Dark and Glass. Since 29 December 2026 the
styles are Classic, Futuristic, Space and Retro, and each theme is in one of them, because most of Space was in Futuristic too and
twelve themes were in none. `Theme::style` has the lists, and a theme without a style does not compile. System is only in "All".

On the same day WinMon's named themes got designs too, but for Copper, which only got an accent of its own. Light and
Dark got round buttons with a tint. See
[Looks](parity.md#looks). The blurred glass of Slate and Sapphire was not looked at with them.

- The needle in Copper would hide the clock and the temperature, so it has the gauge Geiger, which has a needle and shows both.
- WinMon's Frost was removed on the same day: once Light had round, tinted buttons, both looked nearly the same. Settings with
  Frost open with Light and keep the rest. Its chart palette, High contrast, can still be chosen.
- The gauge of a theme is only its default: every gauge and palette can be used in every theme.
- Since 27 December 2026 Midnight has the gauge Cockpit instead of Bowl. Memory did not become Honeycomb in any theme: at the
  usual width of the window it cuts off the amount.
- On the same day Sapphire got the gauge Bottom bar instead of Light trail, which it shared with Photon, and Crystal got Segmented
  arc instead of Bowl, which it shared with Prism. The disc of Black hole became fainter at low values, which it outshone.
- Characters that a font lacks, such as Japanese, come from the system's font.
- Cost, with five release builds running at the same time for 25 seconds: 21 to 26 ms of processor time per second and 106 to
  110 MB of private memory, against 24 ms and 107 MB with Dark.
- Looked at on Windows only, and only in English. There are no light versions.

Later that day the parts of a design became independent of each other, so that a new theme can combine them without new drawing code:

- `Lines` has separate fields for the form of the lines, what is behind them, their ends, glow, fill and patterns. A comparison of
  4,123 drawings of the charts and the gallery showed no difference in any theme.
- `Layers` took the place of a single texture: a reflection, a light, a pattern and a halo. Helix got hexagons and a glow around
  its panels. Menus and dialogs have a soft shadow in Candy and Porcelain, which was not looked at.
- `display` is a font for headings, tabs and the values of gauges. Crystal has Oxanium there and Midnight has Exo 2, with the
  font of the system for the rest.
- `Alert` colors a gauge from 85% and from 95%. Since 27 December 2026 every theme has one, and a test keeps its colors apart from
  those of the resources in the theme's own palette. In LCARS and Photon the bands or lines around the chart
  and the lists turn red too. Rates have no such level. Looked at with lower limits. High contrast has no alerts.

A review of the interface in every theme led to more changes on 27 December 2026:

- The gauges Orbit and Black hole are open at the bottom, as Rings is, so that a peak of 100% is not where 0% is. The peak of
  Turbine is at the blade that it lit last.
- Where the chart and the lists have less than 360 points together, only one of them is open. The button of the other one swaps
  them, and both return in a higher window. A tour still shows both. F8, Escape and End work without the chart too.
- The keyboard focus is outlined on chips and on the cells of lists too, and on a selected page in the color of its text. The accent
  color was the one behind it in five themes.

On 27 December 2026 Singularity followed: warm light on black, Exo 2, round buttons, no grid, and names at the ends of lines
that glow. It has two new parts, which other themes can use too:

- The gauge Black hole: the value is a ring of light, and the disc around it is brighter the higher the value is. The disc has the
  accent color of the theme.
- The pattern `Stars`, a tile that is drawn once. Unlike the other patterns it also lies behind charts.
  The stars keep their places in the window. They are faint, because they are behind the text of the lists too.

Later that day Corona and Solar Storm followed, two themes with an aurora behind the whole window: green rays around a point
overhead, and pink curtains with green lower edges. Both have Exo 2, round buttons, no grid, and names at the ends of lines that glow.
Their new parts can be used by other themes too:

- The lights `Rays` and `Curtains`: one picture of 512 by 320 pixels, drawn when the theme is chosen and stretched over the window.
  A test checks that no part of it is brighter than the highlight color, on which the contrast of text is checked. Names and
  lines become lighter where they need it, whatever the chart palette. Alerts need less contrast there, or their red would be pale.
- The gauges Corona, rays that light up around a ring, and Ribbon, a folded ribbon of light that gets longer. They have the accent
  and the color of the GPU, and only the ring or the dot at the start has that of the resource. An alert colors all of it.
- `strips` in `Lines`: the area below the first line is in upright strips.
- Cost, with four release builds running at the same time for 40 seconds: 29 ms of processor time per second and 110 to 111 MB, as
  with Singularity, against 29 ms and 106 MB with Dark.
- Looked at on Windows only, and only in English. The example chart in Preferences has neither the sky nor the strips.

Airlock followed on 27 December 2026, a light theme with a design of its own: white panels with cut corners on a pale hull, a cobalt
accent and Oxanium. Its gauges are turbines at both sides of the chart.

- Turbine is the first gauge that grows: beside the chart it is as large as its place allows, with the number below it, in every theme.
  That needs all gauges to be turbines, because gauges in a column have the same height. Otherwise they stay as they were.
- Looked at on Windows only, and only in English.

## Gauges to choose

Done on 27 December 2026. WinMon does not have this. Preferences, Appearance, Gauges lists the gauges of the dashboard: up to 12,
in any order, each with the style of all gauges or one of its own. The six resources stay the default. More than six continue in a
second row where the window is too narrow, and the drawer below opens for both rows.

- A gauge shows a resource or one of the measures that trends record (`resourcemon-monitor/src/reading.rs`), so the command line
  and the MCP server have the same readings. New among them: the memory of the GPU in percent, the power of the CPU in watts, and
  that of the GPU in watts or in percent of its limit. Windows only tells the percentage, so the gauge in watts is not offered there.
- Seven new styles, all drawn with plain shapes: Cockpit, Thermometer, Turbine, Mirror, Honeycomb, Tape and Core map. A new gauge
  begins with the one that suits its reading. Mirror needs two directions and Core map the processors: for other readings they are
  History bars and Honeycomb. Those with a number beside the drawing, as Orbit and Geiger have it, continue in a second row where
  the window is too narrow, for example beside Ask AI. They become Bowl only where two rows are too narrow as well.
- Gauges are dragged to their place in that list, or moved with the arrows, which also work with keys. Rows change places during the
  drag, and Escape puts the gauge back.
- A right click on a gauge of the dashboard or of the compact view opens Preferences, Appearance, Theme and charts. Removed on
  28 December 2026, when the title bar got a button for Preferences.
- "Sync gauges" is on by default and gives all gauges the general style, so a new theme changes all of them. The styles of single
  gauges are kept and return when it is off.
- "Browse…" beside the style opens a window with every style (`styles.rs`), and above them the gauges of the user in the one that is
  clicked. The list of gauges only shows a style beside each while they are not in step; that opens the same window for one gauge.
  This replaced the example gauges below the list, which with many gauges were far from what they showed.
- A temperature has the color of a warning from the limit of its capture rule on, and that of a critical one ten degrees above.
- Looked at on Windows only, in English, in ten setups of theme, width and style.

Later that day gauges got a width and rows, the first step of [ADR 0015](../adr/0015-gauge-layouts.md). WinMon does not have this
either.

- Each gauge in that list can be twice as wide or have a row of its own, and can begin a new row. A picture above the list shows the
  rows, for the main window as large as it was when Preferences opened. It does not know of Ask AI, which makes the rows narrower.
- Without room for these rows, they are automatic until there is. Without a width or a new row, a test keeps everything where it was.
- Looked at on Windows only, in English, in Photon, Porcelain, LCARS, Dark and Orbital, in the compact view and in the smallest
  window. Nobody who speaks the other languages has read the new texts.

The second step followed on the same day: the gauges can be at the top, at the bottom, at the left or at the right.

- Five themes bring a place: Orbital the left, Helix the right, both of Phosphor the bottom, and Photon a row for the first gauge. Only
  new settings follow them. An update moves nothing: files from before are read as "At the top".
- Beside the chart, gauges have no details to pull down, only the hint. The chart and the lists keep 600 points there. With less, the
  gauges are at the top until there is room.
- The pictures of the themes in Preferences and in [themes](../themes.md) show the places.
- Every theme is drawn at every side in a test, in the usual window and in the smallest. Looked at on Windows only, in English, in nine
  setups. The compact view keeps its shape.

The third step, also on that day: the compact view can be a column, 200 points wide.

- All menus are behind one button, below each other and without their keys. The window grows while the menu is open, and can be dragged
  by its gauges.
- Gauges that are higher than the screen stay a strip. The column keeps the width that the strip had.
- Screen readers can now open what opens below its name, such as the topics of the tour in that menu.
- Looked at on Windows only, in English, in seven themes. To try by hand: dragging the column, and all of it on Linux and on a Mac.

Then the gauges could also be at both sides, with the chart and the lists between two columns.

- The first half of them is at the left, in their order. An odd number leaves one more there. Below 944 points, or 1,084 with the
  blocks of LCARS, they are at the top.
- Orbital brings this place now instead of the left, for those who follow the theme.
- Looked at on Windows only, in English, in Orbital, LCARS, Dark, Porcelain and Photon.

As the last step, View has "Arrange gauges", which lets the gauges be dragged on the dashboard.

- A gauge goes to another place, to the other side or to a new row. With gauges at both sides, that sets how many are at the left,
  which Preferences can set too. The edge between two gauges changes their widths.
- Escape ends a drag, and then all of it. What would not fit is not offered.
- The text of a gauge took the drag, because it can be selected. That also kept the narrow column of the compact view from being
  moved by it, and is corrected for both.

## More than two disks

Done on 27 December 2026. WinMon shows two. Preferences, Monitored devices, has a third and a fourth disk, which are off at first.
They have what the first two have: gauges, charts, trends, CSV, capture rules and the diagnosis, also in the command line and the MCP
server. See [ADR 0014](../adr/0014-four-disks.md).

- The alert "Any disk, free space" watches all drives, shown or not.
- Incident files hold which volumes were shown, so that they open with the same disks.
- The terminal monitor shows as many of them as there is room for, and always the first.

## Less work on Linux

Done on 27 December 2026. Processes are read from `/proc` without `sysinfo`, and on all systems a reading draws one frame instead of
two. The app used 65 instead of 98 ms of processor time per second, see [Collectors on Linux](../benchmarks/results.md#collectors-on-linux).
The single frame was not looked at on Windows or a Mac.

## WinMon's keys and habits

On 2026-12-25 the desktop app was given the keys, menus and remembered choices of WinMon, and then what its lists still
lacked, such as traffic in Connections and the load at startup. The remaining differences are on purpose, and are in
[Parity](parity.md#interaction). The comparison was made from WinMon's code. The main windows
were then photographed side by side, see [Looks](parity.md#looks). The themes with names and the colors of the other windows followed on 2026-12-26.

## Audit of all crates

Done on 28 December 2026. All eight crates were read for errors, risks, slow paths and code that is not needed, and what was confirmed
is corrected. The largest corrections:

- The background service does not open the files of programs any more. It has the rights of the system, and needs no icons.
- On Linux and macOS, a second copy of the app does not overwrite the settings and chats of the first.
- Automatic captures of the same second have names of their own.
- Capture rules that a system cannot measure are refused instead of never firing.
- A clock that is wrong at the start does not delete saved history.
- The names of the lists stay beside the search in a narrow window. They were looked at in Russian on Windows.

The changes for Linux were tested without a desktop, and those for macOS were only checked by the compiler.

A second audit followed on 29 December 2026. The largest corrections:

- One unknown value in the settings, such as a theme of a newer version, does not reset all others.
- Two programs that begin a recording in the same second keep both.
- A service that stops is followed in the list, so that it can be started again.
- On macOS, a process that uses no processor time does not keep its last share.
- Icons are whole where Windows enlarges everything. This was not looked at on such a screen yet.
- Errors of the MCP server do not name the folder of the user.

A third audit followed on 31 December 2026. The largest corrections:

- The programs load the libraries of Windows only from its own folder. Another program could put a false one beside them, which
  then ran with administrator rights when the user let the service be installed.
- The installer of the service holds its own file from its start on, so that another program cannot take its place meanwhile. The
  few milliseconds before that stay open. Checking the signature of the copy would close them.
- Models in the cloud of Ollama are refused, because readings would leave the computer without a question.
- A question about the processor use of one program is not answered with that of the whole computer.
- An answer that was asked for again stays if the provider fails.
- A freeze of nearly two minutes during a peak is in its recording, and a shorter interval does not look like a freeze.
- "Reset chart view settings" in Focus does not hide the other resources in every other chart.

## More main boards · 29 December 2026

The background service also reads the temperatures and fans of boards with a Nuvoton NCT6779 or NCT679x, as on many of ASUS and
ASRock. This was only tried on a simulated chip, so it needs someone with such a board before a release names it. Chips of ITE,
as on most boards of Gigabyte, are not read. See [ADR 0008](../adr/0008-background-service.md).

## Log beside the dashboard · 30 December 2026

"Log" above the chart opens a log at the right. It has the averages of ten seconds and what happened between them.
Three buttons in it make it as high as the gauges, the chart or the window, and its left edge sets the width. Without
room for a height it has the next higher one, and in a window under 880 points there is no log. As high as the window, it is
below Ask AI while that is open. The [mockup of the places](../design/log-places.html) compares them, and the
[first mockup](../design/log-panel.html) has two that were not chosen. It keeps 1,000 lines of averages and 5,000 events in memory, so events stay longer. The averages are not
saved, because History has the readings. "Keep events across restarts" saves the events, see
[ADR 0005](../adr/0005-saved-history.md). "Log" in Preferences
has its pace, its limits, what it tells, and how new lines appear: at once, typed or decoded, with a flash for events
and an afterglow.

Since 31 December 2026 the newest 200 saved incidents have a line where they happened, whichever program saved them, and
a click opens them. The app looks into their folder every ten seconds while the log is open. The line of a rule becomes
the link itself once its capture is saved. Without its file a line leads to its moment. "Show in log" in the list of saved
incidents leads back. Without "Rules and their captures", the log leaves out what the rules of the app saved.

Left out on purpose:

- Processes that started or ended. A build would fill it, and History lists them for each moment.
- Crashes and apps that stopped responding. The app reads Windows events only when asked, so this needs a regular look.

## Instrument dashboards

Synapse and Reactor add a network of live devices and radial reactor instruments to the Chart menu. Both share the
live history and the controls for reviewing the past, and their motion can be turned off in Preferences.
See [Instrument dashboards](../themes.md#instrument-dashboards).

## Distribution

All versions since 8.0.0, except 8.2.0, are on GitHub, signed and with the notices of the dependencies and fonts.

| Channel | Needs |
| --- | --- |
| GitHub releases | Done, with checksums. Build provenance is missing |
| WinGet | 8.1.0 was [sent](https://github.com/microsoft/winget-pkgs/pull/518520), passed the checks and waits for a moderator. `packaging/manifests.sh` writes the files |
| Homebrew | Done: 8.3.1 is in the owner's tap. The same script writes the cask. Installing 8.3.0 from it and upgrading to 8.3.1 were tried on a Mac with Apple silicon on 2026-12-27, with the app closed. Homebrew first asks for `brew trust --cask galenblakeman/tap/resourcemon` |
| Linux | A Debian package first, as LnxMon has; then Flatpak, which must be tested because its sandbox hides processes |
| crates.io | Probably not. The crates serve this app and have no stable interface. |
