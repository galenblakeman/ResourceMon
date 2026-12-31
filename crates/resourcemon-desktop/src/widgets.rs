//! Pieces shared by several parts of the window.

use std::{cmp::Ordering, collections::HashMap, sync::Arc};

use eframe::egui::{
    self, Align, Align2, Button, Color32, ColorImage, ComboBox, Frame, InputState, Key,
    KeyboardShortcut, Label, Layout, Mesh, Modifiers, Popup, Rect, Response, RichText, Role, Sense,
    SetOpenCommand, Shadow, Shape, Stroke, TextureHandle, Ui, Vec2, WidgetInfo, WidgetRect,
    accesskit::Action, pos2, vec2,
};
use egui_extras::TableRow;
use resourcemon_core::Program;

pub use resourcemon_monitor::{Unit, round_up};

use crate::{
    chart,
    finishes::{Corners, Frames},
    processes,
    theme::{self, DashboardControls},
};
use crate::{lang::tr, pictures, tf};

mod control_finishes;

const MAX_ICONS: usize = 512;

/// Opens what a right click opens. Some keyboards have a key of their own for that.
pub const MENU: KeyboardShortcut = KeyboardShortcut::new(Modifiers::SHIFT, Key::F10);

/// Whether a window beside the main one is to close. On a Mac, Command+W means that too, and nothing else handles it.
pub fn told_to_close(input: &egui::InputState) -> bool {
    let key = cfg!(target_os = "macos") && input.modifiers.command;
    input.viewport().close_requested() || key && input.key_pressed(egui::Key::W)
}

/// A drop-down list. Screen readers read its name.
pub fn select(ui: &mut Ui, name: &str, selected: String, options: impl FnOnce(&mut Ui)) {
    let list = ComboBox::from_id_salt(name)
        .selected_text(selected)
        .width(200.0)
        // All choices show without scrolling.
        .height(400.0);
    let list = as_block(ui, |ui| list.show_ui(ui, options));
    named_list(list.response, name);
}

/// Names a drop-down list for screen readers, and lets them open and close it.
pub fn named_list(list: Response, name: &str) -> Response {
    let ctx = list.ctx.clone();
    if told_to_turn(&list, ComboBox::is_open(&ctx, list.id)) {
        // The name that egui gives to the open list.
        egui::Popup::toggle_id(&ctx, list.id.with("popup"));
        ctx.request_repaint();
    }
    list.accessible_name(name)
}

/// Tells screen readers whether something is open, and returns whether one of them asks to change that.
fn told_to_turn(button: &Response, open: bool) -> bool {
    let wanted = if open {
        Action::Collapse
    } else {
        Action::Expand
    };
    button.ctx.accesskit_node_builder(button.id, |node| {
        node.set_expanded(open);
        node.add_action(wanted);
    });
    let asked = |input: &egui::InputState| input.has_accesskit_action_request(button.id, wanted);
    button.ctx.input(asked)
}

/// A tab, underlined while it is selected.
pub fn tab(ui: &mut Ui, name: &str, selected: bool, size: f32) -> Response {
    draw_tab(ui, name, selected, size, false)
}

/// An activity tab can share its face with the chart's time keys.
pub fn activity_tab(ui: &mut Ui, name: &str, selected: bool) -> Response {
    draw_tab(ui, name, selected, 14.0, true)
}

fn draw_tab(ui: &mut Ui, name: &str, selected: bool, size: f32, dashboard: bool) -> Response {
    let palette = theme::palette(ui);
    let controls = if dashboard {
        palette.dashboard_controls
    } else {
        DashboardControls::Plain
    };
    let color = if selected {
        selected_control_ink(controls, &palette)
    } else if let DashboardControls::Finish(finish) = controls {
        control_finishes::resting_ink(finish, &palette)
    } else {
        palette.header_weak
    };
    let font = if selected {
        theme::semibold(size)
    } else {
        egui::FontId::proportional(size)
    };
    let text = ui.painter().layout_no_wrap(name.to_owned(), font, color);
    let wrapped = palette.design.frames == Frames::Wrapped;
    let [left, right] = dashboard_label_insets(controls);
    let wide_tabs = wrapped
        && !matches!(
            controls,
            DashboardControls::Finish(
                crate::settings::Theme::Phosphor | crate::settings::Theme::PhosphorAmber
            )
        );
    let padding = vec2(
        if wide_tabs {
            14.0
        } else if left + right > 0.0 {
            5.0
        } else {
            8.0
        },
        8.0,
    );
    let size = text.size() + 2.0 * padding + vec2(left + right, 0.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, selected, name));
    if controls != DashboardControls::Plain {
        let face = rect.shrink2(vec2(0.0, 2.0));
        dashboard_control(ui, &palette, face, &response, selected);
        let label = Rect::from_min_max(face.min + vec2(left, 0.0), face.max - vec2(right, 0.0));
        let corner = Align2::CENTER_CENTER.align_size_within_rect(text.size(), label);
        ui.painter().galley(corner.min, text, color);
        return response;
    }
    if response.hovered() && !selected {
        let fill = palette.text.gamma_multiply(0.06);
        ui.painter().rect_filled(rect, palette.corners(4), fill);
    }
    let corner = Align2::CENTER_CENTER.align_size_within_rect(text.size(), rect);
    ui.painter().galley(corner.min, text, color);
    if selected && wrapped {
        // Along the whole row, and around the name up to half of its height.
        let row = ui.max_rect();
        // In a header it is the line below that.
        let (low, high) = ((rect.bottom() + 6.0).min(row.bottom()), rect.center().y);
        let line = Stroke::new(1.5, palette.weak);
        let beside = padding.x - 5.0;
        for (end, side, inwards) in [
            (row.left(), rect.left(), beside),
            (row.right(), rect.right(), -beside),
        ] {
            let points = [
                (end, low),
                (side, low),
                (side, high),
                (side + inwards, high),
            ];
            let points = points.map(|(x, y)| pos2(x, y)).to_vec();
            ui.painter().line(points, line);
        }
    } else if selected {
        let line = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 3.0), rect.max);
        ui.painter().rect_filled(line, 1.5, palette.accent);
    }
    if response.has_focus() {
        let line = Stroke::new(1.0, palette.accent);
        let inside = egui::StrokeKind::Inside;
        ui.painter()
            .rect_stroke(rect, palette.corners(4), line, inside);
    }
    response
}

/// A box with a tick and its text, as WinMon draws them: empty, or filled with the accent.
pub struct Check<'a> {
    on: &'a mut bool,
    text: String,
    mark: Option<Color32>,
    room: f32,
}

impl<'a> Check<'a> {
    pub fn new(on: &'a mut bool, text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            on,
            text,
            mark: None,
            room: f32::INFINITY,
        }
    }

    /// The width at which the text wraps in a row or a table.
    pub fn room(self, room: f32) -> Self {
        Self { room, ..self }
    }

    /// Puts a small square of this color before the text.
    pub fn mark(mut self, color: Color32) -> Self {
        self.mark = Some(color);
        self
    }
}

