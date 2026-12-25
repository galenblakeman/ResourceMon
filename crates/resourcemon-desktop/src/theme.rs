//! Colors and spacing for each theme, and the translucent window behind Slate.

use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Id, Shadow, Stroke, Style, TextStyle, Theme,
    Vec2, Visuals,
};

use crate::settings;

#[derive(Clone, Copy)]
pub struct Palette {
    pub background: Color32,
    pub navigation: Color32,
    pub card: Color32,
    control: Color32,
    pub border: Color32,
    pub text: Color32,
    pub weak: Color32,
    /// Meters without a resource, and keyboard focus.
    pub accent: Color32,
    pub cpu: Color32,
    pub memory: Color32,
    pub gpu: Color32,
    pub disk: Color32,
    pub network: Color32,
    /// The empty part of a gauge.
    pub track: Color32,
    /// Read and receive.
    pub inward: Color32,
    /// Write and transmit. Checked to stay distinct from `inward` for color-blind viewers in both themes.
    pub outward: Color32,
    pub critical: Color32,
    hover: Color32,
    selected: Color32,
    selected_text: Color32,
}

const LIGHT: Palette = Palette {
    background: Color32::from_rgb(0xF3, 0xF5, 0xF7),
    navigation: Color32::WHITE,
    card: Color32::WHITE,
    control: Color32::WHITE,
    border: Color32::from_rgb(0xDD, 0xE1, 0xE6),
    text: Color32::from_rgb(0x19, 0x1E, 0x24),
    weak: Color32::from_rgb(0x5B, 0x65, 0x70),
    accent: Color32::from_rgb(0x25, 0x7D, 0xE0),
    cpu: Color32::from_rgb(0x25, 0x7D, 0xE0),
    memory: Color32::from_rgb(0x25, 0x7D, 0xE0),
    gpu: Color32::from_rgb(0x25, 0x7D, 0xE0),
    disk: Color32::from_rgb(0x25, 0x7D, 0xE0),
    network: Color32::from_rgb(0x25, 0x7D, 0xE0),
    track: Color32::from_rgb(0xDD, 0xE1, 0xE6),
    inward: Color32::from_rgb(0x00, 0xB8, 0x94),
    outward: Color32::from_rgb(0xF4, 0x72, 0x30),
    critical: Color32::from_rgb(0xC4, 0x2B, 0x2C),
    hover: Color32::from_rgb(0xE8, 0xEC, 0xF0),
    selected: Color32::from_rgb(0xD6, 0xE6, 0xFA),
    selected_text: Color32::from_rgb(0x19, 0x1E, 0x24),
};

const DARK: Palette = Palette {
    background: Color32::from_rgb(0x12, 0x15, 0x19),
    navigation: Color32::from_rgb(0x1B, 0x1F, 0x24),
    card: Color32::from_rgb(0x1B, 0x1F, 0x24),
    control: Color32::from_rgb(0x1B, 0x1F, 0x24),
    border: Color32::from_rgb(0x2C, 0x32, 0x3A),
    text: Color32::from_rgb(0xE6, 0xEA, 0xEE),
    weak: Color32::from_rgb(0x99, 0xA3, 0xAE),
    accent: Color32::from_rgb(0x33, 0x8C, 0xED),
    cpu: Color32::from_rgb(0x33, 0x8C, 0xED),
    memory: Color32::from_rgb(0x33, 0x8C, 0xED),
    gpu: Color32::from_rgb(0x33, 0x8C, 0xED),
    disk: Color32::from_rgb(0x33, 0x8C, 0xED),
    network: Color32::from_rgb(0x33, 0x8C, 0xED),
    track: Color32::from_rgb(0x2C, 0x32, 0x3A),
    inward: Color32::from_rgb(0x00, 0xA8, 0x88),
    outward: Color32::from_rgb(0xE7, 0x66, 0x24),
    critical: Color32::from_rgb(0xF0, 0x6A, 0x6B),
    hover: Color32::from_rgb(0x25, 0x2B, 0x32),
    selected: Color32::from_rgb(0x1E, 0x3A, 0x5C),
    selected_text: Color32::from_rgb(0xE6, 0xEA, 0xEE),
};

/// WinMon's Slate finish and Ocean chart palette, from its `ThemeFinishes.cs` and `ChartPalettes.cs`.
const SLATE: Palette = Palette {
    background: Color32::from_rgb(0x2B, 0x3A, 0x48),
    navigation: Color32::from_rgb(0x52, 0x68, 0x78),
    card: Color32::from_rgb(0x11, 0x1A, 0x23),
    control: Color32::from_rgb(0x3D, 0x50, 0x61),
    border: Color32::from_rgb(0x64, 0x79, 0x86),
    text: Color32::from_rgb(0xF1, 0xF6, 0xF9),
    weak: Color32::from_rgb(0xCA, 0xD6, 0xDD),
    accent: Color32::from_rgb(0xB6, 0xCA, 0xD7),
    cpu: Color32::from_rgb(0x55, 0xCF, 0xFF),
    memory: Color32::from_rgb(0xB0, 0xA0, 0xFF),
    gpu: Color32::from_rgb(0x60, 0xE0, 0xBD),
    disk: Color32::from_rgb(0xFF, 0xAE, 0x70),
    network: Color32::from_rgb(0xFF, 0x89, 0xB5),
    track: Color32::from_rgb(0x71, 0x85, 0x91),
    // WinMon draws one line per device, so it has no colors for directions. These two are Ocean's most distinct.
    inward: Color32::from_rgb(0x55, 0xCF, 0xFF),
    outward: Color32::from_rgb(0xFF, 0xAE, 0x70),
    critical: Color32::from_rgb(0xFF, 0x9A, 0x9A),
    hover: Color32::from_rgb(0x4D, 0x63, 0x74),
    selected: Color32::from_rgb(0x56, 0x76, 0x8C),
    selected_text: Color32::WHITE,
};

