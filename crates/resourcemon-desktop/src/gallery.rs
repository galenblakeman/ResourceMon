//! A window with a picture of every theme, to choose one from. The pictures are drawn from the themes themselves.

use std::sync::Arc;

use eframe::egui::{
    self, Align, Align2, Button, CentralPanel, Color32, Context, FontId, Frame, Key, Label, Layout,
    Margin, Modifiers, Painter, Panel, Rect, Response, RichText, ScrollArea, Sense, Shape, Stroke,
    StrokeKind, TextWrapMode, Ui, Vec2, ViewportId, WidgetInfo, accesskit::Role, pos2, vec2,
};
use resourcemon_monitor::Resource;

use crate::{
    chart, dialog,
    finishes::{FINISHES, Finish, Form, Frames, Lines},
    gauges, instruments,
    lang::tr,
    settings::{GaugeSide, GaugeWidth, Theme},
    theme::{self, Palette, lettering},
    widgets::{chip, tinted, told_to_close},
};

const SIZE: [f32; 2] = [700.0, 620.0];
const SMALLEST: [f32; 2] = [420.0, 340.0];
const GAP: f32 = 14.0;
/// The least width of a card. As many as fit are beside each other.
const CARD: f32 = 150.0;
const NAME: f32 = 26.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Light,
    Dark,
    Glass,
    Futuristic,
    Space,
    Retro,
}

impl Filter {
    /// System is both light and dark, and it is how to go back.
    fn shows(self, theme: Theme) -> bool {
        let finish = theme::finish(theme, true);
        match self {
            _ if theme == Theme::System => true,
            Self::All => true,
            Self::Light => finish.light,
            Self::Dark => !finish.light,
            Self::Glass => finish.glass.is_some(),
            Self::Futuristic => matches!(
                theme,
                Theme::EventHorizon
                    | Theme::QuantumColumns
                    | Theme::VectorCells
                    | Theme::PulseRibbons
                    | Theme::PolarVector
                    | Theme::Airlock
                    | Theme::Helix
                    | Theme::Lcars
                    | Theme::Orbital
                    | Theme::Photon
                    | Theme::Singularity
                    | Theme::Topograph
                    | Theme::Synapse
                    | Theme::Gravity
            ),
            Self::Space => matches!(
                theme,
                Theme::EventHorizon
                    | Theme::QuantumColumns
                    | Theme::VectorCells
                    | Theme::PulseRibbons
                    | Theme::Reactor
                    | Theme::Corona
                    | Theme::Orbital
                    | Theme::Singularity
                    | Theme::SolarStorm
                    | Theme::Gravity
            ),
            Self::Retro => matches!(
                theme,
                Theme::Studio84
                    | Theme::Forge
                    | Theme::Copper
                    | Theme::Lcars
                    | Theme::Phosphor
                    | Theme::PhosphorAmber
            ),
        }
    }
}

pub enum Outcome<T> {
    Chosen(T),
    Cancelled,
}

/// Below the pictures: what is chosen, and the buttons. Double clicks, Enter and Escape do the same as these.
pub fn footer<T>(ui: &mut Ui, chosen: T, [name, about, confirm]: [&str; 3]) -> Option<Outcome<T>> {
    let mut used = false;
    let mut cancelled = ui.input(|input| input.key_pressed(Key::Escape)) || ui.input(told_to_close);
    let palette = theme::palette(ui);
    let frame = Frame::new()
        .fill(palette.surface)
        .inner_margin(Margin::symmetric(20, 12));
    Panel::bottom("chosen")
        .resizable(false)
        .frame(frame)
        .show(ui, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let line = Stroke::new(1.0, palette.accent);
                let button = Button::new(confirm).stroke(line);
                let free = ui.memory(|memory| memory.focused().is_none());
                let enter =
                    free && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
                used = tinted(ui, |ui| ui.add(button)).clicked() || enter;
                cancelled |= tinted(ui, |ui| ui.button(tr("Cancel"))).clicked();
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add(Label::new(RichText::new(name).size(16.0)).truncate());
                    let about = RichText::new(about).weak();
                    ui.add(Label::new(about.size(12.0)).truncate());
                });
            });
        });
    if used {
        Some(Outcome::Chosen(chosen))
    } else {
        cancelled.then_some(Outcome::Cancelled)
    }
}