impl egui::Widget for Check<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        const BOX: f32 = 17.0;
        const GAP: f32 = 7.0;
        const MARK: f32 = 8.0;
        let Self {
            on,
            text,
            mark,
            room,
        } = self;
        let mut gap = if text.is_empty() { 0.0 } else { GAP };
        if mark.is_some() {
            gap += MARK + 6.0;
        }
        let palette = theme::palette(ui);
        let wrap = if ui.layout().is_horizontal() {
            room - BOX - gap
        } else {
            (ui.available_width() - BOX - gap).max(60.0)
        };
        let font = egui::TextStyle::Body.resolve(ui.style());
        let label = ui.painter().layout(text.clone(), font, palette.text, wrap);
        let size = vec2(BOX + gap + label.size().x, label.size().y.max(24.0));
        let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
        if response.clicked() {
            *on = !*on;
            response.mark_changed();
        }
        let (now, enabled) = (*on, ui.is_enabled());
        response.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, now, &text));
        let place = Rect::from_center_size(
            pos2(rect.left() + BOX / 2.0, rect.center().y),
            Vec2::splat(BOX),
        );
        let (fill, line) = match (now, response.hovered()) {
            (true, _) => (palette.accent, palette.accent),
            (false, true) => (Color32::TRANSPARENT, palette.accent),
            (false, false) => (Color32::TRANSPARENT, palette.weak),
        };
        let line = if response.has_focus() {
            Stroke::new(2.0, palette.text)
        } else {
            Stroke::new(1.0, line)
        };
        let painter = ui.painter();
        let corners = match palette.design.corners {
            Corners::Usual | Corners::Round => 3,
            Corners::Cut | Corners::Square => 0,
        };
        painter.rect(place, corners, fill, line, egui::StrokeKind::Inside);
        if now {
            let tick = [vec2(-4.5, 0.0), vec2(-1.5, 3.0), vec2(4.5, -3.5)];
            let tick = tick.map(|at| place.center() + at).to_vec();
            painter.add(Shape::line(
                tick,
                Stroke::new(1.7, theme::on(palette.accent)),
            ));
        }
        if let Some(color) = mark {
            let at = pos2(place.right() + GAP + MARK / 2.0, rect.center().y);
            painter.rect_filled(Rect::from_center_size(at, Vec2::splat(MARK)), 0, color);
        }
        let at = pos2(place.right() + gap, rect.center().y - label.size().y / 2.0);
        painter.galley(at, label, palette.text);
        response
    }
}

/// One page in the list at the left of a window, without its text. Returns the color for that too.
pub fn page_row(
    ui: &mut Ui,
    height: f32,
    name: &str,
    draw: Draw,
    selected: bool,
) -> (Response, Color32) {
    let palette = theme::palette(ui);
    let size = vec2(ui.available_width(), height);
    let (area, button) = ui.allocate_exact_size(size, Sense::click());
    button.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, name));
    let (fill, color) = match (selected, button.hovered()) {
        (true, _) => (palette.selected, palette.selected_text),
        (false, true) => (palette.hover, palette.text),
        (false, false) => (Color32::TRANSPARENT, palette.text),
    };
    let painter = ui.painter();
    painter.rect_filled(area, palette.corners(4), fill);
    if selected {
        let bar = Rect::from_min_size(area.min + vec2(0.0, 6.0), vec2(3.0, height - 12.0));
        painter.rect_filled(bar, 1.5, palette.accent);
    }
    if button.has_focus() {
        // Inside the row and in the color of its text, which nothing behind a selected page has.
        let line = Stroke::new(1.5, color);
        let inside = area.shrink(3.0);
        painter.rect_stroke(inside, palette.corners(3), line, egui::StrokeKind::Inside);
    }
    draw(painter, area.left_center() + vec2(20.0, 0.0), color);
    (button, color)
}

/// A drop-down list with its name before it, for a row of filters.
pub fn pick<T: PartialEq + Copy>(
    ui: &mut Ui,
    name: &str,
    value: &mut T,
    choices: &[(T, &str)],
) -> Response {
    ui.label(RichText::new(name).strong());
    let chosen = choices.iter().find(|(one, _)| one == value);
    let list = ComboBox::from_id_salt(name)
        .selected_text(chosen.map_or("", |(_, text)| text))
        .width(90.0)
        // All choices show without scrolling.
        .height(400.0);
    let list = as_block(ui, |ui| {
        list.show_ui(ui, |ui| {
            for (one, text) in choices {
                ui.selectable_value(value, *one, *text);
            }
        })
    });
    named_list(list.response, name)
}

/// Shows a drop-down list in the colors that buttons have in the theme.
pub fn as_block<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
    let blocks = theme::palette(ui).design.blocks;
    colored(ui, blocks.map(|[_, color, ..]| color), contents)
}

/// The same for a button that egui draws.
pub fn tinted<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
    let blocks = theme::palette(ui).design.blocks;
    colored(ui, blocks.map(|[color, ..]| color), contents)
}

fn colored<R>(ui: &mut Ui, color: Option<Color32>, contents: impl FnOnce(&mut Ui) -> R) -> R {
    let Some(color) = color else {
        return contents(ui);
    };
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        let states = [&mut widgets.inactive, &mut widgets.open];
        for (look, part) in states
            .into_iter()
            .zip([0.0, 0.25])
            .chain([(&mut widgets.hovered, 0.25), (&mut widgets.active, 0.25)])
        {
            look.weak_bg_fill = color.lerp_to_gamma(Color32::WHITE, part);
            look.fg_stroke.color = theme::on(color);
        }
        contents(ui)
    })
    .inner
}

/// A choice in a block of color, with its name in the lower right corner.
pub fn block(
    ui: &mut Ui,
    area: Rect,
    name: &str,
    color: Color32,
    selected: Option<bool>,
) -> Response {
    let palette = theme::palette(ui);
    let id = ui.scope_id().with(("block", name));
    let response = ui.interact(area, id, Sense::click());
    response.widget_info(|| match selected {
        Some(selected) => WidgetInfo::selected(Role::RadioButton, true, selected, name),
        None => WidgetInfo::labeled(Role::Button, true, name),
    });
    let color = if selected == Some(true) {
        palette.segment
    } else {
        theme::lit(color, &response)
    };
    let painter = ui.painter().with_clip_rect(area);
    painter.rect_filled(area, 0, color);
    let ink = if selected == Some(true)
        && palette.dashboard_controls == DashboardControls::Finish(crate::settings::Theme::Lcars)
    {
        let slot = Rect::from_min_max(
            pos2(
                area.left() + 4.0,
                (area.bottom() - 23.0).max(area.top() + 2.0),
            ),
            area.right_bottom() - vec2(4.0, 2.0),
        );
        painter.rect_filled(slot, 2, palette.card);
        theme::on(palette.card)
    } else {
        theme::on(color)
    };
    let font = egui::FontId::proportional(14.0);
    let mut text = egui::text::LayoutJob::simple_singleline(name.into(), font, ink);
    text.wrap = egui::text::TextWrapping::truncate_at_width(area.width() - 16.0);
    let text = painter.layout_job(text);
    let corner = area.right_bottom() - vec2(9.0, 3.0) - text.size();
    painter.galley(corner, text, ink);
    if response.has_focus() {
        let line = Stroke::new(2.0, theme::on(color));
        painter.rect_stroke(area.shrink(2.0), 0, line, egui::StrokeKind::Inside);
    }
    response
}

/// The row of filters above a list, on the background of a header and as wide as the list.
pub fn filters<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
    let below = ui.painter().add(Shape::Noop);
    let row = ui.horizontal(|ui| {
        ui.set_min_height(32.0);
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.set_min_width(ui.available_width());
        ui.visuals_mut().weak_text_color = Some(theme::palette(ui).header_weak);
        contents(ui)
    });
    // The list begins 8 points from the edges, and 4 below the names of the lists.
    let area = row.response.rect.expand2(vec2(8.0, 4.0));
    let palette = theme::palette(ui);
    ui.painter().set(below, palette.header_shape(area));
    ui.painter().hline(
        area.x_range(),
        area.bottom(),
        Stroke::new(1.0, palette.border),
    );
    ui.add_space(4.0);
    row.inner
}

