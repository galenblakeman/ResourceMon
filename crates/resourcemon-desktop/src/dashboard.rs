//! WinMon's main window: gauges on top, one chart below them, and the activity panel at the bottom.

use std::path::{Path, PathBuf};

use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, EventFilter, FontId, Frame, Key, KeyboardShortcut,
    Layout, Modifiers, Rect, RichText, Role, Sense, Stroke, TextEdit, Ui, UiBuilder, Vec2,
    WidgetInfo, pos2,
    text::{CCursorRange, LayoutJob, TextWrapping},
    text_edit::TextEditState,
    vec2,
};
use resourcemon_core::SystemSample;

use crate::{
    activity::{Around, Event, Recorded, Tab},
    app::{App, PAUSE, SEARCH},
    captures::{Captures, Outcome},
    chart::{self, Chart, ChartKind},
    format,
    gauges::{self, Gauge},
    resources::{Devices, Resource},
    settings::{HISTORY_MINUTES, PROCESS_TOP, Settings},
    theme,
    tour::{self, Place},
    widgets::{clear_button, collapse, dialog_open, icon_button, search_button, tab},
};
use crate::{lang::tr, tf};

const HEADER: f32 = 42.0;
const FOOTER: f32 = 36.0;
const SPLITTER: f32 = 10.0;
/// The least width beside the names of the lists that the search needs. With less, it has a row of its own.
const SEARCH_ROOM: f32 = 290.0;
pub const NEXT_LIST: KeyboardShortcut = KeyboardShortcut::new(Modifiers::CTRL, Key::Tab);
pub const PREVIOUS_LIST: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::CTRL.plus(Modifiers::SHIFT), Key::Tab);

fn search_id() -> egui::Id {
    egui::Id::unique("search the list")
}

