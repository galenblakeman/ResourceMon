//! Turns a theme and a chart palette into colors for the interface.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Id,
    Mesh, Painter, Pos2, Rect, Rgba, Shadow, Shape, Stroke, Style, TextStyle, TextureHandle,
    TextureOptions, TextureWrapMode, Theme, Vec2, Visuals,
    epaint::{
        PathShape, PathStroke,
        text::{FontTweak, VariationCoords},
    },
    pos2, vec2,
};

use resourcemon_collectors::ContrastColors;

use resourcemon_monitor::devices::{DISKS, Resource};

use crate::{
    finishes::{
        Alert, Colors, Corners, DARK, Design, FINISHES, Finish, Frames, LIGHT, Layers, Light,
        PALETTES, Pattern, Reflection, Typeface,
    },
    settings::{self, ChartPalette},
};

/// One color for each resource.
#[derive(Debug, Clone, Copy, Default)]
pub struct Resources {
    pub cpu: Color32,
    pub memory: Color32,
    pub disks: [Color32; DISKS],
    pub network: Color32,
    pub gpu: Color32,
}

impl Resources {
    pub fn of(&self, resource: Resource) -> Color32 {
        match resource {
            Resource::Cpu => self.cpu,
            Resource::Memory => self.memory,
            Resource::Disk(at) => self.disks[at],
            Resource::Network => self.network,
            Resource::Gpu => self.gpu,
        }
    }
}

/// A picture behind the window and how much of it shows.
#[derive(Clone)]
struct Picture {
    texture: TextureHandle,
    chart: f32,
    /// Fainter, so that text on it stays readable.
    panel: f32,
}

/// What makes the window look like an old screen.
#[derive(Clone)]
struct Screen {
    /// Stretched over the window.
    light: TextureHandle,
    /// One of the lines and the space above it.
    lines: TextureHandle,
}

#[derive(Clone, Default)]
pub struct Palette {
    pub background: Color32,
    pub header: Color32,
    /// The row of the menus where it is the title of the window.
    pub title: Color32,
    /// Quiet text on it.
    pub title_weak: Color32,
    /// The middle of the reflection across a header.
    sheen: Option<Color32>,
    glow: Option<Color32>,
    screen: Option<Screen>,
    /// The aurora behind everything, stretched over the window.
    sky: Option<TextureHandle>,
    /// What the sky fills, if not the window: the picture of a theme.
    frame: Option<Rect>,
    /// A tile of two pixels for areas in upright strips.
    strips: Option<TextureHandle>,
    /// One tile of the pattern, and its size.
    pattern: Option<(TextureHandle, Vec2)>,
    picture: Option<Picture>,
    pub card: Color32,
    // A recessed screen has its own contrast requirements, separate from the table.
    scope: Option<Arc<Palette>>,
    pub instrument_grid: bool,
    /// Whether charts and gauges use the restrained live-state language of the precision telemetry themes.
    pub precision_telemetry: bool,
    /// Behind the contents of the other windows, which are never translucent.
    pub surface: Color32,
    pub control: Color32,
    pub border: Color32,
    /// Around controls, which must stand out more than a line between rows.
    pub edge: Color32,
    pub text: Color32,
    pub weak: Color32,
    /// Quiet text on a header, whose reflection can be too bright for `weak`.
    pub header_weak: Color32,
    /// Keyboard focus and the sort arrow.
    pub accent: Color32,
    /// The accent as text in a list, a little lighter in Midnight than WinMon's.
    pub accent_text: Color32,
    /// The same on a header or a pinned row.
    pub header_accent: Color32,
    /// Light or dark enough for text, on the background and on cards.
    pub readout: Resources,
    /// For lines and bars on cards, which need less contrast and so stay closer to the chart palette.
    pub chart: Resources,
    /// For the temperature beside a resource, as a line and as text on cards.
    pub temperature: Color32,
    /// The empty part of a gauge.
    pub track: Color32,
    pub critical: Color32,
    /// Of a gauge that is almost full.
    pub warning: Color32,
    pub hover: Color32,
    pub selected: Color32,
    pub selected_text: Color32,
    /// The chosen one of several choices beside each other.
    pub segment: Color32,
    pub segment_text: Color32,
    pub design: Design,
    pub dashboard_controls: DashboardControls,
    pub layers: Layers,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DashboardControls {
    #[default]
    Plain,
    Studio,
    Pulse,
    Vector,
    Quantum,
    Orbital,
    Helix,
    SolarStorm,
    Corona,
    Candy,
    Finish(settings::Theme),
}

impl Palette {
    /// `colors` are in the order of the built-in palettes.
    pub fn new(finish: &Finish, colors: [Color32; 7], glass: bool) -> Self {
        let light = finish.light;
        let glass = finish.glass.as_ref().filter(|_| glass);
        let see_through = |color, opacity: Option<u8>| match opacity {
            Some(opacity) => translucent(color, opacity),
            None => color,
        };
        let header = |color| see_through(color, glass.map(|glass| glass.header));
        let resources = |surfaces: &[(Color32, f32)]| {
            let [cpu, memory, disk, network, gpu, second_disk, _] =
                colors.map(|color| readable(color, surfaces, light));
            // Palettes have two colors for disks, as in WinMon. Nearer to the text they stay as readable,
            // and with less than 0.55 some look like a warning.
            let more = |color: Color32| color.lerp_to_gamma(finish.text, 0.6);
            Resources {
                cpu,
                memory,
                disks: [disk, second_disk, more(disk), more(second_disk)],
                network,
                gpu,
            }
        };
        // What is behind the glass takes some of the contrast.
        let quiet = if glass.is_some() { 5.4 } else { 4.75 };
        let lit = brightest(finish);
        let readout = resources(&[(finish.surface, 4.75), (lit, 4.55), (finish.plot, 3.5)]);
        let accent = finish.accent.unwrap_or(readout.cpu);
        let title = title(finish, quiet);
        let red = if light { 0xC4_2B_2C } else { 0xF0_6A_6B_u32 }.to_be_bytes();
        let red = Color32::from_rgb(red[1], red[2], red[3]);
        let alert = finish.design.alert;
        // Of a gauge and its large number, which would lose their red with the contrast of small text on the brightest light.
        let on_both = |color| {
            let surfaces = [(finish.surface, 4.75), (lit, 3.5), (finish.plot, 4.75)];
            readable(color, &surfaces, light)
        };
        Self {
            background: see_through(finish.surface, glass.map(|glass| glass.surface)),
            header: header(finish.header),
            title: see_through(title, glass.map(|glass| glass.chrome)),
            // More of what is behind shows through a title than through a header.
            title_weak: readable(
                finish.muted,
                &[(title, if glass.is_some() { 5.8 } else { quiet })],
                light,
            ),
            sheen: sheen(finish).map(header),
            glow: (finish.layers.light != Light::None).then_some(finish.highlight),
            screen: None,
            sky: None,
            frame: None,
            strips: None,
            pattern: None,
            picture: None,
            card: finish.plot,
            instrument_grid: matches!(
                finish.theme,
                settings::Theme::PolarVector | settings::Theme::Orbital
            ),
            precision_telemetry: finish.theme == settings::Theme::Orbital,
            dashboard_controls: match finish.theme {
                settings::Theme::Studio84 => DashboardControls::Studio,
                settings::Theme::PulseRibbons => DashboardControls::Pulse,
                settings::Theme::VectorCells => DashboardControls::Vector,
                settings::Theme::QuantumColumns => DashboardControls::Quantum,
                settings::Theme::Orbital => DashboardControls::Orbital,
                settings::Theme::Helix => DashboardControls::Helix,
                settings::Theme::SolarStorm => DashboardControls::SolarStorm,
                settings::Theme::Corona => DashboardControls::Corona,
                settings::Theme::Candy => DashboardControls::Candy,
                settings::Theme::System => DashboardControls::Plain,
                theme => DashboardControls::Finish(theme),
            },
            scope: (finish.theme == settings::Theme::Studio84).then(|| {
                let matched = named_colors(finish, ChartPalette::Theme);
                let traces = if colors == matched {
                    named_colors(DARK, ChartPalette::Studio84)
                } else {
                    colors
                };
                let mut screen = Self::new(DARK, traces, false);
                screen.design = finish.design;
                screen.card = Color32::from_rgb(28, 18, 10);
                screen.border = Color32::from_rgb(92, 64, 38);
                screen.weak = Color32::from_rgb(232, 208, 170);
                screen.instrument_grid = true;
                screen.precision_telemetry = false;
                Arc::new(screen)
            }),
            surface: finish.surface,
            control: finish.raised,
            border: finish.line,
            edge: readable(
                finish.line,
                &[(finish.surface, 3.0), (finish.raised, 3.0)],
                light,
            ),
            text: finish.text,
            weak: finish.muted,
            header_weak: readable(
                finish.muted,
                &[
                    (finish.header, quiet),
                    (finish.raised, 4.75),
                    (sheen(finish).unwrap_or(finish.header), quiet),
                ],
                light,
            ),
            accent,
            accent_text: readable(accent, &[(finish.surface, 4.75), (lit, 4.55)], light),
            header_accent: readable(accent, &[(finish.header, quiet), (lit, 4.55)], light),
            readout,
            chart: resources(&behind_charts(finish)),
            temperature: readable(colors[6], &[(finish.plot, 4.75), (lit, 4.55)], light),
            // An empty gauge must still show how much room is left.
            track: readable(
                finish.track,
                &[(finish.surface, 1.5), (finish.plot, 1.5)],
                light,
            ),
            critical: on_both(alert.map_or(red, |alert| alert.critical)),
            warning: on_both(alert.map_or(red, |alert| alert.warning)),
            hover: finish.raised.lerp_to_gamma(finish.text, 0.08),
            selected: finish.selected,
            selected_text: finish.selected_text,
            segment: finish.segment,
            segment_text: finish.segment_text,
            design: finish.design,
            layers: finish.layers,
        }
    }