/// The cards of one window: as many beside each other as fit, each at least `least` wide. `draw` gets the width.
pub fn rows<T: Copy>(ui: &mut Ui, all: &[T], least: f32, mut draw: impl FnMut(&mut Ui, T, f32)) {
    // The focus is drawn around the cards.
    ui.add_space(4.0);
    ui.spacing_mut().item_spacing = vec2(GAP, GAP);
    let room = ui.available_width() - 8.0;
    let across = ((room + GAP) / (least + GAP)).floor().max(1.0);
    let width = (room + GAP) / across - GAP;
    for row in all.chunks(across as usize) {
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            for (index, one) in row.iter().enumerate() {
                // Else the focus is lost when a card comes into view, as only then what is in it counts.
                ui.push_id(index, |ui| draw(ui, *one, width));
            }
        });
    }
}

/// A picture to choose, with its name below.
pub struct Card<'a> {
    pub name: &'a str,
    pub selected: bool,
    pub in_use: bool,
}

impl Card<'_> {
    /// Makes room for it. Returns where the picture goes.
    pub fn place(&self, ui: &mut Ui, picture: Vec2, placed: &mut bool) -> (Rect, Response) {
        let size = picture + vec2(0.0, NAME);
        let (area, response) = ui.allocate_exact_size(size, Sense::click());
        let label = if self.in_use {
            format!("{}, {}", self.name, tr("In use"))
        } else {
            self.name.to_owned()
        };
        response
            .widget_info(|| WidgetInfo::selected(Role::RadioButton, true, self.selected, &label));
        if response.gained_focus() {
            response.scroll_to_me(None);
        }
        if self.selected && !*placed {
            response.scroll_to_me(Some(Align::Center));
            *placed = true;
        }
        (area.with_max_y(area.bottom() - NAME), response)
    }

    /// Draws the name, and the line around the picture.
    pub fn finish(&self, ui: &Ui, response: &Response, font: FontId) {
        let palette = theme::palette(ui);
        let area = response.rect;
        let place = area.with_max_y(area.bottom() - NAME);
        let painter = ui.painter();
        let line = if self.selected {
            Stroke::new(3.0, palette.accent)
        } else if response.hovered() {
            Stroke::new(1.0, palette.text)
        } else {
            Stroke::new(1.0, palette.border)
        };
        painter.rect_stroke(place, 0, line, StrokeKind::Outside);
        if response.has_focus() {
            let line = Stroke::new(1.0, palette.text);
            painter.rect_stroke(area.expand(4.0), 0, line, StrokeKind::Inside);
        }
        let mut right = area.right();
        if self.in_use {
            let at = pos2(right, area.bottom() - NAME / 2.0);
            let font = FontId::proportional(12.0);
            let color = palette.accent_text;
            right = painter
                .text(at, Align2::RIGHT_CENTER, tr("In use"), font, color)
                .left()
                - 6.0;
        }
        let name = self.name.to_owned();
        let mut name = egui::text::LayoutJob::simple_singleline(name, font, palette.text);
        name.wrap = egui::text::TextWrapping::truncate_at_width(right - area.left());
        let name = painter.layout_job(name);
        let top = area.bottom() - NAME / 2.0 - name.size().y / 2.0;
        painter.galley(pos2(area.left(), top), name, palette.text);
    }
}

