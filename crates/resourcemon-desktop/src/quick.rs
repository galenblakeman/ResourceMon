//! The menus of a right click on the dashboard: on a gauge for that gauge alone, on the free room around the gauges to add
//! one, and on the chart, the tabs and the title for all of them, with what is otherwise chosen in Preferences. Rows of lists have menus of their own.

use eframe::egui::{
    Align, Button, Context, Id, Layout, Popup, PopupCloseBehavior, PopupKind, Pos2, RadioButton,
    Rect, ScrollArea, SetOpenCommand, Ui, containers::menu::menu_style,
};
use resourcemon_core::History;
use resourcemon_monitor::reading::Reading;

use crate::{
    app::{App, narrow_menu},
    dashboard::arrange_beside,
    dialog,
    fields::by_device,
    finishes::Design,
    gallery::{Gallery, Outcome},
    lang::{mark, tr},
    preferences::{choose_theme, example, look_as_theme, looks_as_theme, show_styles},
    settings::{GaugeSide, GaugeWidth, Gauges, MAX_GAUGES, Settings},
    styles::Styles,
    tf, theme,
    widgets::{Check, chosen, dialog_open, expander},
};

/// What the menu opened: the pictures to choose from, and the gauge that it is about.
#[derive(Default)]
pub struct Quick {
    /// Where the click was, and on which gauge.
    at: Pos2,
    gauge: Option<Reading>,
    /// Whether it was on the chart, the tabs or the title.
    whole: bool,
    /// Where the menu for the whole window opens: the chart and the tabs, as this frame drew them.
    pub areas: Vec<Rect>,
    /// Where the gauges are, with the free room around them.
    pub panels: Vec<Rect>,
    /// The name and the free room in the title, where the app draws it.
    pub title: Vec<Rect>,
    /// Where the name ends and the menus begin.
    pub name_end: f32,
    /// Whether some gauges are smaller than chosen, for lack of room, as they were last drawn.
    pub shrunk: bool,
    /// A right click there that only the system noticed.
    pub title_click: Option<Pos2>,
    /// How high the menu is, while it is open.
    pub height: f32,
    gallery: Option<Gallery>,
    /// With made-up readings for the pictures.
    styles: Option<(Styles, History)>,
}

/// Why a gauge is smaller than chosen.
pub const TOO_LARGE: &str =
    mark("There is not enough room now. Some gauges are smaller until the window is larger.");

/// The menu while it is drawn.
struct Menu {
    design: Design,
    /// Whether it is in the narrow column of the compact view, which has no room beside it.
    narrow: bool,
    /// Whether gauges can have different sizes.
    widths: bool,
    /// Which of the drawn ones are smaller than chosen, for lack of room.
    shrunk: Vec<usize>,
    browse: Option<Browse>,
}

/// Which pictures to open.
enum Browse {
    Themes,
    /// For one gauge or for all of them.
    Styles(Option<Reading>),
}

/// Where a gauge was when keys asked for its menu, until the menu opens there.
pub fn key_id() -> Id {
    Id::unique("quick menu key")
}

