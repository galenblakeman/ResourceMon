//! WinMon's main window: gauges on top, one chart below them, and the activity panel at the bottom. The gauges can also be
//! at another side.

use std::{
    ops::Range,
    path::{Path, PathBuf},
};

use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, EventFilter, FontId, Frame, Key, KeyboardShortcut,
    Layout, Modifiers, Rangef, Rect, RichText, Role, Sense, Shape, Stroke, TextEdit, Ui, UiBuilder,
    Vec2, ViewportCommand, WidgetInfo, pos2,
    text::{CCursorRange, LayoutJob, TextWrapping},
    text_edit::TextEditState,
    vec2,
};
use resourcemon_core::SystemSample;
use resourcemon_monitor::reading::Reading;

use crate::{
    activity::{Around, Event, Recorded, Tab},
    app::{ASK, App, LOG, PAUSE, SEARCH},
    ask,
    captures::{Captures, Outcome},
    chart::{self, Chart, ChartKind},
    finishes::{Design, Frames},
    format, gauges, instruments, log, pictures,
    processes::AVERAGE_SECONDS,
    rail,
    resources::{Devices, Resource, Row},
    settings::{
        GaugeSide, GaugeWidth, Gauges, HISTORY_MINUTES, LogHeight, MIN_WINDOW, PROCESS_TOP,
        Settings, ShownGauge, Theme,
    },
    theme::{self, DashboardControls, Palette},
    title,
    tour::{self, Place},
    widgets::{
        Check, Draw, activity_tab, announced, as_block, block, button_width, chart_range, chosen,
        collapse, dialog_open, icon_button, magnifier, menu_key, named_list, pause_button,
        picture_button, search_button,
    },
};
use crate::{lang::tr, tf};

const HEADER: f32 = 42.0;
const FOOTER: f32 = 36.0;
const SPLITTER: f32 = 10.0;
/// One of the three rows of details below a gauge.
const DETAIL: f32 = 24.0;
const DETAILS: f32 = 3.0 * DETAIL;
/// The width of a gauge beside the chart and the lists. Every style has room in it, in every kind of frame.
const COLUMN: f32 = 172.0;
/// What parts the chart and the lists from the gauges beside them. The chart gives it.
const GAP: f32 = 8.0;
/// A Quantum Columns instrument in its tall, narrow bank.
const QUANTUM_COLUMN: f32 = 80.0;
/// The most height that such a gauge takes. Its drawing stays as high as it is elsewhere, with its history below it.
const TALLEST: f32 = 270.0;
/// The same with one that is only text, which has no history to fill it.
const TALLEST_TEXT: f32 = 140.0;
/// The least width beside the names of the lists that the search needs. With less, it has a row of its own.
const SEARCH_ROOM: f32 = 290.0;
/// What the search and the chevron beside the names of the lists need at least.
const TAB_BUTTONS: f32 = 80.0;
pub const NEXT_LIST: KeyboardShortcut = KeyboardShortcut::new(Modifiers::CTRL, Key::Tab);
pub const PREVIOUS_LIST: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::CTRL.plus(Modifiers::SHIFT), Key::Tab);

fn details_id() -> egui::Id {
    egui::Id::unique("gauge details")
}

fn search_id() -> egui::Id {
    egui::Id::unique("search the list")
}

/// The least height of the chart and of the activity panel, headers included.
const LEAST: [f32; 2] = [190.0, 200.0];

/// Below this height only one of them is open at a time, as neither would be of use in its part.
const BOTH: f32 = 360.0;

/// Below this height, the gauges beside the lists are only numbers, so that the lists show more than a few rows. A window
/// is this low on a laptop with 768 lines, or with 1080 lines at 150%.
const LOW: f32 = 700.0;
/// The height of a row of gauges that are only numbers.
const NUMBERS: f32 = 30.0;

/// The least width of the chart between gauges and the log. The lists keep the whole width below them.
const NARROW: f32 = 420.0;

