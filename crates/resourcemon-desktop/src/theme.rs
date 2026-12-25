//! Turns a theme and a chart palette into colors for the interface.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Id,
    Mesh, Painter, Pos2, Rect, Rgba, Shadow, Stroke, Style, TextStyle, TextureHandle,
    TextureOptions, TextureWrapMode, Theme, Vec2, Visuals, pos2,
};

use crate::{
    finishes::{Colors, DARK, FINISHES, Finish, LIGHT, PALETTES, Texture},
    settings::{self, ChartPalette},
};

/// One color for each resource.
#[derive(Debug, Clone, Copy, Default)]
pub struct Resources {
    pub cpu: Color32,
    pub memory: Color32,
    pub disk: Color32,
    pub second_disk: Color32,
    pub network: Color32,
    pub gpu: Color32,
}

#[derive(Clone, Default)]
pub struct Palette {
    pub background: Color32,
    pub header: Color32,
    /// The middle of the reflection across a header.
    sheen: Option<Color32>,
    /// The lines of brushed metal.
    grain: Option<TextureHandle>,
    pub card: Color32,
    control: Color32,
    pub border: Color32,
    pub text: Color32,
    pub weak: Color32,
    /// Keyboard focus and the sort arrow.
    pub accent: Color32,
    /// Light or dark enough for text, on the background and on cards.
    pub readout: Resources,
    /// For lines and bars on cards, which need less contrast and so stay closer to the chart palette.
    pub chart: Resources,
    /// The empty part of a gauge.
    pub track: Color32,
    pub critical: Color32,
    hover: Color32,
    selected: Color32,
    selected_text: Color32,
}

impl Palette {
    pub fn new(finish: &Finish, palette: ChartPalette, glass: bool) -> Self {
        let light = finish.light;
        let glass = finish.glass.as_ref().filter(|_| glass);
        let see_through = |color, opacity: Option<u8>| match opacity {
            Some(opacity) => translucent(color, opacity),
            None => color,
        };
        let header = |color| see_through(color, glass.map(|glass| glass.header));
        let colors = colors(finish, palette);
        let colors = if light { colors.light } else { colors.dark };
        let resources = |surfaces: &[(Color32, f32)]| {
            let [cpu, memory, disk, network, gpu, second_disk] =
                colors.map(|color| readable(color, surfaces, light));
            Resources {
                cpu,
                memory,
                disk,
                second_disk,
                network,
                gpu,
            }
        };
        let readout = resources(&[(finish.surface, 4.75), (finish.plot, 3.5)]);
        let red = if light { 0xC4_2B_2C } else { 0xF0_6A_6B_u32 }.to_be_bytes();
        let red = Color32::from_rgb(red[1], red[2], red[3]);
        Self {
            background: see_through(finish.surface, glass.map(|glass| glass.surface)),
            header: header(finish.header),
            sheen: sheen(finish).map(header),
            grain: None,
            card: finish.plot,
            control: finish.raised,
            border: finish.line,
            text: finish.text,
            weak: finish.muted,
            accent: finish.accent.unwrap_or(readout.cpu),
            readout,
            chart: resources(&[(finish.plot, 3.5)]),
            track: finish.track,
            critical: readable(red, &[(finish.surface, 4.75), (finish.plot, 4.75)], light),
            hover: finish.raised.lerp_to_gamma(finish.text, 0.08),
            selected: finish.selected,
            selected_text: finish.selected_text,
        }
    }

    /// Fills an area the way WinMon fills its section headers.
    pub fn paint_header(&self, painter: &Painter, area: Rect) {
        let Some(sheen) = self.sheen else {
            painter.rect_filled(area, 0, self.header);
            return;
        };
        // Metal reflects from top to bottom, glass from side to side.
        let brushed = self.grain.is_some();
        let mut mesh = Mesh::default();
        for (step, color) in [(0.0, self.header), (0.5, sheen), (1.0, self.header)] {
            for side in [0.0, 1.0] {
                let (x, y) = if brushed { (side, step) } else { (step, side) };
                mesh.colored_vertex(area.min + area.size() * Vec2::new(x, y), color);
            }
        }
        for corner in [0, 2] {
            mesh.add_triangle(corner, corner + 1, corner + 2);
            mesh.add_triangle(corner + 1, corner + 2, corner + 3);
        }
        painter.add(mesh);
        self.paint_grain(painter, area);
    }