impl App {
    /// Opens the menu after a right click on the gauges, the chart, the tabs or the title that nothing else took, or after the keys of a gauge.
    /// `area` is that of the whole dashboard.
    pub fn quick_menu(&mut self, ui: &mut Ui, area: Rect) {
        let mut areas = std::mem::take(&mut self.quick.areas);
        areas.append(&mut self.quick.title);
        let mut panels = std::mem::take(&mut self.quick.panels);
        if self.store.settings.compact {
            panels.push(area);
        }
        let ctx = ui.ctx().clone();
        let id = Id::unique("quick menu");
        let is_open = Popup::is_id_open(&ctx, id);
        let clicked = ctx.input(|input| input.pointer.secondary_clicked());
        let at = ctx.pointer_interact_pos().filter(|at| {
            // Not on a menu or a dialog, and not where a row has just opened its own menu.
            let mut places = areas.iter().chain(&panels);
            clicked
                && places.any(|place| place.contains(*at))
                && ctx.layer_id_at(*at) == Some(ui.layer_id())
                && (is_open || !Popup::is_any_open(&ctx))
        });
        let key = ctx.data_mut(|data| data.remove_temp::<Pos2>(key_id()));
        let at = at.or(key).or(self.quick.title_click.take());
        // The tour and arranging change settings until they end.
        let busy = self.tour.is_some() || self.arranging.is_some() || dialog_open(&ctx);
        if busy || at.is_none() && !is_open {
            self.quick.height = 0.0;
            return;
        }
        let before = self.store.settings.clone();
        if let Some(at) = at {
            self.quick.at = at;
            self.quick.whole = areas.iter().any(|area| area.contains(at));
            let cell = self.gauge_cells.iter().position(|cell| cell.contains(at));
            let shown = before.gauges(&self.devices);
            self.quick.gauge = cell.and_then(|cell| Some(shown.get(cell)?.0));
        }
        let design = theme::palette(ui).design;
        let narrow = self.is_column(ui);
        let placed = if before.compact {
            self.compact_arrangement(ui)
        } else {
            let taken = self.log_place.map_or(0.0, |log| log.of_strip);
            arrange_beside(&before, &self.devices, &design, area.size(), taken)
        };
        let mut menu = Menu {
            design,
            narrow,
            widths: !narrow && !placed.quantum_bank,
            shrunk: placed.shrunk,
            browse: None,
        };
        let mut after = before.clone();
        let mut compact = before.compact;
        Popup::new(id, ctx.clone(), self.quick.at, ui.layer_id())
            .kind(PopupKind::Menu)
            .layout(Layout::top_down_justified(Align::Min))
            .style(menu_style)
            .open_memory(at.map(|_| SetOpenCommand::Bool(true)))
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                let mut contents = |ui: &mut Ui| {
                    if !self.quick.whole {
                        if let Some(gauge) = self.quick.gauge {
                            self.gauge_choices(ui, &mut after, gauge, &mut menu);
                        }
                        self.add_choice(ui, &mut after, narrow);
                        // Gauges fill this view, so there is hardly another place to click.
                        if before.compact {
                            ui.separator();
                            if chosen(ui, Button::new(tr("Full view"))) {
                                compact = false;
                            }
                        }
                        return;
                    }
                    look_choices(ui, &mut after, &mut menu);
                    self.arrange_choice(ui, &mut compact);
                    reset_choice(ui, &mut after);
                    if before.compact {
                        ui.separator();
                        if chosen(ui, Button::new(tr("Full view"))) {
                            compact = false;
                        }
                    }
                };
                if narrow {
                    narrow_menu(ui, contents);
                } else {
                    contents(ui);
                }
                self.quick.height = ui.min_rect().height();
            });
        if after != before {
            self.change_look(&ctx, after);
        }
        if compact != self.store.settings.compact {
            self.set_compact(&ctx, compact);
        }
        if let Some(browse) = menu.browse {
            self.browse(&ctx, browse);
        }
    }

    /// The themes in a menu of their own.
    pub fn theme_menu(&mut self, ui: &mut Ui) {
        let mut after = self.store.settings.clone();
        let browse = theme_choices(ui, &mut after);
        if after != self.store.settings {
            self.change_look(ui.ctx(), after);
        }
        if browse {
            self.browse(ui.ctx(), Browse::Themes);
        }
    }

    /// What there is for all gauges in a menu of its own.
    pub fn gauges_menu(&mut self, ui: &mut Ui, compact: &mut bool) {
        let before = self.store.settings.clone();
        let mut after = before.clone();
        let design = theme::palette(ui).design;
        let browse = all_gauges(ui, &mut after, &design, false, self.quick.shrunk);
        self.arrange_choice(ui, compact);
        reset_choice(ui, &mut after);
        if after != before {
            self.change_look(ui.ctx(), after);
        }
        if browse {
            self.browse(ui.ctx(), Browse::Styles(None));
        }
    }

    /// The readings that have no gauge yet, as in Preferences.
    fn add_choice(&self, ui: &mut Ui, settings: &mut Settings, narrow: bool) {
        let drawn = settings.drawn(&self.devices);
        let resources: Vec<_> = self.devices.shown().collect();
        let others: Vec<_> = Reading::all()
            .filter(|one| resources.contains(&one.resource()))
            .filter(|one| drawn.iter().all(|(shown, _)| shown != one))
            .map(|one| (one.resource(), one))
            .collect();
        let room = settings.shown_gauges.len() < MAX_GAUGES && !others.is_empty();
        ui.add_enabled_ui(room, |ui| {
            list(ui, narrow, tr("Add a gauge"), |ui| {
                by_device(ui, &self.devices, others.into_iter(), |ui, reading| {
                    if chosen(ui, Button::new(reading.name(&self.devices))) {
                        settings.add_gauge(&self.devices, reading);
                    }
                });
            });
        });
    }

    /// What there is to choose for one gauge.
    fn gauge_choices(&self, ui: &mut Ui, settings: &mut Settings, gauge: Reading, menu: &mut Menu) {
        let (design, narrow) = (&menu.design, menu.narrow);
        let drawn = settings.drawn(&self.devices);
        let place = drawn.iter().position(|(reading, _)| *reading == gauge);
        let mut all = settings.shown_gauges.iter();
        // Without any that this computer has, others are drawn that are not in the settings.
        let at = all.position(|one| one.reading == gauge.key());
        let (Some(place), Some(at)) = (place, at) else {
            return;
        };
        let name = gauge.name(&self.devices);
        let details = |ui: &mut Ui, settings: &Settings| {
            let empty = resourcemon_core::SystemSample::default();
            let sample = self.readings.latest().unwrap_or(&empty);
            let (value, detail) = gauge.gauge_text(&self.devices, sample);
            let value = if gauge.value(&self.devices, sample).is_some() {
                value.as_str()
            } else {
                tr("Unavailable")
            };
            ui.label(format!("{name}: {value}"));
            if !detail.is_empty() {
                ui.label(detail);
            }
            let seconds = f64::from(settings.peak_minutes) * 60.0;
            let samples = self
                .readings
                .history
                .between(sample.elapsed - seconds, sample.elapsed);
            let style = own_style(settings, at)
                .or(settings.gauges)
                .or(design.gauges)
                .for_reading(gauge);
            if matches!(style, Gauges::Mirror | Gauges::DoubleBar)
                && gauge.directions(&self.devices, sample).is_some()
            {
                let sides = if gauge.resource() == crate::resources::Resource::Network {
                    [tr("Receive"), tr("Send")]
                } else {
                    [tr("Read"), tr("Write")]
                };
                let mut peaks: [Option<f64>; 2] = [None; 2];
                for rates in samples.filter_map(|sample| gauge.directions(&self.devices, sample)) {
                    for (peak, rate) in peaks.iter_mut().zip(rates) {
                        if let Some(rate) = rate.filter(|rate| rate.is_finite()) {
                            *peak = Some(peak.map_or(rate, |peak| peak.max(rate)));
                        }
                    }
                }
                for (side, value) in sides.into_iter().zip(peaks) {
                    if let Some(value) = value {
                        let peak = tf!("Peak: {value}", value = crate::format::rate(Some(value)));
                        ui.label(format!("{side} · {peak}"));
                    }
                }
            } else if let Some(at) = samples
                .filter_map(|at| Some((gauge.value(&self.devices, at)?, at)))
                .filter(|(value, _)| value.is_finite())
                .max_by(|(a, _), (b, _)| a.total_cmp(b))
                .map(|(_, at)| at)
            {
                ui.label(tf!(
                    "Peak: {value}",
                    value = gauge.peak_text(&self.devices, at)
                ));
            }
            for (name, value) in self
                .devices
                .details(gauge.resource(), &self.readings.info, sample)
            {
                ui.label(format!("{name}: {value}"));
            }
        };
        ui.weak(&name);
        list(ui, narrow, tr("Style"), |ui| {
            if chosen(ui, Button::new(tr("Browse…"))) {
                menu.browse = Some(Browse::Styles(Some(gauge)));
            }
            let for_all = Button::new(tr("Use this style for all gauges"));
            ui.add_enabled_ui(!settings.sync_gauges, |ui| {
                if chosen(ui, for_all) {
                    share_style(settings, at);
                }
            });
            ui.separator();
            let general = tr(settings.gauges.or(design.gauges).name());
            let general = tf!("{name} (as the others)", name = general);
            // What it draws, where it has a style that it cannot have.
            let now = own_style(settings, at).for_reading(gauge);
            let mut style = now;
            choice(ui, &mut style, Gauges::Theme, &general);
            for (group, styles) in Gauges::groups_for(Some(gauge)) {
                self::group(ui, narrow, tr(group), |ui| {
                    for one in styles {
                        choice(ui, &mut style, one, tr(one.name()));
                    }
                });
            }
            if style != now {
                set_style(settings, gauge, style);
            }
        });
        if menu.widths {
            let width = &mut settings.shown_gauges[at].width;
            let shrunk = menu.shrunk.contains(&place);
            *width = size_list(ui, Some(*width), shrunk).unwrap_or(*width);
        }
        list(ui, narrow, tr("Details"), |ui| details(ui, settings));
        ui.separator();
        let remove = Button::new(tr("Remove"));
        // Without any, all would return.
        ui.add_enabled_ui(drawn.len() > 1, |ui| {
            if chosen(ui, remove) {
                settings.remove_gauge(at);
            }
        });
    }

    /// Changes how the app looks, here and in Preferences unless it was changed there.
    pub fn change_look(&mut self, ctx: &Context, after: Settings) {
        if let Some(preferences) = &mut self.preferences {
            preferences.follow(&self.store.settings, &after);
        }
        self.apply(ctx, after);
    }

    fn browse(&mut self, ctx: &Context, browse: Browse) {
        if let Some(preferences) = &mut self.preferences {
            // They would be in the same window.
            preferences.close_pictures();
        }
        let settings = &self.store.settings;
        let window = match browse {
            Browse::Themes => {
                let (theme, apart) = (settings.theme, !looks_as_theme(settings));
                let confirm = tr("Use this theme");
                self.quick.gallery = Some(Gallery::new(ctx, theme, theme, apart, confirm));
                Gallery::id()
            }
            Browse::Styles(of) => {
                let title = match of {
                    Some(gauge) => tf!("Style of {name}", name = gauge.name(&self.devices)),
                    None => tr("Choose a gauge style").into(),
                };
                let mut all = settings.shown_gauges.iter();
                let at = of.and_then(|of| all.position(|one| one.reading == of.key()));
                let now = at.map_or(settings.gauges, |at| own_style(settings, at));
                self.quick.styles = Some((Styles::new(of, title, now), example()));
                Styles::id()
            }
        };
        dialog::raise(ctx, window);
    }

    /// Shows the pictures that the menu opened. What is chosen there applies at once.
    pub fn show_quick(&mut self, ctx: &Context) {
        let pictures = self.preferences.as_ref();
        if pictures.is_some_and(|preferences| preferences.shows_pictures()) {
            (self.quick.gallery, self.quick.styles) = (None, None);
        }
        if self.quick.gallery.is_none() && self.quick.styles.is_none() {
            return;
        }
        let mut after = self.store.settings.clone();
        if let Some(gallery) = &mut self.quick.gallery
            && let Some(outcome) = gallery.show(ctx)
        {
            let reset = gallery.reset;
            self.quick.gallery = None;
            if let Outcome::Chosen(theme) = outcome {
                choose_theme(&mut after, theme, ctx.global_style().visuals.dark_mode);
                if reset {
                    look_as_theme(&mut after);
                }
            }
        }
        if let Some((mut styles, example)) = self.quick.styles.take() {
            let mut draft = after.clone();
            if styles.of.is_some() {
                part(&mut draft);
            }
            match show_styles(ctx, &mut styles, &draft, &example) {
                Some(Outcome::Chosen(style)) => match styles.of {
                    Some(gauge) => set_style(&mut after, gauge, style),
                    None => after.gauges = style,
                },
                Some(Outcome::Cancelled) => {}
                None => self.quick.styles = Some((styles, example)),
            }
        }
        if after != self.store.settings {
            self.change_look(ctx, after);
        }
    }
}