    /// Gives each line of the chart a pattern, also in a theme that only has colors for them.
    pub fn with_patterns(mut self) -> Self {
        self.design.lines.patterns = true;
        if let Some(screen) = &mut self.scope {
            Arc::make_mut(screen).design.lines.patterns = true;
        }
        self
    }

    pub fn chart_surface(&self) -> &Self {
        self.scope.as_deref().unwrap_or(self)
    }

    /// The color of a gauge that is almost full. High contrast has none.
    pub fn alert(&self, percent: Option<f64>) -> Option<Color32> {
        self.design.alert?;
        Alert::critical(percent).map(|critical| {
            if critical {
                self.critical
            } else {
                self.warning
            }
        })
    }

    /// Paints the warning and critical parts of a percentage scale. These are deliberately quiet until a reading
    /// reaches them; their job is to explain the scale, not to look like an active alert.
    pub fn paint_thresholds(&self, painter: &Painter, area: Rect) {
        if !self.precision_telemetry {
            return;
        }
        for (from, to, color) in [
            (Alert::WARNING, Alert::CRITICAL, self.warning),
            (Alert::CRITICAL, 100.0, self.critical),
        ] {
            let y = |percent: f64| area.bottom() - area.height() * (percent / 100.0) as f32;
            let band = Rect::from_x_y_ranges(area.x_range(), y(to)..=y(from));
            painter.rect_filled(band, 0, color.gamma_multiply(0.075));
            painter.hline(
                band.x_range(),
                band.bottom(),
                Stroke::new(0.75, color.gamma_multiply(0.35)),
            );
        }
    }

    /// What is around menus, dialogs and panels.
    pub fn halo(&self) -> Option<Shadow> {
        let color = self.layers.halo?;
        Some(Shadow {
            offset: [0, 2],
            blur: 14,
            spread: 0,
            color,
        })
    }

    /// Behind a button that is pressed or has the focus. Its text keeps its color, which some selections would hide.
    fn pressed(&self) -> Color32 {
        if contrast(self.text, self.selected) >= 4.5 {
            self.selected
        } else {
            self.hover
        }
    }

    /// The corners of a control, which are `usual` in themes without a design of their own.
    pub fn corners(&self, usual: u8) -> CornerRadius {
        match self.design.corners {
            Corners::Usual => CornerRadius::same(usual),
            Corners::Cut => cut(7),
            // Menus and dialogs are higher than a button.
            Corners::Round => CornerRadius::same(if usual > 4 { 10 } else { 14 }),
            Corners::Square => CornerRadius::ZERO,
        }
    }

    /// The colors of a button that draws itself: its background, its line and what is on it.
    pub fn button(&self, ui: &egui::Ui, response: &egui::Response) -> (Color32, Stroke, Color32) {
        let look = ui.style().interact(response);
        let Some([color, ..]) = self.design.blocks else {
            let line = match self.dashboard_controls {
                DashboardControls::Orbital if response.has_focus() => Stroke::new(1.5, self.text),
                DashboardControls::Orbital => Stroke::new(1.0, self.edge),
                _ => look.bg_stroke,
            };
            return (look.weak_bg_fill, line, look.fg_stroke.color);
        };
        let line = if response.has_focus() {
            Stroke::new(2.0, self.text)
        } else {
            Stroke::NONE
        };
        (lit(color, response), line, on(color))
    }

    /// The aurora, unless a picture has its place.
    fn sky(&self) -> Option<&TextureHandle> {
        self.sky.as_ref().filter(|_| !self.has_picture())
    }

    /// Paints the part of the aurora that lies behind an area.
    fn paint_sky(&self, painter: &Painter, area: Rect) {
        if let Some(sky) = self.sky() {
            let window = self.frame.unwrap_or(painter.ctx().content_rect());
            painter.image(sky.id(), area, part_of(window, area), Color32::WHITE);
        }
    }

    /// The same look for a picture of the window in `frame`.
    pub fn framed(&self, frame: Rect) -> Self {
        Self {
            frame: Some(frame),
            ..self.clone()
        }
    }

    /// Turns the area below a line into upright strips, in the themes that have them.
    pub fn in_strips(&self, mut area: Mesh) -> Mesh {
        const PITCH: f32 = 7.0;
        if let Some(strips) = &self.strips {
            area.texture_id = strips.id();
            for vertex in &mut area.vertices {
                vertex.uv = pos2(vertex.pos.x / PITCH, 0.5);
            }
        }
        area
    }