impl App {
    /// Keys for the lists, which also bring them back when they are hidden.
    pub fn activity_keys(&mut self, ctx: &egui::Context) {
        let search = search_id();
        let mut steps = 0_isize;
        ctx.input_mut(|input| {
            // With Shift first, as the other one also matches that.
            steps -= isize::from(input.consume_shortcut(&PREVIOUS_LIST));
            steps += isize::from(input.consume_shortcut(&NEXT_LIST));
        });
        let find = ctx.input_mut(|input| input.consume_shortcut(&SEARCH));
        if steps != 0 || find {
            if self.store.settings.compact {
                self.set_compact(ctx, false);
            }
            self.store.settings.activity_collapsed = false;
            self.chart_first = false;
        }
        if steps != 0 {
            let settings = &mut self.store.settings;
            let tabs: Vec<Tab> = Tab::available().map(|(tab, _)| tab).collect();
            let at = tabs.iter().position(|tab| *tab == settings.activity);
            let next = at.unwrap_or_default() as isize + steps;
            settings.activity = tabs[next.rem_euclid(tabs.len() as isize) as usize];
        }
        if find {
            self.search_open = true;
            ctx.memory_mut(|memory| memory.request_focus(search));
            let mut state = TextEditState::load(ctx, search).unwrap_or_default();
            let all = CCursorRange::select_all_str(&self.search);
            state.cursor.set_char_range(Some(all));
            state.store(ctx, search);
        }
        // Escape has already taken the focus away. It leaves a search before it leaves a past moment.
        if self.searching
            && !self.search.is_empty()
            && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.search.clear();
            ctx.memory_mut(|memory| memory.request_focus(search));
        }
    }

    pub fn dashboard(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        self.arranging_keys(ui.ctx());
        let palette = theme::palette(ui);
        let design = &palette.design;
        let mut whole = ui.available_rect_before_wrap();
        let room = whole.size();
        let log = self.log_place.filter(|log| log.height != LogHeight::Window);
        let taken = log.map_or(0.0, |log| log.of_strip);
        let settings = &self.store.settings;
        let mut placed = arrange_beside(settings, &self.devices, design, room, taken);
        // A log beside the gauges needs their height, and a tour and a drag need the gauges themselves.
        if room.y < LOW
            && !placed.side.is_beside()
            && !settings.activity_collapsed
            && log.is_none()
            && self.arranging.is_none()
            && self.tour.is_none()
        {
            let details = self.details_open(ui).1 * placed.rows.len() as f32;
            let drawn = self.strip_height(ui, &placed) - details;
            let count = settings.gauges(&self.devices).len();
            let row = gauges_in_row(count, room.x, None);
            placed.rows = (0..count)
                .step_by(row)
                .map(|at| vec![0.0; row.min(count - at)])
                .collect();
            placed.numbers = Some(drawn - placed.rows.len() as f32 * NUMBERS);
        }
        let beside_gauges = log.filter(|log| log.height == LogHeight::Gauges);
        self.quick.shrunk = !placed.shrunk.is_empty();
        if !placed.across.is_empty() {
            whole.min.y = self.gauges_across(ui, whole, &placed);
        }
        let mut area = whole;
        let mut sides = [Rect::NOTHING; 2];
        if placed.side.is_beside() && placed.of_chart.is_none() {
            (area, sides) = self.gauge_sides(ui, whole, &placed);
        }
        let blocks = design.blocks.filter(|_| design.has_rail());
        let blocks = blocks.zip(rail::place(area, placed.side.is_beside()));
        let column = blocks.map(|(_, (column, _))| column);
        let mut rest = blocks.map_or(area, |(_, (_, rest))| rest);
        let accent = self.accent(&palette);
        let blocks = blocks.map(|(colors, (column, _))| {
            let alert = accent != palette.accent;
            (if alert { [accent; 4] } else { colors }, column)
        });
        let strip = |app: &mut Self, ui: &mut Ui, area| {
            let strip = UiBuilder::new().max_rect(area);
            let strip = ui.scope_builder(strip, |ui| app.gauge_strip(ui, &placed));
            let gauges = area.with_max_y(strip.response.rect.bottom());
            tour::place(ui.ctx(), Place::Gauges, gauges);
            app.quick.panels.push(gauges);
            gauges
        };
        let mut bands = false;
        let mut top = None;
        if placed.side == GaugeSide::Top {
            let mut gauges = strip(self, ui, rest.with_max_x(rest.right() - taken));
            top = Some(gauges.top());
            if let Some(log) = beside_gauges {
                let place =
                    Rect::from_min_max(gauges.right_top(), pos2(rest.right(), gauges.bottom()));
                self.log_in(ui, place, &log);
                gauges.max.x = rest.right();
            }
            rest.min.y = gauges.bottom();
            if let Some((colors, column)) = blocks {
                let behind = palette.background;
                rail::bands(ui.painter(), column, gauges, colors, accent, behind);
                rest.min.y += rail::BANDS;
                bands = true;
            }
        }
        let below = rest;
        if placed.side == GaugeSide::Bottom {
            rest.max.y -= self.strip_height(ui, &placed);
        }
        ui.scope_builder(UiBuilder::new().max_rect(rest), |ui| {
            let beside = self.sections(ui, column, bands, (whole, top), &placed);
            sides = beside.unwrap_or(sides);
        });
        if placed.side == GaugeSide::Bottom {
            let place = below.with_min_y(rest.bottom());
            let gauges = strip(self, ui, place.with_max_x(place.right() - taken));
            if let Some(log) = beside_gauges {
                self.log_in(ui, place.with_min_x(gauges.right()), &log);
            }
            if let Some(([_, two, three, _], column)) = blocks {
                let area =
                    Rect::from_x_y_ranges(column, gauges.top() + rail::GAP..=gauges.bottom());
                rail::beside(ui.painter(), area, [two, three]);
            }
        }
        self.arrange_gauges(ui, &placed, room, sides, rest);
    }

    /// Draws the gauges with rows of their own above those beside the chart. Returns where they end.
    fn gauges_across(&mut self, ui: &mut Ui, area: Rect, placed: &Arranged) -> f32 {
        let palette = theme::palette(ui);
        let shown = self.store.settings.gauges(&self.devices);
        self.gauge_cells.clear();
        let strip = ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
            for at in &placed.across {
                self.gauge_row(ui, &shown[*at..=*at], &[1.0], 0.0);
                if palette.design.frames == Frames::None {
                    let line = Stroke::new(1.0, palette.border);
                    ui.painter().hline(area.x_range(), ui.cursor().top(), line);
                }
            }
        });
        let across = std::mem::take(&mut self.gauge_cells);
        self.gauge_cells.resize(shown.len(), Rect::NOTHING);
        for (at, cell) in placed.across.iter().zip(across) {
            self.gauge_cells[*at] = cell;
        }
        let gauges = area.with_max_y(strip.response.rect.bottom());
        if placed.rows.is_empty() {
            tour::place(ui.ctx(), Place::Gauges, gauges);
        }
        self.quick.panels.push(gauges);
        gauges.bottom()
    }

    /// Draws the gauges at the sides of `whole`. Returns what they leave of it, and their sides.
    fn gauge_sides(&mut self, ui: &mut Ui, whole: Rect, placed: &Arranged) -> (Rect, [Rect; 2]) {
        let [mut left, mut right] = placed.beside();
        if self.arranging.is_some() && placed.side == GaugeSide::Both {
            // A gauge can be dragged to a side that has none.
            (left, right) = (COLUMN, COLUMN);
        }
        let mut area = whole;
        area.min.x += left;
        area.max.x -= right;
        let sides = [
            whole.with_max_x(area.left()),
            whole.with_min_x(area.right()),
        ];
        for (gauges, rows) in sides.into_iter().zip(placed.sides()) {
            self.gauge_column(ui, gauges, placed, rows);
        }
        self.quick.panels.extend(sides);
        let palette = theme::palette(ui);
        let frames = palette.design.frames;
        // These have a gap and lines of their own around the chart and the lists.
        if !matches!(frames, Frames::Cut | Frames::Brackets) {
            let line = Stroke::new(1.0, palette.border);
            // The blocks of color keep the gap at both sides, and part the left one by themselves.
            let rail = frames == Frames::Rail;
            let inner = area.shrink2(vec2(GAP, 0.0));
            if left > 0.0 && !rail {
                area.min.x = inner.left();
                ui.painter().vline(inner.left() - 1.0, area.y_range(), line);
            }
            if right > 0.0 {
                ui.painter().vline(inner.right(), area.y_range(), line);
                if !rail {
                    area.max.x = inner.right();
                }
            }
        }
        (area, sides)
    }

    /// The most width that a log of this height can have beside a dashboard in `room`, and whether the gauges give it.
    /// `None` where it does not fit.
    pub fn log_beside(&self, ui: &Ui, room: Vec2, height: LogHeight) -> Option<(f32, bool)> {
        let settings = &self.store.settings;
        let design = theme::palette(ui).design;
        let placed = arrange(settings, &self.devices, &design, room);
        let columns = placed.side.is_beside();
        let strip = if placed.side == GaugeSide::Bottom {
            self.strip_height(ui, &placed)
        } else {
            0.0
        };
        // As `sections` has it: in a low window, only the chart or the lists are open.
        let open = !settings.chart_collapsed
            && (settings.activity_collapsed || self.chart_first || room.y - strip >= BOTH);
        let above = placed.side == GaugeSide::Top;
        let of_gauges = match height {
            LogHeight::Gauges if !columns => true,
            LogHeight::Chart if above => true,
            LogHeight::Chart if open => false,
            _ => return None,
        };
        let window = Rect::from_min_size(egui::Pos2::ZERO, room);
        let blocks = design.has_rail().then(|| rail::place(window, columns));
        let blocks = blocks.flatten();
        let blocks_wide = blocks.map_or(0.0, |(_, rest)| room.x - rest.width());
        // Blocks need as much beside them as in the smallest window, and so does a strip of gauges.
        let least = if of_gauges || blocks.is_some() {
            MIN_WINDOW[0]
        } else {
            NARROW
        };
        let sides: f32 = placed.beside().iter().sum();
        let widest = (room.x - sides - blocks_wide - least).min(ask::MAX_WIDTH);
        (widest >= ask::MIN_WIDTH).then_some((widest, of_gauges))
    }

    /// Draws the log beside the gauges or the chart. Its left edge changes its width.
    fn log_in(&mut self, ui: &mut Ui, area: Rect, place: &log::Place) {
        let palette = theme::palette(ui);
        let accent = self.accent(&palette);
        let mut asked = None;
        framed(ui, area, accent, |ui| {
            let options = &self.store.settings.log_options;
            asked = self.log.show(ui, &self.devices, options, place);
        });
        let id = egui::Id::unique("width of the log");
        let handle = Rect::from_center_size(area.left_center(), vec2(8.0, area.height()));
        let response = ui
            .interact(handle, id, Sense::drag())
            .on_hover_and_drag_cursor(CursorIcon::ResizeHorizontal);
        response.widget_info(|| WidgetInfo::labeled(Role::Slider, true, tr("Resize the log")));
        let mut wider = -response.drag_delta().x;
        if response.has_focus() {
            let filter = EventFilter {
                horizontal_arrows: true,
                ..Default::default()
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
            ui.input(|input| {
                wider += 10.0 * input.num_presses(Key::ArrowLeft) as f32;
                wider -= 10.0 * input.num_presses(Key::ArrowRight) as f32;
            });
        }
        if wider != 0.0 {
            // From what shows, not from a width that there was no room for.
            let width = (place.width + wider).clamp(ask::MIN_WIDTH, place.widest);
            self.store.settings.log_width = width;
        }
        let line = if response.hovered() || response.dragged() || response.has_focus() {
            Stroke::new(2.0, palette.accent)
        } else {
            Stroke::new(1.0, palette.border)
        };
        ui.painter().vline(area.left(), area.y_range(), line);
        self.log_asked(ui.ctx(), asked);
    }

    /// The color of what is around the chart and the lists, which can be that of an alert.
    fn accent(&self, palette: &Palette) -> Color32 {
        let frames = palette.design.alert.is_some_and(|alert| alert.frames);
        let latest = self.readings.latest().filter(|_| frames);
        let critical = latest.is_some_and(|sample| {
            let mut shown = self.store.settings.gauges(&self.devices).into_iter();
            // Memory stays almost full on many computers, and a frame that is always red says nothing. Its gauge
            // still has the color.
            shown.any(|(one, _)| {
                one.resource() != Resource::Memory
                    && palette.alert(one.strain(&self.devices, sample)) == Some(palette.critical)
            })
        });
        if critical {
            palette.critical
        } else {
            palette.accent
        }
    }

    /// The chart and the lists. `column` is where their choices have a place on the left, if they have one, and `bands` is
    /// whether it begins below those of the gauges. Gauges beside the chart only are drawn here, at the sides of `whole`,
    /// and their sides are returned. A log beside the chart begins at `top`, that of the gauges above the chart.
    fn sections(
        &mut self,
        ui: &mut Ui,
        column: Option<egui::Rangef>,
        bands: bool,
        (whole, top): (Rect, Option<f32>),
        placed: &Arranged,
    ) -> Option<[Rect; 2]> {
        let log = self.log_place.filter(|log| log.height == LogHeight::Chart);
        let area = ui.available_rect_before_wrap();
        let accent = self.accent(&theme::palette(ui));
        // A tour points at both.
        let touring = self.tour.is_some();
        let settings = &mut self.store.settings;
        // What gauges leave as numbers is for the lists. The chart stays as high as it would be below their drawings.
        let saved = placed.numbers.unwrap_or(0.0);
        let squeezed = area.height() - saved < BOTH
            && !touring
            && !settings.chart_collapsed
            && !settings.activity_collapsed;
        // Only for this frame, so that both return in a higher window.
        if squeezed && self.chart_first {
            settings.activity_collapsed = true;
        } else if squeezed {
            settings.chart_collapsed = true;
        }
        let saved = if settings.activity_collapsed {
            0.0
        } else {
            saved
        };
        let shared = area.height() - saved;
        let mut heights = split(shared, settings, placed.of_chart.unwrap_or(0.0));
        heights[1] += saved;
        if !settings.chart_collapsed && !settings.activity_collapsed {
            let handle = Rect::from_min_size(
                area.min + vec2(0.0, heights[0]),
                vec2(area.width(), SPLITTER),
            );
            splitter(ui, handle, shared, &mut settings.chart_share);
        }
        let mut chart = Rect::from_min_size(area.min, vec2(area.width(), heights[0]));
        let activity = Rect::from_min_max(pos2(area.left(), area.bottom() - heights[1]), area.max);
        let beside = |area: Rect| Some(Rect::from_x_y_ranges(column?, area.y_range()));
        let (mut left, below) = (beside(chart), beside(activity));
        if bands {
            left = left.map(rail::below_band);
        }
        let mut sides = None;
        let mut row = chart;
        if placed.of_chart.is_some() {
            row = Rect::from_x_y_ranges(whole.x_range(), chart.y_range());
        }
        let beside_chart = log.map(|log| {
            let left = row.right() - log.width;
            let from = pos2(left, top.unwrap_or(row.top()));
            let place = Rect::from_min_max(from, row.right_bottom());
            row.max.x = left;
            chart.max.x = left;
            (place, log)
        });
        if placed.of_chart.is_some() {
            let (rest, beside) = self.gauge_sides(ui, row, placed);
            (chart, sides) = (rest, Some(beside));
            // The blocks of the chart stay beside it, and those of the lists at the edge.
            if left.is_some()
                && let Some((column, rest)) = rail::place(rest, true)
            {
                left = Some(Rect::from_x_y_ranges(column, rest.y_range()));
                chart = rest;
            }
        }
        self.quick.areas.push(chart);
        framed(ui, chart, accent, |ui| self.chart(ui, left));
        framed(ui, activity, accent, |ui| self.activity(ui, below));
        if let Some((place, log)) = beside_chart {
            self.log_in(ui, place, &log);
        }
        if squeezed {
            let settings = &mut self.store.settings;
            let hidden = if self.chart_first {
                &mut settings.activity_collapsed
            } else {
                &mut settings.chart_collapsed
            };
            // If it was opened meanwhile, the other one makes room for it.
            self.chart_first ^= !std::mem::replace(hidden, false);
        }
        sides
    }

    /// Draws a gauge at the top of `place` in the panel of the theme, which is `panel` or as large as the gauge. Returns
    /// where the gauge ends.
    fn gauge(
        &self,
        ui: &mut Ui,
        place: Rect,
        gauge: (Reading, Gauges),
        panel: Option<Rect>,
    ) -> f32 {
        let palette = theme::palette(ui);
        let frames = palette.design.frames;
        let pulse = frames == Frames::Brackets && palette.design.gauges == Gauges::PulseRibbon;
        let look = match frames {
            Frames::Cut => Some((theme::cut(10), palette.card)),
            Frames::Brackets if pulse => Some((theme::cut(8), palette.card)),
            Frames::Wrapped if palette.design.gauges == Gauges::Vu => {
                Some((egui::CornerRadius::same(8), palette.card))
            }
            Frames::Wrapped => Some((egui::CornerRadius::ZERO, Color32::TRANSPARENT)),
            _ => None,
        };
        let empty = SystemSample::default();
        let sample = self.readings.latest().unwrap_or(&empty);
        let (devices, history) = (&self.devices, &self.readings.history);
        let seconds = f64::from(self.store.settings.peak_minutes) * 60.0;
        let interval = self.store.settings.monitoring.interval().as_secs_f64();
        let margin = if pulse && place.width() >= 145.0 {
            vec2(14.0, gauge_margin(frames).y)
        } else if gauge.1.or(palette.design.gauges) == Gauges::QuantumColumn
            && place.width() < 110.0
        {
            vec2(7.0, 9.0)
        } else {
            gauge_margin(frames)
        };
        let room = panel.map_or(0.0, |_| place.height() - 2.0 * margin.y);
        let layout = Layout::top_down_justified(Align::LEFT);
        let column = &mut ui.new_child(UiBuilder::new().max_rect(place).layout(layout));
        column.set_width(place.width());
        if self.arranging.is_some() || self.store.settings.compact && panel.is_some() {
            // Here a drag moves the gauge or the window, also by its text.
            column.style_mut().interaction.selectable_labels = false;
        }
        let below = column.painter().add(egui::Shape::Noop);
        let tile = Frame::new().inner_margin(margin);
        let tile = tile.show(column, |ui| {
            let tile = ui.scope(|ui| {
                gauges::show(
                    ui,
                    history,
                    gauge,
                    (seconds, interval),
                    devices,
                    sample,
                    room,
                );
            });
            // It would hide where a gauge can be dropped.
            if self.arranging.is_some() {
                return;
            }
            self.gauge_hint(tile.response, gauge.0);
        });
        if self.arranging.is_none() {
            self.gauge_stop(column, tile.response.rect, gauge.0);
        }
        if let Some((corners, fill)) = look {
            let panel = panel.unwrap_or(tile.response.rect).shrink2(vec2(3.0, 2.0));
            let line = Stroke::new(1.0, palette.border);
            let painter = column.painter();
            if pulse {
                let cut = 7.0;
                let left = panel.left_top();
                let right = panel.right_bottom();
                let start = [left + vec2(0.0, cut), left + vec2(cut, 0.0)];
                let end = [right - vec2(0.0, cut), right - vec2(cut, 0.0)];
                let rim = [
                    start[0],
                    start[1],
                    panel.right_top(),
                    end[0],
                    end[1],
                    panel.left_bottom(),
                ];
                painter.set(below, egui::Shape::convex_polygon(rim.to_vec(), fill, line));
                for edge in [start, end] {
                    painter.line_segment(edge, Stroke::new(1.6, palette.accent));
                }
            } else {
                let inside = egui::StrokeKind::Inside;
                painter.set(
                    below,
                    egui::epaint::RectShape::new(panel, corners, fill, line, inside),
                );
            }
        }
        column.min_rect().bottom()
    }

    /// Tells the details of a gauge while the pointer rests on it.
    fn gauge_hint(&self, response: egui::Response, reading: Reading) {
        response.on_hover_ui(|ui| {
            // A hint cannot leave the window, which can be as narrow as a gauge.
            let room = ui.ctx().content_rect().width() - 24.0;
            ui.set_max_width(room.min(ui.available_width()));
            let empty = SystemSample::default();
            let sample = self.readings.latest().unwrap_or(&empty);
            let info = &self.readings.info;
            for (name, value) in self.devices.details(reading.resource(), info, sample) {
                ui.label(format!("{name}: {value}"));
            }
        });
    }

    /// A stop for Tab, where keys open the menu of a right click. Without clicks, so that hints and drags stay.
    fn gauge_stop(&self, ui: &mut Ui, area: Rect, reading: Reading) {
        let palette = theme::palette(ui);
        let id = egui::Id::unique(("gauge menu", reading.key()));
        let stop = ui.interact(area, id, Sense::focusable_noninteractive());
        let label = tf!("Menu of {name}", name = reading.name(&self.devices));
        stop.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
        if stop.has_focus() {
            let line = Stroke::new(1.0, palette.accent);
            let inside = egui::StrokeKind::Inside;
            let painter = ui.painter();
            painter.rect_stroke(area.shrink(1.0), palette.corners(4), line, inside);
            let asked = ui.input_mut(|input| {
                input.consume_key(Modifiers::NONE, Key::Enter) || menu_key(input)
            });
            if asked {
                // The arrows then begin at the first item of the menu.
                stop.surrender_focus();
                ui.data_mut(|data| data.insert_temp(crate::quick::key_id(), area.center()));
            }
        }
    }

    /// The gauges as numbers, each beside its name, where the window is too low for their drawings.
    fn gauge_numbers(&mut self, ui: &mut Ui, placed: &Arranged) {
        let palette = theme::palette(ui);
        let line = Stroke::new(1.0, palette.border);
        let lined = palette.design.frames == Frames::None;
        let empty = SystemSample::default();
        let sample = self.readings.latest().unwrap_or(&empty);
        let shown = self.store.settings.gauges(&self.devices);
        let mut readings = shown.iter().map(|(reading, _)| *reading);
        let mut cells = Vec::new();
        for row in &placed.rows {
            let size = vec2(ui.available_width(), NUMBERS);
            let (area, _) = ui.allocate_exact_size(size, Sense::hover());
            let row: Vec<_> = readings.by_ref().take(row.len()).collect();
            // For the widest values, so that the others stay where they are when one changes.
            let needs = |size: f32, margin: f32| -> Vec<f32> {
                let need = |reading: &Reading| {
                    let value = gauges::widest(reading.unit(&self.devices));
                    let name = reading.name(&self.devices);
                    let texts =
                        gauges::text_width(ui, &name, size) + gauges::text_width(ui, value, 14.0);
                    texts + 8.0 + 2.0 * margin
                };
                row.iter().map(need).collect()
            };
            let (mut size, mut margin) = (12.0, 9.0);
            let mut widths = needs(size, margin);
            if widths.iter().sum::<f32>() > area.width() {
                (size, margin) = (11.0, 4.0);
                widths = needs(size, margin);
            }
            let all: f32 = widths.iter().sum();
            let mut left = area.left();
            for (reading, wide) in row.into_iter().zip(widths) {
                let across = Rangef::new(left, left + area.width() * wide / all);
                left = across.max;
                let cell = Rect::from_x_y_ranges(across, area.y_range());
                let id = egui::Id::unique(("gauge number", reading.key()));
                self.gauge_hint(ui.interact(cell, id, Sense::hover()), reading);
                let (value, _) = reading.gauge_text(&self.devices, sample);
                let strain = reading.strain(&self.devices, sample);
                let color = palette.alert(strain).unwrap_or(palette.text);
                let mut inner = cell.shrink2(vec2(margin, 0.0));
                let wide = gauges::text_width(ui, &value, 14.0) + 8.0;
                let left_to_right = Layout::left_to_right(Align::Center);
                let name = RichText::new(reading.name(&self.devices)).size(size).weak();
                let place = inner.with_max_x(inner.right() - wide);
                inner.min.x = gauges::put(ui, place, left_to_right, name).right() + 6.0;
                let value = RichText::new(value).font(theme::semibold(14.0));
                gauges::put(ui, inner, left_to_right, value.color(color));
                self.gauge_stop(ui, cell, reading);
                if lined && left < area.right() - 1.0 {
                    ui.painter().vline(left, cell.y_range(), line);
                }
                cells.push(cell);
            }
            if lined {
                let edge = if placed.side == GaugeSide::Bottom {
                    area.top()
                } else {
                    area.bottom()
                };
                ui.painter().hline(area.x_range(), edge, line);
            }
        }
        self.gauge_cells = cells;
    }

    /// Draws gauges beside each other, each in its part of the width, and below them as much of their details as `open`
    /// says.
    fn gauge_row(&mut self, ui: &mut Ui, shown: &[(Reading, Gauges)], parts: &[f32], open: f32) {
        let palette = theme::palette(ui);
        let frames = palette.design.frames;
        let empty = SystemSample::default();
        let sample = self.readings.latest().unwrap_or(&empty);
        let (devices, history) = (&self.devices, &self.readings.history);
        let seconds = f64::from(self.store.settings.peak_minutes) * 60.0;
        let whole = ui.available_rect_before_wrap();
        let mut left = whole.left();
        let mut bottom = whole.top();
        let mut columns = Vec::new();
        for (gauge, part) in shown.iter().zip(parts) {
            let place = Rangef::new(left, left + whole.width() * part);
            left = place.max;
            columns.push(place);
            let place = Rect::from_x_y_ranges(place, whole.y_range());
            bottom = bottom.max(self.gauge(ui, place, *gauge, None));
        }
        if frames == Frames::None {
            // Also after the last one, if the row has room left.
            let ends = columns.iter().map(|place| place.max);
            for x in ends.filter(|x| *x < whole.right() - 1.0) {
                let line = Stroke::new(1.0, palette.border);
                ui.painter().vline(x, whole.top()..=bottom, line);
            }
        }
        ui.advance_cursor_after_rect(whole.with_max_y(bottom));
        let high = Rangef::new(whole.top(), bottom + open);
        let cells = columns.iter();
        let cells = cells.map(|place| Rect::from_x_y_ranges(*place, high));
        self.gauge_cells.extend(cells);
        if open > 0.0 {
            let size = vec2(ui.available_width(), open);
            let (area, _) = ui.allocate_exact_size(size, Sense::hover());
            let line = Stroke::new(1.0, palette.border);
            ui.painter().hline(area.x_range(), area.top(), line);
            let processes = self.readings.processes.as_deref();
            for (index, (column, (reading, _))) in columns.iter().zip(shown).enumerate() {
                if index > 0 {
                    let x = column.min;
                    ui.painter().vline(x, bottom..=area.bottom(), line);
                }
                let rows = reading.rows(devices, sample, processes, history, seconds);
                for (index, row) in rows.iter().enumerate() {
                    let top = area.top() + index as f32 * DETAIL;
                    let place = Rect::from_x_y_ranges(*column, top..=top + DETAIL);
                    // Half open, the drawer shows as much of a row as there is room for.
                    if place.top() < area.bottom() {
                        detail(ui, place.shrink2(vec2(9.0, 0.0)), area, row);
                    }
                }
            }
        }
    }

    /// Draws `rows` of the gauges above each other, beside the chart and the lists or alone. They share the height, and
    /// their details have no place there.
    fn gauge_column(&mut self, ui: &mut Ui, area: Rect, placed: &Arranged, rows: Range<usize>) {
        if rows.is_empty() {
            return;
        }
        let before: usize = placed.rows[..rows.start].iter().map(Vec::len).sum();
        let shown = self.store.settings.gauges(&self.devices);
        let order = placed.order();
        self.gauge_cells.resize(shown.len(), Rect::NOTHING);
        let palette = theme::palette(ui);
        let frames = palette.design.frames;
        let line = Stroke::new(1.0, palette.border);
        let margin = gauge_margin(frames);
        let tallest = if shown.iter().any(|(_, style)| *style == Gauges::None) {
            TALLEST_TEXT
        } else {
            TALLEST
        };
        // The height of a place here, and at the side that has more of them.
        let [tall, least] = if placed.quantum_bank && placed.of_chart.is_some() {
            [area.height(); 2]
        } else if placed.quantum_bank {
            [area.height() - HEADER - FOOTER; 2]
        } else {
            let places: usize = placed.places[rows.clone()].iter().sum();
            [places, placed.highest()].map(|places| (area.height() / places as f32).min(tallest))
        };
        let mut order = order.into_iter().skip(before);
        let mut top = area.top();
        let place = tall;
        for (row, places) in placed.rows[rows.clone()].iter().zip(&placed.places[rows]) {
            // A large gauge has two places.
            let [tall, least] = [place, least].map(|place| place * *places as f32);
            let mut left = area.left();
            for (index, (part, at)) in row.iter().zip(order.by_ref()).enumerate() {
                let gauge = shown[at];
                let wide = area.width() * part;
                let cell = Rect::from_min_size(pos2(left, top), vec2(wide, tall));
                let style = gauge.1.or(palette.design.gauges);
                let [room, least] = [tall, least].map(|tall| tall - 2.0 * margin.y);
                let high = gauges::height_beside(style, room, least) + 2.0 * margin.y;
                let middle = Rect::from_center_size(cell.center(), vec2(wide, high));
                self.gauge(ui, middle, gauge, Some(cell));
                self.gauge_cells[at] = cell;
                if frames == Frames::None && index > 0 {
                    ui.painter().vline(left, cell.y_range(), line);
                }
                left += wide;
            }
            top += tall;
            if frames == Frames::None && top < area.bottom() - 1.0 {
                ui.painter().hline(area.x_range(), top, line);
            }
        }
        let gauges = area.with_max_y(top);
        // With gauges at both sides, a tour points at the first ones.
        if before == 0 {
            tour::place(ui.ctx(), Place::Gauges, gauges);
        }
    }

    /// Where the gauges of the compact view are. There, the window is as high as they are. What limits them is the screen.
    pub fn compact_arrangement(&self, ui: &Ui) -> Arranged {
        let room = vec2(ui.available_width(), compact_room(ui));
        let design = theme::palette(ui).design;
        arrange(&self.store.settings, &self.devices, &design, room)
    }

    /// Whether the window is the narrow column of the compact view.
    pub fn is_column(&self, ui: &Ui) -> bool {
        self.store.settings.compact && self.compact_arrangement(ui).side.is_beside()
    }

    /// The gauges of the compact view.
    pub fn compact_gauges(&mut self, ui: &mut Ui) {
        let placed = self.compact_arrangement(ui);
        self.quick.shrunk = !placed.shrunk.is_empty();
        if !placed.side.is_beside() {
            self.gauge_strip(ui, &placed);
            return;
        }
        let design = theme::palette(ui).design;
        let high = placed.rows.len() as f32 * highest(&self.store.settings, &self.devices, &design);
        let (id, area) = ui.allocate_space(vec2(ui.available_width(), high));
        // Beside its buttons, the title has hardly any room to drag the window.
        let drag = ui.interact(area, id.with("move the window"), Sense::DRAG);
        if drag.drag_started_by(egui::PointerButton::Primary) {
            title::hand_over(ui.ctx(), ViewportCommand::StartDrag);
        }
        self.gauge_column(ui, area, &placed, 0..placed.rows.len());
    }

    /// How far the handle of the details was dragged, while it is, and how much of the details shows.
    fn details_open(&self, ui: &Ui) -> (f32, f32) {
        let pulled: f32 = ui.data(|data| data.get_temp(details_id())).unwrap_or(0.0);
        let settled = if self.store.settings.gauge_details {
            DETAILS
        } else {
            0.0
        };
        (pulled, (settled + pulled).clamp(0.0, DETAILS))
    }

    /// How high the gauges are with what shows of their details and the handle.
    fn strip_height(&self, ui: &Ui, placed: &Arranged) -> f32 {
        if placed.numbers.is_some() {
            return placed.rows.len() as f32 * NUMBERS;
        }
        let design = theme::palette(ui).design;
        let (_, open) = self.details_open(ui);
        let around = 2.0 * gauge_margin(design.frames).y + open;
        let mut shown = self.store.settings.gauges(&self.devices).into_iter();
        let rows = placed.rows.iter().map(|row| {
            let row = shown.by_ref().take(row.len());
            let row = row.map(|(_, style)| gauges::height(style.or(design.gauges)));
            row.fold(0.0, f32::max) + around
        });
        rows.sum::<f32>() + SPLITTER
    }

    /// The rows of gauges and the handle of their details, which is between them and the chart or the lists.
    fn gauge_strip(&mut self, ui: &mut Ui, placed: &Arranged) {
        if placed.numbers.is_some() {
            self.gauge_numbers(ui, placed);
            return;
        }
        let palette = theme::palette(ui);
        let frames = palette.design.frames;
        let line = Stroke::new(1.0, palette.border);
        let shown = self.store.settings.gauges(&self.devices);
        let (pulled, open) = self.details_open(ui);
        let upward = placed.side == GaugeSide::Bottom;
        if upward {
            self.details_handle(ui, placed.rows.len(), pulled, open, upward);
        }
        self.gauge_cells.clear();
        let mut rest = &shown[..];
        for (index, parts) in placed.rows.iter().enumerate() {
            if index > 0 && frames == Frames::None {
                let across = ui.available_rect_before_wrap().x_range();
                ui.painter().hline(across, ui.cursor().top(), line);
            }
            let (row, others) = rest.split_at(parts.len());
            rest = others;
            self.gauge_row(ui, row, parts, open);
        }
        if !upward {
            self.details_handle(ui, placed.rows.len(), pulled, open, upward);
        }
    }

    /// The handle that opens the details of the gauges when it is pulled away from the edge of the window.
    fn details_handle(&mut self, ui: &mut Ui, rows: usize, pulled: f32, open: f32, upward: bool) {
        let palette = theme::palette(ui);
        let id = details_id();
        let settings = &mut self.store.settings;
        let size = vec2(ui.available_width(), SPLITTER);
        // An id of its own keeps the focus when the rows above appear.
        let (_, handle) = ui.allocate_space(size);
        let response = ui.interact(handle, id.with("handle"), Sense::click_and_drag());
        let response = response.on_hover_and_drag_cursor(CursorIcon::ResizeVertical);
        let away = if upward { -1.0 } else { 1.0 };
        if response.dragged() {
            // Every row of gauges opens as far, and together they follow the pointer.
            let pulled = pulled + away * response.drag_delta().y / rows as f32;
            ui.data_mut(|data| data.insert_temp(id, pulled));
        } else if pulled != 0.0 {
            settings.gauge_details = open >= DETAILS / 2.0;
            ui.data_mut(|data| data.remove::<f32>(id));
            ui.ctx().request_repaint();
        }
        if response.has_focus() {
            let filter = EventFilter {
                vertical_arrows: true,
                ..Default::default()
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
            ui.input(|input| {
                if input.key_pressed(Key::ArrowDown) || input.key_pressed(Key::End) {
                    settings.gauge_details = !upward;
                } else if input.key_pressed(Key::ArrowUp) || input.key_pressed(Key::Home) {
                    settings.gauge_details = upward;
                }
            });
        }
        let label = if settings.gauge_details {
            tr("Hide details of the gauges")
        } else {
            tr("Show details of the gauges")
        };
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
        grip(ui, handle, response.hovered() || response.has_focus());
        if palette.design.frames == Frames::None {
            let line = Stroke::new(1.0, palette.border);
            let edge = if upward {
                handle.top()
            } else {
                handle.bottom()
            };
            ui.painter().hline(handle.x_range(), edge, line);
        }
        if response.on_hover_text(label).clicked() {
            settings.gauge_details = !settings.gauge_details;
        }
    }

    fn chart(&mut self, ui: &mut Ui, beside: Option<Rect>) {
        let palette = theme::palette(ui);
        let marks = self.captures.marks();
        let (mut open_history, mut picked) = (false, None);
        let (mut ask, asking) = (false, self.can_ask() && self.ask.open);
        let ask_key = ui.ctx().format_shortcut(&ASK);
        let (mut log, log_fits) = (false, self.log_fits);
        let log_open = self.log_place.is_some();
        let log_key = ui.ctx().format_shortcut(&LOG);
        let settings = &mut self.store.settings;
        let resources: Vec<Resource> = self.devices.shown().collect();
        header(ui, |ui| {
            ui.label(RichText::new(tr("Chart")).font(theme::semibold(15.0)));
            let before = (settings.chart, settings.chart_focus);
            let (mut kind, mut focus) = before;
            let focus_on = |resource| tf!("Focus: {name}", name = self.devices.name(resource));
            let selected = match settings.chart {
                ChartKind::Focus => focus_on(settings.chart_focus),
                other => tr(other.name()).into(),
            };
            let list = egui::ComboBox::from_id_salt("chart type")
                .selected_text(selected)
                .width(150.0)
                .height(430.0);
            let list = as_block(ui, |ui| {
                list.show_ui(ui, |ui| {
                    // All charts should show without scrolling.
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.spacing_mut().button_padding.y = 1.0;
                    ui.spacing_mut().interact_size.y = 24.0;
                    let mut focus_help = "";
                    for (one, name, help) in ChartKind::ALL {
                        if one == ChartKind::Focus {
                            focus_help = tr(help);
                            continue;
                        }
                        if ui
                            .selectable_label(kind == one, tr(name))
                            .on_hover_text(tr(help))
                            .clicked()
                        {
                            kind = one;
                        }
                    }
                    ui.separator();
                    for resource in &resources {
                        let chosen = kind == ChartKind::Focus && focus == *resource;
                        let button = ui.selectable_label(chosen, focus_on(*resource));
                        if button.on_hover_text(focus_help).clicked() {
                            (kind, focus) = (ChartKind::Focus, *resource);
                        }
                    }
                })
            });
            let kinds = named_list(list.response, tr("Chart type"));
            let options = icon_button(ui, tr("Chart options"), gear);
            let both = kinds.rect.union(options.rect);
            tour::place(ui.ctx(), Place::ChartType, both);
            egui::Popup::menu(&options)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    let seconds = f64::from(settings.chart_minutes) * 60.0;
                    let traffic = settings.chart != ChartKind::Flow
                        || self.review.has_traffic(&self.readings.history, seconds);
                    chart_options(ui, settings, &self.devices, &resources, traffic);
                });
            if before != (kind, focus) {
                settings.show_chart(kind, focus);
                settings.chart_collapsed = false;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let labels = [tr("Show chart"), tr("Hide chart")];
                collapse(ui, labels, &mut settings.chart_collapsed, true);
                let names = [tr("Ask AI"), tr("Log"), tr("Auto captures"), tr("History")];
                // The drawings, the chevron and what is between the buttons.
                let ask_on = settings.ask.on;
                let room = names
                    .iter()
                    .skip(usize::from(!ask_on))
                    .map(|name| button_width(ui, name) + 8.0)
                    .sum::<f32>()
                    + 14.0;
                let short = ui.available_width() < room;
                if ask_on {
                    let states = [short, false, asking];
                    let button = picture_button(ui, names[0], pictures::chat, states);
                    let open = |node: &mut egui::accesskit::Node| node.set_expanded(asking);
                    ui.ctx().accesskit_node_builder(button.id, open);
                    ask = button.on_hover_text(ask_key).clicked();
                }
                ui.add_enabled_ui(log_fits, |ui| {
                    let button =
                        picture_button(ui, names[1], pictures::log, [short, false, log_open]);
                    let open = |node: &mut egui::accesskit::Node| node.set_expanded(log_open);
                    ui.ctx().accesskit_node_builder(button.id, open);
                    log = button
                        .on_hover_text(log_key)
                        .on_disabled_hover_text(tr("The window is too narrow for the log."))
                        .clicked();
                });
                picked = captures_menu(ui, &self.captures, settings.monitoring.capture, short);
                let history = picture_button(ui, names[3], pictures::clock, [short, false, false])
                    .on_hover_text(tr("Look through the recording and longer trends"));
                tour::place(ui.ctx(), Place::History, history.rect);
                open_history = history.clicked();
            });
        });
        if open_history {
            self.open_history(ui.ctx());
        }
        if ask {
            self.toggle_ask(ui.ctx());
        }
        if log {
            self.toggle_log();
        }
        match picked {
            Some(Picked::Incident(path)) => self.open_incident(ui.ctx(), path),
            Some(Picked::Rules) => self.open_captures(ui.ctx()),
            None => {}
        }
        let settings = &mut self.store.settings;
        let seconds = f64::from(settings.chart_minutes) * 60.0;
        let live = self.review.paused() && key_for_live(ui);
        let mut toggled = ui.input_mut(|input| input.consume_shortcut(&PAUSE)) || live;
        if settings.chart_collapsed {
            // The lists follow the chosen moment without the chart too.
            if toggled {
                self.review.toggle(&mut self.readings.history, seconds);
            }
            return;
        }
        let ranges = HISTORY_MINUTES.into_iter();
        let ranges = ranges.filter(|minutes| *minutes <= settings.monitoring.history_minutes);
        let ranges: Vec<u32> = ranges.collect();
        let blocks = beside.and_then(|area| rail::stack(area, ranges.len() + 1));
        // Beside the chart there is no room for what is below it while it is paused.
        let footer = if blocks.is_some() && !self.review.paused() {
            0.0
        } else {
            FOOTER
        };
        let height = (ui.available_height() - footer).max(0.0);
        let shown: Vec<Resource> = resources
            .into_iter()
            .filter(|resource| !settings.chart_hidden.contains(resource))
            .collect();
        let size = vec2(ui.available_width(), height);
        let instrument = instruments::View::of(settings.chart);
        let fits = instrument.filter(|_| instruments::View::fits(size));
        let chart = Chart {
            history: &self.readings.history,
            devices: &self.devices,
            palette: &palette,
            // One that needs more room than there is.
            kind: if instrument.is_some() && fits.is_none() {
                ChartKind::Overlay
            } else {
                settings.chart
            },
            shown: &shown,
            focus: settings.chart_focus,
            sort: self.process_page.sort(),
            seconds,
            marks: &marks,
            titles: &self.activity.titles,
        };
        let area = Rect::from_min_size(ui.cursor().min, size);
        let chosen = if let Some(view) = fits {
            view.show(ui, size, &chart, settings, &mut self.review)
        } else {
            chart.show(ui, size, &mut self.review)
        };
        let until = self.review.until().unwrap_or(0.0);
        let selected = self.review.selected();
        let selected = selected.and_then(|at| self.readings.history.nearest(at));
        if let Some(sample) = selected.filter(|_| fits.is_none()) {
            let moment = self.activity.moments.nearest(sample.elapsed);
            toggled |= chart::card(
                ui,
                area,
                &chart,
                sample,
                moment,
                &self.activity.traffic,
                until,
            );
        }
        let moment = selected.map_or(until, |sample| sample.elapsed);
        let clock = chart.clock(moment).unwrap_or_default();
        let paused = self.review.paused();
        let status = review_status(paused, selected.is_some(), &clock);
        let (pause, picture): (_, Draw) = if paused {
            (tr("Resume live"), pictures::play)
        } else {
            (tr("Pause view"), pictures::pause)
        };
        let hint = ui.ctx().format_shortcut(&PAUSE);
        if let (Some(blocks), Some([one, .., last])) = (&blocks, palette.design.blocks) {
            let range_rail = Rect::from_min_max(
                blocks[0].left_top(),
                pos2(blocks[0].left() + 6.0, blocks[ranges.len() - 1].bottom()),
            );
            ui.painter().rect_filled(range_rail, 1, one);
            for (minutes, area) in ranges.iter().zip(blocks) {
                let (minutes, name) = (*minutes, format!("{minutes}m"));
                let chosen = Some(settings.chart_minutes == minutes);
                let button = block(ui, *area, &name, one, chosen)
                    .on_hover_text(tf!("Show the last {minutes} minutes", minutes))
                    .accessible_name(tf!("Last {minutes} minutes", minutes));
                if button.clicked() {
                    settings.chart_minutes = minutes;
                }
            }
            let button = block(ui, blocks[ranges.len()], pause, last, None);
            toggled |= button.on_hover_text(&hint).clicked();
            tour::place(
                ui.ctx(),
                Place::Range,
                blocks[0].union(blocks[ranges.len()]),
            );
        }
        let (footer, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), footer), Sense::hover());
        if blocks.is_none() {
            tour::place(ui.ctx(), Place::Range, footer);
        }
        let line = Stroke::new(1.0, palette.border);
        palette.paint_header(&ui.painter().with_clip_rect(footer), footer);
        if footer.height() > 0.0 {
            ui.painter().hline(footer.x_range(), footer.top(), line);
        }
        let layout = Layout::right_to_left(Align::Center);
        let builder = UiBuilder::new()
            .max_rect(footer.shrink2(vec2(8.0, 4.0)))
            .layout(layout);
        ui.scope_builder(builder, |ui| {
            let controls = palette.dashboard_controls;
            ui.spacing_mut().item_spacing.x = match controls {
                DashboardControls::Plain
                | DashboardControls::SolarStorm
                | DashboardControls::Corona => 6.0,
                DashboardControls::Vector => 5.0,
                _ => 3.0,
            };
            ui.spacing_mut().interact_size.y = 22.0;
            ui.spacing_mut().button_padding = vec2(8.0, 2.0);
            let joined = matches!(
                controls,
                DashboardControls::Vector
                    | DashboardControls::Finish(
                        Theme::Light
                            | Theme::Dark
                            | Theme::Gunmetal
                            | Theme::Sapphire
                            | Theme::Lcars
                    )
            );
            let rail = (joined && blocks.is_none() && ranges.len() > 1)
                .then(|| ui.painter().add(Shape::Noop));
            let mut group = Rect::NOTHING;
            for minutes in ranges.into_iter().rev().filter(|_| blocks.is_none()) {
                let name = format!("{minutes}m");
                let button = chart_range(ui, &name, settings.chart_minutes == minutes)
                    .on_hover_text(tf!("Show the last {minutes} minutes", minutes));
                if button.clicked() {
                    settings.chart_minutes = minutes;
                }
                group = group.union(button.rect);
                button.accessible_name(tf!("Last {minutes} minutes", minutes));
            }
            if let Some(rail) = rail {
                let shape = if controls == DashboardControls::Vector {
                    let y = group.center().y;
                    let ends = [pos2(group.left() + 6.0, y), pos2(group.right() - 8.0, y)];
                    Shape::line_segment(ends, Stroke::new(2.0, palette.track))
                } else {
                    let fill = match controls {
                        DashboardControls::Finish(Theme::Light) => Color32::from_rgb(191, 213, 234),
                        DashboardControls::Finish(Theme::Lcars) => palette.accent,
                        _ => palette.background.lerp_to_gamma(palette.track, 0.48),
                    };
                    Shape::rect_filled(group.expand(2.0), palette.corners(4), fill)
                };
                ui.painter().set(rail, shape);
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                if blocks.is_none() {
                    let button = pause_button(ui, pause, picture, paused);
                    toggled |= button.on_hover_text(hint).clicked();
                }
                if !status.is_empty() {
                    let status = egui::Label::new(RichText::new(status).small());
                    announced(&ui.add(status.truncate()));
                }
            });
        });
        let history = &mut self.readings.history;
        if toggled {
            self.review.toggle(history, seconds);
        } else if let Some(at) = chosen {
            if !self.review.paused() {
                self.review.pause(history, seconds);
            }
            self.review.select(at);
        } else if self.review.paused() {
            // Another range may need more of the past.
            self.review
                .hold(history, f64::from(settings.chart_minutes) * 60.0);
        }
    }

    /// The search and the number of rows, from right to left.
    fn search_controls(&mut self, ui: &mut Ui, mut focus: bool) {
        let settings = &mut self.store.settings;
        let palette = theme::palette(ui);
        let width = (ui.available_width() - 100.0).clamp(90.0, 276.0);
        let (area, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
        let focused = ui.memory(|memory| memory.has_focus(search_id()));
        let line = if focused {
            palette.accent
        } else {
            palette.border
        };
        let line = Stroke::new(1.0, line);
        ui.painter().rect(
            area,
            palette.corners(4),
            palette.card,
            line,
            egui::StrokeKind::Inside,
        );
        magnifier(
            ui.painter(),
            area.left_center() + vec2(14.0, 0.0),
            palette.weak,
        );
        let clear = !self.search.is_empty();
        let end = if clear { 26.0 } else { 6.0 };
        if clear {
            let place =
                Rect::from_center_size(area.right_center() - vec2(14.0, 0.0), Vec2::splat(22.0));
            let cross = ui
                .interact(place, search_id().with("clear"), Sense::click())
                .on_hover_text(tr("Clear search"));
            cross.widget_info(|| WidgetInfo::labeled(Role::Button, true, tr("Clear search")));
            let color = if cross.hovered() || cross.has_focus() {
                palette.text
            } else {
                palette.weak
            };
            pictures::cancel(ui.painter(), place.center(), color);
            if cross.clicked() {
                self.search.clear();
                focus = true;
            }
        }
        let inside = Rect::from_min_max(area.min + vec2(26.0, 4.0), area.max - vec2(end, 4.0));
        let search = TextEdit::singleline(&mut self.search)
            .id(search_id())
            .hint_text(tr("Search"))
            .frame(Frame::NONE)
            .margin(vec2(0.0, 1.0));
        // Its room is taken already, so this must not move what comes next.
        let search = ui
            .new_child(egui::UiBuilder::new().max_rect(inside))
            .put(inside, search);
        let search = search.accessible_name(tr("Search the list"));
        tour::place(ui.ctx(), Place::Search, search.rect);
        // Only now, as the field gives the focus up when a click is not in it.
        if focus {
            search.request_focus();
        }
        self.searching = search.has_focus();
        if search.gained_focus() {
            settings.activity_collapsed = false;
        }
        // Enter ends typing here. The list below would take it for its own.
        if search.lost_focus() {
            ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        }
        let name = |top: usize| match top {
            0 => tr("All rows").to_owned(),
            top => tf!("Top {top}", top),
        };
        // That list is short, and all of it matters.
        if settings.activity == Tab::Startup {
            return;
        }
        let list = egui::ComboBox::from_id_salt("top")
            .selected_text(name(settings.process_top))
            .width(80.0);
        let list = as_block(ui, |ui| {
            list.show_ui(ui, |ui| {
                for top in PROCESS_TOP {
                    ui.selectable_value(&mut settings.process_top, top, name(top));
                }
            })
        });
        named_list(list.response, tr("Number of rows"));
    }

    fn activity(&mut self, ui: &mut Ui, beside: Option<Rect>) {
        let folder = self.store.path().and_then(Path::parent).map(Path::to_owned);
        self.searching = false;
        let (mut narrow, mut opened) = (false, false);
        let blocks = beside.and_then(|area| rail::stack(area, Tab::available().count()));
        let colors = theme::palette(ui).design.blocks.unwrap_or_default();
        let bar = vec2(ui.available_width(), HEADER);
        let bar = Rect::from_min_size(ui.cursor().min, bar);
        self.quick.areas.push(bar);
        // The tabs are beside the lists in some themes.
        self.quick.areas.extend(blocks.iter().flatten());
        header(ui, |ui| {
            let settings = &mut self.store.settings;
            let mut tabs = Rect::NOTHING;
            let shown_id = egui::Id::unique("shown activity");
            let shown: Option<Tab> = ui.data(|data| data.get_temp(shown_id));
            let mut draw = |ui: &mut Ui| {
                for (index, (list, name)) in Tab::available().enumerate() {
                    let chosen = settings.activity == list;
                    let tab = if let Some(blocks) = &blocks {
                        if chosen {
                            let title = RichText::new(tr(name)).font(theme::semibold(18.0));
                            // The block has the same name for screen readers.
                            let title = egui::Label::new(title.color(theme::palette(ui).accent));
                            ui.add(title.selectable(false));
                        }
                        let color = colors[(index + 2) % colors.len()];
                        block(ui, blocks[index], tr(name), color, Some(chosen))
                    } else {
                        activity_tab(ui, tr(name), chosen)
                    };
                    let tab = tab.on_hover_text(list.help());
                    tabs = tabs.union(tab.rect);
                    if settings.activity == list {
                        tour::place(ui.ctx(), Place::Tab, tab.rect);
                    }
                    if tab.clicked() {
                        settings.activity = list;
                        settings.activity_collapsed = false;
                    }
                    // Also when it was chosen with the keyboard or a menu.
                    if tab.gained_focus()
                        || shown != Some(settings.activity) && settings.activity == list
                    {
                        tab.scroll_to_me(None);
                    }
                }
            };
            if blocks.is_some() {
                draw(ui);
            } else {
                // Long names in a narrow window would otherwise lie below the buttons.
                let room = ui.available_width() - TAB_BUTTONS;
                egui::ScrollArea::horizontal()
                    .max_width(room)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, draw);
            }
            ui.data_mut(|data| data.insert_temp(shown_id, settings.activity));
            tour::place(ui.ctx(), Place::Lists, tabs);
            narrow = ui.available_width() < SEARCH_ROOM;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let labels = [tr("Show activity"), tr("Hide activity")];
                collapse(
                    ui,
                    labels,
                    &mut self.store.settings.activity_collapsed,
                    false,
                );
                if !narrow {
                    ui.add_space(8.0);
                    self.search_controls(ui, false);
                    return;
                }
                let button = search_button(ui, tr("Search the list"));
                tour::place(ui.ctx(), Place::Search, button.rect);
                if button.clicked() {
                    self.store.settings.activity_collapsed = false;
                    self.search_open = !self.search_open || !self.search.is_empty();
                    opened = self.search_open;
                }
            });
        });
        let settings = &self.store.settings;
        if narrow && (self.search_open || !self.search.is_empty()) && !settings.activity_collapsed {
            header(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    self.search_controls(ui, opened);
                });
            });
        }
        let settings = &mut self.store.settings;
        self.process_page.set_filter(&self.search);
        self.activity.set_filter(settings.activity, &self.search);
        if settings.activity_collapsed {
            return;
        }
        tour::place(ui.ctx(), Place::Rows, ui.available_rect_before_wrap());
        Frame::new().inner_margin(vec2(8.0, 4.0)).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            let page = &mut self.process_page;
            page.set_top(settings.process_top);
            page.actions_hidden = settings.actions_hidden;
            self.activity.can_ask(settings.activity, page.can_ask);
            if let Some(hidden) = self.activity.actions_hidden(settings.activity) {
                *hidden = settings.actions_hidden;
            }
            let selected = self.review.selected();
            let sample = selected.and_then(|at| self.readings.history.nearest(at));
            if settings.activity != Tab::Processes {
                let processes = self.readings.processes.as_deref().unwrap_or_default();
                let around = Around {
                    processes,
                    recent: &page.recent,
                    interval: settings.monitoring.interval(),
                    folder: folder.as_deref(),
                };
                let (top, icons) = (settings.process_top, &mut page.icons);
                let tab = settings.activity;
                let event = if let Some(sample) = sample {
                    let recorded = Recorded {
                        history: &self.readings.history,
                        sample,
                        seconds: f64::from(settings.chart_minutes) * 60.0,
                    };
                    self.activity
                        .show_past(ui, tab, recorded, &around, top, icons)
                } else {
                    self.activity.show(ui, tab, &around, top, icons)
                };
                [settings.pinned_services, settings.pinned_connections] = self.activity.pinned();
                self.activity.remember(&mut settings.lists);
                if let Some(hidden) = self.activity.actions_hidden(tab) {
                    settings.actions_hidden = *hidden;
                }
                match event {
                    Some(Event::ShowInProcesses(name, host)) => {
                        settings.activity = Tab::Processes;
                        self.search.clear();
                        page.look_for(&name, host, processes);
                    }
                    Some(Event::ShowAll) => settings.process_top = 0,
                    Some(Event::PopOut(name, host)) => {
                        page.pop_out_of_list(ui.ctx(), &name, host, processes);
                    }
                    Some(Event::Ask(about)) => page.ask_about(&about),
                    Some(Event::Watch(metric, name)) => page.watch = Some((metric, name)),
                    Some(Event::CountTraffic) => self.count_traffic = true,
                    _ => {}
                }
                return;
            }
            if let Some(sample) = sample {
                let when = sample
                    .time
                    .map_or_else(|| tr("that moment").into(), format::time);
                page.show_recorded(ui, sample, &when);
                return;
            }
            let processes = self.readings.processes.as_deref();
            if let Some(program) = page.selected_program() {
                page.elsewhere = self.activity.knows(program, processes.unwrap_or_default());
            }
            // Processes show means of a few seconds too, so that the difference means something.
            let latest = self.readings.latest().map_or(0.0, |sample| sample.elapsed);
            let recent = self
                .readings
                .history
                .between(latest - AVERAGE_SECONDS, latest);
            let recent = recent
                .filter(|sample| latest - sample.elapsed < AVERAGE_SECONDS)
                .filter_map(|sample| sample.cpu.total);
            let (count, sum) = recent.fold((0.0, 0.0), |(n, sum), cpu| (n + 1.0, sum + cpu));
            page.total_cpu = (count > 0.0).then_some(sum / count);
            page.show(ui, processes);
            settings.pinned = page.pinned();
            settings.actions_hidden = page.actions_hidden;
            page.remember(&mut settings.lists);
            if std::mem::take(&mut page.needs_all) {
                settings.process_top = 0;
            }
            if let Some((tab, name)) = page.leave_for.take() {
                settings.activity = tab;
                self.search.clear();
                self.activity.look_for(tab, &name);
            }
        });
    }
}

