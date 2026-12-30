# 0015: Layouts for the gauges, which a theme can suggest

Status: accepted, 27 December 2026. All steps below are built. Try the layouts in the [mockup](../design/gauge-layouts.html), which follows the
rules below: open the file in a browser.

## Context

The user chooses which gauges there are, in which order and in which style. Where they go is fixed: a strip at the top, all as
wide as each other, in at most two rows. So every setup has the same outline, and so has every theme, however different its colors
and gauges are.

## Decision

### What the user chooses

| Setting | Values | Key |
| --- | --- | --- |
| Position of the gauges | Theme default, Top, Bottom, Left, Right, Both sides | `gauge_side` |
| Beside the chart only | on or off, for Left, Right and Both sides. Without a choice, as in the theme | `gauges_beside_chart` |
| Size of a gauge | Normal, Large, A row of its own | `width` of a gauge |
| Begins a new row | by dragging with "Arrange gauges" | `new_row` of a gauge |

Changed on 29 December 2026: before, the size was a width at the top and a height beside the chart, where no gauge could have a row of its
own, and all sizes were dropped if one did not fit. Now one size means the same everywhere and shrinks step by step.

Changed on 29 December 2026: each theme keeps its own sizes, because sizes chosen for one looked like a mistake of the next. `width` is
that of the theme in use, and `theme_sizes` has those of the others and of readings outside the active layout. The order, the position and
new rows are still the same in all themes. A saved layout gives its sizes to the theme that it is applied in.

There is no free canvas. Gauges keep an order, and rows are filled from it, so nothing can overlap or be lost outside the window.

### Rules for a strip, at the top or at the bottom

1. Without a width or a row of the user, everything is as it is now, to the pixel. `gauges_in_row` stays for that.
2. Otherwise a gauge counts as one unit, or as two if it is large. A row is full at the number of gauges that fit beside each
   other today, and the gauges in it share its whole width by their units. The rows are about as long as each other.
3. If the rows, with their details if those are open, leave less than 200 points for the rest of the window, the last large gauge
   becomes normal, then the one before it, and after them those with a row of their own. If that is not enough, the rows are automatic.
   The settings stay, and the sizes return in a higher window. The menu of such a gauge and Preferences tell it. In the compact view, the height of the screen counts instead of that of the window.
4. At the bottom, the handle for the details is above the gauges and opens upward.

### Rules for a column, at the left, at the right or at both sides

1. It is 172 points wide, which leaves room for every style in every kind of frame. A large gauge is twice as high
   there: it has two of the places that share the height, with its history below its drawing, or a higher history if that is its
   drawing. In two columns at one side it has both instead. A gauge with a row of its own is above the columns, the chart and the
   lists, as wide as the window, and has no details there either. A new row counts for nothing. Where the window is too low
   for these sizes, they shrink one by one as in a strip.
2. The gauges share the height, up to 270 points each. The drawings keep their height of 98 or 116 points. With 48 points more,
   a gauge has its history below its drawing. Turbine and the styles that draw a history grow instead. If one of them is only
   text, each has up to 140 points. Changed on 29 December 2026: before, only Turbine had more than 140 points, and a part of
   the column stayed empty in most themes. With Both sides, a history or a larger drawing shows only if both sides have room
   for it, so that they look alike. The panels still fill their side. Pulse Ribbon always fills its panel.
3. If they are too many for one column at the left or at the right, there are two. All 12 fit in a window of the usual size, but not beside the blocks
   of LCARS, which need 1,084 points.
4. The chart and the lists keep at least 600 points, the least width of the window today. Where that or the height is not enough,
   also because Ask AI is open, the gauges are at the top until there is room.
5. The details have no place in a column. The hint of each gauge has some of them. For all of them, choose Top or Bottom.
6. With Both sides, each side has one column. The first gauges are at the left, in their order, and the others are at the
   right, so that both sides are about as high; a large gauge counts as two. The left has one more if that is the same. So the
   window needs 944 points, or 1,084 with the blocks of LCARS. Each side fills its height, so with an odd number the gauges at
   the right are higher.
7. `gauges_left` in the settings sets another number at the left. It counts places in the whole list, so that a gauge whose device is
   not there now does not shift it. Preferences shows it without gauges that have a row of their own. It is set by dragging a gauge to the other side, or in Preferences, where "Half of them" removes it.
8. With "Beside the chart only", the column ends with the chart, and the lists have the whole width below. The gauges take the number
   of columns that fits the height of the chart. If none does, the chart is as high as the lowest arrangement needs, and the
   handle between the chart and the lists stops there. That comes before a size shrinks. The lists keep their 200 points. Where that is not enough, or the chart
   is closed, the gauges are at the top. The blocks of LCARS for the lists are then at the edge of the window. Themes with Both sides
   begin with this, and the compact view has nothing below its gauges, so it counts for nothing there.
9. Quantum Columns has a layout of its own: one bank of 3 to 6 columns at the left, each 80 points wide, from a height of 420
   points on. With "Beside the chart only", the chart grows to that height. The bank shows only while Position is "Theme
   default", all gauges have the style of the theme, and none has a size or a new row of its own. "At the left" gives the usual columns.

### What a theme adds

`Design` gets a `side`. As with `gauges`, it is only a default, and every layout
works in every theme. High contrast has the plain one.