/// One of several choices beside each other. The chosen one is filled. Its height is that of other controls here.
pub fn chip(ui: &mut Ui, name: &str, selected: bool) -> Response {
    let palette = theme::palette(ui);
    if palette.dashboard_controls == DashboardControls::Candy {
        return dashboard_choice(ui, &palette, name, selected);
    }
    let (fill, color, line) = if selected {
        (palette.segment, palette.segment_text, palette.segment_text)
    } else if let Some([color, ..]) = palette.design.blocks {
        (color, theme::on(color), color)
    } else {
        (Color32::TRANSPARENT, palette.text, palette.border)
    };
    let text = RichText::new(name).size(12.0).color(color);
    let button = Button::new(text)
        .fill(fill)
        .stroke(Stroke::new(1.0, line))
        .corner_radius(palette.corners(4))
        .min_size(vec2(0.0, ui.spacing().interact_size.y.min(26.0)));
    let response = ui.add(button);
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, selected, name));
    if response.has_focus() {
        // Around it, because its own line can have any color.
        let line = Stroke::new(1.5, palette.text);
        let around = response.rect.expand(1.0);
        ui.painter()
            .rect_stroke(around, palette.corners(5), line, egui::StrokeKind::Outside);
    }
    response
}

/// A time range on the main chart.
pub fn chart_range(ui: &mut Ui, name: &str, selected: bool) -> Response {
    let palette = theme::palette(ui);
    let controls = palette.dashboard_controls;
    if matches!(
        controls,
        DashboardControls::Plain | DashboardControls::SolarStorm
    ) {
        return chip(ui, name, selected);
    }
    dashboard_choice(ui, &palette, name, selected)
}

fn dashboard_choice(ui: &mut Ui, palette: &theme::Palette, name: &str, selected: bool) -> Response {
    let controls = palette.dashboard_controls;
    let font = if selected {
        theme::semibold(12.0)
    } else {
        egui::FontId::proportional(12.0)
    };
    let color = if selected {
        selected_control_ink(controls, palette)
    } else if let DashboardControls::Finish(finish) = controls {
        control_finishes::resting_ink(finish, palette)
    } else {
        palette.text
    };
    let label = ui.painter().layout_no_wrap(name.to_owned(), font, color);
    let [left, right] = dashboard_label_insets(controls);
    let padding = if left + right > 0.0 {
        5.0
    } else {
        ui.spacing().button_padding.x
    };
    let size = vec2(
        (label.size().x + 2.0 * padding + left + right).max(32.0),
        ui.spacing().interact_size.y.min(26.0),
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, selected, name));
    dashboard_control(ui, palette, rect, &response, selected);
    let offset = match controls {
        DashboardControls::Studio => 2.0,
        DashboardControls::Pulse => -1.0,
        _ => 0.0,
    };
    let area = Rect::from_min_max(rect.min + vec2(left, 0.0), rect.max - vec2(right, 0.0));
    let corner = Align2::CENTER_CENTER.align_size_within_rect(label.size(), area);
    ui.painter()
        .galley(corner.min + vec2(0.0, offset), label, color);
    response
}

/// Room for a marker on the leading or trailing edge of a label.
fn dashboard_label_insets(controls: DashboardControls) -> [f32; 2] {
    match controls {
        DashboardControls::Vector => [0.0, 14.0],
        DashboardControls::Quantum => [14.0, 0.0],
        DashboardControls::Orbital => [0.0, 9.0],
        DashboardControls::Helix => [16.0, 0.0],
        DashboardControls::Candy => [0.0, 12.0],
        DashboardControls::Finish(finish) => control_finishes::label_insets(finish),
        _ => [0.0, 0.0],
    }
}

fn selected_control_ink(controls: DashboardControls, palette: &theme::Palette) -> Color32 {
    match controls {
        DashboardControls::Candy => palette.selected_text,
        DashboardControls::Finish(finish) => control_finishes::selected_ink(finish, palette),
        _ => palette.text,
    }
}

fn dashboard_control(
    ui: &Ui,
    palette: &theme::Palette,
    rect: Rect,
    response: &Response,
    selected: bool,
) {
    let painter = ui.painter();
    let pressed = response.is_pointer_button_down_on();
    let fill = if pressed {
        palette.selected.lerp_to_gamma(palette.accent, 0.12)
    } else if selected {
        palette.selected
    } else if response.hovered() {
        palette.hover
    } else {
        palette.control
    };
    match palette.dashboard_controls {
        DashboardControls::Plain => return,
        DashboardControls::Finish(finish) => {
            control_finishes::choice(painter, rect, palette, finish, response, selected);
            return;
        }
        DashboardControls::Studio => studio_control(painter, palette, rect, response, selected),
        DashboardControls::Pulse => {
            painter.rect(
                rect,
                palette.corners(4),
                fill,
                Stroke::new(1.0, palette.edge),
                egui::StrokeKind::Inside,
            );
            if selected {
                let y = rect.bottom() - 4.0;
                let start = pos2(rect.left() + 9.0, y);
                let end = pos2(rect.right() - 6.0, y);
                let accent = palette.accent;
                painter.line_segment([start, end], Stroke::new(4.0, accent.gamma_multiply(0.26)));
                painter.line_segment([start, end], Stroke::new(1.25, accent));
                painter.circle_filled(end, 3.0, accent.gamma_multiply(0.36));
                painter.circle_filled(end, 1.8, palette.text);
            }
        }
        DashboardControls::Vector => {
            vector_control(painter, palette, rect, response, selected, fill);
            return;
        }
        DashboardControls::Quantum => quantum_control(painter, palette, rect, selected, fill),
        DashboardControls::Orbital | DashboardControls::Helix => {
            painter.rect(
                rect,
                palette.corners(4),
                fill,
                Stroke::new(1.0, palette.edge),
                egui::StrokeKind::Inside,
            );
            if palette.dashboard_controls == DashboardControls::Orbital {
                if selected {
                    chart::live_edge(painter, rect.shrink2(vec2(4.0, 3.0)), palette.accent);
                }
            } else {
                helix_dial(painter, palette, rect, selected);
            }
        }
        DashboardControls::SolarStorm => {
            solar_storm_control(painter, palette, rect, response, selected, fill)
        }
        DashboardControls::Corona => {
            let corners = palette.corners(4);
            let edge = if selected {
                let halo = Shadow {
                    offset: [0, 0],
                    blur: 4,
                    spread: 1,
                    color: palette.accent.gamma_multiply(0.46),
                };
                painter.add(halo.as_shape(rect, corners));
                palette.accent
            } else {
                palette.edge
            };
            painter.rect(
                rect,
                corners,
                fill,
                Stroke::new(1.0, edge),
                egui::StrokeKind::Inside,
            );
        }
        DashboardControls::Candy => candy_control(painter, palette, rect, response, selected),
    }
    if response.has_focus() {
        let inset = if palette.dashboard_controls == DashboardControls::Corona {
            2.0
        } else {
            0.5
        };
        painter.rect_stroke(
            rect.shrink(inset),
            palette.corners(4),
            Stroke::new(
                1.5,
                if selected && palette.dashboard_controls == DashboardControls::Candy {
                    palette.selected_text
                } else {
                    palette.text
                },
            ),
            egui::StrokeKind::Inside,
        );
    }
}

fn studio_control(
    painter: &egui::Painter,
    palette: &theme::Palette,
    rect: Rect,
    response: &Response,
    selected: bool,
) {
    let pressed = response.is_pointer_button_down_on();
    let bevel = palette.control.lerp_to_gamma(palette.text, 0.37);
    let (top, bottom) = if selected || pressed {
        (1.5, 0.5)
    } else {
        (0.0, 2.5)
    };
    let face = Rect::from_min_max(rect.min + vec2(0.0, top), rect.max - vec2(0.0, bottom));
    painter.rect_filled(rect, 4, bevel);
    let fill = if selected || pressed {
        palette.control.lerp_to_gamma(palette.selected, 0.35)
    } else if response.hovered() {
        palette.control.lerp_to_gamma(Color32::WHITE, 0.55)
    } else {
        palette.control
    };
    painter.rect(
        face,
        4,
        fill,
        Stroke::new(1.0, palette.edge),
        egui::StrokeKind::Inside,
    );
    let inset = face.shrink2(vec2(4.0, 1.5));
    painter.hline(
        inset.x_range(),
        inset.top(),
        Stroke::new(
            1.0,
            if selected || pressed {
                bevel
            } else {
                Color32::WHITE
            },
        ),
    );
    let lamp = pos2(face.center().x, face.top() + 4.5);
    if selected {
        let amber = Color32::from_rgb(255, 176, 56);
        painter.circle_filled(lamp, 3.2, amber.gamma_multiply(0.38));
        painter.circle(lamp, 1.8, amber, Stroke::new(0.8, palette.accent));
    } else {
        painter.circle_filled(lamp, 1.4, bevel);
    }
}

