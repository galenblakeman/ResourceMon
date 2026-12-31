//! Layouts that the user saves by name, and chooses again in the View menu.

use eframe::egui::{
    Align, Button, CentralPanel, Context, Event, Frame, Id, InputState, Key, KeyboardShortcut,
    Label, Layout as Direction, Margin, Modifiers, Panel, RichText, ScrollArea, TextEdit, Ui,
    ViewportCommand, ViewportId, vec2,
};
use resourcemon_monitor::settings::Monitoring;
use serde::{Deserialize, Serialize};

use crate::{
    activity::Tab,
    app::{App, item},
    arranging::Layout,
    chart::ChartKind,
    dialog,
    lang::tr,
    palettes::clean_name,
    pictures,
    preferences::choose_theme,
    resources::Resource,
    settings::{Gauges, LogHeight, Settings, Theme},
    tf, theme,
    widgets::{Draw, announced, chosen, drawn_button, expander, icon_button, told_to_close},
};

/// One for each key.
const KEYS: [Key; 9] = [
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num4,
    Key::Num5,
    Key::Num6,
    Key::Num7,
    Key::Num8,
    Key::Num9,
];
pub const MAX_LAYOUTS: usize = KEYS.len();

/// Where things are in the main window and what it shows, but not what is measured.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedLayout {
    pub name: String,
    pub gauges: Layout,
    /// The style of all gauges, and whether they share it. Layouts from before they had these leave both as they are.
    #[serde(skip_serializing_if = "Option::is_none")]
    gauge_style: Option<Gauges>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sync_gauges: Option<bool>,
    gauge_details: bool,
    window: [f32; 2],
    compact: bool,
    compact_width: f32,
    on_top: bool,
    chart: ChartKind,
    chart_focus: Resource,
    chart_hidden: Vec<Resource>,
    chart_minutes: u32,
    /// As in [`Settings`].
    #[serde(skip_serializing_if = "Option::is_none")]
    instrument_view: Option<bool>,
    chart_share: f32,
    chart_collapsed: bool,
    activity_collapsed: bool,
    activity: Tab,
    actions_hidden: bool,
    /// Whether the log is open, how high and how wide. Layouts from before they had these leave it as it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    log: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    log_height: Option<LogHeight>,
    #[serde(skip_serializing_if = "Option::is_none")]
    log_width: Option<f32>,
    /// Only where the user asked for it. Others leave the theme as it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    theme: Option<Theme>,
}

impl Default for SavedLayout {
    fn default() -> Self {
        let mut layout = Self::of(String::new(), &Settings::default());
        (layout.gauge_style, layout.sync_gauges) = (None, None);
        (layout.log, layout.log_height, layout.log_width) = (None, None, None);
        layout
    }
}

impl SavedLayout {
    pub fn of(name: String, settings: &Settings) -> Self {
        Self {
            name,
            gauges: Layout::of(settings),
            gauge_style: Some(settings.gauges),
            sync_gauges: Some(settings.sync_gauges),
            gauge_details: settings.gauge_details,
            // Whole points, because a scaled screen gives a slightly different size back.
            window: settings.window.map(f32::round),
            compact: settings.compact,
            compact_width: settings.compact_width.round(),
            on_top: settings.on_top,
            chart: settings.chart,
            chart_focus: settings.chart_focus,
            chart_hidden: settings.chart_hidden.clone(),
            chart_minutes: settings.chart_minutes,
            instrument_view: None,
            chart_share: settings.chart_share,
            chart_collapsed: settings.chart_collapsed,
            activity_collapsed: settings.activity_collapsed,
            activity: settings.activity,
            actions_hidden: settings.actions_hidden,
            log: Some(settings.log),
            log_height: Some(settings.log_height),
            // As the size of the window.
            log_width: Some(settings.log_width.round()),
            theme: None,
        }
    }