    /// Paints the light from above that some themes have on their background, or their sky.
    pub fn paint_glow(&self, painter: &Painter, area: Rect) {
        if self.sky.is_some() {
            self.paint_sky(painter, area);
            return;
        }
        if self.screen.is_some() {
            self.paint_screen(painter, area);
            return;
        }
        let Some(glow) = self.glow.filter(|_| !self.has_picture()) else {
            return;
        };
        let mut mesh = Mesh::default();
        let below = area.top() + area.height() * 0.5;
        for (y, color) in [(area.top(), glow), (below, self.background)] {
            for x in [area.left(), area.right()] {
                mesh.colored_vertex(pos2(x, y), color);
            }
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(1, 2, 3);
        painter.add(mesh);
    }

    /// Paints the part of the old screen or of the sky that lies behind a chart, in the themes that have them.
    pub fn paint_screen(&self, painter: &Painter, area: Rect) {
        self.paint_sky(painter, area);
        if self.layers.pattern == Pattern::Stars && !self.has_picture() {
            // Dense plots need the atmosphere of the star field, not every star at the strength of the window.
            painter.extend(self.pattern_shape(area, Color32::from_white_alpha(0x58)));
        }
        let Some(screen) = self.screen.as_ref().filter(|_| !self.has_picture()) else {
            return;
        };
        let window = self.frame.unwrap_or(painter.ctx().content_rect());
        let part = part_of(window, area);
        painter.image(screen.light.id(), area, part, Color32::WHITE);
        // Whole pixels, or some lines would be thicker than others.
        let pixels = painter.ctx().pixels_per_point();
        let apart = (SCAN_LINES * pixels).round() / pixels;
        let part = Rect::from_x_y_ranges(0.0..=1.0, area.top() / apart..=area.bottom() / apart);
        painter.image(screen.lines.id(), area, part, Color32::WHITE);
    }

    /// Puts a picture behind the window. `opacity` is in percent.
    pub fn with_picture(mut self, texture: TextureHandle, opacity: u8, light: bool) -> Self {
        let chart = f32::from(opacity) / 100.0;
        if let Some(screen) = &mut self.scope {
            Arc::make_mut(screen).picture = Some(Picture {
                texture: texture.clone(),
                chart,
                panel: 0.0,
            });
        }
        self.picture = Some(Picture {
            texture,
            chart,
            panel: panel_opacity(chart, light, self.background, self.weak),
        });
        self
    }

    /// Paints the part of the picture that lies behind an area, as if the picture filled the window.
    pub fn paint_picture(&self, painter: &Painter, area: Rect, chart: bool) {
        let Some(picture) = &self.picture else {
            return;
        };
        let window = painter.ctx().content_rect();
        let size = picture.texture.resolution_vec2();
        let scale = (window.width() / size.x).max(window.height() / size.y);
        let whole = Rect::from_center_size(window.center(), size * scale);
        let part = part_of(whole, area);
        let opacity = if chart { picture.chart } else { picture.panel };
        let tint = Color32::from_white_alpha((opacity * 255.0).round() as u8);
        painter.image(picture.texture.id(), area, part, tint);
    }

    /// The color of headers in a window without glass, where a translucent one would mix with black.
    pub fn solid_header(&self) -> Color32 {
        self.surface.blend(self.header)
    }

    /// Whether lines need an outline to stand out.
    pub fn has_picture(&self) -> bool {
        self.picture.is_some()
    }

    /// Fills an area the way WinMon fills its section headers.
    pub fn paint_header(&self, painter: &Painter, area: Rect) {
        if self.sky().is_some() {
            self.paint_sky(painter, area);
            self.paint_pattern(painter, area);
        }
        painter.add(self.header_shape(area));
    }

    /// Fills the title of the window as WinMon does: without a reflection.
    pub fn paint_title(&self, painter: &Painter, area: Rect) {
        painter.rect_filled(area, 0, self.title);
        self.paint_sky(painter, area);
        self.paint_pattern(painter, area);
    }

    pub fn header_shape(&self, area: Rect) -> Shape {
        if self.screen.is_some() || self.sky().is_some() {
            // The screen or the sky goes on behind it.
            return Shape::Noop;
        }
        let Some(sheen) = self.sheen else {
            let mut shapes = vec![Shape::rect_filled(area, 0, self.header)];
            shapes.extend(self.pattern_shape(area, Color32::WHITE));
            return Shape::Vec(shapes);
        };
        // Metal reflects from top to bottom, glass from side to side.
        let brushed = self.layers.reflection == Reflection::Metal;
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
        let mut shapes = vec![Shape::from(mesh)];
        shapes.extend(self.pattern_shape(area, Color32::WHITE));
        Shape::Vec(shapes)
    }

    pub fn paint_pattern(&self, painter: &Painter, area: Rect) {
        painter.extend(self.pattern_shape(area, Color32::WHITE));
    }

    fn pattern_shape(&self, area: Rect, tint: Color32) -> Option<Shape> {
        let (texture, size) = self.pattern.as_ref()?;
        // Stars stay where they are in the window, or each header would begin with the same ones. In a picture of the
        // window they move with it.
        let from = if self.layers.pattern == Pattern::Stars {
            let window = self.frame.map_or(Pos2::ZERO, |frame| frame.min);
            ((area.min - window) / *size).to_pos2()
        } else {
            Pos2::ZERO
        };
        let part = Rect::from_min_size(from, area.size() / *size);
        Some(Shape::image(texture.id(), area, part, tint))
    }
}

/// Where an area is in another one, as parts of its size.
fn part_of(whole: Rect, area: Rect) -> Rect {
    let place = |point: Pos2| ((point - whole.min) / whole.size()).to_pos2();
    Rect::from_min_max(place(area.min), place(area.max))
}

/// WinMon's reflection. Page names cross it here, so it is dimmed where they would be hard to read.
fn sheen(finish: &Finish) -> Option<Color32> {
    let strength = match finish.layers.reflection {
        Reflection::None => return None,
        Reflection::Metal => 1.0 / 5.0,
        Reflection::Glass => 1.0 / 3.0,
    };
    (0..=20_u8)
        .rev()
        .map(|step| {
            let part = strength * f32::from(step) / 20.0;
            finish.header.lerp_to_gamma(finish.highlight, part)
        })
        .find(|color| contrast(finish.text, *color) >= 4.6)
}

/// WinMon's color of the title, closer to the one of headers where the menus would be hard to read.
fn title(finish: &Finish, least: f32) -> Color32 {
    (0..=20_u8)
        .map(|step| {
            finish
                .chrome
                .lerp_to_gamma(finish.header, f32::from(step) / 20.0)
        })
        .find(|color| contrast(finish.text, *color) >= least)
        .unwrap_or(finish.header)
}

/// WinMon's rule: a third of the opacity on charts, or less if faint text would be hard to read on the worst picture.
fn panel_opacity(chart: f32, light: bool, panel: Color32, faint: Color32) -> f32 {
    let worst = if light {
        Color32::BLACK
    } else {
        Color32::WHITE
    };
    (0..=100_u8)
        .rev()
        .map(|step| chart / 3.0 * f32::from(step) / 100.0)
        .find(|opacity| contrast(faint, panel.lerp_to_gamma(worst, *opacity)) >= 4.5)
        .unwrap_or(0.0)
}

/// The colors of resources and the temperature in a theme, before they are made readable.
pub fn chart_colors(finish: &Finish, settings: &settings::Settings) -> [Color32; 7] {
    match settings.custom() {
        Some(custom) => custom.colors.all(),
        None => named_colors(finish, settings.palette),
    }
}

fn named_colors(finish: &Finish, palette: ChartPalette) -> [Color32; 7] {
    let colors = colors(finish, palette);
    if finish.light {
        colors.light
    } else {
        colors.dark
    }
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
pub fn swatches(ui: &egui::Ui, settings: &settings::Settings) -> [Color32; 6] {
    let finish = finish(settings.theme, ui.visuals().dark_mode);
    swatches_of(finish, chart_colors(finish, settings))
}

fn swatches_of(finish: &Finish, colors: [Color32; 7]) -> [Color32; 6] {
    let [resources @ .., _] = colors;
    resources.map(|color| readable(color, &behind_charts(finish), finish.light))
}

/// The brightest that is behind text.
fn brightest(finish: &Finish) -> Color32 {
    if finish.layers.light.is_sky() {
        finish.highlight
    } else {
        finish.surface
    }
}

/// What lines and bars must stand out from, and how much.
fn behind_charts(finish: &Finish) -> [(Color32, f32); 2] {
    [(finish.plot, 3.5), (brightest(finish), 3.5)]
}

const GRAIN_HEIGHT: usize = 16;
/// The size of one tile with a whole hexagon and four quarters of others, which is as regular as whole points allow.
const HEXAGONS: [u8; 2] = [28, 48];
/// How opaque their lines are.
const HEXAGON_LINE: u8 = 14;
/// How far apart the lines of an old screen are.
const SCAN_LINES: f32 = 3.0;
/// The size of the tile with stars, with one pixel for each point.
const SKY: [u16; 2] = [512, 320];

fn scan_lines() -> ColorImage {
    let dark = Color32::from_black_alpha(0x48);
    ColorImage::new(
        [1, 3],
        vec![Color32::TRANSPARENT, Color32::TRANSPARENT, dark],
    )
}

/// Light that fades from a little above the middle to the edges.
fn screen_light(color: Color32) -> ColorImage {
    const SIZE: u8 = 64;
    let at = |step: u8| (f32::from(step) + 0.5) / f32::from(SIZE);
    let pixels = (0..SIZE).flat_map(|y| (0..SIZE).map(move |x| (at(x), at(y))));
    let pixels = pixels.map(|(x, y)| {
        let away = Vec2::new((x - 0.5) / 0.5, (y - 0.42) / 0.58).length();
        color.gamma_multiply((1.0 - away / 1.1).max(0.0))
    });
    ColorImage::new([SIZE.into(); 2], pixels.collect())
}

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

/// Lines halfway between the centers of hexagons, with two pixels for each point.
fn hexagons(light: bool) -> ColorImage {
    let [wide, high] = HEXAGONS.map(|side| usize::from(side) * 2);
    let [across, down] = HEXAGONS.map(f32::from);
    let centers = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (0.5, 0.5)];
    // The neighbors on the left and right, whose lines touch this tile.
    let centers = centers.into_iter().chain([(-0.5, 0.5), (1.5, 0.5)]);
    let centers: Vec<Pos2> = centers.map(|(x, y)| pos2(x * across, y * down)).collect();
    let pixel = |x: usize, y: usize| {
        let at = pos2(x as f32 + 0.5, y as f32 + 0.5) / 2.0;
        let mut near: Vec<f32> = centers.iter().map(|one| one.distance(at)).collect();
        near.sort_by(f32::total_cmp);
        let line = (1.0 - (near[1] - near[0])).max(0.0);
        let opacity = (f32::from(HEXAGON_LINE) * line).round() as u8;
        if light {
            Color32::from_black_alpha(opacity)
        } else {
            Color32::from_white_alpha(opacity)
        }
    };
    let pixels = (0..high).flat_map(|y| (0..wide).map(move |x| (x, y)));
    ColorImage::new([wide, high], pixels.map(|(x, y)| pixel(x, y)).collect())
}

/// Points of different brightness, some with a faint edge. They are always at the same places.
fn stars() -> ColorImage {
    let [wide, high] = SKY.map(u32::from);
    let mut pixels = vec![Color32::TRANSPARENT; (wide * high) as usize];
    let mut seed = 7_u32;
    let mut random = |below: u32| {
        // The numbers of a common generator, whose upper bits are the better ones.
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) % below
    };
    for star in 0..110 {
        // Away from the edges, so that none is cut.
        let at = (1 + random(high - 2)) * wide + 1 + random(wide - 2);
        let opacity = 30 + random(90) as u8;
        let mut light = |at: u32, opacity| {
            pixels[at as usize] = Color32::from_rgba_unmultiplied(0xFF, 0xE9, 0xD0, opacity);
        };
        if star % 6 == 0 {
            for near in [at - 1, at + 1, at - wide, at + wide] {
                light(near, opacity / 3);
            }
        }
        light(at, opacity);
    }
    ColorImage::new(SKY.map(usize::from), pixels)
}

/// The colors of light with how strong it is, at rising places from 0 to 1.
type Ramp = [(f32, [u8; 3], f32); 5];

/// Puts light over a color. Beyond the ends of the ramp there is none.
fn shine(under: [f32; 3], ramp: &Ramp, at: f32, strength: f32) -> [f32; 3] {
    let Some(pair) = ramp
        .windows(2)
        .find(|pair| (pair[0].0..pair[1].0).contains(&at))
    else {
        return under;
    };
    let (from, to) = (pair[0], pair[1]);
    let part = (at - from.0) / (to.0 - from.0);
    let between = |from: f32, to: f32| from + (to - from) * part;
    let opacity = between(from.2, to.2) * strength;
    [0, 1, 2].map(|index| {
        let light = between(f32::from(from.1[index]), f32::from(to.1[index]));
        under[index] + (light - under[index]) * opacity
    })
}

/// An aurora over the color of a window, for the whole window. It is soft, so it can be stretched.
fn aurora(light: Light, surface: Color32) -> ColorImage {
    // What the places below are measured in: the usual size of the window.
    const WINDOW: [f32; 2] = [1_100.0, 640.0];
    const RAYS: Ramp = [
        (0.08, [0x5C, 0xF0, 0xA0], 0.0),
        (0.2, [0x3B, 0xE8, 0x96], 0.33),
        (0.5, [0x3A, 0x8F, 0xC0], 0.21),
        (0.95, [0x8A, 0x5B, 0xFF], 0.06),
        (1.0, [0x8A, 0x5B, 0xFF], 0.0),
    ];
    const CURTAIN: Ramp = [
        (0.0, [0x5C, 0xF5, 0xA8], 0.0),
        (0.06, [0x5C, 0xF5, 0xA8], 0.29),
        (0.18, [0xFF, 0x5F, 0xB4], 0.2),
        (0.55, [0xB0, 0x4B, 0xD8], 0.12),
        (1.0, [0x5A, 0x3B, 0xFF], 0.0),
    ];
    // Uneven from 0 to 1, and the same again after a whole turn.
    let uneven = |turn: f32| {
        let slow = (41.0 * turn + 2.0 * (5.0 * turn).sin()).sin();
        let fast = (67.0 * turn + 3.0 * (3.0 * turn).sin()).sin();
        0.5 + 0.25 * slow + 0.25 * fast
    };
    let dark = [surface.r(), surface.g(), surface.b()].map(f32::from);
    let color = |x: f32, y: f32| {
        if light == Light::Rays {
            let from = vec2(x - 550.0, y - 150.0);
            let strength = 0.12 + 0.88 * uneven(from.angle()).powi(2);
            return shine(dark, &RAYS, from.length() / 720.0, strength);
        }
        // Two curtains, the far one first: where its lower edge is, its waves, and how high and strong it is.
        let curtains = [
            (300.0, [60.0, 24.0], 190.0, 260.0, 0.75),
            (500.0, [46.0, 30.0], 130.0, 300.0, 1.0),
        ];
        curtains.into_iter().fold(
            dark,
            |under, (edge, [wide, narrow], length, height, strength)| {
                let edge =
                    edge + wide * (x / length + edge).sin() + narrow * (x / 47.0 + edge).sin();
                let ray = uneven(x / 170.0);
                let height = height + 50.0 * (x / 83.0).sin() + 46.0 * ray;
                shine(
                    under,
                    &CURTAIN,
                    (edge - y) / height,
                    strength * (0.8 + 0.2 * ray),
                )
            },
        )
    };
    let size = SKY.map(usize::from);
    let pixels = (0..size[1]).flat_map(|y| (0..size[0]).map(move |x| [x, y]));
    let pixels = pixels.map(|[x, y]| {
        let [wide, high] = SKY.map(f32::from);
        let at = |step: usize, of: f32, window: f32| (step as f32 + 0.5) / of * window;
        let color = color(at(x, wide, WINDOW[0]), at(y, high, WINDOW[1]));
        // Neighbors are rounded differently, or dark light would have steps.
        let round = [[0.125, 0.625], [0.875, 0.375]][y % 2][x % 2];
        let [red, green, blue] = color.map(|part| (part + round) as u8);
        Color32::from_rgb(red, green, blue)
    });
    ColorImage::new(size, pixels.collect())
}

fn translucent(color: Color32, opacity: u8) -> Color32 {
    let [red, green, blue, _] = color.to_array();
    Color32::from_rgba_unmultiplied(red, green, blue, opacity)
}

/// Black or white, whichever is easier to see on a color.
pub fn on(color: Color32) -> Color32 {
    if contrast(Color32::BLACK, color) >= contrast(Color32::WHITE, color) {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

pub fn contrast(one: Color32, other: Color32) -> f32 {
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

/// The finish that high contrast asks for, whatever theme is chosen.
pub fn contrast_finish(colors: &ContrastColors) -> Finish {
    let color = |[red, green, blue]: [u8; 3]| Color32::from_rgb(red, green, blue);
    let (window, text) = (color(colors.window), color(colors.text));
    Finish {
        theme: settings::Theme::System,
        palette: ChartPalette::HighContrast,
        light: contrast(window, Color32::BLACK) > contrast(window, Color32::WHITE),
        surface: window,
        raised: color(colors.control),
        chrome: window,
        header: window,
        plot: window,
        selected: color(colors.selected),
        selected_text: color(colors.selected_text),
        segment: color(colors.selected),
        segment_text: color(colors.selected_text),
        text,
        // Faint text would defeat the purpose.
        muted: text,
        line: text,
        // The color of disabled text can be so bright that an empty gauge looks full.
        track: window.lerp_to_gamma(text, 0.25),
        highlight: text,
        accent: Some(color(colors.link)),
        layers: Layers::PLAIN,
        glass: None,
        design: Design::PLAIN,
    }
}

/// A menu of all themes, with a submenu for each style. `choice` draws the name of one, beside its colors.
pub fn list(ui: &mut egui::Ui, mut choice: impl FnMut(&mut egui::Ui, settings::Theme)) {
    let mut row = |ui: &mut egui::Ui, theme| {
        ui.horizontal(|ui| {
            swatch(ui, theme);
            choice(ui, theme);
        });
    };
    row(ui, settings::Theme::System);
    for (style, themes) in settings::Theme::grouped() {
        crate::quick::list(ui, false, crate::lang::tr(style), |ui| {
            themes.into_iter().for_each(|theme| row(ui, theme));
        });
    }
}

/// A theme in small beside its name: its background, and its accent on it.
fn swatch(ui: &mut egui::Ui, theme: settings::Theme) {
    let finish = finish(theme, ui.visuals().dark_mode);
    let (area, _) = ui.allocate_exact_size(Vec2::splat(14.0), egui::Sense::hover());
    let line = Stroke::new(1.0, palette(ui).weak);
    let painter = ui.painter();
    painter.rect(area, 3, finish.surface, line, egui::StrokeKind::Inside);
    painter.circle_filled(area.center(), 3.0, finish.accent.unwrap_or(finish.text));
}

/// The colors in use.
pub fn palette(ui: &egui::Ui) -> Arc<Palette> {
    palette_of(ui.ctx(), ui.visuals().dark_mode)
}

pub fn palette_of(ctx: &egui::Context, dark: bool) -> Arc<Palette> {
    let id = Id::unique(("palette", dark));
    ctx.data(|data| data.get_temp(id)).unwrap_or_default()
}

/// Whether Windows can blur what is behind a window: from Windows 11 version 22H2.
pub fn glass_supported() -> bool {
    resourcemon_collectors::windows_build().is_some_and(|build| build >= 22_621)
}

#[cfg(windows)]
fn native(color: Color32) -> winit::platform::windows::Color {
    winit::platform::windows::Color::from_rgb(color.r(), color.g(), color.b())
}

/// What Windows draws behind the window, and the color of its title.
#[cfg(windows)]
fn backdrop(
    finish: &Finish,
    glass: bool,
) -> (
    winit::platform::windows::BackdropType,
    winit::platform::windows::Color,
) {
    use crate::finishes::Blur;
    use winit::platform::windows::{BackdropType, Color};
    let shown = finish.glass.as_ref().filter(|_| glass);
    // A title with its own color would hide the blur.
    match shown.map(|glass| glass.blur) {
        Some(Blur::Mica) => (BackdropType::MainWindow, Color::SYSTEM_DEFAULT),
        Some(Blur::Acrylic) => (BackdropType::TransientWindow, Color::SYSTEM_DEFAULT),
        None => (BackdropType::None, native(finish.chrome)),
    }
}

/// Sets what Windows draws behind the window and its title.
#[cfg(windows)]
pub fn set_backdrop(window: &winit::window::Window, finish: &Finish, glass: bool) {
    use winit::platform::windows::WindowExtWindows;
    let (behind, title) = backdrop(finish, glass);
    window.set_system_backdrop(behind);
    window.set_title_background_color(Some(title));
    window.set_title_text_color(native(finish.text));
}

/// Gives the titles of the app's other windows the color of their contents.
#[cfg(windows)]
pub fn color_titles(window: &winit::window::Window, finish: &Finish) {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(handle) = window.window_handle()
        && let RawWindowHandle::Win32(handle) = handle.as_raw()
    {
        let rgb = |color: Color32| [color.r(), color.g(), color.b()];
        let colors = [rgb(finish.surface), rgb(finish.text)];
        resourcemon_collectors::color_titles(handle.hwnd.get(), colors, !finish.light);
    }
}

const SEMIBOLD: &str = "semibold";
const NUMBERS: &str = "numbers";

/// For the values of gauges.
pub fn numbers(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(NUMBERS.into()))
}

/// For titles.
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

/// The regular font of a theme, whatever theme is chosen.
pub fn lettering(typeface: Typeface, size: f32) -> FontId {
    let family = match typeface {
        Typeface::System => FontFamily::Proportional,
        own => FontFamily::Name(format!("{own:?}").into()),
    };
    FontId::new(size, family)
}

/// Text of a size for one of two lines in a row. The lines of some fonts are too high for two of them.
pub fn snug(ui: &egui::Ui, text: impl Into<egui::RichText>, size: f32) -> egui::RichText {
    let text = text.into().size(size);
    match palette(ui).design.font {
        Typeface::System => text,
        _ => text.line_height(Some(1.33 * size)),
    }
}

/// The system's own font as a regular and a semibold file. Linux has no fixed one, so it keeps the bundled font.
const SYSTEM_FONTS: [&str; 2] = if cfg!(windows) {
    ["segoeui.ttf", "seguisb.ttf"]
} else if cfg!(target_os = "macos") {
    // One file with every weight. Only its regular weight is used.
    ["/System/Library/Fonts/SFNS.ttf"; 2]
} else {
    [""; 2]
};

/// On Windows the file is not copied into memory.
fn system_font(name: &str) -> Option<FontData> {
    #[cfg(windows)]
    let font = FontData::from_blob(
        std::sync::Arc::new(resourcemon_collectors::system_font(name)?),
        0,
    );
    #[cfg(not(windows))]
    let font = FontData::from_owned(std::fs::read(name).ok()?);
    Some(font)
}

/// A color of a block, a little lighter under the pointer.
pub fn lit(color: Color32, response: &egui::Response) -> Color32 {
    let part = if response.hovered() { 0.25 } else { 0.0 };
    color.lerp_to_gamma(Color32::WHITE, part)
}

/// The regular and the semibold font of a theme, from `assets/fonts`.
fn typeface(typeface: Typeface) -> Option<[FontData; 2]> {
    // Fonts of different makers look as large as each other only at different sizes.
    let weights = |font: &'static [u8], scale, down| {
        Some([400.0, 600.0].map(|weight| {
            FontData::from_static(font).tweak(FontTweak {
                scale,
                y_offset_factor: down,
                coords: VariationCoords::new([(b"wght", weight)]),
                ..Default::default()
            })
        }))
    };
    match typeface {
        Typeface::System => None,
        Typeface::Saira => Some(
            [
                FontData::from_static(include_bytes!(
                    "../assets/fonts/SairaSemiCondensed-Regular.ttf"
                )),
                FontData::from_static(include_bytes!(
                    "../assets/fonts/SairaSemiCondensed-SemiBold.ttf"
                )),
            ]
            .map(|font| {
                font.tweak(FontTweak {
                    scale: 1.06,
                    ..Default::default()
                })
            }),
        ),
        Typeface::Exo => weights(include_bytes!("../assets/fonts/Exo2.ttf"), 1.0, 0.0),
        Typeface::Oxanium => weights(include_bytes!("../assets/fonts/Oxanium.ttf"), 1.0, 0.2),
        Typeface::Antonio => weights(include_bytes!("../assets/fonts/Antonio.ttf"), 1.1, 0.0),
        // It has only one weight.
        Typeface::ShareTech => Some([(); 2].map(|()| {
            FontData::from_static(include_bytes!("../assets/fonts/ShareTechMono-Regular.ttf"))
                .tweak(FontTweak {
                    scale: 1.06,
                    ..Default::default()
                })
        })),
    }
}

/// Loads the fonts of themes without one of their own. Call it once, before the first text is drawn.
pub fn install_fonts(ctx: &egui::Context) {
    set_fonts(ctx, [Typeface::System; 2]);
}

/// Puts the fonts of a theme, for text and for display, before the others, which have the characters that they lack.
fn set_fonts(ctx: &egui::Context, chosen: [Typeface; 2]) {
    ctx.data_mut(|data| data.insert_temp(typeface_id(), chosen));
    let [text, display] = chosen.map(typeface);
    let [regular, semibold] = display.map_or([None, None], |fonts| fonts.map(Some));
    let own = [text.map(|[regular, _]| regular), semibold, regular];
    let mut fonts = FontDefinitions::default();
    let mut bundled = fonts.families[&FontFamily::Proportional].clone();
    // It has the arrows that the others lack.
    bundled.extend(fonts.families[&FontFamily::Monospace].first().cloned());
    let families = [
        FontFamily::Proportional,
        FontFamily::Name(SEMIBOLD.into()),
        FontFamily::Name(NUMBERS.into()),
    ];
    let [plain, bold] = SYSTEM_FONTS;
    for ((family, path), own) in families.into_iter().zip([plain, bold, plain]).zip(own) {
        let mut names = bundled.clone();
        if fonts.font_data.contains_key(path) {
            names.insert(0, path.into());
        } else if let Some(font) = system_font(path) {
            names.insert(0, path.into());
            fonts.font_data.insert(path.into(), font.into());
        }
        if let Some(font) = own {
            let name = format!("theme {family}");
            names.insert(0, name.clone());
            fonts.font_data.insert(name, font.into());
        }
        fonts.families.insert(family, names);
    }
    // For the names of the themes, each in its own font.
    for typeface in Typeface::OWN {
        let Some([font, _]) = self::typeface(typeface) else {
            continue;
        };
        let name = format!("{typeface:?}");
        let mut names = vec![name.clone()];
        let system = SYSTEM_FONTS[0];
        names.extend(fonts.font_data.contains_key(system).then(|| system.into()));
        names.extend(bundled.clone());
        fonts.font_data.insert(name.clone(), font.into());
        let family = FontFamily::Name(name.into());
        fonts.families.insert(family, names);
    }
    ctx.set_fonts(fonts);
}

fn typeface_id() -> Id {
    Id::unique("typeface")
}

/// Marks corners that [`CutCorners`] cuts. No other rectangle has corners like these.
pub fn cut(size: u8) -> CornerRadius {
    CornerRadius {
        ne: size,
        sw: size,
        ..CornerRadius::ZERO
    }
}

/// Turns rectangles with the corners of [`cut`] into polygons, so that also the controls of egui can have them.
struct CutCorners;

impl egui::Plugin for CutCorners {
    fn debug_name(&self) -> &'static str {
        "cut corners"
    }

    fn output_hook(&mut self, _ctx: &egui::Context, output: &mut egui::FullOutput) {
        for shape in &mut output.shapes {
            cut_corners(&mut shape.shape);
        }
    }
}

fn cut_corners(shape: &mut Shape) {
    match shape {
        Shape::Vec(shapes) => shapes.iter_mut().for_each(cut_corners),
        Shape::Rect(rect) if rect.corner_radius.ne > 0 => {
            let (area, size) = (rect.rect, rect.corner_radius.ne);
            if rect.corner_radius != cut(size) || !area.is_positive() {
                return;
            }
            let size = f32::from(size).min(area.size().min_elem() / 2.0);
            let corners = vec![
                area.left_top(),
                area.right_top() - Vec2::new(size, 0.0),
                area.right_top() + Vec2::new(0.0, size),
                area.right_bottom(),
                area.left_bottom() + Vec2::new(size, 0.0),
                area.left_bottom() - Vec2::new(0.0, size),
            ];
            let stroke = PathStroke::from(rect.stroke).with_kind(rect.stroke_kind);
            *shape = PathShape::convex_polygon(corners, rect.fill, stroke).into();
        }
        _ => {}
    }
}

/// What decides the look besides the settings.
#[derive(Clone, Default)]
pub struct Surroundings {
    /// Whether the window can be translucent.
    pub glass: bool,
    pub picture: Option<TextureHandle>,
    pub contrast: Option<ContrastColors>,
}

impl Surroundings {
    /// A picture takes the place of glass, and high contrast allows neither.
    pub fn shows_glass(&self) -> bool {
        self.glass && self.picture.is_none() && self.contrast.is_none()
    }
}

/// The colors of a theme with the textures that it draws.
fn dressed(ctx: &egui::Context, finish: &Finish, colors: [Color32; 7], glass: bool) -> Palette {
    let mut palette = Palette::new(finish, colors, glass);
    let repeated = |options| TextureOptions {
        wrap_mode: TextureWrapMode::Repeat,
        ..options
    };
    let pattern = match finish.layers.pattern {
        Pattern::None => None,
        Pattern::Grain => {
            let size = vec2(1.0, GRAIN_HEIGHT as f32);
            Some((grain(finish.light), size, TextureOptions::NEAREST))
        }
        Pattern::Hexagons => {
            let size = HEXAGONS.map(f32::from).into();
            Some((hexagons(finish.light), size, TextureOptions::LINEAR))
        }
        Pattern::Stars => {
            let size = SKY.map(f32::from).into();
            Some((stars(), size, TextureOptions::LINEAR))
        }
    };
    palette.pattern = pattern.map(|(tile, size, options)| {
        let texture = ctx.load_texture("pattern", tile, repeated(options));
        (texture, size)
    });
    if finish.layers.light.is_sky() {
        let sky = aurora(finish.layers.light, finish.surface);
        palette.sky = Some(ctx.load_texture("sky", sky, TextureOptions::LINEAR));
    }
    if finish.design.lines.strips {
        let tile = vec![Color32::WHITE, Color32::from_white_alpha(0x70)];
        let tile = ColorImage::new([2, 1], tile);
        let options = repeated(TextureOptions::NEAREST);
        palette.strips = Some(ctx.load_texture("strips", tile, options));
    }
    if finish.layers.light == Light::Screen {
        let lines = repeated(TextureOptions::NEAREST);
        let light = screen_light(finish.highlight);
        palette.screen = Some(Screen {
            light: ctx.load_texture("screen light", light, TextureOptions::LINEAR),
            lines: ctx.load_texture("screen lines", scan_lines(), lines),
        });
    }
    palette
}

/// A theme with its own chart palette and without glass, for a picture of it.
pub fn own_look(ctx: &egui::Context, finish: &Finish) -> Arc<Palette> {
    let colors = named_colors(finish, ChartPalette::Theme);
    Arc::new(dressed(ctx, finish, colors, false))
}

/// The name of the chart palette that belongs to a theme.
pub fn palette_name_of(finish: &Finish) -> &'static str {
    crate::lang::tr(colors(finish, ChartPalette::Theme).name)
}