fn vector_control(
    painter: &egui::Painter,
    palette: &theme::Palette,
    rect: Rect,
    response: &Response,
    selected: bool,
    fill: Color32,
) {
    let y = rect.center().y;
    let left = rect.left();
    let right = rect.right();
    let corners = vec![
        pos2(left, y),
        pos2(left + 4.0, rect.top()),
        pos2(right - 6.0, rect.top()),
        pos2(right, y),
        pos2(right - 6.0, rect.bottom()),
        pos2(left + 4.0, rect.bottom()),
    ];
    let edge = if response.has_focus() {
        Stroke::new(1.5, palette.text)
    } else {
        Stroke::new(1.0, palette.edge)
    };
    painter.add(Shape::convex_polygon(corners, fill, edge));
    let cap = pictures::hexagon(pos2(right - 8.0, y), vec2(5.4, 4.5));
    let (fill, edge) = if selected {
        (palette.accent, palette.text)
    } else {
        (palette.card, palette.edge)
    };
    painter.add(Shape::convex_polygon(cap, fill, Stroke::new(1.0, edge)));
}

fn quantum_control(
    painter: &egui::Painter,
    palette: &theme::Palette,
    rect: Rect,
    selected: bool,
    fill: Color32,
) {
    painter.rect(
        rect,
        palette.corners(4),
        fill,
        Stroke::new(1.0, palette.edge),
        egui::StrokeKind::Inside,
    );
    let center = pos2(rect.left() + 9.0, rect.center().y);
    let track = rect.shrink2(vec2(0.0, 4.0));
    painter.vline(center.x, track.y_range(), Stroke::new(1.0, palette.edge));
    let (fill, edge) = if selected {
        let beam = center.y..=track.bottom();
        for (width, color) in chart::glow(1.6, palette.accent) {
            painter.vline(center.x, beam.clone(), Stroke::new(width, color));
        }
        painter.vline(center.x, beam, Stroke::new(1.6, palette.accent));
        painter.hline(
            center.x - 3.0..=center.x + 3.0,
            track.bottom(),
            Stroke::new(1.1, palette.accent),
        );
        (palette.accent, palette.text)
    } else {
        (palette.card, palette.edge)
    };
    painter.add(pictures::diamond(center, 3.8, fill, Stroke::new(1.0, edge)));
}

fn solar_storm_control(
    painter: &egui::Painter,
    palette: &theme::Palette,
    rect: Rect,
    response: &Response,
    selected: bool,
    fill: Color32,
) {
    let pressed = response.is_pointer_button_down_on();
    if selected || response.hovered() || pressed {
        painter.rect(
            rect,
            palette.corners(4),
            fill.lerp_to_gamma(palette.control, 0.45),
            Stroke::new(1.0, palette.edge),
            egui::StrokeKind::Inside,
        );
    }
    if selected {
        let edge = rect.shrink2(vec2(8.0, 0.0));
        let y = edge.bottom() - 3.0;
        let mut mesh = Mesh::default();
        for (x, color) in [
            (edge.left(), Color32::from_rgb(202, 138, 255)),
            (edge.center().x, Color32::from_rgb(141, 161, 255)),
            (edge.right(), Color32::from_rgb(100, 238, 202)),
        ] {
            mesh.colored_vertex(pos2(x, y - 5.0), Color32::TRANSPARENT);
            mesh.colored_vertex(pos2(x, y - 2.0), color);
            mesh.colored_vertex(pos2(x, y), color);
        }
        // Each pair of color stops spans a soft inner edge and a bright lower edge.
        for left in [0, 3] {
            for top in [left, left + 1] {
                mesh.add_triangle(top, top + 1, top + 3);
                mesh.add_triangle(top + 1, top + 3, top + 4);
            }
        }
        painter.add(mesh);
    }
}

fn candy_control(
    painter: &egui::Painter,
    palette: &theme::Palette,
    rect: Rect,
    response: &Response,
    selected: bool,
) {
    let pressed = response.is_pointer_button_down_on();
    let (fill, edge) = if selected {
        (palette.selected, palette.accent)
    } else if pressed || response.hovered() {
        (palette.hover, palette.weak)
    } else {
        (palette.control, palette.edge)
    };
    painter.rect(
        rect,
        palette.corners(4),
        fill,
        Stroke::new(1.0, edge),
        egui::StrokeKind::Inside,
    );
    let well = Rect::from_center_size(rect.right_center() - vec2(8.0, 0.0), vec2(8.0, 5.0));
    let recess = fill.lerp_to_gamma(palette.text, if selected { 0.45 } else { 0.16 });
    painter.rect_filled(well, 2.5, recess);
    if selected {
        painter.rect_filled(well.shrink(0.9), 2.0, Color32::from_rgb(255, 224, 102));
    }
}

fn helix_dial(painter: &egui::Painter, palette: &theme::Palette, rect: Rect, selected: bool) {
    let center = pos2(rect.left() + 11.0, rect.center().y);
    let color = if selected {
        palette.accent
    } else {
        palette.edge
    };
    for tick in 0..=6_u8 {
        let angle = (135.0 + 45.0 * f32::from(tick)).to_radians();
        let direction = vec2(angle.cos(), angle.sin());
        let inner = if tick % 3 == 0 { 4.0 } else { 5.0 };
        let ends = [center + inner * direction, center + 7.0 * direction];
        if selected {
            painter.line_segment(ends, Stroke::new(3.0, color.gamma_multiply(0.27)));
        }
        painter.line_segment(ends, Stroke::new(1.15, color));
    }
}

/// Sets `value` when its chip is clicked.
pub fn choose<T: PartialEq>(ui: &mut Ui, value: &mut T, one: T, name: &str) -> Response {
    let mut response = chip(ui, name, *value == one);
    if response.clicked() && *value != one {
        *value = one;
        response.mark_changed();
    }
    response
}

/// Where the pointer is over something, or where a finger tapped it. That is gone when the tap is known.
pub fn pointed(response: &Response) -> Option<egui::Pos2> {
    response
        .hover_pos()
        .or_else(|| response.interact_pointer_pos())
}

/// Draws a picture about 14 points wide around a point.
pub type Draw = fn(&egui::Painter, egui::Pos2, Color32);

/// A button with a drawing before its text, which may be off.
pub fn drawn_button(ui: &mut Ui, enabled: bool, name: &str, draw: Draw) -> Response {
    let button = |ui: &mut Ui| picture_button(ui, name, draw, [false; 3]);
    ui.add_enabled_ui(enabled, button).inner
}

/// A button with a drawing before its text, and with a chevron after it if it opens a menu. Without room, only the
/// drawing shows. `accent` marks the most important one.
pub fn picture_button(ui: &mut Ui, name: &str, draw: Draw, options: [bool; 3]) -> Response {
    draw_picture_button(ui, name, draw, options, None, 28.0)
}

/// A square one with only the drawing, for a place without the height of the usual ones.
pub fn small_button(ui: &mut Ui, name: &str, draw: Draw, accent: bool, side: f32) -> Response {
    draw_picture_button(ui, name, draw, [true, false, accent], None, side)
}

/// The dashboard's Pause view and Resume live share one rocker in Studio 84.
pub fn pause_button(ui: &mut Ui, name: &str, draw: Draw, paused: bool) -> Response {
    let studio = theme::palette(ui).dashboard_controls == DashboardControls::Studio;
    let rocker = studio.then_some(paused);
    draw_picture_button(ui, name, draw, [false; 3], rocker, 28.0)
}