    /// All but the theme and the style of all gauges, which Preferences has to follow.
    fn put(&self, settings: &mut Settings) {
        self.gauges.put(settings);
        settings.gauge_details = self.gauge_details;
        settings.window = self.window;
        settings.compact = self.compact;
        settings.compact_width = self.compact_width;
        settings.on_top = self.on_top;
        // First, so that the chart that was there keeps its own choices.
        let own = settings.theme.chart();
        let own = own.filter(|_| self.instrument_view == Some(true));
        settings.show_chart(own.unwrap_or(self.chart), self.chart_focus);
        settings.chart_hidden.clone_from(&self.chart_hidden);
        settings.chart_minutes = self.chart_minutes;
        settings.chart_share = self.chart_share;
        settings.chart_collapsed = self.chart_collapsed;
        settings.activity_collapsed = self.activity_collapsed;
        settings.activity = self.activity;
        settings.actions_hidden = self.actions_hidden;
        settings.log = self.log.unwrap_or(settings.log);
        settings.log_height = self.log_height.unwrap_or(settings.log_height);
        settings.log_width = self.log_width.unwrap_or(settings.log_width);
    }

    /// What Reset brings back: new settings, with gauges for all disks that were chosen.
    pub fn first(monitoring: &Monitoring) -> Self {
        let mut settings = Settings {
            monitoring: monitoring.clone(),
            ..Default::default()
        };
        settings.add_disks(&Monitoring::default());
        Self::of(String::new(), &settings)
    }
}

/// Cleans the names. Leaves out layouts without one of their own, and those that no key is left for.
pub fn sanitize(layouts: &mut Vec<SavedLayout>) {
    let mut seen = Vec::new();
    layouts.retain_mut(|layout| {
        let Some(name) = clean_name(&layout.name) else {
            return false;
        };
        let lower = name.to_lowercase();
        let new = !seen.contains(&lower);
        seen.push(lower);
        layout.name = name;
        new
    });
    layouts.truncate(MAX_LAYOUTS);
}

/// Where a layout with this name is.
fn find(layouts: &[SavedLayout], name: &str) -> Option<usize> {
    let name = name.to_lowercase();
    let mut layouts = layouts.iter();
    layouts.position(|layout| layout.name.to_lowercase() == name)
}

pub fn shortcut(at: usize) -> KeyboardShortcut {
    KeyboardShortcut::new(Modifiers::COMMAND, KEYS[at])
}

/// Takes the key of a layout out of the input. Some keyboards, such as French ones, need Shift for digits, so there the
/// place of the key counts.
fn pressed(input: &mut InputState) -> Option<usize> {
    let mut found = None;
    input.events.retain(|event| {
        let Event::Key {
            key,
            physical_key,
            pressed: true,
            repeat,
            modifiers,
        } = event
        else {
            return true;
        };
        if !modifiers.matches_exact(Modifiers::COMMAND) {
            return true;
        }
        let place = |key: &Key| KEYS.iter().position(|one| one == key);
        let at = place(key).or_else(|| physical_key.as_ref().and_then(place));
        // Held keys are taken too, but choose only once.
        found = found.or(at.filter(|_| !repeat));
        at.is_none()
    });
    found
}

/// The window that is open for them.
enum Window {
    /// With the name as typed, and whether the theme is part of it.
    Save(String, bool),
    /// With the list as it will be.
    Manage(Vec<SavedLayout>),
}

#[derive(Default)]
pub struct Layouts {
    window: Option<Window>,
    /// What was there before the last one was applied, until the app ends.
    previous: Option<SavedLayout>,
    /// The name that was saved or applied last.
    last: String,
}

impl Layouts {
    pub fn is_open(&self) -> bool {
        self.window.is_some()
    }

    pub fn has_previous(&self) -> bool {
        self.previous.is_some()
    }
}

fn id() -> ViewportId {
    ViewportId::from_hash_of("layouts")
}