/// The themes, below their pictures. Returns whether to show those.
fn theme_choices(ui: &mut Ui, settings: &mut Settings) -> bool {
    let browse = chosen(ui, Button::new(tr("Browse…")));
    ui.separator();
    let mut theme = settings.theme;
    theme::list(ui, |ui, one| choice(ui, &mut theme, one, &one.name()));
    choose_theme(settings, theme, ui.visuals().dark_mode);
    browse
}

/// What there is to choose for the whole window.
fn look_choices(ui: &mut Ui, settings: &mut Settings, menu: &mut Menu) {
    list(ui, menu.narrow, tr("Theme"), |ui| {
        if theme_choices(ui, settings) {
            menu.browse = Some(Browse::Themes);
        }
    });
    ui.separator();
    ui.weak(tr("All gauges"));
    let shrunk = !menu.shrunk.is_empty();
    if all_gauges(ui, settings, &menu.design, menu.narrow, shrunk) {
        menu.browse = Some(Browse::Styles(None));
    }
}

/// The sizes that gauges can have. Returns the chosen one, which is `now` until then.
fn size_list(ui: &mut Ui, now: Option<GaugeWidth>, shrunk: bool) -> Option<GaugeWidth> {
    let mut width = now;
    // The narrow column has no sizes.
    list(ui, false, tr("Size"), |ui| {
        for (one, name) in GaugeWidth::ALL {
            choice(ui, &mut width, Some(one), tr(name));
        }
        if shrunk {
            ui.set_max_width(220.0);
            ui.weak(tr(TOO_LARGE));
        }
    });
    width
}

