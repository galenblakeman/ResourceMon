//! Colors and spacing for the light and dark themes.

use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Shadow, Stroke, Style, TextStyle, Theme, Vec2,
    Visuals,
};

use crate::settings;

pub struct Palette {
    pub background: Color32,
    pub card: Color32,
    pub border: Color32,
    pub text: Color32,
    pub weak: Color32,
    /// Charts with one series. The title says what it is, so the color does not have to.
    pub accent: Color32,
    /// Read and receive.
    pub inward: Color32,
    /// Write and transmit. Checked to stay distinct from `inward` for color-blind viewers in both themes.
    pub outward: Color32,
    pub critical: Color32,
    hover: Color32,
    selected: Color32,
}

const LIGHT: Palette = Palette {
    background: Color32::from_rgb(0xF3, 0xF5, 0xF7),
    card: Color32::WHITE,
    border: Color32::from_rgb(0xDD, 0xE1, 0xE6),
    text: Color32::from_rgb(0x19, 0x1E, 0x24),
    weak: Color32::from_rgb(0x5B, 0x65, 0x70),
    accent: Color32::from_rgb(0x25, 0x7D, 0xE0),
    inward: Color32::from_rgb(0x00, 0xB8, 0x94),
    outward: Color32::from_rgb(0xF4, 0x72, 0x30),
    critical: Color32::from_rgb(0xC4, 0x2B, 0x2C),
    hover: Color32::from_rgb(0xE8, 0xEC, 0xF0),
    selected: Color32::from_rgb(0xD6, 0xE6, 0xFA),
};

const DARK: Palette = Palette {
    background: Color32::from_rgb(0x12, 0x15, 0x19),
    card: Color32::from_rgb(0x1B, 0x1F, 0x24),
    border: Color32::from_rgb(0x2C, 0x32, 0x3A),
    text: Color32::from_rgb(0xE6, 0xEA, 0xEE),
    weak: Color32::from_rgb(0x99, 0xA3, 0xAE),
    accent: Color32::from_rgb(0x33, 0x8C, 0xED),
    inward: Color32::from_rgb(0x00, 0xA8, 0x88),
    outward: Color32::from_rgb(0xE7, 0x66, 0x24),
    critical: Color32::from_rgb(0xF0, 0x6A, 0x6B),
    hover: Color32::from_rgb(0x25, 0x2B, 0x32),
    selected: Color32::from_rgb(0x1E, 0x3A, 0x5C),
};

pub fn palette(ui: &egui::Ui) -> &'static Palette {
    if ui.visuals().dark_mode {
        &DARK
    } else {
        &LIGHT
    }
}

/// The largest number on a page or card.
pub fn figure() -> TextStyle {
    TextStyle::Name("figure".into())
}

pub fn install(ctx: &egui::Context, theme: settings::Theme) {
    ctx.style_mut_of(Theme::Light, |style| apply(style, &LIGHT, Visuals::light()));
    ctx.style_mut_of(Theme::Dark, |style| apply(style, &DARK, Visuals::dark()));
    select(ctx, theme);
}

pub fn select(ctx: &egui::Context, theme: settings::Theme) {
    ctx.set_theme(match theme {
        settings::Theme::System => egui::ThemePreference::System,
        settings::Theme::Light => egui::ThemePreference::Light,
        settings::Theme::Dark => egui::ThemePreference::Dark,
    });
}

fn apply(style: &mut Style, palette: &Palette, mut visuals: Visuals) {
    let font = |size| FontId::new(size, FontFamily::Proportional);
    style.text_styles = [
        (TextStyle::Small, font(12.0)),
        (TextStyle::Body, font(14.0)),
        (TextStyle::Button, font(14.0)),
        (TextStyle::Heading, font(22.0)),
        (figure(), font(26.0)),
        (
            TextStyle::Monospace,
            FontId::new(13.0, FontFamily::Monospace),
        ),
    ]
    .into();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 6.0);
    style.spacing.interact_size.y = 28.0;

    let radius = CornerRadius::same(6);
    visuals.panel_fill = palette.background;
    visuals.window_fill = palette.card;
    visuals.window_stroke = Stroke::new(1.0, palette.border);
    visuals.window_corner_radius = radius;
    visuals.menu_corner_radius = radius;
    visuals.window_shadow = Shadow::NONE;
    visuals.extreme_bg_color = palette.card;
    visuals.faint_bg_color = palette.background;
    visuals.weak_text_color = Some(palette.weak);
    visuals.error_fg_color = palette.critical;
    visuals.selection.bg_fill = palette.selected;
    visuals.selection.stroke = Stroke::new(1.0, palette.text);
    let widgets = &mut visuals.widgets;
    for (widget, fill) in [
        (&mut widgets.noninteractive, palette.card),
        (&mut widgets.inactive, palette.card),
        (&mut widgets.hovered, palette.hover),
        (&mut widgets.active, palette.selected),
        (&mut widgets.open, palette.hover),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::new(1.0, palette.border);
        widget.fg_stroke = Stroke::new(1.0, palette.text);
        widget.corner_radius = radius;
        widget.expansion = 0.0;
    }
    // Keyboard focus must be easy to see.
    widgets.hovered.bg_stroke = Stroke::new(1.0, palette.weak);
    widgets.active.bg_stroke = Stroke::new(1.5, palette.accent);
    style.visuals = visuals;
}