    pub fn paint_grain(&self, painter: &Painter, area: Rect) {
        if let Some(grain) = &self.grain {
            let repeats = area.height() / GRAIN_HEIGHT as f32;
            let part = Rect::from_min_max(Pos2::ZERO, pos2(1.0, repeats));
            painter.image(grain.id(), area, part, Color32::WHITE);
        }
    }
}

/// WinMon's reflection. Page names cross it here, so it is dimmed where they would be hard to read.
fn sheen(finish: &Finish) -> Option<Color32> {
    let strength = match finish.texture {
        Texture::Plain => return None,
        Texture::Brushed => 1.0 / 5.0,
        Texture::Sheen => 1.0 / 3.0,
    };
    (0..=20_u8)
        .rev()
        .map(|step| {
            let part = strength * f32::from(step) / 20.0;
            finish.header.lerp_to_gamma(finish.highlight, part)
        })
        .find(|color| contrast(finish.text, *color) >= 4.6)
}

/// The palette a theme uses when `palette` is "Match theme", or the chosen one.
fn colors(finish: &Finish, palette: ChartPalette) -> &'static Colors {
    let name = match palette {
        ChartPalette::Theme => finish.palette,
        named => named,
    };
    PALETTES
        .iter()
        .find(|colors| colors.palette == name)
        .unwrap_or(&PALETTES[0])
}

/// The six colors to show beside a palette's name.
pub fn swatches(ui: &egui::Ui, theme: settings::Theme, palette: ChartPalette) -> [Color32; 6] {
    let finish = finish(theme, ui.visuals().dark_mode);
    let colors = colors(finish, palette);
    let colors = if finish.light {
        colors.light
    } else {
        colors.dark
    };
    colors.map(|color| readable(color, &[(finish.plot, 3.5)], finish.light))
}

const GRAIN_HEIGHT: usize = 16;

/// WinMon's fine lines: every 1.4 points, a third of them light and the rest dark.
fn grain(light: bool) -> ColorImage {
    let mut pixels = vec![Color32::TRANSPARENT; GRAIN_HEIGHT];
    for line in 0..11_u8 {
        let bright = line % 3 == 0;
        let opacity = match (bright, light) {
            (true, true) => 18.0,
            (true, false) => 15.0,
            (false, true) => 14.0,
            (false, false) => 12.0,
        };
        // Lines are thinner than a pixel, so they are fainter instead.
        let width = if line % 4 == 0 { 0.4 } else { 0.25 };
        let opacity = f32::round(opacity * width) as u8;
        let level = if bright { opacity } else { 0 };
        let row = (0.55 + f32::from(line) * 1.4) as usize;
        pixels[row] = Color32::from_rgba_premultiplied(level, level, level, opacity);
    }
    ColorImage::new([1, GRAIN_HEIGHT], pixels)
}

fn translucent(color: Color32, opacity: u8) -> Color32 {
    let [red, green, blue, _] = color.to_array();
    Color32::from_rgba_unmultiplied(red, green, blue, opacity)
}

fn contrast(one: Color32, other: Color32) -> f32 {
    let luminance = |color: Color32| {
        let [red, green, blue, _] = Rgba::from(color).to_array();
        0.2126 * red + 0.7152 * green + 0.0722 * blue + 0.05
    };
    let (one, other) = (luminance(one), luminance(other));
    one.max(other) / one.min(other)
}

/// WinMon's rule: a color that is hard to see on any of these surfaces becomes lighter or darker, but keeps its hue
/// and saturation. Each surface comes with the least contrast it needs.
fn readable(color: Color32, surfaces: &[(Color32, f32)], light: bool) -> Color32 {
    let passes = |color| {
        surfaces
            .iter()
            .all(|(surface, least)| contrast(color, *surface) >= *least)
    };
    if passes(color) {
        return color;
    }
    let [red, green, blue] = [color.r(), color.g(), color.b()].map(|part| f32::from(part) / 255.0);
    let (most, least) = (red.max(green).max(blue), red.min(green).min(blue));
    let (spread, original) = (most - least, (most + least) / 2.0);
    let (hue, saturation) = if spread == 0.0 {
        (0.0, 0.0)
    } else {
        let hue = if most == red {
            ((green - blue) / spread + 6.0) % 6.0
        } else if most == green {
            (blue - red) / spread + 2.0
        } else {
            (red - green) / spread + 4.0
        };
        (hue, spread / (1.0 - (2.0 * original - 1.0).abs()))
    };
    let at = |lightness: f32| {
        // Dark yellow looks olive, so it turns toward amber.
        let hue = if light && hue > 0.65 && hue < 1.1 {
            hue - (hue - 0.65) * ((original - lightness) / 0.25).min(1.0)
        } else {
            hue
        };
        let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
        let second = chroma * (1.0 - (hue % 2.0 - 1.0).abs());
        let parts = match hue as u8 {
            0 => [chroma, second, 0.0],
            1 => [second, chroma, 0.0],
            2 => [0.0, chroma, second],
            3 => [0.0, second, chroma],
            4 => [second, 0.0, chroma],
            _ => [chroma, 0.0, second],
        };
        let [red, green, blue] =
            parts.map(|part| ((part + lightness - chroma / 2.0) * 255.0).round() as u8);
        Color32::from_rgb(red, green, blue)
    };
    let (mut low, mut high) = if light {
        (0.0, original)
    } else {
        (original, 1.0)
    };
    for _ in 0..20 {
        let middle = (low + high) / 2.0;
        if passes(at(middle)) == light {
            low = middle;
        } else {
            high = middle;
        }
    }
    at(if light { low } else { high })
}