/// The style, the size and the position of all gauges. Returns whether to show the pictures of the styles.
fn all_gauges(
    ui: &mut Ui,
    settings: &mut Settings,
    design: &Design,
    narrow: bool,
    shrunk: bool,
) -> bool {
    let default = |name| tf!("{name} (theme default)", name = tr(name));
    let mut browse = false;
    list(ui, narrow, tr("Style"), |ui| {
        browse = chosen(ui, Button::new(tr("Browse…")));
        // The way back after a gauge got a style of its own.
        let sync = ui.add(Check::new(&mut settings.sync_gauges, tr("Sync gauges")));
        let about = tr("All gauges have this style. Their own styles return when this is off.");
        if sync.on_hover_text(about).clicked() {
            ui.close();
        }
        ui.separator();
        let style = &mut settings.gauges;
        choice(ui, style, Gauges::Theme, &default(design.gauges.name()));
        for (group, styles) in Gauges::GROUPS {
            self::group(ui, narrow, tr(group), |ui| {
                for &one in styles {
                    choice(ui, style, one, tr(one.name()));
                }
            });
        }
    });
    if !narrow {
        let gauges = &mut settings.shown_gauges;
        // None is marked while they differ.
        let first = gauges.first().map(|gauge| gauge.width);
        let now = first.filter(|width| gauges.iter().all(|gauge| gauge.width == *width));
        if let Some(width) = size_list(ui, now, shrunk) {
            for gauge in gauges {
                gauge.width = width;
            }
        }
    }
    list(ui, narrow, tr("Position"), |ui| {
        let side = &mut settings.gauge_side;
        let own = default(design.side.name());
        choice(ui, side, GaugeSide::Theme, &own);
        for (one, name) in GaugeSide::ALL {
            choice(ui, side, one, tr(name));
        }
        if side.or(design.side).is_beside() {
            ui.separator();
            let mut only = settings.beside_chart_only(design);
            let check = ui.add(Check::new(&mut only, tr("Beside the chart only")));
            let about = tr("The lists below the chart then have the whole width.");
            if check.on_hover_text(about).clicked() {
                settings.set_beside_chart_only(design, only);
                ui.close();
            }
        }
    });
    browse
}