fn draw_picture_button(
    ui: &mut Ui,
    name: &str,
    draw: Draw,
    [short, menu, accent]: [bool; 3],
    rocker: Option<bool>,
    side: f32,
) -> Response {
    let palette = theme::palette(ui);
    let font = egui::FontId::proportional(13.0);
    let text = ui
        .painter()
        .layout_no_wrap(name.to_owned(), font, palette.text);
    let mut width = side;
    if !short {
        width += text.size().x + 10.0;
    }
    if menu {
        width += 14.0;
    }
    let (rect, response) = ui.allocate_exact_size(vec2(width, side), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    let (mut fill, mut line, mut ink) = palette.button(ui, &response);
    if accent && palette.dashboard_controls == DashboardControls::Candy {
        fill = palette.selected;
        ink = palette.selected_text;
        line = if response.has_focus() {
            Stroke::new(1.5, ink)
        } else {
            Stroke::new(1.0, palette.accent)
        };
    } else if accent && let Some([.., last]) = palette.design.blocks {
        fill = last;
        ink = theme::on(last);
    } else if accent {
        fill = fill.lerp_to_gamma(palette.accent, 0.18);
        line = Stroke::new(1.0, palette.accent);
    }
    let painter = ui.painter();
    let helix = palette.dashboard_controls == DashboardControls::Helix;
    let icon = pos2(
        rect.left()
            + if helix
                || side < 28.0
                || palette.dashboard_controls
                    == DashboardControls::Finish(crate::settings::Theme::Airlock)
            {
                side / 2.0
            } else {
                15.0
            },
        rect.center().y,
    );
    if let Some(engaged) = rocker {
        dashboard_control(ui, &palette, rect, &response, engaged);
    } else if let DashboardControls::Finish(finish) = palette.dashboard_controls {
        control_finishes::action(
            painter,
            &palette,
            finish,
            &response,
            fill,
            line,
            short && !menu,
        );
    } else if !helix || !short || menu {
        painter.rect(
            rect,
            palette.corners(4),
            fill,
            line,
            egui::StrokeKind::Inside,
        );
    }
    if helix {
        helix_bezel(
            painter,
            &palette,
            icon,
            side / 28.0,
            fill,
            &response,
            accent,
        );
    }
    draw(painter, icon, ink);
    if !short {
        let left = rect.left() + if helix { 31.0 } else { 27.0 };
        let at = pos2(left, rect.center().y - text.size().y / 2.0);
        painter.galley_with_override_text_color(at, text, ink);
    }
    if menu {
        let at = pos2(rect.right() - 11.0, rect.center().y);
        chevron(painter, at, ink, 0.0);
    }
    if short {
        response.on_hover_text(name)
    } else {
        response
    }
}

/// Buttons of the bar below a list, from right to left. Returns whether to copy and to open Properties.
pub fn common_actions(ui: &mut Ui, menu: impl FnOnce(&mut Ui)) -> [bool; 2] {
    // Leaves room for the name.
    let short = ui.available_width() < 480.0;
    let more = picture_button(ui, tr("More"), pictures::more, [short, true, false]);
    egui::Popup::menu(&more).show(menu);
    [
        (tr("Copy details"), pictures::copy as Draw),
        (tr("Properties"), pictures::info),
    ]
    .map(|(name, draw)| picture_button(ui, name, draw, [short, false, false]).clicked())
}

/// How wide a button with a drawing and text is.
pub fn button_width(ui: &Ui, name: &str) -> f32 {
    let font = egui::FontId::proportional(13.0);
    let text = ui
        .painter()
        .layout_no_wrap(name.to_owned(), font, Color32::WHITE);
    text.size().x + 38.0
}

/// Adds an item to a menu and returns whether it was chosen. The menu itself closes only after a click with the mouse,
/// not after the Enter key or a screen reader.
pub fn chosen(ui: &mut Ui, item: impl egui::Widget) -> bool {
    let chosen = ui.add(item).clicked();
    if chosen {
        ui.close();
    }
    chosen
}

/// A button that opens a menu, with a chevron after its text. `name` is what screen readers read.
pub fn menu_button(ui: &mut Ui, text: &str, name: &str) -> Response {
    let palette = theme::palette(ui);
    let font = egui::FontId::proportional(13.0);
    let text = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, palette.text);
    let size = vec2(text.size().x + 30.0, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    let (fill, line, ink) = palette.button(ui, &response);
    let painter = ui.painter();
    let inside = egui::StrokeKind::Inside;
    painter.rect(rect, palette.corners(4), fill, line, inside);
    let at = pos2(rect.left() + 8.0, rect.center().y - text.size().y / 2.0);
    painter.galley_with_override_text_color(at, text, ink);
    let at = pos2(rect.right() - 11.0, rect.center().y);
    chevron(painter, at, ink, 0.0);
    response
}

/// Points down, or to the right after a quarter turn back, which `turned` counts.
pub fn chevron(painter: &egui::Painter, center: egui::Pos2, color: Color32, turned: f32) {
    let turn = egui::emath::Rot2::from_angle(-turned * std::f32::consts::FRAC_PI_2);
    let points = [vec2(-3.5, -1.8), vec2(0.0, 1.8), vec2(3.5, -1.8)];
    let points = points.map(|by| center + turn * by).to_vec();
    painter.add(Shape::line(points, Stroke::new(1.3, color)));
}

/// Something that opens below its name, which has a round button with a chevron before it.
pub fn expander(ui: &mut Ui, id: egui::Id, name: &str, contents: impl FnOnce(&mut Ui)) {
    const ROUND: f32 = 19.0;
    let palette = theme::palette(ui);
    let mut state =
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false);
    let font = egui::FontId::proportional(13.0);
    let room = (ui.available_width() - ROUND - 8.0).max(40.0);
    let text = ui
        .painter()
        .layout(name.to_owned(), font, palette.text, room);
    let size = vec2(ROUND + 8.0 + text.size().x, text.size().y.max(24.0));
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    if told_to_turn(&response, state.is_open()) || response.clicked() {
        state.toggle(ui);
    }
    let look = ui.style().interact(&response);
    let center = pos2(rect.left() + ROUND / 2.0, rect.center().y);
    let line = if response.has_focus() || response.hovered() {
        Stroke::new(1.0, palette.accent)
    } else {
        look.bg_stroke
    };
    let painter = ui.painter();
    painter.circle(center, ROUND / 2.0 - 0.5, look.weak_bg_fill, line);
    chevron(
        painter,
        center,
        palette.text,
        2.0 * state.openness(ui.ctx()),
    );
    let at = pos2(
        rect.left() + ROUND + 8.0,
        rect.center().y - text.size().y / 2.0,
    );
    painter.galley(at, text, palette.text);
    state.show_body_unindented(ui, |ui| {
        let inside = egui::Margin {
            left: 27,
            bottom: 4,
            ..Default::default()
        };
        Frame::new().inner_margin(inside).show(ui, contents);
    });
}

/// A magnifier.
pub fn search_button(ui: &mut Ui, label: &str) -> Response {
    icon_button(ui, label, magnifier)
}

pub fn magnifier(painter: &egui::Painter, center: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.5, color);
    painter.circle_stroke(center - vec2(1.5, 1.5), 4.5, stroke);
    painter.line_segment([center + vec2(2.0, 2.0), center + vec2(6.0, 6.0)], stroke);
}

/// Stands in for a list whose rows are all hidden by what the user chose.
pub fn nothing_matches(ui: &mut Ui) {
    ui.add_space(16.0);
    ui.vertical_centered(|ui| {
        ui.weak(tr("Nothing in this list matches the search or filter."));
    });
}

/// Whether a dialog covers the main window, which then leaves the keys to it.
pub fn dialog_open(ctx: &egui::Context) -> bool {
    ctx.memory(|memory| memory.top_modal_layer().is_some())
}