/// What was chosen from the menu of captures.
enum Picked {
    Incident(PathBuf),
    Rules,
}

/// What the rules noticed last, and the way to the rules.
fn captures_menu(ui: &mut Ui, captures: &Captures, on: bool, short: bool) -> Option<Picked> {
    let mut open = None;
    let button = picture_button(
        ui,
        tr("Auto captures"),
        pictures::capture,
        [short, true, false],
    );
    tour::place(ui.ctx(), Place::Captures, button.rect);
    egui::Popup::menu(&button).show(|ui| {
        ui.set_min_width(260.0);
        if !on {
            ui.label(tr("Automatic captures are off."));
        } else if captures.notes.is_empty() {
            ui.label(tr("The rules have not noticed anything yet."));
        }
        for note in &captures.notes {
            let when = note.time.map_or_else(String::new, format::time);
            let (state, path) = match &note.outcome {
                Outcome::Alert => (tr("alert").into(), None),
                Outcome::Waiting(_) => (tr("recording").into(), None),
                Outcome::Saved(path) => (tr("saved").into(), Some(path)),
                Outcome::Failed(error) => (tf!("not saved: {error}", error), None),
            };
            let button = egui::Button::new(format!("{when}  {} ({state})", note.text));
            if ui.add_enabled(path.is_some(), button).clicked() {
                open = path.cloned().map(Picked::Incident);
                ui.close();
            }
        }
        ui.separator();
        if chosen(ui, egui::Button::new(tr("Choose what is captured…"))) {
            open = Some(Picked::Rules);
        }
    });
    open
}