type Look = (&'static Finish, Arc<Palette>);

pub struct Gallery {
    /// The theme that the app has now.
    pub in_use: Theme,
    chosen: Theme,
    filter: Filter,
    looks: Vec<Look>,
    /// Whether the chosen theme was brought into view.
    placed: bool,
    /// Whether the user has a chart palette, gauges or their position apart from the theme, so that a theme would not
    /// look like its picture.
    apart: bool,
    /// Whether to give those up for what the chosen theme has.
    pub reset: bool,
    /// On the button that chooses. Where that only changes a draft, it must not say that the theme is used.
    confirm: &'static str,
}

impl Gallery {
    pub fn new(
        ctx: &Context,
        in_use: Theme,
        chosen: Theme,
        apart: bool,
        confirm: &'static str,
    ) -> Self {
        let looks = FINISHES.iter();
        Self {
            in_use,
            chosen,
            filter: Filter::All,
            looks: looks
                .map(|finish| (finish, theme::own_look(ctx, finish)))
                .collect(),
            placed: false,
            apart,
            reset: false,
            confirm,
        }
    }

    pub fn id() -> ViewportId {
        ViewportId::from_hash_of("themes")
    }

    fn look(&self, theme: Theme, dark: bool) -> Look {
        let finish = theme::finish(theme, dark);
        let look = self.looks.iter().find(|(one, _)| one.theme == finish.theme);
        look.unwrap_or(&self.looks[0]).clone()
    }

    /// Shows the window in the colors of the chosen theme. The other windows keep theirs.
    pub fn show(&mut self, ctx: &Context) -> Option<Outcome<Theme>> {
        let title = tr("Choose a theme");
        dialog::show(ctx, Self::id(), title, SIZE, SMALLEST, |ui| {
            let dark = ui.ctx().system_theme() != Some(egui::Theme::Light);
            let (finish, palette) = self.look(self.chosen, dark);
            if theme::high_contrast(ui.ctx()) {
                return self.contents(ui, finish);
            }
            theme::with_look(ui, finish, &palette, |ui| self.contents(ui, finish))
        })
    }

    fn contents(&mut self, ui: &mut Ui, finish: &Finish) -> Option<Outcome<Theme>> {
        let (name, about) = (self.chosen.name(), describe(self.chosen, finish));
        let texts = [&*name, &*about, self.confirm];
        let mut outcome = footer(ui, self.chosen, texts);
        let palette = theme::palette(ui);
        let frame = Frame::new()
            .fill(palette.surface)
            .inner_margin(Margin::symmetric(20, 12));
        Panel::top("filters")
            .resizable(false)
            .show_separator_line(false)
            .frame(frame)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    // A chip that does not fit goes to the next line whole.
                    ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);
                    for (filter, name) in [
                        (Filter::All, tr("All")),
                        (Filter::Light, tr("Light")),
                        (Filter::Dark, tr("Dark")),
                        (Filter::Glass, tr("Glass")),
                        (Filter::Futuristic, tr("Futuristic")),
                        (Filter::Space, tr("Space")),
                        (Filter::Retro, tr("Retro")),
                    ] {
                        // Without the blur these are dark themes like the others.
                        if filter == Filter::Glass && !theme::glass_supported() {
                            continue;
                        }
                        if chip(ui, name, self.filter == filter).clicked() {
                            self.filter = filter;
                        }
                    }
                });
                if self.apart {
                    let with = tr("With its chart palette and gauges");
                    ui.checkbox(&mut self.reset, with);
                }
            });
        let frame = Frame::new()
            .fill(palette.surface)
            .inner_margin(Margin::symmetric(20, 4));
        CentralPanel::default().frame(frame).show(ui, |ui| {
            ScrollArea::vertical()
                .id_salt(self.filter as u8)
                .auto_shrink(false)
                .show(ui, |ui| {
                    let themes = Theme::listed().into_iter();
                    let themes: Vec<Theme> =
                        themes.filter(|theme| self.filter.shows(*theme)).collect();
                    rows(ui, &themes, CARD, |ui, theme, width| {
                        if self.card(ui, theme, width) {
                            outcome = Some(Outcome::Chosen(theme));
                        }
                    });
                });
        });
        outcome
    }

    /// Returns whether it was clicked twice, which chooses and closes.
    fn card(&mut self, ui: &mut Ui, theme: Theme, width: f32) -> bool {
        let name = theme.name();
        let card = Card {
            name: &name,
            selected: self.chosen == theme,
            in_use: self.in_use == theme,
        };
        let size = vec2(width, (width * 0.68).round());
        let (place, response) = card.place(ui, size, &mut self.placed);
        if response.clicked() {
            self.chosen = theme;
        }
        if !ui.is_rect_visible(response.rect) {
            return false;
        }
        if theme == Theme::System {
            // Half of each of the two that it chooses from.
            let middle = place.center().x;
            for (dark, half) in [
                (false, place.with_max_x(middle)),
                (true, place.with_min_x(middle)),
            ] {
                let (finish, look) = self.look(theme, dark);
                let clip = half.intersect(ui.clip_rect());
                picture(&ui.painter().with_clip_rect(clip), place, finish, &look);
            }
        } else {
            let (finish, look) = self.look(theme, true);
            let clip = place.intersect(ui.clip_rect());
            picture(&ui.painter().with_clip_rect(clip), place, finish, &look);
        }
        let font = lettering(theme::finish(theme, true).design.display, 13.0);
        card.finish(ui, &response, font);
        response.double_clicked()
    }
}

/// What comes with a theme, in one line.
fn describe(theme: Theme, finish: &Finish) -> String {
    if theme == Theme::System {
        return tr("Light or dark, as the system is.").into();
    }
    let light = if finish.light {
        tr("Light")
    } else {
        tr("Dark")
    };
    let mut parts = vec![light.to_owned()];
    let glass = finish.glass.as_ref().filter(|_| theme::glass_supported());
    parts.extend(glass.map(|_| tr("Glass").into()));
    let gauges = tr(finish.design.gauges.name());
    parts.push(format!("{}: {gauges}", tr("Gauges")));
    let side = finish.design.arrangement.side;
    parts.extend((side != GaugeSide::Top).then(|| tr(side.name()).into()));
    let palette = theme::palette_name_of(finish);
    parts.push(format!("{}: {palette}", tr("Chart palette")));
    parts.join(" · ")
}