/// Gives all gauges what the theme has for them, unless they have it.
fn reset_choice(ui: &mut Ui, settings: &mut Settings) {
    let mut reset = settings.clone();
    reset.reset_gauges();
    ui.add_enabled_ui(reset != *settings, |ui| {
        if chosen(ui, Button::new(tr("Reset to defaults"))) {
            *settings = reset;
        }
    });
}

/// Choices beside the menu, or below their name where there is no room beside it.
pub fn list(ui: &mut Ui, below: bool, name: &str, contents: impl FnOnce(&mut Ui)) {
    let scrolled = |ui: &mut Ui, most: f32| {
        ui.set_max_height(most);
        // Most of a long list should show.
        ui.spacing_mut().item_spacing.y = 1.0;
        let area = ScrollArea::vertical().id_salt(name).max_height(most);
        area.show(ui, contents);
    };
    if below {
        // The window grows with the menu, but not by a whole list.
        expander(ui, Id::unique(("quick", name)), name, |ui| {
            scrolled(ui, 240.0)
        });
    } else {
        ui.menu_button(name, |ui| {
            let most = ui.ctx().content_rect().height() - 32.0;
            scrolled(ui, most);
        });
    }
}

/// A part of a list, which scrolls with it where it is below its name.
fn group(ui: &mut Ui, below: bool, name: &str, contents: impl FnOnce(&mut Ui)) {
    if below {
        expander(ui, Id::unique(("quick group", name)), name, contents);
    } else {
        list(ui, below, name, contents);
    }
}

fn choice<T: PartialEq>(ui: &mut Ui, value: &mut T, one: T, name: &str) {
    if chosen(ui, RadioButton::new(*value == one, name)) {
        *value = one;
    }
}

/// The style that a gauge has apart from the others.
fn own_style(settings: &Settings, at: usize) -> Gauges {
    if settings.sync_gauges {
        Gauges::Theme
    } else {
        settings.shown_gauges[at].style
    }
}

/// Gives all gauges the style of one.
fn share_style(settings: &mut Settings, at: usize) {
    let style = own_style(settings, at);
    if style != Gauges::Theme {
        settings.gauges = style;
    }
    settings.sync_gauges = true;
}

/// Lets gauges have styles of their own, and keeps how they look now.
fn part(settings: &mut Settings) {
    if std::mem::take(&mut settings.sync_gauges) {
        for gauge in &mut settings.shown_gauges {
            gauge.style = Gauges::Theme;
        }
    }
}

/// Gives one gauge a style of its own.
fn set_style(settings: &mut Settings, of: Reading, style: Gauges) {
    if settings.sync_gauges && style == Gauges::Theme {
        return;
    }
    part(settings);
    let mut gauges = settings.shown_gauges.iter_mut();
    if let Some(gauge) = gauges.find(|gauge| gauge.reading == of.key()) {
        gauge.style = style;
    }
}