/// Whether a key asks to leave the review. Only while nothing else could want it, such as an open menu or a text.
fn key_for_live(ui: &Ui) -> bool {
    ui.input(|input| input.key_pressed(Key::End) || input.key_pressed(Key::Escape))
        && !dialog_open(ui.ctx())
        && !ui.ctx().text_edit_focused()
        && !egui::Popup::is_any_open(ui.ctx())
}

/// What is beside the button that pauses the chart. Empty while it is live.
fn review_status(paused: bool, selected: bool, clock: &str) -> String {
    match (paused, selected) {
        (false, _) => String::new(),
        (true, true) => tf!("Reviewing {clock}. Collection and gauges stay live.", clock),
        (true, false) => tf!("Paused at {clock}. Select a point to review it.", clock),
    }
}

/// Which resources the chart shows. `traffic` is whether it can show the network.
fn chart_options(
    ui: &mut Ui,
    settings: &mut Settings,
    devices: &Devices,
    resources: &[Resource],
    traffic: bool,
) {
    ui.set_min_width(170.0);
    ui.label(RichText::new(tr("Resources")).strong());
    if matches!(
        settings.chart,
        ChartKind::LogicalProcessors
            | ChartKind::TopProcesses
            | ChartKind::LoadDial
            | ChartKind::SystemMap
    ) {
        ui.label(tr("This chart does not show separate resources."));
        return;
    }
    let without = (!traffic).then_some(Resource::Network);
    let resources = resources.iter().filter(|one| Some(**one) != without);
    let hidden = &mut settings.chart_hidden;
    let shown = resources.clone().filter(|name| !hidden.contains(name));
    let shown = shown.count();
    for resource in resources {
        let mut show = !hidden.contains(resource);
        // At least one stays, and the large one of Focus always does.
        let large = settings.chart == ChartKind::Focus && *resource == settings.chart_focus;
        let changeable = !show || (shown > 1 && !large);
        let check = Check::new(&mut show, devices.name(*resource));
        if ui.add_enabled(changeable, check).changed() {
            if show {
                hidden.retain(|other| other != resource);
            } else {
                hidden.push(*resource);
            }
        }
    }
}