| Theme | Arrangement | Why |
| --- | --- | --- |
| Orbital | Both sides | Two banks of instruments. The panels with cut corners stack well |
| Airlock | Both sides | Its large turbines fill the height |
| Polar Vector | Both sides | Its segmented arcs frame the chart |
| Studio 84 | Both sides | Its analog meters frame the chart |
| Copper | Both sides | Its segmented arcs are instruments on a panel of brushed metal |
| Sapphire | Both sides | Its glass rings are high, and cost the chart no height there |
| Pulse Ribbons | Both sides | Its ribbons of recent readings frame the chart |
| Quantum Columns | Left | Its containment beams stand beside each other in one bank, as high as the window |
| Helix | Right | Its rings are the highest style. In a column they cost the chart no height |
| Phosphor, Phosphor Amber | Right | A column of instruments beside the screen of a terminal. Changed on 29 December 2026: before, they were at the bottom, as its status line |
| LCARS | Top | Its bands turn between the gauges and the chart |
| All others | Top | As now |

- Changed on 29 December 2026: no theme gives a gauge a size. Before, the first gauge was twice as wide in Event Horizon, Photon and
  Vector Cells, and a little wider in Quantum Columns. It looked like a mistake beside themes with equal gauges.
- The setting names what it stands for, such as "Left (theme default)", as the gauge style does.
- Changed on 30 December 2026: the themes with Both sides have "Beside the chart only" on, until the user turns it off. That is then off
  in every theme. Turning it back on, or "Reset to defaults", follows the theme again.
- **An update moves nothing.** Settings without `gauge_side` are read as Top. New settings begin with "Theme default". An on or off of
  `gauges_beside_chart` that is in the settings counts as the choice of the user.

Frames follow the side:

| Frames | In a column |
| --- | --- |
| None | The lines between gauges are level |
| Cut, Wrapped | The same panels above each other |
| Brackets, Edge | Only around or above the chart and the lists, as now |
| All | A gap of 8 points parts the gauges from the chart and the lists, which give it from their 600. Where these have no panel of their own, an upright line is at its edge |
| Rail (LCARS) | The blocks stay beside the chart and the lists that they are for, so the column is outside them. With both sides, they are between the left column and the chart. There they show from a width of 740 points on, as the chart and the lists keep 600. The bands show only with the gauges at the top. At the bottom, two blocks are beside the gauges |

### Where it is chosen

- **Preferences, Gauges**: Position is the first choice under "Shown gauges". Each gauge in that list gets its width and "Begins a new row". A small
  picture above the list shows the result, drawn by the same rules, because the main window only changes after Save.
- **On the dashboard**, as the last step: View, "Arrange gauges". Drag a gauge to its place, or its edge to another width. A drop
  between two rows begins a new one, and a drop at the other side changes how many are at each. Escape ends a drag, and the next one
  restores what was there. Preferences does the same with keys.
- **The pictures of the themes** in "Browse…" show the arrangement, and so does the line below them.

### The compact view

Its shape follows the position of the gauges, also that of a theme: a strip for Top and Bottom, and a column for Left, Right and
Both sides. The strip has the rows of the user. The column is 200 points
wide, so its menus go behind one button. It becomes a strip if the gauges are higher than the screen.

Changed on 28 December 2026, before any release had it: the shape was a setting of its own, `compact_shape`, so that the window
would not change its shape with a theme. One choice for both views is simpler, and whoever wants to keep a shape chooses a
position. The two views can no longer differ.

The one menu has the items of all four below each other, without their keys, and the topics of the tour open below instead of beside
it, because a menu cannot leave the window. The window grows while the menu is open. The buttons leave hardly any title to hold, so the
window is also dragged by its gauges. The width of the strip is kept for when it returns.

## How it is built

One function without drawing, `arrange` in `dashboard.rs`, takes the settings, the design of the theme and the room, and returns the
side and the rows, with the part of the width that each gauge takes. The dashboard, the compact view and the picture in Preferences
use it. The pictures of the themes are drawn from `side` alone, as they have three gauges and always room.

| Step | Contents | Also |
| --- | --- | --- |
| 1, done | Widths and new rows, the list and the picture in Preferences | Both views have it |
| 2, done | The four sides, `side` in `Design`, the pictures of the themes | New pictures in `docs/themes.md` for the five themes |
| 3, done | The compact column, with all menus behind one button | Tried on Windows only. The riskiest on Linux and on a Mac |
| 3b, done | Both sides | Orbital suggests it instead of the left, with a new picture |
| 4, done | Arranging on the dashboard, with the number at each side | Tried on Windows only, with simulated pointer input |

Each step can ship alone, with its texts in the nine languages and in the guide, which says now that the gauges are at the top.

Tests to write with the steps:

- No width or row chosen: the same rectangles as before, for 1 to 12 gauges.
- For 1 to 12 gauges, every side and windows from 600 × 480 on: nothing overlaps or leaves the window, and the rest keeps its room.
- Settings from before are read as Top, and a file with the new keys comes back the same.
- Every theme in every side, drawn without a window, as the gallery is now.

## Consequences

- The drawings cannot be higher than now. That needs new ones for about 25 styles. What is left of the height is for a history.
- Wide gauges are worth it for History line, History bars, Light trail and the bars. Dials only got more room around them at
  first. Changed on 28 December 2026: from 305 points on, a dial keeps 215 of them and has its history beside it, and what
  repeats, such as bars and cells, repeats more often instead of getting larger. The light of Light trail then only runs along
  the bottom, because around a wide gauge half of the scale looked like all of it.
- A change of the theme can move the gauges for those who leave Position at "Theme default".
- An older version ignores the new keys, and forgets them when it saves.