/// The harmless answer of a dialog, Cancel or Close. Enter gives it, unless another control has the focus.
pub fn default_button(ui: &mut Ui, text: &str) -> Response {
    let button = drawn_button(ui, true, text, pictures::cancel);
    if ui.memory(|memory| memory.focused().is_none()) {
        button.request_focus();
    }
    button
}

/// A button with a chevron that hides or shows a part of the window. The labels are for showing and hiding it. The
/// chevron points where the part goes: `upwards`, or else downwards.
pub fn collapse(ui: &mut Ui, [show, hide]: [&str; 2], collapsed: &mut bool, upwards: bool) {
    let label = if *collapsed { show } else { hide };
    let response = icon_button(ui, label, |painter, center, color| {
        let up = if *collapsed == upwards { -1.0 } else { 1.0 };
        let points = [-4.0, 0.0, 4.0]
            .map(|x| center + vec2(x, if x == 0.0 { -2.0 } else { 2.0 } * up))
            .to_vec();
        painter.add(Shape::line(points, Stroke::new(1.5, color)));
    });
    if response.clicked() {
        *collapsed = !*collapsed;
    }
}

/// Makes screen readers say this text by themselves when it changes. Not for texts that change with every reading.
pub fn announced(response: &Response) {
    let live = |node: &mut egui::accesskit::Node| node.set_live(egui::accesskit::Live::Polite);
    response.ctx.accesskit_node_builder(response.id, live);
}

/// Tells screen readers that a row of a table is one item, and whether it is selected if it can be. `readings` are its
/// columns, each with a name and a value. Also outlines the cell that has the keyboard focus, which the table does not.
pub fn row_item<'a>(
    row: &Response,
    selected: Option<bool>,
    name: &str,
    readings: impl FnOnce() -> Vec<(&'a str, String)>,
) {
    row.widget_info(|| WidgetInfo::labeled(Role::ListItem, true, name));
    row.ctx.accesskit_node_builder(row.id, |node| {
        if let Some(selected) = selected {
            node.set_selected(selected);
        }
        let readings = readings().into_iter();
        let readings: Vec<_> = readings
            .map(|(name, value)| format!("{name} {value}"))
            .collect();
        node.set_description(readings.join(", "));
    });
    if let Some(cell) = focused_cell(row) {
        let palette = theme::palette_of(&row.ctx, row.ctx.global_style().visuals.dark_mode);
        let color = if selected == Some(true) {
            palette.selected_text
        } else {
            palette.text
        };
        let painter = row.ctx.layer_painter(row.layer_id);
        painter.with_clip_rect(cell.interact_rect).rect_stroke(
            cell.rect,
            0,
            Stroke::new(1.5, color),
            egui::StrokeKind::Inside,
        );
    }
}

/// The part of a row that has the focus.
fn focused_cell(row: &Response) -> Option<WidgetRect> {
    let focused = row.ctx.memory(|memory| memory.focused())?;
    // Asking for its response instead would take the focus from a field that is not drawn yet.
    let cell = row
        .ctx
        .viewport(|viewport| viewport.this_pass.widgets.get(focused).copied());
    cell.filter(|cell| cell.layer_id == row.layer_id && row.rect.contains_rect(cell.rect))
}

/// Whether a key asks for a menu.
pub fn menu_key(input: &mut InputState) -> bool {
    input.consume_shortcut(&MENU) || input.consume_key(Modifiers::NONE, Key::Menu)
}

/// Whether a key asks for the menu of the row that has the focus.
pub fn focus_asks_for_menu(row: &Response) -> bool {
    let Some(cell) = focused_cell(row) else {
        return false;
    };
    let asked = row.ctx.input_mut(menu_key);
    if asked {
        // The arrows then begin at the first item of the menu.
        row.ctx.memory_mut(|memory| memory.surrender_focus(cell.id));
    }
    asked
}

/// The menu of a right click on a row. With `asked`, a key opens it, below the row.
pub fn row_menu(row: &Response, asked: bool, contents: impl FnOnce(&mut Ui)) {
    let id = Popup::default_response_id(row);
    let mut menu = Popup::context_menu(row);
    if asked {
        menu = menu.open_memory(SetOpenCommand::Bool(true));
    }
    // Only a click leaves a position.
    if !row.secondary_clicked() && Popup::position_of_id(&row.ctx, id).is_none() {
        menu = menu.anchor(row);
    }
    menu.show(contents);
}

/// Draws a line below each row of a table, given the area where it scrolls and the lower edge of each row.
pub fn row_lines(ui: &Ui, table: Rect, rows: &[f32]) {
    lines_below(ui, table, rows, theme::palette(ui).border);
}

/// As [`row_lines`], in any color.
pub fn lines_below(ui: &Ui, table: Rect, rows: &[f32], color: Color32) {
    let painter = ui.painter().with_clip_rect(table);
    let line = Stroke::new(1.0, color);
    // In the middle of the space between two rows.
    let below = ui.spacing().item_spacing.y / 2.0;
    for bottom in rows {
        painter.hline(table.x_range(), bottom + below, line);
    }
}

/// The rows of a table: pinned ones first, then a line that says how the others are ranked, then those.
#[derive(Clone, Copy)]
pub struct Ranked {
    pinned: usize,
    divided: bool,
}

impl Ranked {
    /// `count` includes the pinned rows. `only` tells whether the list leaves out the others.
    pub fn new(pinned: usize, count: usize, only: bool) -> Self {
        Self {
            pinned,
            divided: !only && (1..count).contains(&pinned),
        }
    }

    /// The heights of the rows and of the line between them.
    pub fn heights(self, count: usize, row: f32) -> impl Iterator<Item = f32> {
        let count = count + usize::from(self.divided);
        (0..count).map(move |index| if self.at(index).is_some() { row } else { 20.0 })
    }

    /// The row at a place in the table, or `None` for the line.
    pub fn at(self, place: usize) -> Option<usize> {
        match place.cmp(&self.pinned) {
            _ if !self.divided => Some(place),
            Ordering::Less => Some(place),
            Ordering::Equal => None,
            Ordering::Greater => Some(place - 1),
        }
    }

    pub fn place(self, row: usize) -> usize {
        row + usize::from(self.divided && !self.is_pinned(row))
    }

    pub fn is_pinned(self, row: usize) -> bool {
        row < self.pinned
    }

    /// Draws the line, given the name of what the rows below are sorted by.
    pub fn line(self, line: &mut TableRow, name: &str) {
        line.set_hovered(false);
        line.col(|ui| {
            ui.add_space(4.0);
            let text = RichText::new(tf!("Ranked by {name}", name))
                .size(11.0)
                .weak();
            ui.add(Label::new(text).selectable(false).truncate());
        });
    }
}

/// Draws the background of the pinned rows, for which `below` keeps the place under the table.
pub fn pinned_background(ui: &Ui, below: egui::layers::ShapeIdx, table: Rect, rows: Rect) {
    if rows.is_positive() {
        let color = theme::palette(ui).header;
        let painter = ui.painter().with_clip_rect(table);
        painter.set(below, Shape::rect_filled(rows, 0, color));
    }
}