impl App {
    pub fn layout_keys(&mut self, ctx: &Context) {
        if let Some(at) = ctx.input_mut(pressed) {
            self.apply_saved(ctx, at);
        }
    }

    /// Their part of the View menu.
    pub fn layout_choices(&mut self, ui: &mut Ui, narrow: bool) {
        let ctx = ui.ctx().clone();
        if chosen(ui, Button::new(tr("Save layout…"))) {
            self.save_layout(&ctx);
        }
        let (mut picked, mut back) = (None, false);
        let list = |ui: &mut Ui| {
            let layouts = &self.store.settings.layouts;
            for (at, layout) in layouts.iter().enumerate() {
                let button = item(ui, &layout.name, &shortcut(at), narrow);
                if chosen(ui, button) {
                    picked = Some(at);
                }
            }
            if layouts.is_empty() {
                ui.weak(tr("There are no saved layouts yet."));
            }
            ui.separator();
            ui.add_enabled_ui(self.layouts.has_previous(), |ui| {
                back = chosen(ui, Button::new(tr("Previous layout")));
            });
        };
        if narrow {
            // A list beside this one would not fit in the window.
            expander(ui, Id::unique("saved layouts"), tr("Apply layout"), list);
        } else {
            ui.menu_button(tr("Apply layout"), list);
        }
        if let Some(at) = picked {
            self.apply_saved(&ctx, at);
        }
        if back {
            self.previous_layout(&ctx);
        }
        if chosen(ui, Button::new(tr("Manage layouts…"))) {
            self.manage_layouts(&ctx);
        }
        if chosen(ui, Button::new(tr("Reset layout"))) {
            self.reset_layout(&ctx);
        }
    }

    pub fn save_layout(&mut self, ctx: &Context) {
        let last = &self.layouts.last;
        let layouts = &self.store.settings.layouts;
        let window = match find(layouts, last) {
            Some(at) => Window::Save(last.clone(), layouts[at].theme.is_some()),
            None => Window::Save(String::new(), false),
        };
        self.open_layouts(ctx, window);
    }

    pub fn manage_layouts(&mut self, ctx: &Context) {
        let layouts = self.store.settings.layouts.clone();
        self.open_layouts(ctx, Window::Manage(layouts));
    }

    /// One that is open already stays, with what was changed there.
    fn open_layouts(&mut self, ctx: &Context, window: Window) {
        if self.layouts.is_open() {
            ctx.send_viewport_cmd_to(id(), ViewportCommand::Focus);
        } else {
            self.layouts.window = Some(window);
        }
    }

    pub fn apply_saved(&mut self, ctx: &Context, at: usize) {
        if let Some(layout) = self.store.settings.layouts.get(at).cloned() {
            self.apply_layout(ctx, &layout);
        }
    }

    pub fn reset_layout(&mut self, ctx: &Context) {
        let first = SavedLayout::first(&self.store.settings.monitoring);
        self.apply_layout(ctx, &first);
    }

    /// Goes back to what was there before the last layout, and with a second call to that one.
    pub fn previous_layout(&mut self, ctx: &Context) {
        if let Some(previous) = self.layouts.previous.take() {
            self.apply_layout(ctx, &previous);
        }
    }