/// A gear wheel.
pub fn gear(painter: &egui::Painter, center: egui::Pos2, color: Color32) {
    let line = Stroke::new(1.5, color);
    painter.circle_stroke(center, 4.5, line);
    painter.circle_stroke(center, 1.5, Stroke::new(1.0, color));
    for tooth in 0..8_u8 {
        let direction = Vec2::angled(f32::from(tooth) * std::f32::consts::FRAC_PI_4);
        painter.line_segment([center + direction * 4.5, center + direction * 7.0], line);
    }
}

/// The heights of the chart and of the activity panel. The gauges beside the chart need `gauges` of its height.
fn split(height: f32, settings: &Settings, gauges: f32) -> [f32; 2] {
    match (settings.chart_collapsed, settings.activity_collapsed) {
        (true, true) => [HEADER, (height - HEADER).max(HEADER)],
        (true, false) => [HEADER, height - HEADER],
        (false, true) => [height - HEADER, HEADER],
        (false, false) => {
            let height = (height - SPLITTER).max(0.0);
            // In a window too small for both, each keeps its part of the least heights.
            let least = [LEAST[0].max(gauges), LEAST[1]];
            let scale = (height / (least[0] + least[1])).min(1.0);
            let [least, below] = least.map(|least| least * scale);
            let chart = (height * settings.chart_share).clamp(least, (height - below).max(least));
            [chart, height - chart]
        }
    }
}