/// Draws the main window in small, with made-up readings.
fn picture(painter: &Painter, area: Rect, finish: &Finish, palette: &Palette) {
    const LEVELS: [(Resource, [f32; 2]); 3] = [
        (Resource::Cpu, [0.42, 0.7]),
        (Resource::Memory, [0.61, 0.66]),
        (Resource::Gpu, [0.18, 0.45]),
    ];
    let palette = &palette.framed(area);
    let design = &finish.design;
    let part = |area: Rect, from: f32, to: f32| {
        let at = |part: f32| area.top() + area.height() * part;
        Rect::from_x_y_ranges(area.x_range(), at(from)..=at(to))
    };
    // Stands for text.
    let bar = |left: f32, y: f32, width: f32, color: Color32| {
        let bar = Rect::from_min_size(pos2(left, y - 1.0), vec2(width, 2.0));
        painter.rect_filled(bar, 0, color);
    };
    painter.rect_filled(area, 0, palette.background);
    palette.paint_glow(painter, area);
    palette.paint_pattern(painter, area);

    let title = part(area, 0.0, 0.08);
    palette.paint_title(painter, title);
    bar(area.left() + 5.0, title.center().y, 26.0, palette.text);
    for index in 0..3_u8 {
        let x = area.right() - 5.0 - 6.0 * f32::from(index);
        painter.circle_filled(pos2(x, title.center().y), 1.2, palette.title_weak);
    }

    let mut rest = part(area, 0.08, 1.0);
    if let Some(colors) = design.blocks.filter(|_| design.frames == Frames::Rail) {
        let rail = rest.with_max_x(rest.left() + 14.0);
        for (index, color) in (0_u8..).zip(colors) {
            let from = f32::from(index) / 4.0;
            let block = part(rail, from, from + 0.25);
            painter.rect_filled(block.with_max_y(block.bottom() - 1.5), 0, color);
        }
        rest.min.x = rail.right() + 2.0;
    }

    // Three gauges, and the part of the height from which on the chart and the lists have which part of it.
    let third = rest.width() / 3.0;
    let thirds = |strip: Rect| {
        [0.0, 1.0, 2.0].map(|index| {
            let left = strip.left() + third * index;
            strip.with_min_x(left).with_max_x(left + third)
        })
    };
    let stacked = |rest: Rect| [0.02, 0.34, 0.66].map(|from| part(rest, from, from + 0.32));
    let arrangement = design.arrangement;
    let (cells, from, high) = match arrangement.side {
        GaugeSide::Left | GaugeSide::Right => {
            let (left, right) = if arrangement.side == GaugeSide::Left {
                rest.split_left_right_at_x(rest.left() + third)
            } else {
                rest.split_left_right_at_x(rest.right() - third)
            };
            let gauges = if arrangement.side == GaugeSide::Left {
                rest = right;
                left
            } else {
                rest = left;
                right
            };
            (stacked(gauges), 0.0, 1.0)
        }
        GaugeSide::Both => {
            let wide = third * 0.8;
            let [first, second, _] = stacked(rest.with_max_x(rest.left() + wide));
            let [other, ..] = stacked(rest.with_min_x(rest.right() - wide));
            rest = rest.shrink2(vec2(wide, 0.0));
            ([first, second, other], 0.0, 1.0)
        }
        GaugeSide::Bottom => (thirds(part(rest, 0.65, 0.99)), 0.0, 0.62),
        _ if arrangement.first == GaugeWidth::Row => {
            let [left, middle, _] = thirds(part(rest, 0.27, 0.51));
            let half = left.right() + third / 2.0;
            let cells = [
                part(rest, 0.02, 0.26),
                left.with_max_x(half),
                middle.with_min_x(half).with_max_x(rest.right()),
            ];
            (cells, 0.53, 0.47)
        }
        _ => (thirds(part(rest, 0.02, 0.36)), 0.38, 0.62),
    };
    for ((resource, levels), cell) in LEVELS.into_iter().zip(cells) {
        let color = palette.readout.of(resource);
        gauges::small(painter, cell.shrink(3.0), design, palette, color, levels);
    }

    // Parts of a picture with its gauges at the top.
    let part = |area: Rect, top: f32, bottom: f32| {
        let at = |place: f32| from + (place - 0.38) / 0.62 * high;
        part(area, at(top), at(bottom))
    };
    let header = part(rest, 0.38, 0.47);
    painter.add(palette.header_shape(header));
    let line = Stroke::new(1.0, palette.border);
    painter.hline(header.x_range(), header.top(), line);
    bar(header.left() + 5.0, header.center().y, 18.0, palette.text);
    for (index, chosen) in [(0_u8, false), (1, true)] {
        let right = header.right() - 5.0 - 15.0 * f32::from(index);
        let button = Rect::from_x_y_ranges(right - 12.0..=right, header.y_range()).shrink(1.0);
        let fill = match design.blocks {
            _ if chosen => palette.segment,
            Some([color, ..]) => color,
            None => palette.control,
        };
        painter.rect(
            button,
            palette.corners(4),
            fill,
            Stroke::NONE,
            StrokeKind::Inside,
        );
    }

    let plot = part(rest, 0.47, 0.74);
    let screen = palette.chart_surface();
    painter.rect_filled(plot, 0, screen.card);
    palette.paint_screen(painter, plot);
    painter.hline(plot.x_range(), plot.bottom(), line);
    if let Some(view) = instruments::View::of(palette) {
        view.preview(painter, plot.shrink(2.0), screen);
    } else {
        for (index, (resource, [level, _])) in (0_u8..).zip(LEVELS) {
            lines(painter, plot.shrink(2.0), design.lines, level, index)
                .into_iter()
                .for_each(|(points, width, faint)| {
                    let color = screen.chart.of(resource).gamma_multiply(faint);
                    painter.add(Shape::line(points, Stroke::new(width, color)));
                });
        }
    }

    for index in 0..3_u8 {
        let from = 0.76 + 0.08 * f32::from(index);
        let row = part(rest, from, from + 0.075);
        let (text, weak) = if index == 0 {
            painter.rect_filled(row, 0, palette.selected);
            (palette.selected_text, palette.selected_text)
        } else {
            painter.hline(row.x_range(), row.bottom(), line);
            (palette.text, palette.weak)
        };
        let y = row.center().y;
        bar(row.left() + 5.0, y, 30.0 - 6.0 * f32::from(index), text);
        for column in 0..3_u8 {
            bar(row.right() - 14.0 - 17.0 * f32::from(column), y, 9.0, weak);
        }
    }
}