    fn apply_layout(&mut self, ctx: &Context, layout: &SavedLayout) {
        self.end_tour();
        self.arranging = None;
        let mut before = SavedLayout::of(self.layouts.last.clone(), &self.store.settings);
        let mut after = self.store.settings.clone();
        // First, as a theme can bring a chart, but that of the layout counts.
        if let Some(theme) = layout.theme {
            before.theme = Some(self.store.settings.theme);
            choose_theme(&mut after, theme, ctx.global_style().visuals.dark_mode);
        }
        after.gauges = layout.gauge_style.unwrap_or(after.gauges);
        after.sync_gauges = layout.sync_gauges.unwrap_or(after.sync_gauges);
        if after != self.store.settings {
            self.change_look(ctx, after);
        }
        self.put_layout(&layout.gauges);
        let settings = &mut self.store.settings;
        layout.put(settings);
        // It may be from a larger screen.
        if let Some(screen) = ctx.input(|input| input.viewport().monitor_size) {
            let screen = screen * ctx.zoom_factor();
            settings.window[0] = settings.window[0].min(screen.x);
            settings.window[1] = settings.window[1].min(screen.y);
            settings.compact_width = settings.compact_width.min(screen.x);
        }
        *settings = std::mem::take(settings).sanitized();
        let mut now = SavedLayout::of(before.name.clone(), settings);
        now.theme = layout.theme;
        // The size of a maximized window is not in the settings.
        let maximized = ctx.input(|input| input.viewport().maximized == Some(true));
        if maximized
            || (now.compact, now.window, now.compact_width)
                != (before.compact, before.window, before.compact_width)
        {
            self.set_compact(ctx, layout.compact);
        }
        self.set_on_top(ctx, layout.on_top);
        self.layouts.last.clone_from(&layout.name);
        // The same one again must not take away the way back.
        if now != before {
            self.layouts.previous = Some(before);
        }
        ctx.request_repaint();
    }

    pub fn show_layouts(&mut self, ctx: &Context) {
        let Some(mut window) = self.layouts.window.take() else {
            return;
        };
        let (title, size) = match window {
            Window::Save(..) => (tr("Save layout…"), [420.0, 240.0]),
            Window::Manage(_) => (tr("Manage layouts…"), [480.0, 420.0]),
        };
        let title = title.trim_end_matches('…');
        let saved = &self.store.settings.layouts;
        let done = dialog::show(ctx, id(), title, size, [360.0, 240.0], |ui| {
            contents(ui, &mut window, saved)
        });
        match done {
            None => self.layouts.window = Some(window),
            Some(false) => {}
            Some(true) => {
                match window {
                    Window::Save(name, theme) => self.keep_layout(&name, theme),
                    Window::Manage(layouts) => self.store.settings.layouts = layouts,
                }
                sanitize(&mut self.store.settings.layouts);
                self.tray.show_layouts(&self.store.settings.layouts);
                self.store.save();
            }
        }
    }

    /// Saves what is there now, in the place of one with the same name.
    fn keep_layout(&mut self, name: &str, theme: bool) {
        let Some(name) = clean_name(name) else { return };
        // It shows other things than the user chose.
        self.end_tour();
        self.layouts.last.clone_from(&name);
        let mut layout = SavedLayout::of(name, &self.store.settings);
        layout.theme = theme.then_some(self.store.settings.theme);
        let layouts = &mut self.store.settings.layouts;
        match find(layouts, &layout.name) {
            Some(at) => layouts[at] = layout,
            None => layouts.push(layout),
        }
    }
}