/// The finish of a theme. `dark` says what the system prefers, for the theme that follows it.
pub fn finish(theme: settings::Theme, dark: bool) -> &'static Finish {
    FINISHES
        .iter()
        .find(|finish| finish.theme == theme)
        .unwrap_or(if dark { DARK } else { LIGHT })
}

/// The colors in use.
pub fn palette(ui: &egui::Ui) -> Arc<Palette> {
    let id = Id::unique(("palette", ui.visuals().dark_mode));
    ui.data(|data| data.get_temp(id)).unwrap_or_default()
}

/// Whether Windows can blur what is behind a window: from Windows 11 version 22H2.
pub fn glass_supported() -> bool {
    resourcemon_collectors::windows_build().is_some_and(|build| build >= 22_621)
}

/// Sets what Windows draws behind the window and its title.
#[cfg(windows)]
pub fn set_backdrop(window: &winit::window::Window, finish: &Finish) {
    use crate::finishes::Blur;
    use winit::platform::windows::{BackdropType, Color, WindowExtWindows};
    let native = |color: Color32| Color::from_rgb(color.r(), color.g(), color.b());
    window.set_system_backdrop(match finish.glass.as_ref().map(|glass| glass.blur) {
        Some(Blur::Mica) => BackdropType::MainWindow,
        Some(Blur::Acrylic) => BackdropType::TransientWindow,
        None => BackdropType::None,
    });
    // A title with its own color would hide the blur.
    window.set_title_background_color(Some(match finish.glass {
        Some(_) => Color::SYSTEM_DEFAULT,
        None => native(finish.chrome),
    }));
    window.set_title_text_color(native(finish.text));
}

const SEMIBOLD: &str = "semibold";

/// For titles.
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

/// The system's own font as a regular and a semibold file. Linux has no fixed one, so it keeps the bundled font.
const SYSTEM_FONTS: [&str; 2] = if cfg!(windows) {
    [
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\seguisb.ttf",
    ]
} else if cfg!(target_os = "macos") {
    // One file with every weight. Only its regular weight is used.
    ["/System/Library/Fonts/SFNS.ttf"; 2]
} else {
    [""; 2]
};

/// Loads fonts. Call it once, before the first text is drawn.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut bundled = fonts.families[&FontFamily::Proportional].clone();
    // It has the arrows that the others lack.
    bundled.extend(fonts.families[&FontFamily::Monospace].first().cloned());
    let families = [FontFamily::Proportional, FontFamily::Name(SEMIBOLD.into())];
    for (family, path) in families.into_iter().zip(SYSTEM_FONTS) {
        let mut names = bundled.clone();
        if let Ok(file) = std::fs::read(path) {
            names.insert(0, path.into());
            let font = FontData::from_owned(file);
            fonts.font_data.insert(path.into(), font.into());
        }
        fonts.families.insert(family, names);
    }
    ctx.set_fonts(fonts);
}

pub fn select(ctx: &egui::Context, theme: settings::Theme, palette: ChartPalette, glass: bool) {
    for (dark, preference) in [(false, Theme::Light), (true, Theme::Dark)] {
        // A theme with a name has one look, whatever the system prefers.
        let finish = Some(finish(theme, dark))
            .filter(|finish| finish.light != dark)
            .unwrap_or(if dark { DARK } else { LIGHT });
        let mut palette = Palette::new(finish, palette, glass);
        if finish.texture == Texture::Brushed {
            let options = TextureOptions {
                wrap_mode: TextureWrapMode::Repeat,
                ..TextureOptions::NEAREST
            };
            palette.grain = Some(ctx.load_texture("grain", grain(finish.light), options));
        }
        let visuals = if dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };
        ctx.style_mut_of(preference, |style| apply(style, &palette, visuals));
        ctx.data_mut(|data| data.insert_temp(Id::unique(("palette", dark)), Arc::new(palette)));
    }
    ctx.set_theme(match theme {
        settings::Theme::System => egui::ThemePreference::System,
        named if finish(named, true).light => egui::ThemePreference::Light,
        _ => egui::ThemePreference::Dark,
    });
}