/// Lets the chart and the activity panel share their space differently, with the pointer or the arrow keys.
fn splitter(ui: &mut Ui, handle: Rect, height: f32, share: &mut f32) {
    let id = ui.scope_id().with("splitter");
    let response = ui
        .interact(handle, id, Sense::drag())
        .on_hover_and_drag_cursor(CursorIcon::ResizeVertical);
    let label = tr("Resize the chart and the activity panel");
    response.widget_info(|| WidgetInfo::labeled(Role::Slider, true, label));
    let mut moved = response.drag_delta().y;
    if response.has_focus() {
        let filter = EventFilter {
            vertical_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
        ui.input(|input| {
            moved += 10.0 * input.num_presses(Key::ArrowDown) as f32;
            moved -= 10.0 * input.num_presses(Key::ArrowUp) as f32;
        });
    }
    if moved != 0.0 && height > SPLITTER {
        // From where it is, not from a share that the least heights did not allow.
        let current = handle.top() - ui.available_rect_before_wrap().top();
        *share = ((current + moved) / (height - SPLITTER)).clamp(0.1, 0.9);
    }
    let active = response.hovered() || response.dragged() || response.has_focus();
    grip(ui, handle, active);
}

/// The short bar in the middle of a handle.
fn grip(ui: &Ui, handle: Rect, active: bool) {
    let palette = theme::palette(ui);
    let bar = Align2::CENTER_CENTER.align_size_within_rect(vec2(32.0, 3.0), handle);
    let color = if active { palette.accent } else { palette.weak };
    ui.painter().rect_filled(bar, 1.5, color);
}

/// The room between the edge of a gauge and what is in it. A panel needs more.
fn gauge_margin(frames: Frames) -> Vec2 {
    match frames {
        Frames::Cut | Frames::Wrapped => vec2(12.0, 9.0),
        Frames::Edge => vec2(6.0, 7.0),
        _ => vec2(9.0, 4.0),
    }
}

/// How many gauges fit beside each other. `least` is the width that each must have to keep its style. Without one, as
/// many as there are at first always fit.
fn fit(width: f32, least: Option<f32>) -> usize {
    const ALWAYS: usize = 6;
    match least {
        Some(least) => (width / least) as usize,
        None => ((width / 150.0) as usize).max(ALWAYS),
    }
}

/// How many of `count` gauges are beside each other, in at most two rows.
pub fn gauges_in_row(count: usize, width: f32, least: Option<f32>) -> usize {
    // Rows of about the same length.
    let rows = if count > fit(width, least) { 2 } else { 1 };
    count.div_ceil(rows).max(1)
}

/// How high the gauges of the compact view and what would be below them can be: as high as the screen.
pub fn compact_room(ui: &Ui) -> f32 {
    let screen = ui.input(|input| input.viewport().monitor_size);
    screen.map_or(f32::INFINITY, |screen| screen.y)
}

/// The height of the highest gauge with its margins.
fn highest(settings: &Settings, devices: &Devices, design: &Design) -> f32 {
    let styles = settings.gauges(devices).into_iter();
    let high = styles.map(|(_, style)| gauges::height(style.or(design.gauges)));
    high.fold(0.0, f32::max) + 2.0 * gauge_margin(design.frames).y
}

/// Where the gauges are.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Arranged {
    /// Never [`GaugeSide::Theme`]. The compact view has them at the left if it is a column.
    pub side: GaugeSide,
    /// The parts of the width that the gauges of each row take.
    pub rows: Vec<Vec<f32>>,
    /// The number of columns reserved on each occupied side.
    pub columns: usize,
    /// How many places of the height each row takes: two for a large gauge beside the chart.
    pub places: Vec<usize>,
    /// Which of the drawn gauges have a row of their own above those beside the chart. They are not in `rows`.
    pub across: Vec<usize>,
    /// Which of the drawn gauges are smaller than chosen, for lack of room.
    pub shrunk: Vec<usize>,
    /// How many of the rows are at the left of the chart and the lists. The others are at the right.
    pub left: usize,
    /// Whether all rows and sizes are those of the user.
    pub own: bool,
    /// A single bank of tall, narrow Quantum Columns beside the chart.
    pub quantum_bank: bool,
    /// The height that the gauges need of the chart, if they are beside it only and not beside the lists.
    pub of_chart: Option<f32>,
    /// What something beside a strip takes from its width.
    pub taken: f32,
    /// The height that the lists get because the gauges are only numbers, if they are.
    pub numbers: Option<f32>,
}

impl Arranged {
    /// Which of the drawn gauges are in `rows`, one after the other.
    pub fn order(&self) -> Vec<usize> {
        let count = self.across.len() + self.rows.iter().map(Vec::len).sum::<usize>();
        let all = 0..count;
        all.filter(|at| !self.across.contains(at)).collect()
    }

    /// The rows at the left and at the right of the chart and the lists.
    pub fn sides(&self) -> [Range<usize>; 2] {
        [0..self.left, self.left..self.rows.len()]
    }

    /// The most places that are above each other.
    pub fn highest(&self) -> usize {
        let [left, right] = self
            .sides()
            .map(|rows| self.places[rows].iter().sum::<usize>());
        left.max(right)
    }

    /// The width of the gauges at the left and at the right of the chart and the lists.
    fn beside(&self) -> [f32; 2] {
        let width = if self.quantum_bank {
            QUANTUM_COLUMN
        } else {
            COLUMN
        };
        let columns = self.columns as f32;
        let wide = |rows: Range<usize>| {
            if rows.is_empty() {
                0.0
            } else {
                columns * width
            }
        };
        self.sides().map(wide)
    }
}

/// Where the gauges are in `room`, which is that of the chart and the lists too. The place and the sizes of the user count
/// as far as there is room for them.
pub fn arrange(settings: &Settings, devices: &Devices, design: &Design, room: Vec2) -> Arranged {
    arrange_beside(settings, devices, design, room, 0.0)
}

/// The same while a strip has to leave the width `taken` to the log.
pub fn arrange_beside(
    settings: &Settings,
    devices: &Devices,
    design: &Design,
    room: Vec2,
    taken: f32,
) -> Arranged {
    let styles = settings.gauges(devices).into_iter();
    let styles: Vec<Gauges> = styles.map(|(_, style)| style.or(design.gauges)).collect();
    let margin = gauge_margin(design.frames);
    let mut high = highest(settings, devices, design);
    let drawn = settings.drawn(devices);
    // The compact view has nothing that its gauges could be below or beside, so only its shape follows.
    let mut side = match settings.gauge_side.or(design.side) {
        side if !settings.compact => side,
        side if side.is_beside() => GaugeSide::Left,
        _ => GaugeSide::Top,
    };
    let window = Rect::from_min_size(egui::Pos2::ZERO, room);
    if side.is_beside() {
        let count = drawn.len();
        let chart_only = settings.beside_chart_only(design) && !settings.compact;
        let tall = if chart_only {
            // The chart grows for them, as it does for other gauges.
            beside_chart(room.y, settings)[1]
        } else {
            room.y
        };
        if settings.gauge_side == GaugeSide::Theme
            && !settings.compact
            && design.gauges == Gauges::QuantumColumn
            && (3..=6).contains(&count)
            && styles.iter().all(|style| *style == Gauges::QuantumColumn)
            && drawn
                .iter()
                .all(|(_, gauge)| gauge.width == GaugeWidth::Normal && !gauge.new_row)
            && room.x >= MIN_WINDOW[0] + count as f32 * QUANTUM_COLUMN
            && tall >= 420.0
        {
            return Arranged {
                side,
                rows: vec![vec![1.0 / count as f32; count]],
                columns: count,
                places: vec![1],
                left: 1,
                quantum_bank: true,
                of_chart: chart_only.then_some(420.0),
                ..Arranged::default()
            };
        }
        if settings.compact && count as f32 * high + title::HEIGHT <= room.y {
            return Arranged {
                side,
                rows: vec![vec![1.0]; count],
                columns: 1,
                places: vec![1; count],
                left: count,
                ..Arranged::default()
            };
        }
        let on_left = settings.on_left(devices);
        let mut sized = drawn.clone();
        let mut shrunk = Vec::new();
        loop {
            // It has only the one column above.
            if settings.compact {
                break;
            }
            let side = (side, on_left.as_deref());
            if let Some(placed) = beside(settings, design, side, &sized, (room, high)) {
                return Arranged {
                    own: shrunk.is_empty(),
                    shrunk,
                    ..placed
                };
            }
            let Some(at) = shrink(&mut sized) else {
                break;
            };
            shrunk.push(at);
        }
        side = GaugeSide::Top;
    }
    let blocks = design.has_rail() && !settings.compact;
    let blocks = blocks.then(|| rail::place(window, false)).flatten();
    let width = blocks.map_or(room.x, |(_, rest)| rest.width()) - taken;
    if settings.gauge_details {
        high += DETAILS;
    }
    let least = styles.iter().any(|style| gauges::needs_room(*style));
    let least = least.then_some(gauges::NARROW + 2.0 * margin.x);
    let fit = fit(width, least);
    let mut sized = drawn.clone();
    let mut shrunk = Vec::new();
    let rows = loop {
        let rows = own_rows(&sized, fit);
        let rows = rows.filter(|rows| rows.len() as f32 * high + SPLITTER + LEAST[1] <= room.y);
        match rows {
            None if let Some(at) = shrink(&mut sized) => shrunk.push(at),
            rows => break rows,
        }
    };
    let own = rows.is_some() && shrunk.is_empty();
    let rows = rows.unwrap_or_else(|| {
        let columns = gauges_in_row(drawn.len(), width, least);
        let rows = drawn.chunks(columns);
        rows.map(|row| vec![1.0 / columns as f32; row.len()])
            .collect()
    });
    Arranged {
        side,
        places: vec![1; rows.len()],
        rows,
        shrunk,
        own,
        taken,
        ..Arranged::default()
    }
}

/// Makes one gauge smaller for lack of room, and tells which: the last large one, or else the last with a row of its own.
fn shrink(sized: &mut [(Reading, ShownGauge)]) -> Option<usize> {
    let last = |width| sized.iter().rposition(|(_, gauge)| gauge.width == width);
    let at = last(GaugeWidth::Double).or_else(|| last(GaugeWidth::Row))?;
    sized[at].1.width = GaugeWidth::Normal;
    Some(at)
}

/// The gauges beside the chart, all with their sizes. `on_left` is which of them the user has at the left of both sides,
/// and `high` the least height of one. `None` without room for that, also in a higher chart.
fn beside(
    settings: &Settings,
    design: &Design,
    (side, on_left): (GaugeSide, Option<&[bool]>),
    sized: &[(Reading, ShownGauge)],
    (room, high): (Vec2, f32),
) -> Option<Arranged> {
    let gauges = sized.iter().map(|(_, gauge)| gauge).enumerate();
    let (across, others): (Vec<_>, Vec<_>) =
        gauges.partition(|(_, gauge)| gauge.width == GaugeWidth::Row);
    let across: Vec<usize> = across.into_iter().map(|(at, _)| at).collect();
    let height = room.y - across.len() as f32 * high;
    if !across.is_empty() && height < SPLITTER + LEAST[1] {
        return None;
    }
    let chart_only = settings.beside_chart_only(design);
    // The height that there is, and the most that the chart can give.
    let [tall, most_tall] = if chart_only {
        beside_chart(height, settings)
    } else {
        [height; 2]
    };
    let large = |(_, gauge): &(usize, &ShownGauge)| gauge.width == GaugeWidth::Double;
    let both = side == GaugeSide::Both;
    let mut higher: Option<Arranged> = None;
    for columns in if both { 2..=2 } else { 1..=2 } {
        let rest = Rect::from_min_size(pos2(0.0, 0.0), vec2(room.x - columns as f32 * COLUMN, 1.0));
        let wide = if design.has_rail() {
            rail::place(rest, true).is_some()
        } else {
            rest.width() >= MIN_WINDOW[0]
        };
        if !wide && !others.is_empty() {
            continue;
        }
        // Two columns are at both sides, or beside each other at one.
        let single = both || columns == 1;
        let (rows, places): (Vec<Vec<f32>>, Vec<usize>) = if single {
            let places = others.iter().map(|one| 1 + usize::from(large(one)));
            places.map(|places| (vec![1.0], places)).unzip()
        } else {
            let rows = pairs(others.iter().map(large)).into_iter();
            rows.map(|row| (row, 1)).unzip()
        };
        let left = match (side, on_left) {
            (GaugeSide::Both, Some(on_left)) => {
                others.iter().filter(|(at, _)| on_left[*at]).count()
            }
            (GaugeSide::Both, None) => half(&places),
            (GaugeSide::Right, _) => 0,
            _ => rows.len(),
        };
        let mut placed = Arranged {
            side,
            rows,
            columns: if single { 1 } else { columns },
            places,
            across: across.clone(),
            left,
            ..Arranged::default()
        };
        let needed = placed.highest() as f32 * high;
        placed.of_chart = chart_only.then_some(needed);
        if needed <= tall {
            return Some(placed);
        }
        let least = higher.as_ref().and_then(|placed| placed.of_chart);
        if needed <= most_tall && least.is_none_or(|least| needed < least) {
            higher = Some(placed);
        }
    }
    higher
}

/// How many gauges are at the left so that both sides are about as high. The left has more if that is the same.
fn half(places: &[usize]) -> usize {
    let higher = |left: &usize| {
        let (left, right) = places.split_at(*left);
        left.iter().sum::<usize>().max(right.iter().sum())
    };
    let counts = (0..=places.len()).rev();
    counts.min_by_key(higher).unwrap_or(0)
}

/// The height that the chart has in a window without a strip of gauges, and the most that it can have. Both are zero where
/// it is closed, also for lack of room.
fn beside_chart(height: f32, settings: &Settings) -> [f32; 2] {
    let alone = settings.activity_collapsed;
    if settings.chart_collapsed || !alone && height < BOTH {
        return [0.0; 2];
    }
    let now = split(height, settings, 0.0)[0];
    let most = if alone {
        now
    } else {
        height - SPLITTER - LEAST[1]
    };
    [now.min(most), most]
}