/// One line of the chart: its points, and how wide and how strong to draw them, the glow first.
fn lines(
    painter: &Painter,
    area: Rect,
    style: Lines,
    level: f32,
    index: u8,
) -> Vec<(Vec<egui::Pos2>, f32, f32)> {
    const POINTS: u8 = 24;
    let points = (0..=POINTS).map(|step| {
        let at = f32::from(step) / f32::from(POINTS);
        let phase = f32::from(index) * 2.1;
        let wave = 0.13 * (at * 15.0 + phase).sin() + 0.07 * (at * 41.0 + phase).sin();
        let up = (level + wave).clamp(0.02, 0.98);
        pos2(
            area.left() + area.width() * at,
            area.bottom() - area.height() * up,
        )
    });
    let mut points: Vec<_> = points.collect();
    if style.form == Form::Steps {
        points = chart::steps(&points);
        // Between pixels, level lines would look faint.
        for point in &mut points {
            point.y = painter.round_to_pixel_center(point.y);
        }
    }
    let mut lines = Vec::new();
    if style.glow {
        lines.push((points.clone(), 4.0, 0.2));
    }
    lines.push((points, 1.2, 1.0));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_filter_shows_system_and_what_it_says() {
        let shown = |filter: Filter| Theme::ALL.into_iter().filter(move |one| filter.shows(*one));
        assert_eq!(shown(Filter::All).count(), Theme::ALL.len());
        let parted = shown(Filter::Light).count() + shown(Filter::Dark).count();
        // System is in both.
        assert_eq!(parted, Theme::ALL.len() + 1);
        let glass: Vec<Theme> = shown(Filter::Glass).collect();
        let expected = [
            Theme::System,
            Theme::Crystal,
            Theme::Prism,
            Theme::Sapphire,
            Theme::Slate,
        ];
        assert_eq!(glass, expected);
        // Each theme with a design of its own is in one of these.
        let own = Theme::ALL
            .into_iter()
            .skip_while(|one| *one != Theme::Orbital);
        for theme in own {
            let styles = [Filter::Futuristic, Filter::Space, Filter::Retro];
            assert!(styles.iter().any(|one| one.shows(theme)), "{theme:?}");
        }
    }
}