fn apply(style: &mut Style, palette: &Palette, mut visuals: Visuals) {
    let font = |size| FontId::new(size, FontFamily::Proportional);
    style.text_styles = [
        (TextStyle::Small, font(12.0)),
        (TextStyle::Body, font(14.0)),
        (TextStyle::Button, font(14.0)),
        (TextStyle::Heading, font(22.0)),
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
    use crate::finishes::Blur;

    /// The darkest and lightest that the blur can be, measured in title bars on Windows 11. Mica depends on the
    /// desktop picture and was 0x20 with one, so its range is a wide guess.
    fn behind(finish: &Finish) -> [Color32; 2] {
        match finish
            .glass
            .as_ref()
            .map(|glass| (glass.blur, finish.light))
        {
            Some((Blur::Acrylic, false)) => [0x33, 0x92],
            Some((Blur::Acrylic, true)) => [0x78, 0xFF],
            _ => [0x00, 0x50],
        }
        .map(Color32::from_gray)
    }

    fn check(name: &str, text: Color32, surface: Color32, least: f32, problems: &mut Vec<String>) {
        let ratio = contrast(text, surface);
        if ratio < least {
            problems.push(format!(
                "{name}: {text:?} on {surface:?} is {ratio:.2}, not {least}"
            ));
        }
    }

    #[test]
    fn text_is_readable_in_every_theme() {
        let mut problems = Vec::new();
        for finish in &FINISHES {
            for glass in [false, true] {
                let palette = Palette::new(finish, ChartPalette::Theme, glass);
                for behind in behind(finish) {
                    let background = behind.blend(palette.background);
                    let mut header = vec![behind.blend(palette.header)];
                    header.extend(palette.sheen.map(|sheen| behind.blend(sheen)));
                    let mut check = |part: &str, text, surface| {
                        let name = format!("{:?} glass {glass} {part}", finish.theme);
                        check(&name, text, surface, 4.5, &mut problems);
                    };
                    check("text", palette.text, background);
                    check("weak", palette.weak, background);
                    for header in header {
                        check("header", palette.text, header);
                    }
                    check("control", palette.text, palette.control);
                    check("hover", palette.text, palette.hover);
                    check("card", palette.text, palette.card);
                    check("weak card", palette.weak, palette.card);
                    check("selected", palette.selected_text, palette.selected);
                }
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    #[test]
    fn every_chart_palette_is_readable_in_every_theme() {
        let mut problems = Vec::new();
        for finish in &FINISHES {
            for colors in &PALETTES {
                let palette = Palette::new(finish, colors.palette, false);
                let name = format!("{:?} with {}", finish.theme, colors.name);
                let all = |set: Resources| {
                    let disks = [set.disk, set.second_disk];
                    [
                        set.cpu,
                        set.memory,
                        disks[0],
                        disks[1],
                        set.network,
                        set.gpu,
                    ]
                };
                for color in all(palette.readout) {
                    check(&name, color, palette.background, 4.7, &mut problems);
                    check(&name, color, palette.card, 3.45, &mut problems);
                }
                for color in all(palette.chart) {
                    check(&name, color, palette.card, 3.45, &mut problems);
                }
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    #[test]
    fn a_readable_color_is_kept_and_a_faint_one_keeps_its_hue() {
        let white = [(Color32::WHITE, 4.5)];
        let blue = Color32::from_rgb(0x14, 0x69, 0xB5);
        assert_eq!(readable(blue, &white, true), blue);
        let green = readable(Color32::from_rgb(0x73, 0xFF, 0x35), &white, true);
        assert!(contrast(green, Color32::WHITE) >= 4.45);
        assert!(green.g() > green.r() && green.r() > green.b(), "{green:?}");
    }

    #[test]
    fn every_theme_and_palette_can_be_chosen() {
        for theme in settings::Theme::ALL {
            assert!(theme == settings::Theme::System || finish(theme, true).theme == theme);
        }
        for palette in ChartPalette::ALL {
            assert!(palette == ChartPalette::Theme || colors(DARK, palette).palette == palette);
        }
    }
}