/// The rows of two columns beside the chart. A large gauge has both.
fn pairs(large: impl Iterator<Item = bool>) -> Vec<Vec<f32>> {
    let mut rows: Vec<Vec<f32>> = Vec::new();
    for whole in large {
        match rows.last_mut() {
            Some(row) if !whole && *row == [0.5] => row.push(0.5),
            _ => rows.push(vec![if whole { 1.0 } else { 0.5 }]),
        }
    }
    rows
}

/// The rows that the user chose, if any. A row is full when `fit` gauges of the normal width are in it, and those in it
/// share its whole width.
fn own_rows(drawn: &[(Reading, ShownGauge)], fit: usize) -> Option<Vec<Vec<f32>>> {
    let mut gauges = drawn.iter().map(|(_, gauge)| gauge).enumerate();
    // The first one always begins a row.
    if !gauges.any(|(at, gauge)| gauge.width != GaugeWidth::Normal || at > 0 && gauge.new_row) {
        return None;
    }
    let filled = |fit: usize| {
        let mut rows: Vec<Vec<usize>> = Vec::new();
        let mut alone = true;
        for (_, gauge) in drawn {
            let units = 1 + usize::from(gauge.width == GaugeWidth::Double);
            let begins = alone || gauge.new_row || gauge.width == GaugeWidth::Row;
            match rows.last_mut() {
                Some(row) if !begins && row.iter().sum::<usize>() + units <= fit => row.push(units),
                _ => rows.push(vec![units]),
            }
            alone = gauge.width == GaugeWidth::Row;
        }
        rows
    };
    // Rows of about the same length, but no more of them.
    let fewest = filled(fit).len();
    let rows = (1..=fit)
        .map(filled)
        .find(|rows| rows.len() == fewest)
        .unwrap_or_else(|| filled(fit));
    let shared = |row: Vec<usize>| {
        let all: usize = row.iter().sum();
        let part = |units| units as f32 / all as f32;
        row.into_iter().map(part).collect()
    };
    Some(rows.into_iter().map(shared).collect())
}

/// Shows the chart or the lists in the frame that the theme has for them.
fn framed(ui: &mut Ui, area: Rect, accent: Color32, contents: impl FnOnce(&mut Ui)) {
    const CUT: u8 = 12;
    let palette = theme::palette(ui);
    let frames = palette.design.frames;
    let area = match frames {
        Frames::None | Frames::Edge | Frames::Wrapped | Frames::Rail => area,
        Frames::Cut | Frames::Brackets => {
            let mut area = area.shrink2(vec2(GAP, 0.0));
            let window = ui.ctx().content_rect().bottom();
            area.max.y = area.max.y.min(window - 6.0).max(area.min.y);
            if !palette.has_picture() {
                // One around cut corners would fill what is cut off.
                let halo = palette.halo().filter(|_| frames == Frames::Brackets);
                ui.painter()
                    .extend(halo.map(|halo| halo.as_shape(area, 0).into()));
                ui.painter().rect_filled(area, 0, palette.card);
            }
            area
        }
    };
    ui.scope_builder(UiBuilder::new().max_rect(area), contents);
    if frames == Frames::Edge {
        let line = Stroke::new(2.0, accent);
        ui.painter().hline(area.x_range(), area.top() + 1.0, line);
    }
    if frames == Frames::Brackets {
        const LONG: f32 = 16.0;
        let inside = egui::StrokeKind::Inside;
        let faint = Stroke::new(1.0, palette.border);
        ui.painter().rect_stroke(area, 0, faint, inside);
        let area = area.shrink(0.75);
        let line = Stroke::new(1.5, accent);
        for (corner, x, y) in [
            (area.left_top(), LONG, LONG),
            (area.right_top(), -LONG, LONG),
            (area.left_bottom(), LONG, -LONG),
            (area.right_bottom(), -LONG, -LONG),
        ] {
            let points = vec![corner + vec2(x, 0.0), corner, corner + vec2(0.0, y)];
            ui.painter().line(points, line);
        }
    }
    if frames == Frames::Cut {
        // What is in the panel does not know of its corners.
        if !palette.has_picture() {
            let size = f32::from(CUT) + 1.0;
            for (corner, side) in [(area.right_top(), 1.0), (area.left_bottom(), -1.0)] {
                let points = vec![
                    corner,
                    corner + side * vec2(0.0, size),
                    corner - side * vec2(size, 0.0),
                ];
                let corner = egui::Shape::convex_polygon(points, palette.background, Stroke::NONE);
                ui.painter().add(corner);
            }
        }
        let line = Stroke::new(1.0, palette.border);
        let inside = egui::StrokeKind::Inside;
        ui.painter()
            .rect_stroke(area, theme::cut(CUT), line, inside);
    }
}

/// The bar above a section.
fn header(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    let palette = theme::palette(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEADER), Sense::hover());
    palette.paint_header(&ui.painter().with_clip_rect(rect), rect);
    let line = Stroke::new(1.0, palette.border);
    ui.painter().hline(rect.x_range(), rect.bottom(), line);
    let builder = UiBuilder::new()
        .max_rect(rect.shrink2(vec2(8.0, 0.0)))
        .layout(Layout::left_to_right(Align::Center));
    ui.scope_builder(builder, |ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
        contents(ui);
    });
}

/// A name on the left and a value on the right, cut to the width of a gauge and to the open part of the drawer. A long
/// name gives way to the value.
fn detail(ui: &Ui, row: Rect, drawer: Rect, content: &Row) {
    let Row { name, value, help } = content;
    let visible = row.intersect(drawer);
    let palette = theme::palette(ui);
    let id = ui.scope_id().with((row.left() as i32, row.top() as i32));
    let response = ui.interact(visible, id, Sense::hover());
    let layout = |text: &str, color: Color32, width: f32| {
        let mut job = LayoutJob::simple_singleline(text.into(), FontId::proportional(11.0), color);
        job.wrap = TextWrapping::truncate_at_width(width);
        ui.painter().layout_job(job)
    };
    let value_text = layout(value, palette.text, f32::INFINITY);
    let left = (row.width() - value_text.size().x - 8.0).max(row.width() * 0.4);
    let name_text = layout(name, palette.weak, left);
    let room = row.width() - name_text.size().x - 8.0;
    let x = (row.right() - value_text.size().x).max(row.right() - room);
    let painter = ui.painter().with_clip_rect(visible);
    let top = row.center().y - name_text.size().y / 2.0;
    painter.galley(pos2(row.left(), top), name_text, palette.weak);
    painter.galley(pos2(x, top), value_text, palette.text);
    let text = format!("{name}: {value}");
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
    response.on_hover_ui(|ui| {
        ui.label(&text);
        if !help.is_empty() {
            ui.label(help);
        }
    });
}