/// The least height of the chart and of the activity panel, headers included.
const LEAST: [f32; 2] = [190.0, 200.0];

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
        let top = ui.cursor().min;
        self.gauge_strip(ui);
        let area = ui.available_rect_before_wrap();
        let gauges = Rect::from_min_max(top, pos2(area.right(), area.top()));
        tour::place(ui.ctx(), Place::Gauges, gauges);
        let settings = &mut self.store.settings;
        let heights = split(area.height(), settings);
        if !settings.chart_collapsed && !settings.activity_collapsed {
            let handle = Rect::from_min_size(
                area.min + vec2(0.0, heights[0]),
                vec2(area.width(), SPLITTER),
            );
            splitter(ui, handle, area.height(), &mut settings.chart_share);
        }
        let chart = Rect::from_min_size(area.min, vec2(area.width(), heights[0]));
        let activity = Rect::from_min_max(pos2(area.left(), area.bottom() - heights[1]), area.max);
        ui.scope_builder(UiBuilder::new().max_rect(chart), |ui| self.chart(ui));
        ui.scope_builder(UiBuilder::new().max_rect(activity), |ui| self.activity(ui));
    }

    pub fn gauge_strip(&mut self, ui: &mut Ui) {
        let palette = theme::palette(ui);
        let settings = &mut self.store.settings;
        let empty = SystemSample::default();
        let sample = self.readings.latest().unwrap_or(&empty);
        let devices = &self.devices;
        let shown: Vec<Resource> = devices.shown().collect();
        let seconds = f64::from(settings.peak_minutes) * 60.0;
        ui.columns(shown.len(), |columns| {
            for (column, resource) in columns.iter_mut().zip(&shown) {
                let gauge = Gauge {
                    name: devices.name(*resource),
                    color: palette.readout.of(*resource),
                    unit: devices.unit(*resource),
                    metric: &|sample| devices.value(*resource, sample),
                    text: devices.text(*resource, sample),
                    detail: devices.detail(*resource, sample),
                    peak_text: &|sample| devices.peak_text(*resource, sample),
                };
                Frame::new()
                    .inner_margin(vec2(9.0, 4.0))
                    .show(column, |ui| {
                        let info = &self.readings.info;
                        let details = || devices.details(*resource, info, sample);
                        let tile = ui.scope(|ui| {
                            gauges::show(
                                ui,
                                &self.readings.history,
                                settings.gauges,
                                seconds,
                                &gauge,
                            );
                        });
                        if settings.gauge_details {
                            ui.add_space(4.0);
                            for (name, value) in details() {
                                detail(ui, name, &value);
                            }
                        } else {
                            tile.response.on_hover_ui(|ui| {
                                for (name, value) in details() {
                                    ui.label(format!("{name}: {value}"));
                                }
                            });
                        }
                    });
            }
            let height = columns
                .iter()
                .map(|column| column.min_rect().bottom())
                .fold(0.0, f32::max);
            for column in &columns[1..] {
                let top = column.min_rect().left_top();
                let line = Stroke::new(1.0, palette.border);
                column.painter().vline(top.x, top.y..=height, line);
            }
        });
        let (handle, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), SPLITTER), Sense::click());
        let label = if settings.gauge_details {
            tr("Hide details of the gauges")
        } else {
            tr("Show details of the gauges")
        };
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
        grip(ui, handle, response.hovered() || response.has_focus());
        let line = Stroke::new(1.0, palette.border);
        ui.painter().hline(handle.x_range(), handle.bottom(), line);
        if response.on_hover_text(label).clicked() {
            settings.gauge_details = !settings.gauge_details;
        }
    }

    fn chart(&mut self, ui: &mut Ui) {
        let palette = theme::palette(ui);
        let marks = self.captures.marks();
        let (mut open_history, mut open_incident) = (false, None);
        let settings = &mut self.store.settings;
        let resources: Vec<Resource> = self.devices.shown().collect();
        header(ui, |ui| {
            ui.label(RichText::new(tr("Chart")).font(theme::semibold(15.0)));
            let before = (settings.chart, settings.chart_focus);
            let (mut kind, mut focus) = before;
            let kinds = egui::ComboBox::from_id_salt("chart type")
                .selected_text(tr(settings.chart.name()))
                .width(150.0)
                .height(400.0)
                .show_ui(ui, |ui| {
                    for (one, name, help) in ChartKind::ALL {
                        ui.selectable_value(&mut kind, one, tr(name))
                            .on_hover_text(tr(help));
                    }
                })
                .response
                .accessible_name(tr("Chart type"));
            let options = icon_button(ui, tr("Chart options"), gear);
            let both = kinds.rect.union(options.rect);
            tour::place(ui.ctx(), Place::ChartType, both);
            egui::Popup::menu(&options)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| chart_options(ui, settings, &mut focus, &self.devices, &resources));
            if before != (kind, focus) {
                settings.show_chart(kind, focus);
                settings.chart_collapsed = false;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let labels = [tr("Show chart"), tr("Hide chart")];
                collapse(ui, labels, &mut settings.chart_collapsed);
                let history = ui
                    .button(tr("History"))
                    .on_hover_text(tr("Look through the recording and longer trends"));
                tour::place(ui.ctx(), Place::History, history.rect);
                open_history = history.clicked();
                if settings.monitoring.capture {
                    open_incident = captures_menu(ui, &self.captures);
                }
            });
        });
        if open_history {
            self.open_history(ui.ctx());
        }
        if let Some(path) = open_incident {
            self.open_incident(ui.ctx(), path);
        }
        let settings = &mut self.store.settings;
        if settings.chart_collapsed {
            return;
        }
        let height = (ui.available_height() - FOOTER).max(0.0);
        let seconds = f64::from(settings.chart_minutes) * 60.0;
        let live = ui.input_mut(|input| {
            // Only while nothing else could want the key, such as an open menu or a text.
            input.key_pressed(Key::End) || input.key_pressed(Key::Escape)
        }) && self.review.paused()
            && !dialog_open(ui.ctx())
            && !ui.ctx().text_edit_focused()
            && !egui::Popup::is_any_open(ui.ctx());
        let mut toggled = ui.input_mut(|input| input.consume_shortcut(&PAUSE)) || live;
        let shown: Vec<Resource> = resources
            .into_iter()
            .filter(|resource| !settings.chart_hidden.contains(resource))
            .collect();
        let chart = Chart {
            history: &self.readings.history,
            devices: &self.devices,
            palette: &palette,
            kind: settings.chart,
            shown: &shown,
            focus: settings.chart_focus,
            sort: self.process_page.sort(),
            seconds,
            marks: &marks,
        };
        let size = vec2(ui.available_width(), height);
        let area = Rect::from_min_size(ui.cursor().min, size);
        let chosen = chart.show(ui, size, &mut self.review);
        let until = self.review.until().unwrap_or(0.0);
        let selected = self.review.selected();
        let selected = selected.and_then(|at| self.readings.history.nearest(at));
        if let Some(sample) = selected {
            toggled |= chart::card(ui, area, &chart, sample, until);
        }
        let moment = selected.map_or(until, |sample| sample.elapsed);
        let clock = chart.clock(moment).unwrap_or_default();
        let status = match (self.review.paused(), selected) {
            (false, _) => String::new(),
            (true, Some(_)) => tf!("Reviewing {clock}. Collection and gauges stay live.", clock),
            (true, None) => tf!("Paused at {clock}. Select a point to review it.", clock),
        };

        let (footer, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), FOOTER), Sense::hover());
        tour::place(ui.ctx(), Place::Range, footer);
        let line = Stroke::new(1.0, palette.border);
        ui.painter().hline(footer.x_range(), footer.top(), line);
        let layout = Layout::right_to_left(Align::Center);
        let builder = UiBuilder::new()
            .max_rect(footer.shrink2(vec2(8.0, 4.0)))
            .layout(layout);
        ui.scope_builder(builder, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.spacing_mut().interact_size.y = 22.0;
            ui.spacing_mut().button_padding = vec2(8.0, 2.0);
            let ranges = HISTORY_MINUTES.into_iter().rev();
            for minutes in ranges.filter(|minutes| *minutes <= settings.monitoring.history_minutes)
            {
                let text = RichText::new(format!("{minutes}m")).small();
                let button = ui
                    .selectable_value(&mut settings.chart_minutes, minutes, text)
                    .on_hover_text(tf!("Show the last {minutes} minutes", minutes));
                button.accessible_name(tf!("Last {minutes} minutes", minutes));
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let paused = self.review.paused();
                let name = if paused {
                    tr("Resume live")
                } else {
                    tr("Pause view")
                };
                let button = ui.button(RichText::new(name).small());
                let hint = ui.ctx().format_shortcut(&PAUSE);
                toggled |= button.on_hover_text(hint).clicked();
                ui.add(egui::Label::new(RichText::new(status).small()).truncate());
            });
        });
        let history = &mut self.readings.history;
        if toggled && self.review.paused() {
            self.review.resume(history);
        } else if toggled {
            self.review.pause(history, seconds);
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
        if !self.search.is_empty() && clear_button(ui, tr("Clear search")).clicked() {
            self.search.clear();
            focus = true;
        }
        let width = (ui.available_width() - 100.0).clamp(60.0, 260.0);
        let search = TextEdit::singleline(&mut self.search)
            .id(search_id())
            .hint_text(tr("Search"))
            .desired_width(width)
            .margin(vec2(8.0, 5.0));
        let search = ui.add(search);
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
            0 => tr("All").to_owned(),
            top => tf!("Top {top}", top),
        };
        // That list is short, and all of it matters.
        if settings.activity == Tab::Startup {
            return;
        }
        egui::ComboBox::from_id_salt("top")
            .selected_text(name(settings.process_top))
            .width(80.0)
            .show_ui(ui, |ui| {
                for top in PROCESS_TOP {
                    ui.selectable_value(&mut settings.process_top, top, name(top));
                }
            })
            .response
            .accessible_name(tr("Number of rows"));
    }

    fn activity(&mut self, ui: &mut Ui) {
        let folder = self.store.path().and_then(Path::parent).map(Path::to_owned);
        self.searching = false;
        let (mut narrow, mut opened) = (false, false);
        header(ui, |ui| {
            let settings = &mut self.store.settings;
            let mut tabs = Rect::NOTHING;
            for (list, name) in Tab::available() {
                let tab = tab(ui, tr(name), settings.activity == list, 14.0);
                let tab = tab.on_hover_text(list.help());
                tabs = tabs.union(tab.rect);
                if tab.clicked() {
                    settings.activity = list;
                    settings.activity_collapsed = false;
                }
            }
            tour::place(ui.ctx(), Place::Lists, tabs);
            narrow = ui.available_width() < SEARCH_ROOM;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let labels = [tr("Show activity"), tr("Hide activity")];
                collapse(ui, labels, &mut self.store.settings.activity_collapsed);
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
                    Some(Event::ShowInProcesses(name)) => {
                        settings.activity = Tab::Processes;
                        self.search.clear();
                        page.look_for(&name);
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

/// What the rules noticed last. Returns an incident to open.
fn captures_menu(ui: &mut Ui, captures: &Captures) -> Option<PathBuf> {
    let mut open = None;
    ui.menu_button(tr("Captures"), |ui| {
        ui.set_min_width(260.0);
        if captures.notes.is_empty() {
            ui.label(tr("The rules have not noticed anything yet."));
        }
        for note in &captures.notes {
            let when = note.time.map_or_else(String::new, format::time);
            let (state, path) = match &note.outcome {
                Outcome::Alert => (tr("alert").into(), None),
                Outcome::Waiting => (tr("recording").into(), None),
                Outcome::Saved(path) => (tr("saved").into(), Some(path)),
                Outcome::Failed(error) => (tf!("not saved: {error}", error), None),
            };
            let button = egui::Button::new(format!("{when}  {} ({state})", note.text));
            if ui.add_enabled(path.is_some(), button).clicked() {
                open = path.cloned();
            }
        }
    });
    open
}

/// Which resources the chart shows, and which one Focus enlarges.
fn chart_options(
    ui: &mut Ui,
    settings: &mut Settings,
    focus: &mut Resource,
    devices: &Devices,
    resources: &[Resource],
) {
    ui.set_min_width(170.0);
    if settings.chart == ChartKind::Focus {
        ui.label(RichText::new(tr("Focus")).strong());
        for resource in resources {
            let name = tf!("Focus: {name}", name = devices.name(*resource));
            ui.radio_value(focus, *resource, name);
        }
        ui.separator();
    }
    ui.label(RichText::new(tr("Resources")).strong());
    if matches!(
        settings.chart,
        ChartKind::LogicalProcessors | ChartKind::TopProcesses
    ) {
        ui.label(tr("This chart does not show separate resources."));
        return;
    }
    let hidden = &mut settings.chart_hidden;
    let shown = resources.iter().filter(|name| !hidden.contains(name));
    let shown = shown.count();
    for resource in resources {
        let mut show = !hidden.contains(resource);
        // At least one stays, and the large one of Focus always does.
        let large = settings.chart == ChartKind::Focus && *resource == settings.chart_focus;
        let changeable = !show || (shown > 1 && !large);
        let check = egui::Checkbox::new(&mut show, devices.name(*resource));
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
fn gear(painter: &egui::Painter, center: egui::Pos2, color: Color32) {
    let line = Stroke::new(1.5, color);
    painter.circle_stroke(center, 4.5, line);
    painter.circle_stroke(center, 1.5, Stroke::new(1.0, color));
    for tooth in 0..8_u8 {
        let direction = Vec2::angled(f32::from(tooth) * std::f32::consts::FRAC_PI_4);
        painter.line_segment([center + direction * 4.5, center + direction * 7.0], line);
    }
}

/// The heights of the chart and of the activity panel.
fn split(height: f32, settings: &Settings) -> [f32; 2] {
    match (settings.chart_collapsed, settings.activity_collapsed) {
        (true, true) => [HEADER, (height - HEADER).max(HEADER)],
        (true, false) => [HEADER, height - HEADER],
        (false, true) => [height - HEADER, HEADER],
        (false, false) => {
            let height = (height - SPLITTER).max(0.0);
            // In a window too small for both, each keeps its part of the least heights.
            let scale = (height / (LEAST[0] + LEAST[1])).min(1.0);
            let [least, below] = LEAST.map(|least| least * scale);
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

/// A name on the left and a value on the right, cut to the width of a gauge. A long name gives way to the value.
fn detail(ui: &mut Ui, name: &str, value: &str) {
    let palette = theme::palette(ui);
    let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), 17.0), Sense::hover());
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
    let painter = ui.painter().with_clip_rect(row);
    painter.galley(row.left_top(), name_text, palette.weak);
    painter.galley(pos2(x, row.top()), value_text, palette.text);
    let text = format!("{name}: {value}");
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
    response.on_hover_text(&text);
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
                let [chart, activity] = split(height, &settings);
                assert!(chart >= 0.0 && activity >= 0.0, "{height}");
                assert!(chart + activity <= height, "{height}");
                if height >= 400.0 {
                    assert!(chart >= LEAST[0] && activity >= LEAST[1], "{height}");
                }
            }
        }
        settings.chart_collapsed = true;
        assert_eq!(split(500.0, &settings), [HEADER, 500.0 - HEADER]);
        settings.activity_collapsed = true;
        assert_eq!(split(500.0, &settings)[0], HEADER);
    }
}