/// Fills the window. Returns whether to save, once it closes.
fn contents(ui: &mut Ui, window: &mut Window, saved: &[SavedLayout]) -> Option<bool> {
    let mut done = None;
    if ui.input(|input| input.key_pressed(Key::Escape) || told_to_close(input)) {
        done = Some(false);
    }
    let mut action = tr("Save");
    let (ready, note) = match window {
        Window::Save(name, _) => {
            let name = clean_name(name);
            let there = name.as_ref().and_then(|name| find(saved, name));
            let full = there.is_none() && saved.len() >= MAX_LAYOUTS;
            let note = if there.is_some() {
                action = tr("Replace");
                Some(tr("This replaces the saved layout with this name.").to_owned())
            } else {
                full.then(|| {
                    tf!(
                        "There is room for {count} layouts. Use the name of one to replace it, or remove one first.",
                        count = MAX_LAYOUTS
                    )
                })
            };
            (name.is_some() && !full, note)
        }
        Window::Manage(layouts) => {
            let mut kept = layouts.clone();
            sanitize(&mut kept);
            let ready = kept.len() == layouts.len();
            let note = (!ready).then(|| tr("Each layout needs a name of its own.").to_owned());
            (ready, note)
        }
    };
    let frame = Frame::new().fill(theme::palette(ui).surface);
    Panel::bottom("layout actions")
        .resizable(false)
        .frame(frame.inner_margin(Margin::symmetric(20, 12)))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if drawn_button(ui, ready, action, pictures::save).clicked() {
                    done = Some(true);
                }
                if drawn_button(ui, true, tr("Cancel"), pictures::cancel).clicked() {
                    done = Some(false);
                }
            });
        });
    let frame = frame.inner_margin(Margin::symmetric(20, 12));
    CentralPanel::default().frame(frame).show(ui, |ui| {
        match window {
            Window::Save(name, theme) => {
                ui.label(tr("Layout name"));
                let edit = TextEdit::singleline(name).desired_width(f32::INFINITY);
                let edit = ui.add(edit).accessible_name(tr("Layout name"));
                if edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
                    if ready {
                        done = Some(true);
                    }
                } else if ui.memory(|memory| memory.focused().is_none()) {
                    edit.request_focus();
                }
                ui.checkbox(theme, tr("Include the theme"));
            }
            Window::Manage(layouts) => manage(ui, layouts),
        }
        if let Some(note) = note {
            announced(&ui.add(Label::new(RichText::new(note).weak()).wrap()));
        }
    });
    done
}