/// With WinMon's opacities. Charts and process data keep a solid surface.
const SLATE_GLASS: Palette = Palette {
    background: translucent(SLATE.background, 210),
    navigation: translucent(SLATE.navigation, 190),
    ..SLATE
};

const fn translucent(color: Color32, opacity: u8) -> Color32 {
    const fn scale(channel: u8, opacity: u8) -> u8 {
        (channel as u16 * opacity as u16 / 255) as u8
    }
    Color32::from_rgba_premultiplied(
        scale(color.r(), opacity),
        scale(color.g(), opacity),
        scale(color.b(), opacity),
        opacity,
    )
}

pub fn palette(ui: &egui::Ui) -> &'static Palette {
    let named: Option<Option<&'static Palette>> = ui.data(|data| data.get_temp(Id::NULL));
    match named.flatten() {
        Some(palette) => palette,
        None if ui.visuals().dark_mode => &DARK,
        None => &LIGHT,
    }
}

/// Whether Windows can blur what is behind a window: from Windows 11 version 22H2.
pub fn glass_supported() -> bool {
    resourcemon_collectors::windows_build().is_some_and(|build| build >= 22_621)
}

/// Sets what Windows draws behind the window and its title.
#[cfg(windows)]
pub fn set_backdrop(window: &winit::window::Window, theme: settings::Theme) {
    use winit::platform::windows::{BackdropType, Color, WindowExtWindows};
    if theme == settings::Theme::Slate {
        let [red, green, blue, _] = SLATE.text.to_array();
        window.set_system_backdrop(BackdropType::TransientWindow);
        window.set_title_text_color(Color::from_rgb(red, green, blue));
    } else {
        window.set_system_backdrop(BackdropType::None);
        window.set_title_text_color(Color::SYSTEM_DEFAULT);
    }
}

/// The largest number on a page or card.
pub fn figure() -> TextStyle {
    TextStyle::Name("figure".into())
}

pub fn install(ctx: &egui::Context, theme: settings::Theme, glass: bool) {
    ctx.style_mut_of(Theme::Light, |style| apply(style, &LIGHT, Visuals::light()));
    select(ctx, theme, glass);
}

pub fn select(ctx: &egui::Context, theme: settings::Theme, glass: bool) {
    let named = match theme {
        settings::Theme::Slate if glass => Some(&SLATE_GLASS),
        settings::Theme::Slate => Some(&SLATE),
        _ => None,
    };
    ctx.data_mut(|data| data.insert_temp::<Option<&'static Palette>>(Id::NULL, named));
    let dark = named.unwrap_or(&DARK);
    ctx.style_mut_of(Theme::Dark, |style| apply(style, dark, Visuals::dark()));
    ctx.set_theme(match theme {
        settings::Theme::System => egui::ThemePreference::System,
        settings::Theme::Light => egui::ThemePreference::Light,
        settings::Theme::Dark | settings::Theme::Slate => egui::ThemePreference::Dark,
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
    visuals.window_fill = palette.control;
    visuals.window_stroke = Stroke::new(1.0, palette.border);
    visuals.window_corner_radius = radius;
    visuals.menu_corner_radius = radius;
    visuals.window_shadow = Shadow::NONE;
    visuals.extreme_bg_color = palette.card;
    visuals.faint_bg_color = palette.background;
    visuals.weak_text_color = Some(palette.weak);
    visuals.error_fg_color = palette.critical;
    visuals.selection.bg_fill = palette.selected;
    visuals.selection.stroke = Stroke::new(1.0, palette.selected_text);
    let widgets = &mut visuals.widgets;
    for (widget, fill) in [
        (&mut widgets.noninteractive, palette.control),
        (&mut widgets.inactive, palette.control),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(one: Color32, other: Color32) -> f32 {
        let luminance = |color: Color32| {
            let [red, green, blue, _] = egui::Rgba::from(color).to_array();
            0.2126 * red + 0.7152 * green + 0.0722 * blue + 0.05
        };
        let (one, other) = (luminance(one), luminance(other));
        one.max(other) / one.min(other)
    }

    #[test]
    fn text_is_readable_in_every_theme_and_over_any_window() {
        for palette in [&LIGHT, &DARK, &SLATE, &SLATE_GLASS] {
            // Dark Acrylic turns a white window behind it into about this gray, and a black one into about 0x33.
            for behind in [0x33, 0x92].map(Color32::from_gray) {
                let [background, navigation] =
                    [palette.background, palette.navigation].map(|glass| behind.blend(glass));
                for (text, surface, least) in [
                    (palette.text, background, 4.5),
                    (palette.weak, background, 4.5),
                    (palette.text, navigation, 4.5),
                    (palette.selected_text, palette.selected, 4.5),
                    (palette.text, palette.control, 4.5),
                    (palette.text, palette.card, 4.5),
                    (palette.weak, palette.card, 4.5),
                    (palette.critical, background, 3.0),
                ] {
                    let ratio = contrast(text, surface);
                    assert!(ratio >= least, "{text:?} on {surface:?}: {ratio:.2}");
                }
            }
        }
        // Gauges write their values in the color of the resource.
        for color in [
            SLATE.cpu,
            SLATE.memory,
            SLATE.gpu,
            SLATE.disk,
            SLATE.network,
        ] {
            for behind in [0x33, 0x92].map(Color32::from_gray) {
                let ratio = contrast(color, behind.blend(SLATE_GLASS.background));
                assert!(ratio >= 3.0, "{color:?}: {ratio:.2}");
            }
        }
    }
}