/// A small text after the title of the first column, its color, and what it means.
pub type Note = (String, Color32, &'static str);

/// How many rows are pinned, if any are.
pub fn pinned_note(ui: &Ui, count: usize) -> Option<Note> {
    let help = tr(
        "Pinned rows stay above the others and do not count toward the number of rows. The search and the filters apply to them too.",
    );
    let color = theme::palette(ui).accent_text;
    (count > 0).then(|| (tf!("{count} pinned", count), color, help))
}

/// Shows notes after the title of a column. Without room for all, the first ones move to the hint of the last one.
pub fn heading_notes(ui: &mut Ui, notes: impl IntoIterator<Item = Note>) {
    const GAP: f32 = 12.0;
    let font = egui::FontId::proportional(11.0);
    let laid = notes.into_iter().map(|(text, color, help)| {
        let text = ui.painter().layout_no_wrap(text, font.clone(), color);
        (text, help)
    });
    let mut laid: Vec<_> = laid.collect();
    let mut hidden = String::new();
    let room = ui.available_width();
    while laid.len() > 1
        && laid
            .iter()
            .map(|(text, _)| text.size().x + GAP)
            .sum::<f32>()
            - GAP
            > room
    {
        hidden += laid.remove(0).0.text();
        hidden += "\n";
    }
    let last = laid.len().saturating_sub(1);
    ui.spacing_mut().item_spacing.x = GAP;
    for (index, (text, help)) in laid.into_iter().enumerate() {
        let help = if index == last {
            format!("{hidden}{help}")
        } else {
            help.to_owned()
        };
        ui.add(Label::new(text).selectable(false).truncate())
            .on_hover_text(help);
    }
}

/// The bar below a list for what is selected in it. `content` goes from right to left.
pub fn actions_bar(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    let palette = theme::palette(ui);
    ui.add_space(4.0);
    let frame = Frame::new()
        .fill(palette.header)
        .stroke(Stroke::new(1.0, palette.border))
        .corner_radius(palette.corners(4))
        .inner_margin(egui::Margin::symmetric(12, 6));
    let bar = frame.show(ui, |ui| {
        ui.visuals_mut().weak_text_color = Some(palette.header_weak);
        ui.set_height(34.0);
        ui.with_layout(Layout::right_to_left(Align::Center), content);
    });
    accent_strip(ui, bar.response.rect);
}

/// A strip in the accent color at the left edge of a bar, as long as its corners allow.
fn accent_strip(ui: &Ui, bar: Rect) {
    let palette = theme::palette(ui);
    let [above, below] = match palette.design.corners {
        Corners::Usual | Corners::Square => [0.0; 2],
        Corners::Cut => [0.0, 7.0],
        Corners::Round => [12.0; 2],
    };
    let strip = Rect::from_min_max(
        bar.left_top() + vec2(0.0, above),
        bar.left_bottom() + vec2(3.0, -below),
    );
    ui.painter().rect_filled(strip, 1, palette.accent);
}

/// The switch at the end of the bar below a list, or of the strip that stays when the bar is hidden. It has the same
/// identity in both, so the keyboard focus stays on it.
pub fn actions_switch(ui: &mut Ui, hidden: &mut bool) {
    let same = egui::UiBuilder::new().scope_id(egui::Id::unique("actions switch"));
    ui.scope_builder(same, |ui| {
        collapse(ui, [tr("Show actions"), tr("Hide actions")], hidden, false);
    });
}

/// Where the scale of a graph has labels.
pub const QUARTERS: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];

/// What a graph needs on its left for the widest of these labels of its scale.
pub fn labels_width(painter: &egui::Painter, labels: impl IntoIterator<Item = String>) -> f32 {
    let font = egui::FontId::proportional(12.0);
    let width = |text| {
        let text = painter.layout_no_wrap(text, font.clone(), Color32::PLACEHOLDER);
        text.size().x
    };
    labels.into_iter().map(width).fold(0.0, f32::max).ceil() + 10.0
}

/// What stays of the bar below a list when it is hidden: what is selected, and the way back.
pub fn actions_strip(ui: &mut Ui, title: &str, details: &str, hidden: &mut bool) {
    let palette = theme::palette(ui);
    ui.add_space(4.0);
    let strip = Frame::new()
        .fill(palette.header)
        .stroke(Stroke::new(1.0, palette.border))
        .corner_radius(palette.corners(4))
        .inner_margin(egui::Margin::symmetric(12, 0));
    let strip = strip.show(ui, |ui| {
        ui.set_height(28.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            actions_switch(ui, hidden);
            let text = RichText::new(format!("{title}  ·  {details}")).small();
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                announced(&ui.add(Label::new(text).truncate()));
            });
        });
    });
    accent_strip(ui, strip.response.rect);
}

/// A square button with a drawing. Its label is shown as a hint and read by screen readers.
pub fn icon_button(
    ui: &mut Ui,
    label: &str,
    draw: impl FnOnce(&egui::Painter, egui::Pos2, Color32),
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    let palette = theme::palette(ui);
    let (fill, line, ink) = palette.button(ui, &response);
    let painter = ui.painter();
    if palette.dashboard_controls == DashboardControls::Helix {
        helix_bezel(
            painter,
            &palette,
            rect.center(),
            1.0,
            fill,
            &response,
            false,
        );
    } else if let DashboardControls::Finish(finish) = palette.dashboard_controls {
        control_finishes::action(painter, &palette, finish, &response, fill, line, true);
    } else {
        painter.rect(
            rect,
            palette.corners(4),
            fill,
            line,
            egui::StrokeKind::Inside,
        );
    }
    draw(ui.painter(), rect.center(), ink);
    response.on_hover_text(label)
}

/// The recessed ring around an icon in Helix. `lit` as long as what it opens is there.
fn helix_bezel(
    painter: &egui::Painter,
    palette: &theme::Palette,
    center: egui::Pos2,
    scale: f32,
    fill: Color32,
    response: &Response,
    lit: bool,
) {
    let rim = if lit || response.hovered() || response.is_pointer_button_down_on() {
        palette.accent
    } else {
        palette.edge
    };
    let inset = fill.lerp_to_gamma(palette.card, 0.65);
    painter.circle(center, 12.0 * scale, inset, Stroke::new(1.2, rim));
    painter.circle_stroke(
        center,
        9.8 * scale,
        Stroke::new(0.8, rim.gamma_multiply(0.5)),
    );
    if response.has_focus() {
        painter.circle_stroke(center, 13.0 * scale, Stroke::new(1.5, palette.text));
    }
}

/// The title of a column that sorts when clicked. `sorted` tells whether it does now, and whether in descending order.
/// `help` says what the numbers mean, or is empty.
pub fn sort_heading(ui: &mut Ui, name: &str, sorted: Option<bool>, help: &str) -> bool {
    let mut text = RichText::new(name);
    if sorted.is_some() {
        text = text.strong();
    }
    let response = ui.add(Button::new(text).frame(false));
    if let Some(descending) = sorted {
        // Painted rather than written, because the bundled fonts have no arrows.
        let (rect, _) = ui.allocate_exact_size(vec2(8.0, 5.0), Sense::hover());
        let (base, tip) = if descending {
            (rect.top(), rect.bottom())
        } else {
            (rect.bottom(), rect.top())
        };
        ui.painter().add(Shape::convex_polygon(
            vec![
                pos2(rect.left(), base),
                pos2(rect.right(), base),
                pos2(rect.center().x, tip),
            ],
            theme::palette(ui).accent,
            Stroke::NONE,
        ));
    }
    let mut hint = match sorted {
        None => tf!("Sort by {name}", name),
        Some(true) => tr("Sorted in descending order").into(),
        Some(false) => tr("Sorted in ascending order").into(),
    };
    if !help.is_empty() {
        hint = format!("{help}\n{hint}");
    }
    response.on_hover_text(hint).clicked()
}

/// The icons of programs, loaded when they are first shown.
#[derive(Default)]
pub struct Icons(HashMap<Arc<str>, TextureHandle>);

impl Icons {
    pub fn show(&mut self, ui: &mut Ui, program: Option<&Program>, size: f32) {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
        let image = program.and_then(|program| Some((program, program.icon.as_ref()?)));
        let Some((program, icon)) = image else {
            // A window without contents.
            let weak = ui.visuals().weak_text_color();
            let color = processes::on_selection(ui).unwrap_or(weak);
            let area = rect.shrink2(vec2(2.0, 3.0));
            let line = Stroke::new(1.0, color);
            ui.painter()
                .rect_stroke(area, 1, line, egui::StrokeKind::Inside);
            let bar = Rect::from_min_size(area.min, vec2(area.width(), 3.0));
            ui.painter().rect_filled(bar, 1, color);
            return;
        };
        if self.0.len() >= MAX_ICONS {
            self.0.clear();
        }
        let texture = self.0.entry(program.path.clone()).or_insert_with(|| {
            let image = ColorImage::from_rgba_unmultiplied([icon.size; 2], &icon.rgba);
            let options = egui::TextureOptions::LINEAR;
            ui.ctx().load_texture("program", image, options)
        });
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter()
            .image(texture.id(), rect, whole, Color32::WHITE);
    }