fn manage(ui: &mut Ui, layouts: &mut Vec<SavedLayout>) {
    if layouts.is_empty() {
        ui.weak(tr("There are no saved layouts yet."));
    }
    let (mut swap, mut remove) = (None, None);
    let last = layouts.len().saturating_sub(1);
    // Leaves room for a note below.
    let high = (ui.available_height() - 40.0).max(60.0);
    ScrollArea::vertical().max_height(high).show(ui, |ui| {
        for (at, layout) in layouts.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.set_min_height(32.0);
                ui.with_layout(Direction::right_to_left(Align::Center), |ui| {
                    let name = layout.name.clone();
                    let mut button = |enabled, label: String, draw: Draw| {
                        let button = |ui: &mut Ui| icon_button(ui, &label, draw);
                        ui.add_enabled_ui(enabled, button).inner.clicked()
                    };
                    if button(true, tf!("Remove {name}", name), pictures::cancel) {
                        remove = Some(at);
                    }
                    if button(at < last, tf!("Move {name} down", name), pictures::down) {
                        swap = Some((at, at + 1));
                    }
                    if button(at > 0, tf!("Move {name} up", name), pictures::up) {
                        swap = Some((at, at - 1));
                    }
                    ui.weak(ui.ctx().format_shortcut(&shortcut(at)));
                    let edit = TextEdit::singleline(&mut layout.name);
                    let edit = ui.add_sized(vec2(ui.available_width(), 24.0), edit);
                    edit.accessible_name(tr("Layout name"));
                });
            });
        }
    });
    if let Some((one, other)) = swap {
        layouts.swap(one, other);
    }
    if let Some(at) = remove {
        layouts.remove(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{GaugeSide, GaugeWidth, LogHeight};

    #[test]
    fn a_layout_without_a_gauge_keeps_its_size_in_another_theme() {
        let mut settings = Settings::default().sanitized();
        settings.change_theme(Theme::Copper);
        settings.shown_gauges[0].width = GaugeWidth::Double;
        settings.change_theme(Theme::Slate);
        let full = SavedLayout::of("Full".into(), &settings);
        let mut fewer = settings.clone();
        fewer.remove_gauge(0);
        let fewer = SavedLayout::of("Fewer".into(), &fewer);
        fewer.put(&mut settings);
        settings.change_theme(Theme::Copper);

        // The reading is outside the active layout when the settings are saved and reopened.
        let text = toml::to_string(&settings).unwrap();
        let mut settings = toml::from_str::<Settings>(&text).unwrap().sanitized();
        settings.change_theme(Theme::Slate);
        full.put(&mut settings);
        assert_eq!(settings.shown_gauges[0].width, GaugeWidth::Normal);
        settings.change_theme(Theme::Copper);
        assert_eq!(settings.shown_gauges[0].width, GaugeWidth::Double);
    }

    fn named(name: &str) -> SavedLayout {
        SavedLayout {
            name: name.into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_layout_is_saved_with_the_settings_and_changes_only_what_it_has() {
        let mut settings = Settings {
            gauge_side: GaugeSide::Both,
            compact: true,
            compact_width: 800.0,
            chart: ChartKind::Focus,
            chart_focus: Resource::Gpu,
            chart_hidden: vec![Resource::Memory],
            chart_minutes: 10,
            activity: Tab::Usage,
            chart_share: 0.25,
            log: true,
            log_height: LogHeight::Gauges,
            log_width: 500.0,
            ..Default::default()
        };
        let layout = SavedLayout::of("Games".into(), &settings);
        settings.layouts.push(layout.clone());
        let text = toml::to_string(&settings).unwrap();
        let read: Settings = toml::from_str(&text).unwrap();
        assert_eq!(read, settings);

        let mut other = Settings {
            theme: Theme::Copper,
            pinned: vec!["a.exe".into()],
            position: Some([7, 8]),
            chart_minutes: 5,
            ..Default::default()
        };
        layout.put(&mut other);
        assert_eq!(SavedLayout::of("Games".into(), &other), layout);
        assert_eq!(other.theme, Theme::Copper);
        assert_eq!(other.pinned, ["a.exe"]);
        assert_eq!(other.position, Some([7, 8]));
        // The chart that was there comes back with its own time.
        other.show_chart(ChartKind::Overlay, Resource::Cpu);
        assert_eq!(other.chart_minutes, 5);
    }

    #[test]
    fn a_layout_with_missing_keys_opens_and_unusable_ones_are_left_out() {
        let old: Settings = toml::from_str("[[layouts]]\nname = \"Work\"\n").unwrap();
        assert_eq!(old.layouts, [named("Work")]);
        // One from before the log was in it leaves that as it is.
        let mut open = Settings {
            log: true,
            log_height: LogHeight::Window,
            ..Default::default()
        };
        old.layouts[0].put(&mut open);
        assert_eq!((open.log, open.log_height), (true, LogHeight::Window));
        let mut layouts = vec![named(" Work "), named("\n"), named("work")];
        layouts.extend((0..MAX_LAYOUTS).map(|at| named(&format!("{at}"))));
        sanitize(&mut layouts);
        assert_eq!(layouts.len(), MAX_LAYOUTS);
        assert_eq!((&*layouts[0].name, &*layouts[1].name), ("Work", "0"));
    }

    #[test]
    fn a_digit_that_needs_shift_is_found_by_its_place() {
        let press = |key, physical_key, modifiers| {
            let mut input = InputState::default();
            input.events.push(Event::Key {
                key,
                physical_key: Some(physical_key),
                pressed: true,
                repeat: false,
                modifiers,
            });
            (pressed(&mut input), input.events.len())
        };
        let ctrl = Modifiers::COMMAND;
        assert_eq!(press(Key::Num3, Key::Num3, ctrl), (Some(2), 0));
        assert_eq!(press(Key::Minus, Key::Num6, ctrl), (Some(5), 0));
        assert_eq!(press(Key::Num0, Key::Num0, ctrl), (None, 1));
        assert_eq!(press(Key::Num3, Key::Num3, Modifiers::NONE), (None, 1));
        assert_eq!(
            press(Key::Num3, Key::Num3, ctrl | Modifiers::ALT),
            (None, 1)
        );
    }
}