impl App {
    /// Works out the devices again, after a reading or a change of settings.
    pub fn choose_devices(&mut self) {
        if let Some(sample) = self.readings.latest() {
            self.devices = Devices::new(&self.store.settings.monitoring, sample);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_panels_fit_at_any_height() {
        let mut settings = Settings::default();
        for share in [0.1, 0.44, 0.9] {
            settings.chart_share = share;
            for height in [0.0, 5.0, 120.0, 360.0, 600.0, 2_000.0] {
                let [chart, activity] = split(height, &settings, 0.0);
                assert!(chart >= 0.0 && activity >= 0.0, "{height}");
                assert!(chart + activity <= height, "{height}");
                if height >= 400.0 {
                    assert!(chart >= LEAST[0] && activity >= LEAST[1], "{height}");
                }
            }
        }
        settings.chart_collapsed = true;
        assert_eq!(split(500.0, &settings, 0.0), [HEADER, 500.0 - HEADER]);
        settings.activity_collapsed = true;
        assert_eq!(split(500.0, &settings, 0.0)[0], HEADER);
    }

    /// The numbers of gauges in each row.
    fn counts(rows: &[Vec<f32>]) -> Vec<usize> {
        rows.iter().map(Vec::len).collect()
    }

    #[test]
    fn gauges_without_a_width_or_a_row_stay_where_they_were() {
        let devices = Devices::default();
        let all = Settings {
            shown_gauges: Reading::all().map(ShownGauge::new).collect(),
            ..Default::default()
        };
        let most = all.drawn(&devices).len().min(12);
        for count in 1..=most {
            let shown = all.drawn(&devices).into_iter().take(count);
            let mut settings = Settings {
                shown_gauges: shown.map(|(_, gauge)| gauge).collect(),
                ..Default::default()
            };
            for (style, least) in [(Gauges::Bowl, None), (Gauges::Orbit, Some(148.0))] {
                settings.gauges = style;
                for size in [[600.0, 444.0], [1_000.0, 824.0], [2_000.0, 264.0]] {
                    let columns = gauges_in_row(count, size[0], least);
                    let rows = arrange(&settings, &devices, &Design::PLAIN, size.into()).rows;
                    let parts = rows.iter().flatten();
                    assert_eq!(rows.len(), count.div_ceil(columns));
                    assert_eq!(parts.clone().count(), count);
                    assert!(parts.into_iter().all(|part| *part == 1.0 / columns as f32));
                    // The first gauge begins a row anyway.
                    settings.shown_gauges[0].new_row = true;
                    let same = arrange(&settings, &devices, &Design::PLAIN, size.into()).rows;
                    assert_eq!(same, rows);
                    settings.shown_gauges[0].new_row = false;
                }
            }
        }
    }

    #[test]
    fn every_side_leaves_the_chart_and_the_lists_their_room() {
        let devices = Devices::default();
        let all: Vec<ShownGauge> = Reading::all().map(ShownGauge::new).collect();
        let most = Settings {
            shown_gauges: all,
            ..Default::default()
        };
        let most: Vec<ShownGauge> = most.drawn(&devices).into_iter().map(|one| one.1).collect();
        for finish in &crate::finishes::FINISHES {
            let design = &finish.design;
            for count in 1..=most.len().min(12) {
                for side in GaugeSide::ALL.map(|(side, _)| side) {
                    let mut settings = Settings {
                        shown_gauges: most[..count].to_vec(),
                        gauge_side: side,
                        ..Default::default()
                    };
                    for size in [[600.0, 444.0], [1_000.0, 824.0], [1_400.0, 600.0]] {
                        let room = Vec2::from(size);
                        let placed = arrange(&settings, &devices, design, room);
                        let gauges: usize = placed.rows.iter().map(Vec::len).sum();
                        assert_eq!(gauges, count);
                        if placed.side.is_beside() {
                            assert_eq!(placed.side, side);
                            let blocks = if design.has_rail() { 140.0 } else { 0.0 };
                            let beside: f32 = placed.beside().iter().sum();
                            assert!(room.x - beside - blocks >= MIN_WINDOW[0]);
                            assert!(placed.highest() as f32 * 98.0 <= room.y);
                        } else if side.is_beside() {
                            assert_eq!(placed.side, GaugeSide::Top);
                        }
                    }
                    // The compact view has only two shapes.
                    settings.compact = true;
                    let placed = arrange(&settings, &devices, design, vec2(1_000.0, 4_000.0));
                    let shape = if side.is_beside() {
                        GaugeSide::Left
                    } else {
                        GaugeSide::Top
                    };
                    assert_eq!(placed.side, shape);
                }
            }
        }
    }

    #[test]
    fn the_quantum_bank_leaves_room_for_the_chart_and_follows_the_chosen_placement() {
        use crate::settings::Theme;

        let devices = Devices::default();
        let mut settings = Settings {
            theme: Theme::QuantumColumns,
            gauge_side: GaugeSide::Theme,
            ..Settings::default()
        };
        let design = &theme::finish(settings.theme, true).design;
        let count = settings.drawn(&devices).len();
        let enough = vec2(MIN_WINDOW[0] + QUANTUM_COLUMN * count as f32, 600.0);
        let placed = arrange(&settings, &devices, design, enough);
        assert!(placed.quantum_bank);
        assert_eq!(counts(&placed.rows), [count]);
        assert_eq!(placed.beside(), [QUANTUM_COLUMN * count as f32, 0.0]);

        let narrow = enough - vec2(1.0, 0.0);
        assert!(!arrange(&settings, &devices, design, narrow).quantum_bank);

        // Beside the chart only, the chart grows for the bank, wherever its handle was.
        settings.gauges_beside_chart = Some(true);
        for share in [0.1, 1.0 / 2.25, 0.9] {
            settings.chart_share = share;
            for high in [420.0 + SPLITTER + LEAST[1], 824.0] {
                let placed = arrange(&settings, &devices, design, vec2(enough.x, high));
                assert!(placed.quantum_bank, "{share} {high}");
                let [chart, lists] = split(high, &settings, placed.of_chart.unwrap());
                assert!(chart >= 420.0 && lists >= LEAST[1], "{share} {high}");
            }
        }
        let low = vec2(enough.x, 419.0 + SPLITTER + LEAST[1]);
        assert!(!arrange(&settings, &devices, design, low).quantum_bank);
        settings.gauges_beside_chart = None;
        settings.gauge_side = GaugeSide::Left;
        assert!(!arrange(&settings, &devices, design, enough).quantum_bank);
        settings.gauge_side = GaugeSide::Theme;
        settings.gauges = Gauges::Needle;
        assert!(!arrange(&settings, &devices, design, enough).quantum_bank);
    }

    #[test]
    fn gauges_at_both_sides_are_split_in_half_where_there_is_room_for_two_columns() {
        let devices = Devices::default();
        let mut settings = Settings {
            gauge_side: GaugeSide::Both,
            ..Default::default()
        };
        // This does not count beside the chart.
        settings.shown_gauges[1].new_row = true;
        let at = |settings: &Settings, design: &Design, wide, high| {
            arrange(settings, &devices, design, vec2(wide, high))
        };
        // Three of the five at the left, each 106 points high.
        let placed = at(&settings, &Design::PLAIN, 944.0, 318.0);
        assert_eq!((placed.side, placed.left), (GaugeSide::Both, 3));
        assert_eq!(counts(&placed.rows), [1; 5]);
        assert_eq!(placed.beside(), [COLUMN; 2]);
        for (wide, high) in [(943.0, 318.0), (944.0, 317.0)] {
            let placed = at(&settings, &Design::PLAIN, wide, high);
            assert_eq!(placed.side, GaugeSide::Top, "{wide} {high}");
        }
        // The blocks of LCARS are beside the chart too.
        let lcars = &theme::finish(crate::settings::Theme::Lcars, true).design;
        assert_eq!(at(&settings, lcars, 1_083.0, 824.0).side, GaugeSide::Top);
        assert_eq!(at(&settings, lcars, 1_084.0, 824.0).side, GaugeSide::Both);
        // Nothing is kept free at the right for a single gauge.
        settings.shown_gauges.truncate(1);
        let placed = at(&settings, &Design::PLAIN, 1_000.0, 824.0);
        assert_eq!(placed.beside(), [COLUMN, 0.0]);
    }

    #[test]
    fn gauges_beside_the_chart_only_fit_its_height_and_leave_the_lists_theirs() {
        let devices = Devices::default();
        let mut settings = Settings {
            gauge_side: GaugeSide::Right,
            gauges_beside_chart: Some(true),
            ..Default::default()
        };
        let at = |settings: &Settings, high| {
            let placed = arrange(settings, &devices, &Design::PLAIN, vec2(1_000.0, high));
            let heights = split(high, settings, placed.of_chart.unwrap_or(0.0));
            (placed, heights)
        };
        // Five gauges, each 106 points high, in as many columns as the height of the chart needs.
        settings.chart_share = 0.9;
        let (placed, _) = at(&settings, 824.0);
        assert_eq!((placed.columns, placed.of_chart), (1, Some(530.0)));
        settings.chart_share = 0.44;
        let (placed, _) = at(&settings, 824.0);
        assert_eq!((placed.columns, placed.of_chart), (2, Some(318.0)));
        // The chart stays high enough for them.
        settings.chart_share = 0.1;
        assert_eq!(at(&settings, 824.0).1, [318.0, 496.0]);
        assert_eq!(at(&settings, 528.0).1, [318.0, LEAST[1]]);
        let (placed, _) = at(&settings, 527.0);
        assert_eq!((placed.side, placed.of_chart), (GaugeSide::Top, None));
        settings.activity_collapsed = true;
        assert_eq!(at(&settings, 400.0).0.side, GaugeSide::Right);
        settings.chart_collapsed = true;
        assert_eq!(at(&settings, 824.0).0.side, GaugeSide::Top);
    }

    #[test]
    fn a_double_gauge_is_twice_as_high_beside_the_chart_where_there_is_room() {
        let devices = Devices::default();
        let mut settings = Settings {
            gauge_side: GaugeSide::Left,
            ..Default::default()
        };
        settings.shown_gauges[1].width = GaugeWidth::Double;
        let at = |settings: &Settings, wide, high| {
            arrange(settings, &devices, &Design::PLAIN, vec2(wide, high))
        };
        // Five gauges in six places, each 106 points high.
        let placed = at(&settings, 1_000.0, 636.0);
        assert_eq!(placed.places, [1, 2, 1, 1, 1]);
        assert_eq!((placed.highest(), placed.columns), (6, 1));
        assert_eq!(placed.beside(), [COLUMN, 0.0]);
        // Too low for that, it has both of two columns instead.
        let placed = at(&settings, 1_000.0, 635.0);
        assert_eq!(
            placed.rows,
            [vec![0.5], vec![1.0], vec![0.5, 0.5], vec![0.5]]
        );
        assert_eq!((placed.highest(), placed.columns), (4, 2));
        assert_eq!(placed.beside(), [2.0 * COLUMN, 0.0]);
        // Without room for a second column, all are as high.
        let placed = at(&settings, 2.0 * COLUMN + MIN_WINDOW[0] - 1.0, 635.0);
        assert_eq!(
            (placed.side, &placed.places),
            (GaugeSide::Left, &vec![1; 5])
        );
        // At both sides, it is as high as two others.
        settings.gauge_side = GaugeSide::Both;
        let placed = at(&settings, 1_000.0, 318.0);
        assert_eq!((placed.left, placed.highest(), placed.own), (2, 3, true));
    }

    #[test]
    fn the_chart_makes_room_for_a_double_gauge_beside_it() {
        let devices = Devices::default();
        let mut settings = Settings {
            gauge_side: GaugeSide::Both,
            gauges_beside_chart: Some(true),
            chart_share: 0.3,
            ..Default::default()
        };
        settings.shown_gauges[0].width = GaugeWidth::Double;
        settings.shown_gauges[1].width = GaugeWidth::Double;
        let at = |high| arrange(&settings, &devices, &Design::PLAIN, vec2(1_706.0, high));
        // Four places at the left, each 106 points high, are more than the chart has.
        let placed = at(1_000.0);
        assert_eq!(placed.places, [2, 2, 1, 1, 1]);
        assert_eq!((placed.of_chart, placed.own), (Some(424.0), true));
        // Where the lists would lose their room, only one stays large.
        let placed = at(424.0 + SPLITTER + LEAST[1] - 1.0);
        assert_eq!(placed.places, [2, 1, 1, 1, 1]);
        assert_eq!((placed.of_chart, placed.own), (Some(318.0), false));
    }

    #[test]
    fn all_large_gauges_can_span_two_columns() {
        let devices = Devices::default();
        for (side, widths) in [
            (GaugeSide::Left, [2.0 * COLUMN, 0.0]),
            (GaugeSide::Right, [0.0, 2.0 * COLUMN]),
        ] {
            let mut settings = Settings {
                gauge_side: side,
                ..Settings::default()
            };
            for gauge in &mut settings.shown_gauges {
                gauge.width = GaugeWidth::Double;
            }
            let placed = arrange(&settings, &devices, &Design::PLAIN, vec2(1_200.0, 824.0));
            assert_eq!(placed.side, side);
            assert!(placed.shrunk.is_empty());
            assert_eq!(placed.rows, vec![vec![1.0]; 5]);
            assert_eq!(placed.beside(), widths);
        }
    }

    #[test]
    fn sizes_beside_the_chart_shrink_one_by_one_and_both_sides_are_about_as_high() {
        let devices = Devices::default();
        let mut settings = Settings {
            gauge_side: GaugeSide::Both,
            ..Default::default()
        };
        settings.shown_gauges = settings
            .drawn(&devices)
            .into_iter()
            .map(|one| one.1)
            .collect();
        for at in [0, 1, 4] {
            settings.shown_gauges[at].width = GaugeWidth::Double;
        }
        let at = |settings: &Settings, high| {
            arrange(settings, &devices, &Design::PLAIN, vec2(1_200.0, high))
        };
        // Two large ones are as high as a large one and two others.
        let placed = at(&settings, 424.0);
        assert_eq!((placed.left, placed.highest()), (2, 4));
        assert!(placed.own && placed.shrunk.is_empty());
        let placed = at(&settings, 423.0);
        assert_eq!((placed.highest(), &placed.shrunk), (3, &vec![4, 1]));
        assert_eq!((placed.places, placed.own), (vec![2, 1, 1, 1, 1], false));

        // Those with a row of their own are above the others, which share what is left.
        settings.shown_gauges[1].width = GaugeWidth::Row;
        settings.shown_gauges[4].width = GaugeWidth::Row;
        let placed = at(&settings, 424.0);
        assert_eq!(
            (&placed.across, placed.order()),
            (&vec![1, 4], vec![0, 2, 3])
        );
        assert_eq!((placed.places, placed.left), (vec![2, 1, 1], 1));
        // The large one is the first to shrink, and then the last with a row.
        assert_eq!(at(&settings, 423.0).shrunk, [0, 4]);
        for gauge in &mut settings.shown_gauges {
            gauge.width = GaugeWidth::Row;
        }
        let placed = at(&settings, 824.0);
        assert_eq!((placed.across.len(), placed.rows.len()), (5, 0));
        assert_eq!(placed.beside(), [0.0; 2]);
    }

    #[test]
    fn the_compact_column_becomes_a_strip_where_the_screen_is_too_low() {
        let devices = Devices::default();
        let settings = Settings {
            compact: true,
            gauge_side: GaugeSide::Right,
            ..Default::default()
        };
        let count = settings.drawn(&devices).len();
        let least = count as f32 * 106.0 + title::HEIGHT;
        let at = |high: f32| arrange(&settings, &devices, &Design::PLAIN, vec2(200.0, high));
        assert_eq!(counts(&at(least).rows), vec![1; count]);
        assert!(at(least).side.is_beside());
        assert_eq!(at(least - 1.0).side, GaugeSide::Top);
    }

    #[test]
    fn the_compact_view_takes_its_shape_from_the_theme_for_those_who_chose_no_position() {
        use crate::settings::Theme;
        let devices = Devices::default();
        let mut settings = Settings {
            compact: true,
            ..Default::default()
        };
        let side = |settings: &Settings, theme| {
            let design = &theme::finish(theme, true).design;
            arrange(settings, &devices, design, vec2(1_000.0, 2_000.0)).side
        };
        for (theme, shape) in [
            (Theme::Orbital, GaugeSide::Left),
            (Theme::Helix, GaugeSide::Left),
            (Theme::Phosphor, GaugeSide::Left),
            (Theme::Dark, GaugeSide::Top),
        ] {
            assert_eq!(side(&settings, theme), shape, "{theme:?}");
        }
        settings.gauge_side = GaugeSide::Bottom;
        assert_eq!(side(&settings, Theme::Orbital), GaugeSide::Top);
    }

    #[test]
    fn every_theme_gives_all_gauges_the_same_size() {
        let devices = Devices::default();
        let settings = Settings::default();
        for finish in &crate::finishes::FINISHES {
            for size in [[1_000.0, 824.0], [1_706.0, 1_209.0]] {
                let placed = arrange(&settings, &devices, &finish.design, size.into());
                let mut parts = placed.rows.iter().flatten();
                let first = parts.next().unwrap();
                assert!(parts.all(|part| part == first), "{:?}", finish.theme);
                assert!(placed.places.iter().all(|places| *places == 1));
            }
        }
    }

    #[test]
    fn a_theme_places_the_gauges_only_for_those_who_chose_nothing() {
        let devices = Devices::default();
        let photon = &theme::finish(crate::settings::Theme::Photon, true).design;
        let room = vec2(1_000.0, 824.0);
        let mut settings = Settings::default();
        let rows = |settings: &Settings| counts(&arrange(settings, &devices, photon, room).rows);
        assert_eq!(rows(&settings), [5]);
        settings.shown_gauges[2].new_row = true;
        assert_eq!(rows(&settings), [2, 3]);
        settings.shown_gauges[2].new_row = false;
        settings.gauge_side = GaugeSide::Bottom;
        assert_eq!(rows(&settings), [5]);
        settings.gauge_side = GaugeSide::Theme;
        settings.compact = true;
        assert_eq!(rows(&settings), [5]);
        settings.compact = false;
        let orbital = &theme::finish(crate::settings::Theme::Orbital, true).design;
        let side = |settings: &Settings| arrange(settings, &devices, orbital, room).side;
        assert_eq!(side(&settings), GaugeSide::Both);
        settings.gauge_side = GaugeSide::Top;
        assert_eq!(side(&settings), GaugeSide::Top);
    }

    #[test]
    fn wide_gauges_and_new_rows_share_the_whole_width_where_there_is_room() {
        let devices = Devices::default();
        let usual = vec2(1_000.0, 824.0);
        let mut settings = Settings {
            gauges: Gauges::Bowl,
            ..Default::default()
        };
        let rows =
            |settings: &Settings, room| arrange(settings, &devices, &Design::PLAIN, room).rows;
        let count = settings.drawn(&devices).len();
        assert_eq!(count, 5);
        settings.shown_gauges[0].width = GaugeWidth::Row;
        assert_eq!(counts(&rows(&settings, usual)), [1, 4]);
        settings.shown_gauges[0].width = GaugeWidth::Double;
        assert_eq!(rows(&settings, usual)[0][..2], [2.0 / 6.0, 1.0 / 6.0]);
        // With a second double one they need seven places, and six fit. Both rows are about as long.
        settings.shown_gauges[1].width = GaugeWidth::Double;
        assert_eq!(counts(&rows(&settings, usual)), [2, 3]);
        settings.shown_gauges[1] = ShownGauge::new(Reading::Whole(Resource::Memory));
        settings.shown_gauges[2].new_row = true;
        assert_eq!(counts(&rows(&settings, usual)), [2, 3]);
        for row in rows(&settings, usual) {
            assert!((row.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        }
        // What is below the gauges keeps its room, also with their details.
        for gauge in &mut settings.shown_gauges {
            gauge.width = GaugeWidth::Row;
        }
        assert_eq!(counts(&rows(&settings, usual)), [1; 5]);
        // Without room for all of these rows, the last ones share one. The third still begins a new one.
        assert_eq!(counts(&rows(&settings, vec2(600.0, 444.0))), [2, 3]);
        assert_eq!(counts(&rows(&settings, vec2(600.0, 340.0))), [5]);
        settings.gauge_details = true;
        assert_eq!(counts(&rows(&settings, usual)), [1, 1, 3]);
        assert_eq!(counts(&rows(&settings, vec2(600.0, f32::INFINITY))), [1; 5]);
    }
}