/// Shows something as if another theme was chosen, in its font where egui draws the text.
pub fn with_look<R>(
    ui: &mut egui::Ui,
    finish: &Finish,
    palette: &Arc<Palette>,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let (theme, visuals) = if finish.light {
        (Theme::Light, Visuals::light())
    } else {
        (Theme::Dark, Visuals::dark())
    };
    let ctx = ui.ctx().clone();
    let mut style = (*ctx.style_of(theme)).clone();
    apply(&mut style, palette, visuals);
    for (kind, font) in &mut style.text_styles {
        if *kind != TextStyle::Monospace {
            *font = lettering(finish.design.font, font.size);
        }
    }
    let id = Id::unique(("palette", !finish.light));
    let own: Option<Arc<Palette>> = ctx.data(|data| data.get_temp(id));
    ctx.data_mut(|data| data.insert_temp(id, palette.clone()));
    let builder = egui::UiBuilder::new().max_rect(ui.max_rect()).style(style);
    let result = ui.scope_builder(builder, contents).inner;
    if let Some(own) = own {
        ctx.data_mut(|data| data.insert_temp(id, own));
    }
    result
}

/// Whether the system asks for high contrast, which no theme changes.
pub fn high_contrast(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp(Id::unique("high contrast")))
        .unwrap_or(false)
}