    /// The end of the bar below a list: the icon of what is selected, and its name above what is known of it.
    pub fn show_named(
        &mut self,
        ui: &mut Ui,
        program: Option<&Program>,
        name: &str,
        details: &str,
        status: Option<(&str, Color32)>,
    ) {
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            self.show(ui, program, 24.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let name = RichText::new(name).font(theme::semibold(14.0));
                let name = Label::new(name).truncate();
                if let Some((status, color)) = status {
                    ui.horizontal(|ui| named_badge(ui, name, status, color));
                } else {
                    announced(&ui.add(name));
                }
                let details = Label::new(RichText::new(details).small().weak());
                announced(&ui.add(details.truncate()));
            });
        });
    }
}

/// A name with a frame beside it that holds a dot and a status. The name gets shorter to leave room for it.
fn named_badge(ui: &mut Ui, name: Label, status: &str, color: Color32) {
    let font = egui::FontId::proportional(11.0);
    let text = ui.painter().layout_no_wrap(status.to_owned(), font, color);
    let size = text.size() + vec2(27.0, 2.0);
    let spacing = ui.spacing().item_spacing.x;
    ui.scope(|ui| {
        ui.set_max_width((ui.available_width() - size.x - spacing).max(0.0));
        announced(&ui.add(name));
    });
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, status));
    announced(&response);
    let line = Stroke::new(1.0, color);
    let painter = ui.painter();
    painter.rect_stroke(rect, 4, line, egui::StrokeKind::Inside);
    painter.circle_filled(rect.left_center() + vec2(10.5, 0.0), 3.5, color);
    painter.galley(rect.min + vec2(20.0, 1.0), text, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_reader_opens_and_closes_a_drop_down_list() {
        use egui_kittest::{
            Harness,
            kittest::{NodeT, Queryable},
        };
        let mut chosen = 1;
        let mut harness = Harness::new_ui(|ui| {
            pick(ui, "Sort by", &mut chosen, &[(1, "First"), (2, "Second")]);
        });
        for (action, open) in [(Action::Expand, true), (Action::Collapse, false)] {
            let list = harness.get_by_role(Role::ComboBox);
            assert_eq!(list.accesskit_node().data().is_expanded(), Some(!open));
            let (target_node, target_tree) = list.accesskit_node().locate();
            harness.event(egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action,
                    target_tree,
                    target_node,
                    data: None,
                },
            ));
            harness.run();
            assert_eq!(harness.query_by_label("Second").is_some(), open);
        }
    }

    #[test]
    fn a_screen_reader_opens_and_closes_an_expander() {
        use egui_kittest::{
            Harness,
            kittest::{NodeT, Queryable},
        };
        let mut harness = Harness::new_ui(|ui| {
            expander(ui, egui::Id::unique("more"), "More", |ui| {
                ui.label("Inside");
            });
        });
        for (action, open) in [(Action::Expand, true), (Action::Collapse, false)] {
            let button = harness.get_by_label("More");
            let (target_node, target_tree) = button.accesskit_node().locate();
            harness.event(egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action,
                    target_tree,
                    target_node,
                    data: None,
                },
            ));
            harness.run();
            assert_eq!(harness.query_by_label("Inside").is_some(), open);
        }
    }

    #[test]
    fn a_line_parts_pinned_rows_from_the_others() {
        let parted = Ranked::new(2, 4, false);
        let heights: Vec<f32> = parted.heights(4, 36.0).collect();
        assert_eq!(heights, [36.0, 36.0, 20.0, 36.0, 36.0]);
        let rows: Vec<_> = (0..5).map(|place| parted.at(place)).collect();
        assert_eq!(rows, [Some(0), Some(1), None, Some(2), Some(3)]);
        for row in 0..4 {
            assert_eq!(parted.at(parted.place(row)), Some(row));
        }
        // Without pins, without others, and where the others are left out.
        for (pinned, only) in [(0, false), (4, false), (2, true)] {
            let whole = Ranked::new(pinned, 4, only);
            assert_eq!(whole.heights(4, 36.0).count(), 4);
            assert_eq!((whole.at(3), whole.place(3)), (Some(3), 3));
        }
    }

    #[test]
    fn notes_without_room_move_to_the_hint() {
        use egui_kittest::kittest::Queryable;
        let shown = |width: f32| {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(vec2(width, 60.0))
                .build_ui(|ui| {
                    ui.horizontal(|ui| {
                        let note = |text: &str| (text.to_owned(), Color32::WHITE, "What it means");
                        heading_notes(ui, [note("12.5% unattributed"), note("2 pinned")]);
                    });
                });
            harness.run();
            harness
        };
        let wide = shown(400.0);
        assert!(wide.query_by_label("12.5% unattributed").is_some());
        assert!(wide.query_by_label("2 pinned").is_some());
        let mut narrow = shown(120.0);
        assert!(narrow.query_by_label("12.5% unattributed").is_none());
        narrow.get_by_label("2 pinned").hover();
        narrow.run_steps(60);
        narrow.get_by_label_contains("12.5% unattributed\nWhat");
    }

    #[test]
    fn a_marked_button_has_text_for_its_own_color() {
        for finish in crate::finishes::FINISHES.iter().filter(|finish| {
            finish.design.blocks.is_some() || finish.theme == crate::settings::Theme::Candy
        }) {
            let ctx = egui::Context::default();
            let look = theme::own_look(&ctx, finish);
            let mut output = ctx.run_ui(Default::default(), |ui| {
                theme::with_look(ui, finish, &look, |ui| {
                    picture_button(ui, "Ask AI", pictures::chat, [false, false, true]);
                });
            });
            output.textures_delta.clear();
            let shapes = || output.shapes.iter().map(|shape| &shape.shape);
            let fill = shapes().find_map(|shape| match shape {
                Shape::Rect(rect) => Some(rect.fill),
                _ => None,
            });
            let ink = shapes().find_map(|shape| match shape {
                Shape::Text(text) => text.override_text_color,
                _ => None,
            });
            if finish.theme == crate::settings::Theme::Candy {
                assert_eq!(fill, Some(finish.selected));
            }
            assert_eq!(ink, fill.map(theme::on), "{:?}", finish.theme);
        }
    }

    #[test]
    fn each_row_has_a_line_below_it() {
        let ctx = egui::Context::default();
        let table = Rect::from_min_size(pos2(10.0, 20.0), vec2(300.0, 90.0));
        let mut below = 0.0;
        let mut output = ctx.run_ui(Default::default(), |ui| {
            below = ui.spacing().item_spacing.y / 2.0;
            row_lines(ui, table, &[40.0, 60.0]);
        });
        output.textures_delta.clear();
        let lines = output.shapes.iter().filter_map(|shape| match &shape.shape {
            Shape::LineSegment { points, .. } => Some((points[0], points[1], shape.clip_rect)),
            _ => None,
        });
        let expected = [40.0, 60.0].map(|bottom| {
            let y = bottom + below;
            (pos2(10.0, y), pos2(310.0, y), table)
        });
        assert_eq!(lines.collect::<Vec<_>>(), expected);
    }

    #[test]
    fn scales_are_round_and_cover_the_peak() {
        assert_eq!(round_up(1.0), 1.0);
        assert_eq!(round_up(1.1), 2.0);
        assert_eq!(round_up(2.1e6), 5e6);
        assert_eq!(round_up(51_000.0), 100_000.0);
        for peak in [0.0, 1.0, 9_999.0, 123_456.0, 7.5e9] {
            assert!(Unit::Rate.axis_top(peak) >= peak);
        }
        assert_eq!(Unit::Percent.axis_top(3.0), 100.0);
    }
}