pub fn select(ctx: &egui::Context, settings: &settings::Settings, around: &Surroundings) {
    let theme = settings.theme;
    let contrast = around.contrast.as_ref().map(contrast_finish);
    ctx.add_plugin(CutCorners);
    ctx.data_mut(|data| data.insert_temp(Id::unique("high contrast"), contrast.is_some()));
    let design = contrast.as_ref().unwrap_or(finish(theme, true)).design;
    let fonts = [design.font, design.display];
    if ctx.data(|data| data.get_temp(typeface_id())) != Some(fonts) {
        set_fonts(ctx, fonts);
    }
    for (dark, preference) in [(false, Theme::Light), (true, Theme::Dark)] {
        // A theme with a name has one look, whatever the system prefers.
        let named = Some(finish(theme, dark))
            .filter(|finish| finish.light != dark)
            .unwrap_or(if dark { DARK } else { LIGHT });
        let finish = contrast.as_ref().unwrap_or(named);
        let colors = match contrast {
            Some(_) => named_colors(finish, ChartPalette::Theme),
            None => chart_colors(finish, settings),
        };
        let mut palette = dressed(ctx, finish, colors, around.shows_glass());
        if settings.line_patterns {
            palette = palette.with_patterns();
        }
        if let Some(picture) = &around.picture
            && contrast.is_none()
        {
            palette = palette.with_picture(picture.clone(), settings.picture_opacity, finish.light);
        }
        let visuals = if dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };
        ctx.style_mut_of(preference, |style| apply(style, &palette, visuals));
        ctx.data_mut(|data| data.insert_temp(Id::unique(("palette", dark)), Arc::new(palette)));
    }
    if let Some(contrast) = contrast {
        ctx.set_theme(if contrast.light {
            Theme::Light
        } else {
            Theme::Dark
        });
        return;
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

    let radius = palette.corners(6);
    visuals.panel_fill = palette.background;
    visuals.window_fill = palette.control;
    visuals.window_stroke = Stroke::new(1.0, palette.border);
    visuals.window_corner_radius = radius;
    visuals.menu_corner_radius = radius;
    visuals.window_shadow = palette.halo().unwrap_or(Shadow::NONE);
    visuals.popup_shadow = palette.halo().unwrap_or(visuals.popup_shadow);
    visuals.extreme_bg_color = palette.card;
    // Every other row of a grid. A solid one would cut the background picture into strips.
    visuals.faint_bg_color = if palette.has_picture() {
        palette.background.gamma_multiply(0.5)
    } else {
        palette.background
    };
    // Its rows have a line below them instead.
    visuals.table.striped = false;
    visuals.weak_text_color = Some(palette.weak);
    visuals.error_fg_color = palette.critical;
    visuals.selection.bg_fill = palette.selected;
    visuals.selection.stroke = Stroke::new(1.0, palette.selected_text);
    // An outline is all that a button has on an old screen.
    let edge = if palette.design.frames == Frames::Wrapped {
        palette.weak
    } else {
        palette.edge
    };
    let widgets = &mut visuals.widgets;
    for (widget, fill) in [
        (&mut widgets.noninteractive, palette.control),
        (&mut widgets.inactive, palette.control),
        (&mut widgets.hovered, palette.hover),
        (&mut widgets.active, palette.pressed()),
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
    widgets.inactive.bg_stroke = Stroke::new(1.0, edge);
    widgets.open.bg_stroke = Stroke::new(1.0, edge);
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

    #[test]
    #[cfg(windows)]
    fn a_title_has_its_own_color_only_without_blur() {
        use winit::platform::windows::{BackdropType, Color};
        for (theme, behind) in [
            (settings::Theme::Crystal, BackdropType::MainWindow),
            (settings::Theme::Sapphire, BackdropType::TransientWindow),
        ] {
            let finish = finish(theme, true);
            assert_eq!(backdrop(finish, true), (behind, Color::SYSTEM_DEFAULT));
            let plain = (BackdropType::None, native(finish.chrome));
            assert_eq!(backdrop(finish, false), plain);
        }
        assert_eq!(backdrop(DARK, true).0, BackdropType::None);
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
                let colors = named_colors(finish, ChartPalette::Theme);
                let palette = Palette::new(finish, colors, glass);
                let bar = palette.solid_header();
                assert!(
                    bar.is_opaque() && contrast(bar, finish.header) < 1.2,
                    "{bar:?}"
                );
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
                    if let Some(glow) = palette.glow {
                        check("weak in the light", palette.weak, glow);
                        if finish.layers.light != Light::Above {
                            for resource in Resource::ALL {
                                check("name in the light", palette.readout.of(resource), glow);
                            }
                        }
                    }
                    for block in palette.design.blocks.into_iter().flatten() {
                        check("block", on(block), block);
                    }
                    check("running", palette.accent_text, background);
                    check("running, pinned", palette.header_accent, header[0]);
                    for header in header {
                        check("header", palette.text, header);
                        check("quiet header", palette.header_weak, header);
                    }
                    let title = behind.blend(palette.title);
                    if finish.layers.pattern == Pattern::Hexagons {
                        let line = if finish.light {
                            Color32::from_black_alpha(HEXAGON_LINE)
                        } else {
                            Color32::from_white_alpha(HEXAGON_LINE)
                        };
                        let glow = palette.glow.unwrap_or(background);
                        check("weak on a line", palette.weak, glow.blend(line));
                    }
                    check("critical", palette.critical, palette.card);
                    check("warning", palette.warning, palette.card);
                    check("title", palette.text, title);
                    check("quiet title", palette.title_weak, title);
                    check("control", palette.text, palette.control);
                    check("quiet control", palette.header_weak, palette.control);
                    check("hover", palette.text, palette.hover);
                    check("pressed", palette.text, palette.pressed());
                    check("card", palette.text, palette.card);
                    check("weak card", palette.weak, palette.card);
                    check("selected", palette.selected_text, palette.selected);
                    check("segment", palette.segment_text, palette.segment);
                }
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    #[test]
    fn controls_selections_and_empty_gauges_stand_out() {
        let mut problems = Vec::new();
        for finish in &FINISHES {
            let colors = named_colors(finish, ChartPalette::Theme);
            let palette = Palette::new(finish, colors, false);
            let name = |part: &str| format!("{:?} {part}", finish.theme);
            for behind in [palette.surface, palette.card] {
                check(
                    &name("selected row"),
                    palette.selected,
                    behind,
                    1.5,
                    &mut problems,
                );
                check(&name("track"), palette.track, behind, 1.45, &mut problems);
            }
            for behind in [palette.surface, palette.control] {
                check(&name("edge"), palette.edge, behind, 2.95, &mut problems);
            }
        }
        assert!(
            problems.is_empty(),
            "{}",
            problems.join(
                "
"
            )
        );
    }

    #[test]
    fn every_chart_palette_is_readable_in_every_theme() {
        let mut problems = Vec::new();
        for finish in &FINISHES {
            for colors in &PALETTES {
                let chosen = named_colors(finish, colors.palette);
                let palette = Palette::new(finish, chosen, false);
                let name = format!("{:?} with {}", finish.theme, colors.name);
                let all = |set: Resources| Resource::ALL.map(|resource| set.of(resource));
                for color in all(palette.readout) {
                    check(&name, color, palette.background, 4.7, &mut problems);
                    check(&name, color, palette.card, 3.45, &mut problems);
                }
                let temperature = palette.temperature;
                check(&name, temperature, palette.card, 4.7, &mut problems);
                for color in all(palette.chart) {
                    check(&name, color, palette.card, 3.45, &mut problems);
                }
                // Preferences shows the colors that the chart has.
                let chart = &palette.chart;
                let [disk, second_disk, ..] = chart.disks;
                let five = [chart.cpu, chart.memory, disk, chart.network, chart.gpu];
                let swatches = swatches_of(finish, chosen);
                assert_eq!(swatches[..5], five, "{name}");
                assert_eq!(swatches[5], second_disk, "{name}");
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    #[test]
    fn faint_text_stays_readable_on_any_picture() {
        for finish in &FINISHES {
            let panel = panel_opacity(0.4, finish.light, finish.surface, finish.muted);
            assert!((0.0..=0.4 / 3.0).contains(&panel));
            for picture in [Color32::BLACK, Color32::WHITE] {
                let surface = finish.surface.lerp_to_gamma(picture, panel);
                let ratio = contrast(finish.muted, surface);
                assert!(ratio >= 4.5, "{:?}: {ratio}", finish.theme);
            }
        }
    }

    #[test]
    fn high_contrast_uses_only_the_colors_of_the_system() {
        let colors = ContrastColors {
            window: [0; 3],
            text: [255; 3],
            control: [0; 3],
            control_text: [255, 255, 0],
            selected: [0, 128, 0],
            selected_text: [255; 3],
            disabled: [63, 242, 63],
            link: [255, 255, 0],
        };
        let finish = contrast_finish(&colors);
        assert!(!finish.light);
        let colors = named_colors(&finish, ChartPalette::Theme);
        let palette = Palette::new(&finish, colors, true);
        assert_eq!(
            (palette.background, palette.weak),
            (Color32::BLACK, Color32::WHITE)
        );
        assert!(contrast(palette.readout.memory, Color32::BLACK) >= 4.7);
    }

    #[test]
    fn every_theme_colors_a_gauge_that_is_almost_full() {
        for finish in &FINISHES {
            let colors = named_colors(finish, ChartPalette::Theme);
            let palette = Palette::new(finish, colors, false);
            let name = finish.theme;
            for (percent, color) in [
                (None, None),
                (Some(84.9), None),
                (Some(85.0), Some(palette.warning)),
                (Some(95.0), Some(palette.critical)),
            ] {
                assert_eq!(palette.alert(percent), color, "{name:?} {percent:?}");
            }
            // Not by their hue alone, which some eyes cannot tell apart.
            let apart = contrast(palette.warning, palette.critical);
            assert!(apart >= 1.5, "{name:?}: {apart}");
            let set = palette.readout;
            let resources = Resource::ALL.map(|resource| set.of(resource));
            // Otherwise the gauge of that resource would look the same as before.
            for (alert, other) in [
                (palette.warning, palette.critical),
                (palette.critical, palette.warning),
            ] {
                for color in resources.into_iter().chain([other]) {
                    let apart: u32 = std::iter::zip(alert.to_array(), color.to_array())
                        .map(|(a, b)| u32::from(a.abs_diff(b)))
                        .sum();
                    assert!(apart >= 40, "{name:?}: {alert:?} and {color:?}, {apart}");
                }
            }
        }
        let contrast = Palette {
            design: Design::PLAIN,
            ..Default::default()
        };
        assert_eq!(contrast.alert(Some(100.0)), None, "high contrast");
    }

    #[test]
    fn orbital_alone_uses_precision_telemetry() {
        let palette = |theme| {
            let finish = finish(theme, false);
            Palette::new(finish, named_colors(finish, ChartPalette::Theme), false)
        };
        let orbital = palette(settings::Theme::Orbital);
        assert!(orbital.precision_telemetry);
        assert!(orbital.instrument_grid);
        assert!(orbital.design.lines.glow);
        assert!(orbital.design.lines.fade);

        let polar = palette(settings::Theme::PolarVector);
        assert!(!polar.precision_telemetry);
        assert!(polar.instrument_grid);

        let porcelain = palette(settings::Theme::Porcelain);
        assert!(!porcelain.precision_telemetry);
        assert!(!porcelain.design.lines.glow);
        assert!(!porcelain.design.lines.fade);

        let dark = palette(settings::Theme::Dark);
        assert!(!dark.precision_telemetry);
        assert!(!dark.instrument_grid);
    }

    #[test]
    fn no_part_of_an_aurora_is_brighter_than_what_text_is_checked_on() {
        let skies: Vec<_> = FINISHES
            .iter()
            .filter(|finish| finish.layers.light.is_sky())
            .collect();
        assert_eq!(skies.len(), 2);
        for finish in skies {
            let sky = aurora(finish.layers.light, finish.surface);
            let ratio = |color: &Color32| contrast(*color, Color32::BLACK);
            let brightest = sky.pixels().iter().map(ratio).fold(0.0, f32::max);
            let most = ratio(&finish.highlight);
            // Nor so faint that it is not there.
            let range = most * 0.8..=most;
            assert!(
                range.contains(&brightest),
                "{:?}: {brightest} of {most}",
                finish.theme
            );
        }
    }

    #[test]
    fn the_tiles_of_hexagons_fit_together() {
        let tile = hexagons(false);
        let [wide, high] = tile.resolution();
        let at = |x: usize, y: usize| tile.pixels()[y * wide + x];
        // Both halves mirror each other, so the edges meet their own like.
        assert!((0..high).all(|y| at(0, y) == at(wide - 1, y)));
        assert!((0..wide).all(|x| at(x, 0) == at(x, high - 1)));
        let strongest = tile.pixels().iter().map(|pixel| pixel.a()).max().unwrap();
        assert!((HEXAGON_LINE / 2..=HEXAGON_LINE).contains(&strongest));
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
    fn only_the_corners_of_a_cut_are_cut() {
        let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 10.0));
        let mut round: Shape =
            eframe::egui::epaint::RectShape::filled(area, 4, DARK.surface).into();
        cut_corners(&mut round);
        assert!(matches!(round, Shape::Rect(_)));
        let mut shape = eframe::egui::epaint::RectShape::filled(area, cut(7), DARK.surface).into();
        cut_corners(&mut shape);
        let Shape::Path(path) = shape else {
            panic!("not cut")
        };
        // No more than half of the height.
        assert_eq!(path.points[1..3], [pos2(95.0, 0.0), pos2(100.0, 5.0)]);
    }

    #[test]
    fn instrument_themes_default_to_two_banks() {
        use settings::{GaugeSide, Gauges, Theme};
        for (theme, gauge) in [
            (Theme::PolarVector, Gauges::Vector),
            (Theme::Studio84, Gauges::Vu),
        ] {
            let finish = finish(theme, true);
            assert!(finish.light);
            assert_eq!(finish.design.arrangement.side, GaugeSide::Both);
            assert_eq!(finish.design.gauges, gauge);
            let palette = Palette::new(finish, named_colors(finish, ChartPalette::Theme), false);
            let screen = palette.chart_surface();
            assert!(screen.instrument_grid);
            assert_eq!(palette.card != screen.card, theme == Theme::Studio84);
            assert!(contrast(screen.card, screen.weak) >= 4.5);
            assert!(contrast(screen.card, screen.temperature) >= 4.5);
            assert!(contrast(screen.card, screen.chart.gpu) >= 3.5);
        }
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

    #[cfg(windows)]
    #[test]
    fn text_is_in_the_font_of_the_system() {
        let widths = [false, true].map(|installed| {
            let ctx = egui::Context::default();
            if installed {
                assert!(SYSTEM_FONTS.iter().all(|name| system_font(name).is_some()));
                install_fonts(&ctx);
            }
            let mut width = 0.0;
            let mut output = ctx.run_ui(Default::default(), |ui| {
                let text = "ResourceMon".to_owned();
                let text =
                    ui.painter()
                        .layout_no_wrap(text, FontId::proportional(40.0), Color32::RED);
                width = text.size().x;
            });
            output.textures_delta.clear();
            width
        });
        assert_ne!(widths[0], widths[1]);
    }
}
