//! WinMon's themes but for Frost, and its chart palettes, copied from its `ThemeFinishes.cs`, `ApplicationTheme.cs` and `ChartPalettes.cs`, and
//! Orbital, Airlock, Helix, Photon, LCARS, the two of Phosphor, Singularity, Corona and Solar Storm, which WinMon does not have. The designs, the accents of Copper and Gunmetal, and the tracks of Crystal, Gunmetal
//! and Slate are not from WinMon either.

use eframe::egui::Color32;

use crate::lang::mark;
use crate::settings::{ChartPalette, GaugeSide, GaugeWidth, Gauges, Theme};

pub struct Finish {
    pub theme: Theme,
    /// What "Match theme" stands for.
    pub palette: ChartPalette,
    pub light: bool,
    pub surface: Color32,
    pub raised: Color32,
    /// The title bar.
    pub chrome: Color32,
    pub header: Color32,
    /// Behind charts and process data.
    pub plot: Color32,
    pub selected: Color32,
    pub selected_text: Color32,
    /// The chosen one of several choices beside each other.
    pub segment: Color32,
    pub segment_text: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub line: Color32,
    pub track: Color32,
    pub highlight: Color32,
    /// `None` follows the CPU color.
    pub accent: Option<Color32>,
    pub layers: Layers,
    pub glass: Option<Glass>,
    pub design: Design,
}

/// What a theme changes besides colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Design {
    pub font: Typeface,
    /// Of headings, tabs and the values of gauges.
    pub display: Typeface,
    pub corners: Corners,
    /// What the gauges of the theme are. Any others can be chosen with it.
    pub gauges: Gauges,
    pub arrangement: Arrangement,
    pub lines: Lines,
    pub frames: Frames,
    /// Colors that fill buttons, which then have dark text.
    pub blocks: Option<[Color32; 4]>,
    pub alert: Option<Alert>,
}

/// Where the gauges of a theme are, as long as the user has not chosen a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrangement {
    /// Never [`GaugeSide::Theme`].
    pub side: GaugeSide,
    /// The width of the first gauge, as long as no gauge has one or a new row from the user.
    pub first: GaugeWidth,
}

impl Arrangement {
    pub const PLAIN: Self = Self::at(GaugeSide::Top);

    const fn at(side: GaugeSide) -> Self {
        let first = GaugeWidth::Normal;
        Self { side, first }
    }
}

/// The colors of a gauge whose resource is almost fully used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Alert {
    pub warning: Color32,
    /// Also that of errors.
    pub critical: Color32,
    /// Whether what is around the chart and the lists has the critical color too, as long as a gauge has it.
    pub frames: bool,
}

impl Alert {
    /// Percentages from which on a gauge has the colors.
    pub const WARNING: f64 = 85.0;
    pub const CRITICAL: f64 = 95.0;

    /// Whether a reading is critical, or `None` below a warning. High contrast has these too, without their colors.
    pub fn critical(percent: Option<f64>) -> Option<bool> {
        match percent? {
            Self::CRITICAL.. => Some(true),
            Self::WARNING.. => Some(false),
            _ => None,
        }
    }
}

impl Design {
    /// That of WinMon.
    pub const PLAIN: Self = Self {
        font: Typeface::System,
        display: Typeface::System,
        corners: Corners::Usual,
        gauges: Gauges::Bowl,
        arrangement: Arrangement::PLAIN,
        lines: Lines::PLAIN,
        frames: Frames::None,
        blocks: None,
        alert: None,
    };

    /// Whether blocks of color on the left hold the choices of the chart and of the lists.
    pub fn has_rail(&self) -> bool {
        self.frames == Frames::Rail && self.blocks.is_some()
    }
}

impl Default for Design {
    fn default() -> Self {
        Self::PLAIN
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Typeface {
    System,
    Saira,
    Exo,
    Oxanium,
    Antonio,
    ShareTech,
}

impl Typeface {
    /// Those that come with the app.
    pub const OWN: [Self; 5] = [
        Self::Saira,
        Self::Exo,
        Self::Oxanium,
        Self::Antonio,
        Self::ShareTech,
    ];
}

/// The corners of buttons, menus and dialogs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Corners {
    /// A little round.
    Usual,
    /// Straight cuts at the upper right and the lower left.
    Cut,
    /// Half circles at both ends of a button.
    Round,
    Square,
}

/// How charts draw their lines and what is behind them. Every part goes with every other one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lines {
    pub form: Form,
    pub guides: Guides,
    pub ends: Ends,
    /// Whether solid lines have a glow around them.
    pub glow: bool,
    /// Whether the area below a line fades toward the bottom. In Overlay, that of the first line is always filled then.
    pub fade: bool,
    /// Whether that area is in upright strips, as the light of an aurora.
    pub strips: bool,
    /// Whether each resource has a width and dashes of its own, for palettes in which one hue cannot tell them apart.
    pub patterns: bool,
}

impl Lines {
    pub const PLAIN: Self = Self {
        form: Form::Direct,
        guides: Guides::Grid,
        ends: Ends::Plain,
        glow: false,
        fade: false,
        strips: false,
        patterns: false,
    };
    const NAMED: Self = Self {
        guides: Guides::Crosses,
        ends: Ends::Names,
        ..Self::PLAIN
    };
    const GLOWING: Self = Self {
        ends: Ends::Ring,
        glow: true,
        fade: true,
        ..Self::PLAIN
    };
}

/// The way of a line from one reading to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Direct,
    Pulse,
    /// Only level or upright.
    Steps,
    /// As columns in Small multiples, and as thicker lines elsewhere.
    Columns,
}

/// What is behind the lines. Small graphs have a grid instead of crosses and dots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Guides {
    /// Only a line at the bottom.
    None,
    Grid,
    Crosses,
    Dots,
}

/// What is at the ends of the lines of Overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ends {
    Plain,
    /// The name and the value of each line, where they fit.
    Names,
    /// A dot in a ring, on the first line only.
    Ring,
    /// A square on each line.
    Squares,
}

/// What is around each gauge, the chart and the lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frames {
    /// Only lines between them.
    None,
    /// A panel with cut corners for each.
    Cut,
    /// Marks at the corners of the chart and of the lists.
    Brackets,
    /// A bright line above the chart and above the lists.
    Edge,
    /// A line around each gauge, and one below tabs that rises around the chosen one.
    Wrapped,
    /// Blocks of color on the left, which hold the choices of the chart and of the lists.
    Rail,
}

/// What is drawn over the plain colors. Every part goes with every other one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Layers {
    pub reflection: Reflection,
    pub light: Light,
    pub pattern: Pattern,
    /// Around menus and dialogs, and around the panels of [`Frames::Brackets`]: a dark color is a shadow, a bright one
    /// a glow.
    pub halo: Option<Color32>,
}

impl Layers {
    pub const PLAIN: Self = Self {
        reflection: Reflection::None,
        light: Light::None,
        pattern: Pattern::None,
        halo: None,
    };
    const BRUSHED: Self = Self {
        reflection: Reflection::Metal,
        pattern: Pattern::Grain,
        ..Self::PLAIN
    };
    const SHEEN: Self = Self {
        reflection: Reflection::Glass,
        ..Self::PLAIN
    };
    const GLOW: Self = Self {
        light: Light::Above,
        ..Self::PLAIN
    };
    const SCREEN: Self = Self {
        light: Light::Screen,
        ..Self::PLAIN
    };
    /// Of paper on a desk.
    const SHADOW: Self = Self {
        halo: Some(Color32::from_black_alpha(0x40)),
        ..Self::PLAIN
    };
}

/// A soft reflection across headers in the highlight color.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Reflection {
    #[default]
    None,
    /// From top to bottom.
    Metal,
    /// From side to side.
    Glass,
}

/// Light in the highlight color on the background of the window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Light {
    #[default]
    None,
    Above,
    /// In the middle, with the lines of an old screen, behind everything.
    Screen,
    /// The rays of an aurora around a point overhead, behind everything. No part of them is brighter than the highlight color.
    Rays,
    /// The same with the curtains of an aurora.
    Curtains,
}

impl Light {
    /// Whether it is a sky, which fills the window.
    pub fn is_sky(self) -> bool {
        matches!(self, Self::Rays | Self::Curtains)
    }
}

/// A faint pattern on the background and on headers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Pattern {
    #[default]
    None,
    /// Fine horizontal lines, as on brushed metal.
    Grain,
    Hexagons,
    /// Behind charts too.
    Stars,
}

/// What Windows draws behind the window, and how opaque the surfaces over it are.
pub struct Glass {
    #[cfg_attr(not(windows), allow(dead_code))]
    pub blur: Blur,
    pub surface: u8,
    pub header: u8,
    pub chrome: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blur {
    /// The desktop picture only.
    Mica,
    /// Everything behind the window.
    Acrylic,
}

const fn hex(rgb: u32) -> Color32 {
    let [_, red, green, blue] = rgb.to_be_bytes();
    Color32::from_rgb(red, green, blue)
}

pub const LIGHT: &Finish = &FINISHES[0];
pub const DARK: &Finish = &FINISHES[1];

/// Of an old terminal with one color.
const PHOSPHOR: Design = Design {
    font: Typeface::ShareTech,
    display: Typeface::ShareTech,
    corners: Corners::Square,
    gauges: Gauges::Geiger,
    arrangement: Arrangement::at(GaugeSide::Bottom),
    lines: Lines {
        guides: Guides::Dots,
        ends: Ends::Names,
        patterns: true,
        ..Lines::GLOWING
    },
    frames: Frames::Wrapped,
    blocks: None,
    alert: Some(Alert {
        warning: hex(0xE4FF6B),
        critical: hex(0xFFA836),
        frames: false,
    }),
};

/// Of an aurora at night.
const AURORA: Design = Design {
    font: Typeface::Exo,
    display: Typeface::Exo,
    corners: Corners::Round,
    lines: Lines {
        guides: Guides::None,
        ends: Ends::Names,
        strips: true,
        ..Lines::GLOWING
    },
    ..Design::PLAIN
};

pub static FINISHES: [Finish; 34] = [
    Finish {
        theme: Theme::Light,
        palette: ChartPalette::Classic,
        light: true,
        surface: hex(0xF0F5FA),
        raised: hex(0xFFFFFF),
        chrome: hex(0xDCE7F1),
        header: hex(0xE5EEF7),
        plot: hex(0xFFFFFF),
        selected: hex(0x1469B5),
        selected_text: hex(0xFFFFFF),
        segment: hex(0x1469B5),
        segment_text: hex(0xFFFFFF),
        text: hex(0x20334A),
        muted: hex(0x465D78),
        line: hex(0xCCD9E5),
        track: hex(0xCCD9E5),
        highlight: hex(0xFFFFFF),
        accent: Some(hex(0x1469B5)),
        layers: Layers::PLAIN,
        glass: None,
        design: Design {
            corners: Corners::Round,
            blocks: Some([hex(0xCFE1F2), hex(0xCFE1F2), hex(0xCFE1F2), hex(0x1469B5)]),
            alert: Some(Alert {
                warning: hex(0x6E3206),
                critical: hex(0xC8102E),
                frames: false,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::Dark,
        palette: ChartPalette::Classic,
        light: false,
        surface: hex(0x15191E),
        raised: hex(0x20262D),
        chrome: hex(0x30343B),
        header: hex(0x252A31),
        plot: hex(0x15191E),
        selected: hex(0x3D4855),
        selected_text: hex(0xEDF2F6),
        segment: hex(0xD5DEE8),
        segment_text: hex(0x15191E),
        text: hex(0xEDF2F6),
        muted: hex(0xB3BDC8),
        line: hex(0x35404B),
        track: hex(0x35404B),
        highlight: hex(0xFFFFFF),
        accent: None,
        layers: Layers::PLAIN,
        glass: None,
        design: Design {
            corners: Corners::Round,
            blocks: Some([hex(0x3B4551), hex(0x3B4551), hex(0x3B4551), hex(0xD5DEE8)]),
            alert: Some(Alert {
                warning: hex(0xFFA53D),
                critical: hex(0xFF5C5C),
                frames: false,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::Candy,
        palette: ChartPalette::Candy,
        light: true,
        surface: hex(0xFFF8F1),
        raised: hex(0xFFF2DD),
        chrome: hex(0xF7A6C7),
        header: hex(0xFBD3E2),
        plot: hex(0xFFFCF9),
        selected: hex(0xC71D68),
        selected_text: hex(0xFFFFFF),
        segment: hex(0xC71D68),
        segment_text: hex(0xFFFFFF),
        text: hex(0x2E2134),
        muted: hex(0x655369),
        line: hex(0xD3C6CE),
        track: hex(0xD9D2D2),
        highlight: hex(0xFF78AA),
        accent: Some(hex(0xBF155D)),
        layers: Layers::SHADOW,
        glass: None,
        design: Design {
            corners: Corners::Round,
            lines: Lines {
                fade: true,
                ..Lines::PLAIN
            },
            alert: Some(Alert {
                warning: hex(0x853000),
                critical: hex(0xD6004F),
                frames: false,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::Copper,
        palette: ChartPalette::Copper,
        light: false,
        surface: hex(0x574033),
        raised: hex(0x71503E),
        chrome: hex(0xA67556),
        header: hex(0x77513C),
        plot: hex(0x1E1511),
        selected: hex(0xB77A4D),
        selected_text: hex(0x15191E),
        segment: hex(0x96664B),
        segment_text: hex(0xFFFFFF),
        text: hex(0xFFF1E6),
        muted: hex(0xE0BEAA),
        line: hex(0x956E59),
        track: hex(0x7D5F4E),
        highlight: hex(0xEFC398),
        accent: Some(hex(0xEFC398)),
        layers: Layers::BRUSHED,
        glass: None,
        design: Design {
            gauges: Gauges::Geiger,
            lines: Lines {
                guides: Guides::Dots,
                ..Lines::PLAIN
            },
            alert: Some(Alert {
                warning: hex(0xFFE566),
                critical: hex(0xFF9D86),
                frames: false,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::Crystal,
        palette: ChartPalette::CoolTech,
        light: false,
        surface: hex(0x1C2938),
        raised: hex(0x344B61),
        chrome: hex(0x537399),
        header: hex(0x435E7D),
        plot: hex(0x121B27),
        selected: hex(0x426992),
        selected_text: hex(0xFFFFFF),
        segment: hex(0x516C89),
        segment_text: hex(0xFFFFFF),
        text: hex(0xEDF5FC),
        muted: hex(0xC5D3E0),
        line: hex(0x5A7894),
        track: hex(0x425466),
        highlight: hex(0x95C5E7),
        accent: Some(hex(0xA5D0F2)),
        layers: Layers::SHEEN,
        glass: Some(Glass {
            blur: Blur::Mica,
            surface: 240,
            header: 229,
            chrome: 215,
        }),
        design: Design {
            display: Typeface::Oxanium,
            corners: Corners::Cut,
            gauges: Gauges::SegmentedArc,
            alert: Some(Alert {
                warning: hex(0xFFC23D),
                critical: hex(0xFF4F8F),
                frames: false,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::Evergreen,
        palette: ChartPalette::EarthTones,
        light: false,
        surface: hex(0x172522),
        raised: hex(0x23352F),
        chrome: hex(0x30463D),
        header: hex(0x273C34),
        plot: hex(0x111E1B),
        selected: hex(0x456C4B),
        selected_text: hex(0xFFFFFF),
        segment: hex(0x345540),
        segment_text: hex(0xFFFFFF),
        text: hex(0xEFF3EA),
        muted: hex(0xBFCCBE),
        line: hex(0x52665A),
        track: hex(0x3D5045),
        highlight: hex(0x78967A),
        accent: Some(hex(0x87B782)),
        layers: Layers::PLAIN,
        glass: None,
        design: Design {
            corners: Corners::Round,
            lines: Lines {
                fade: true,
                ..Lines::NAMED
            },
            alert: Some(Alert {
                warning: hex(0xFFC629),
                critical: hex(0xFF475C),
                frames: false,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::Gunmetal,
        palette: ChartPalette::Gunmetal,
        light: false,
        surface: hex(0x1D252C),
        raised: hex(0x2A343D),
        chrome: hex(0x3A454D),
        header: hex(0x303B43),
        plot: hex(0x151D26),
        selected: hex(0x49687C),
        selected_text: hex(0xFFFFFF),
        segment: hex(0x465B68),
        segment_text: hex(0xFFFFFF),
        text: hex(0xECF3F5),
        muted: hex(0xB6C5CB),
        line: hex(0x53626B),
        track: hex(0x495761),
        highlight: hex(0x849BA6),
        accent: Some(hex(0x9CC3DA)),
        layers: Layers::BRUSHED,
        glass: None,
        design: Design {
            font: Typeface::Saira,
            display: Typeface::Saira,
            corners: Corners::Cut,
            gauges: Gauges::SegmentedArc,
            alert: Some(Alert {
                warning: hex(0xF7DA6E),
                critical: hex(0xFF5289),
                frames: false,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::Midnight,
        palette: ChartPalette::Neon,
        light: false,
        surface: hex(0x101A28),
        raised: hex(0x1B2A3D),
        chrome: hex(0x23364C),
        header: hex(0x1D3045),
        plot: hex(0x0D1724),
        selected: hex(0x315A82),
        selected_text: hex(0xFFFFFF),
        segment: hex(0x294766),
        segment_text: hex(0xFFFFFF),
        text: hex(0xEAF1F7),
        muted: hex(0xB9C9D8),
        line: hex(0x43566A),
        track: hex(0x52677D),
        highlight: hex(0x1B3350),
        accent: Some(hex(0x477DAE)),
        layers: Layers::GLOW,
        glass: None,
        design: Design {
            display: Typeface::Exo,
            corners: Corners::Round,
            gauges: Gauges::Cockpit,
            lines: Lines::GLOWING,
            alert: Some(Alert {
                warning: hex(0xFFBF52),
                critical: hex(0xFF5266),
                frames: false,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::Porcelain,
        palette: ChartPalette::Ocean,
        light: true,
        surface: hex(0xF5F2EB),
        raised: hex(0xFFFEFA),
        chrome: hex(0xE8E2D8),
        header: hex(0xEEE9E0),
        plot: hex(0xFFFEFA),
        selected: hex(0x365F85),
        selected_text: hex(0xFFFFFF),
        segment: hex(0xD6E4EF),
        segment_text: hex(0x242B31),
        text: hex(0x242B31),
        muted: hex(0x59636A),
        line: hex(0xCCC5B9),
        track: hex(0xD5D0C7),
        highlight: hex(0xFFFEFA),
        accent: Some(hex(0x365F85)),
        layers: Layers::SHADOW,
        glass: None,
        design: Design {
            gauges: Gauges::Orbit,
            lines: Lines::NAMED,
            alert: Some(Alert {
                warning: hex(0x6B400F),
                critical: hex(0xCB0B2B),
                frames: false,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::Prism,
        palette: ChartPalette::Arcade,
        light: false,
        surface: hex(0x1A2031),
        raised: hex(0x303A53),
        chrome: hex(0x332F5C),
        header: hex(0x303A63),
        plot: hex(0x101624),
        selected: hex(0x455A91),
        selected_text: hex(0xFFFFFF),
        segment: hex(0x43527A),
        segment_text: hex(0xFFFFFF),
        text: hex(0xF1F2FF),
        muted: hex(0xC0C3E0),
        line: hex(0x5467A0),
        track: hex(0x3F4A6B),
        highlight: hex(0x8C76D7),
        accent: Some(hex(0x8DCAFF)),
        layers: Layers::SHEEN,
        glass: Some(Glass {
            blur: Blur::Mica,
            surface: 238,
            header: 224,
            chrome: 216,
        }),
        design: Design {
            corners: Corners::Cut,
            lines: Lines {
                guides: Guides::Dots,
                ..Lines::GLOWING
            },
            alert: Some(Alert {
                warning: hex(0xFFC23D),
                critical: hex(0xFF7F7A),
                frames: false,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::Sapphire,
        palette: ChartPalette::Tropical,
        light: false,
        surface: hex(0x10213C),
        raised: hex(0x1B3050),
        chrome: hex(0x19395F),
        header: hex(0x1A3658),
        plot: hex(0x0B1930),
        selected: hex(0x315D90),
        selected_text: hex(0xFFFFFF),
        segment: hex(0x2B527F),
        segment_text: hex(0xFFFFFF),
        text: hex(0xF1F6FF),
        muted: hex(0xC2D2E5),
        line: hex(0x496787),
        track: hex(0x56718E),
        highlight: hex(0x4E82B1),
        accent: Some(hex(0x5C9BE0)),
        layers: Layers::SHEEN,
        glass: Some(Glass {
            blur: Blur::Acrylic,
            surface: 228,
            header: 224,
            chrome: 208,
        }),
        design: Design {
            gauges: Gauges::BottomBar,
            lines: Lines::GLOWING,
            frames: Frames::Edge,
            alert: Some(Alert {
                warning: hex(0xFFD666),
                critical: hex(0xF8818F),
                frames: false,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::Slate,
        palette: ChartPalette::Ocean,
        light: false,
        surface: hex(0x2B3A48),
        raised: hex(0x3D5061),
        chrome: hex(0x526878),
        header: hex(0x4D6374),
        plot: hex(0x111A23),
        selected: hex(0x56768C),
        selected_text: hex(0xFFFFFF),
        segment: hex(0x566E80),
        segment_text: hex(0xFFFFFF),
        text: hex(0xF1F6F9),
        muted: hex(0xCAD6DD),
        line: hex(0x647986),
        track: hex(0x556774),
        highlight: hex(0xB7CBD7),
        accent: Some(hex(0xB6CAD7)),
        layers: Layers::PLAIN,
        glass: Some(Glass {
            blur: Blur::Acrylic,
            surface: 210,
            header: 205,
            chrome: 190,
        }),
        design: Design {
            corners: Corners::Square,
            gauges: Gauges::SegmentedBar,
            lines: Lines::NAMED,
            alert: Some(Alert {
                warning: hex(0xFFFC66),
                critical: hex(0xFF8165),
                frames: false,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::Wildberry,
        palette: ChartPalette::Wildberry,
        light: false,
        surface: hex(0x211629),
        raised: hex(0x38203F),
        chrome: hex(0x492447),
        header: hex(0x4A2549),
        plot: hex(0x1D1424),
        selected: hex(0x753259),
        selected_text: hex(0xFFF3F9),
        segment: hex(0x5C2B4F),
        segment_text: hex(0xFFF3F9),
        text: hex(0xFFF1FA),
        muted: hex(0xD0AFC8),
        line: hex(0x69405F),
        track: hex(0x4F3A4C),
        highlight: hex(0xBA5A8A),
        accent: Some(hex(0xE36B9D)),
        layers: Layers::PLAIN,
        glass: None,
        design: Design {
            corners: Corners::Round,
            gauges: Gauges::Rings,
            lines: Lines::GLOWING,
            alert: Some(Alert {
                warning: hex(0xEBF20D),
                critical: hex(0xFF6052),
                frames: false,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::Orbital,
        palette: ChartPalette::Orbital,
        light: false,
        surface: hex(0x0B1013),
        raised: hex(0x243138),
        chrome: hex(0x182126),
        header: hex(0x141C21),
        plot: hex(0x0E1417),
        selected: hex(0x5A3A1C),
        selected_text: hex(0xFFC48D),
        segment: hex(0xFFA04A),
        segment_text: hex(0x14100A),
        text: hex(0xE3E9EA),
        muted: hex(0x9FB0B7),
        line: hex(0x2D3A40),
        track: hex(0x3A4A51),
        highlight: hex(0xFFFFFF),
        accent: Some(hex(0xFFA04A)),
        layers: Layers::PLAIN,
        glass: None,
        design: Design {
            font: Typeface::Saira,
            display: Typeface::Saira,
            corners: Corners::Cut,
            gauges: Gauges::Orbit,
            arrangement: Arrangement::at(GaugeSide::Both),
            lines: Lines {
                guides: Guides::Grid,
                ends: Ends::Names,
                glow: true,
                fade: true,
                ..Lines::PLAIN
            },
            frames: Frames::Cut,
            blocks: None,
            alert: Some(Alert {
                warning: hex(0xFFD84D),
                critical: hex(0xFF4D3D),
                frames: false,
            }),
        },
    },
    Finish {
        theme: Theme::Airlock,
        palette: ChartPalette::Airlock,
        light: true,
        surface: hex(0xDFE6EE),
        raised: hex(0xFFFFFF),
        chrome: hex(0xF7F9FC),
        header: hex(0xF4F7FA),
        plot: hex(0xFFFFFF),
        selected: hex(0x1D3FE0),
        selected_text: hex(0xFFFFFF),
        segment: hex(0x1D3FE0),
        segment_text: hex(0xFFFFFF),
        text: hex(0x0F1B2E),
        muted: hex(0x4B5A70),
        line: hex(0xAAB8C8),
        track: hex(0xCCD7E3),
        highlight: hex(0xEFF3F8),
        accent: Some(hex(0x1D3FE0)),
        layers: Layers::GLOW,
        glass: None,
        design: Design {
            font: Typeface::Oxanium,
            display: Typeface::Oxanium,
            corners: Corners::Cut,
            gauges: Gauges::Turbine,
            arrangement: Arrangement::at(GaugeSide::Both),
            lines: Lines {
                fade: true,
                ..Lines::NAMED
            },
            frames: Frames::Cut,
            blocks: None,
            alert: Some(Alert {
                warning: hex(0x6B3F00),
                critical: hex(0xD0101C),
                frames: false,
            }),
        },
    },
    Finish {
        theme: Theme::Helix,
        palette: ChartPalette::Helix,
        light: false,
        surface: hex(0x071728),
        raised: hex(0x12304A),
        chrome: hex(0x12293C),
        header: hex(0x0D2338),
        plot: hex(0x091B2E),
        selected: hex(0x1C4A66),
        selected_text: hex(0xF2FAFF),
        segment: hex(0xBDF1FF),
        segment_text: hex(0x05202F),
        text: hex(0xDDEEF8),
        muted: hex(0xA9C6DC),
        line: hex(0x1F4361),
        track: hex(0x1D3C5A),
        highlight: hex(0x0F3353),
        accent: Some(hex(0x7FE6FF)),
        layers: Layers {
            pattern: Pattern::Hexagons,
            halo: Some(Color32::from_rgba_premultiplied(0x0E, 0x2A, 0x33, 0x38)),
            ..Layers::GLOW
        },
        glass: None,
        design: Design {
            font: Typeface::Exo,
            display: Typeface::Exo,
            corners: Corners::Round,
            gauges: Gauges::Rings,
            arrangement: Arrangement::at(GaugeSide::Right),
            lines: Lines::GLOWING,
            frames: Frames::Brackets,
            blocks: None,
            alert: Some(Alert {
                warning: hex(0xFF9B29),
                critical: hex(0xFF4D5E),
                frames: false,
            }),
        },
    },
    Finish {
        theme: Theme::Photon,
        palette: ChartPalette::Photon,
        light: false,
        surface: hex(0x000000),
        raised: hex(0x071820),
        chrome: hex(0x071820),
        header: hex(0x04090D),
        plot: hex(0x000000),
        selected: hex(0x4A2208),
        selected_text: hex(0xFFD2AD),
        segment: hex(0x19E3FF),
        segment_text: hex(0x00161C),
        text: hex(0xDCEDF4),
        muted: hex(0x8FAAB8),
        line: hex(0x1E3542),
        track: hex(0x1E3542),
        highlight: hex(0xFFFFFF),
        accent: Some(hex(0x19E3FF)),
        layers: Layers::PLAIN,
        glass: None,
        design: Design {
            font: Typeface::Oxanium,
            display: Typeface::Oxanium,
            corners: Corners::Square,
            gauges: Gauges::Trail,
            arrangement: Arrangement {
                first: GaugeWidth::Row,
                ..Arrangement::PLAIN
            },
            lines: Lines {
                form: Form::Steps,
                ends: Ends::Squares,
                glow: true,
                ..Lines::PLAIN
            },
            frames: Frames::Edge,
            blocks: None,
            alert: Some(Alert {
                warning: hex(0xFFB000),
                critical: hex(0xFF4060),
                frames: true,
            }),
        },
    },
    Finish {
        theme: Theme::Lcars,
        palette: ChartPalette::Lcars,
        light: false,
        surface: hex(0x000000),
        raised: hex(0x241E2C),
        chrome: hex(0x1C1822),
        header: hex(0x000000),
        plot: hex(0x000000),
        selected: hex(0xFF9A3C),
        selected_text: hex(0x000000),
        segment: hex(0xFFF4E2),
        segment_text: hex(0x000000),
        text: hex(0xF3E9DC),
        muted: hex(0xB9ADC4),
        line: hex(0x3A3442),
        track: hex(0x2E2935),
        highlight: hex(0xFFFFFF),
        accent: Some(hex(0xFF9A3C)),
        layers: Layers::PLAIN,
        glass: None,
        design: Design {
            font: Typeface::Antonio,
            display: Typeface::Antonio,
            corners: Corners::Round,
            gauges: Gauges::Blocks,
            arrangement: Arrangement::PLAIN,
            lines: Lines {
                form: Form::Columns,
                guides: Guides::None,
                ..Lines::PLAIN
            },
            frames: Frames::Rail,
            blocks: Some([hex(0xCBA2F0), hex(0x9DB4FF), hex(0xFFCF87), hex(0xEE8278)]),
            // Red alert.
            alert: Some(Alert {
                warning: hex(0xFFE14D),
                critical: hex(0xFF4A3D),
                frames: true,
            }),
        },
    },
    Finish {
        theme: Theme::Phosphor,
        palette: ChartPalette::Phosphor,
        light: false,
        surface: hex(0x031008),
        raised: hex(0x06200F),
        chrome: hex(0x031008),
        header: hex(0x031008),
        plot: hex(0x031008),
        selected: hex(0x3DFF74),
        selected_text: hex(0x031008),
        segment: hex(0x3DFF74),
        segment_text: hex(0x031008),
        text: hex(0xB6FFC4),
        muted: hex(0x27B553),
        line: hex(0x125C2B),
        track: hex(0x125C2B),
        highlight: hex(0x0B2A15),
        accent: Some(hex(0x3DFF74)),
        layers: Layers::SCREEN,
        glass: None,
        design: PHOSPHOR,
    },
    Finish {
        theme: Theme::PhosphorAmber,
        palette: ChartPalette::PhosphorAmber,
        light: false,
        surface: hex(0x120B02),
        raised: hex(0x221504),
        chrome: hex(0x120B02),
        header: hex(0x120B02),
        plot: hex(0x120B02),
        selected: hex(0xFFB02E),
        selected_text: hex(0x120B02),
        segment: hex(0xFFB02E),
        segment_text: hex(0x120B02),
        text: hex(0xFFE6B0),
        muted: hex(0xC98518),
        line: hex(0x6B440A),
        track: hex(0x6B440A),
        highlight: hex(0x2B1C05),
        accent: Some(hex(0xFFB02E)),
        layers: Layers::SCREEN,
        glass: None,
        design: Design {
            alert: Some(Alert {
                warning: hex(0xFF9A5C),
                critical: hex(0xFF4F33),
                frames: false,
            }),
            ..PHOSPHOR
        },
    },
    Finish {
        theme: Theme::Singularity,
        palette: ChartPalette::Singularity,
        light: false,
        surface: hex(0x000000),
        raised: hex(0x1A100A),
        chrome: hex(0x000000),
        header: hex(0x000000),
        plot: hex(0x000000),
        selected: hex(0x4A2A10),
        selected_text: hex(0xFFF1DE),
        segment: hex(0xFFA84A),
        segment_text: hex(0x1E0F02),
        text: hex(0xFFF1DE),
        muted: hex(0xCDAE8E),
        line: hex(0x4B3220),
        track: hex(0x3A2719),
        highlight: hex(0xFFD9A8),
        accent: Some(hex(0xFF9A3D)),
        layers: Layers {
            pattern: Pattern::Stars,
            halo: Some(Color32::from_rgba_premultiplied(0x38, 0x1E, 0x0A, 0x38)),
            ..Layers::PLAIN
        },
        glass: None,
        design: Design {
            font: Typeface::Exo,
            display: Typeface::Exo,
            corners: Corners::Round,
            gauges: Gauges::BlackHole,
            arrangement: Arrangement::PLAIN,
            lines: Lines {
                guides: Guides::None,
                ends: Ends::Names,
                ..Lines::GLOWING
            },
            frames: Frames::None,
            blocks: None,
            alert: Some(Alert {
                warning: hex(0xFFD34D),
                critical: hex(0xFF5247),
                frames: false,
            }),
        },
    },
    Finish {
        theme: Theme::Corona,
        palette: ChartPalette::Corona,
        light: false,
        surface: hex(0x050C14),
        raised: hex(0x0B1E29),
        chrome: hex(0x050C14),
        header: hex(0x050C14),
        plot: hex(0x050C14),
        selected: hex(0x14493A),
        selected_text: hex(0xEAF6FF),
        segment: hex(0x5CF0A0),
        segment_text: hex(0x04231A),
        text: hex(0xEAF6FF),
        muted: hex(0xA9C2CF),
        line: hex(0x24434F),
        track: hex(0x35525E),
        highlight: hex(0x1A5743),
        accent: Some(hex(0x5CF0A0)),
        layers: Layers {
            light: Light::Rays,
            pattern: Pattern::Stars,
            halo: Some(Color32::from_rgba_premultiplied(0x0A, 0x2C, 0x22, 0x38)),
            ..Layers::PLAIN
        },
        glass: None,
        design: Design {
            gauges: Gauges::Corona,
            alert: Some(Alert {
                warning: hex(0xFFD75A),
                critical: hex(0xFF7373),
                frames: false,
            }),
            ..AURORA
        },
    },
    Finish {
        theme: Theme::SolarStorm,
        palette: ChartPalette::SolarStorm,
        light: false,
        surface: hex(0x0C0616),
        raised: hex(0x1D0E2A),
        chrome: hex(0x0C0616),
        header: hex(0x0C0616),
        plot: hex(0x0C0616),
        selected: hex(0x5A2350),
        selected_text: hex(0xFBEFF8),
        segment: hex(0xFF85CB),
        segment_text: hex(0x33061F),
        text: hex(0xFBEFF8),
        muted: hex(0xD3B8D2),
        line: hex(0x4A2A58),
        track: hex(0x55396A),
        highlight: hex(0x1B5545),
        accent: Some(hex(0xFF85CB)),
        layers: Layers {
            light: Light::Curtains,
            pattern: Pattern::Stars,
            halo: Some(Color32::from_rgba_premultiplied(0x30, 0x10, 0x28, 0x38)),
            ..Layers::PLAIN
        },
        glass: None,
        design: Design {
            gauges: Gauges::Ribbon,
            alert: Some(Alert {
                warning: hex(0xFFD75A),
                critical: hex(0xFF6464),
                frames: false,
            }),
            ..AURORA
        },
    },
    Finish {
        theme: Theme::EventHorizon,
        palette: ChartPalette::EventHorizon,
        light: false,
        surface: hex(0x090B18),
        raised: hex(0x13182B),
        chrome: hex(0x0E1021),
        header: hex(0x1B2039),
        plot: hex(0x060914),
        selected: hex(0x36305C),
        selected_text: hex(0xFFFFFF),
        segment: hex(0x78FFE0),
        segment_text: hex(0x04171B),
        text: hex(0xF2F5FF),
        muted: hex(0xADBAD7),
        line: hex(0x354365),
        track: hex(0x304160),
        highlight: hex(0xB99AFF),
        accent: Some(hex(0x78FFE0)),
        layers: Layers::PLAIN,
        glass: None,
        design: Design {
            display: Typeface::Oxanium,
            corners: Corners::Cut,
            gauges: Gauges::Reactor,
            arrangement: Arrangement {
                first: GaugeWidth::Double,
                ..Arrangement::PLAIN
            },
            frames: Frames::Cut,
            lines: Lines {
                form: Form::Pulse,
                guides: Guides::Crosses,
                ends: Ends::Ring,
                glow: true,
                fade: true,
                ..Lines::PLAIN
            },
            alert: Some(Alert {
                warning: hex(0xFFBA55),
                critical: hex(0xFF536F),
                frames: true,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::PolarVector,
        palette: ChartPalette::PolarVector,
        light: true,
        surface: hex(0xF3F9FF),
        raised: hex(0xFFFFFF),
        chrome: hex(0xEBF5FF),
        header: hex(0xE4F2FF),
        plot: hex(0xFAFDFF),
        selected: hex(0x094BDC),
        selected_text: hex(0xFFFFFF),
        segment: hex(0x094BDC),
        segment_text: hex(0xFFFFFF),
        text: hex(0x08183E),
        muted: hex(0x344C70),
        line: hex(0x83B4EA),
        track: hex(0xB5D4F4),
        highlight: hex(0xFFFFFF),
        accent: Some(hex(0x094BDC)),
        layers: Layers {
            reflection: Reflection::Glass,
            pattern: Pattern::None,
            ..Layers::SHADOW
        },
        glass: None,
        design: Design {
            display: Typeface::Exo,
            corners: Corners::Cut,
            gauges: Gauges::Vector,
            arrangement: Arrangement::at(GaugeSide::Both),
            frames: Frames::Cut,
            lines: Lines {
                // Its palette is one hue.
                patterns: true,
                ..Lines::PLAIN
            },
            alert: Some(Alert {
                warning: hex(0x6B3F00),
                critical: hex(0xD0101C),
                frames: false,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::Studio84,
        palette: ChartPalette::Studio84,
        light: true,
        surface: hex(0xF1DFC4),
        raised: hex(0xFFF2DA),
        chrome: hex(0xDFC49E),
        header: hex(0xE7CEAC),
        plot: hex(0xFAECD6),
        selected: hex(0xD9A866),
        selected_text: hex(0x241405),
        segment: hex(0xAC3900),
        segment_text: hex(0xFFFFFF),
        text: hex(0x271809),
        muted: hex(0x58412D),
        line: hex(0x987854),
        track: hex(0xC8AC84),
        highlight: hex(0xFFF4DB),
        accent: Some(hex(0xAC3900)),
        layers: Layers {
            reflection: Reflection::Metal,
            pattern: Pattern::Grain,
            ..Layers::SHADOW
        },
        glass: None,
        design: Design {
            display: Typeface::Antonio,
            corners: Corners::Usual,
            gauges: Gauges::Vu,
            arrangement: Arrangement::at(GaugeSide::Both),
            frames: Frames::Wrapped,
            lines: Lines {
                glow: true,
                ..Lines::PLAIN
            },
            alert: Some(Alert {
                warning: hex(0x4A4200),
                critical: hex(0xBB1825),
                frames: false,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::QuantumColumns,
        palette: ChartPalette::QuantumColumns,
        light: false,
        surface: hex(0x050817),
        raised: hex(0x101B30),
        chrome: hex(0x071120),
        header: hex(0x0A1729),
        plot: hex(0x030813),
        selected: hex(0x123F62),
        selected_text: hex(0xF5FBFF),
        segment: hex(0x43F2FF),
        segment_text: hex(0x021318),
        text: hex(0xF2F7FF),
        muted: hex(0xA9BED8),
        line: hex(0x27516E),
        track: hex(0x29445E),
        highlight: hex(0x17385A),
        accent: Some(hex(0x43F2FF)),
        layers: Layers {
            pattern: Pattern::Stars,
            halo: Some(Color32::from_rgba_premultiplied(0x18, 0x85, 0xA8, 0x35)),
            ..Layers::PLAIN
        },
        glass: None,
        design: Design {
            font: Typeface::Exo,
            display: Typeface::Oxanium,
            corners: Corners::Cut,
            gauges: Gauges::QuantumColumn,
            arrangement: Arrangement::at(GaugeSide::Left),
            frames: Frames::Cut,
            lines: Lines {
                form: Form::Pulse,
                guides: Guides::Grid,
                ends: Ends::Names,
                glow: true,
                fade: true,
                ..Lines::PLAIN
            },
            alert: Some(Alert {
                warning: hex(0xFF9B42),
                critical: hex(0xFF4D74),
                frames: true,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::VectorCells,
        palette: ChartPalette::VectorCells,
        light: false,
        surface: hex(0x040B14),
        raised: hex(0x0C1A29),
        chrome: hex(0x06101D),
        header: hex(0x071522),
        plot: hex(0x020811),
        selected: hex(0x12384E),
        selected_text: hex(0xF4FCFF),
        segment: hex(0x27E8F2),
        segment_text: hex(0x001416),
        text: hex(0xEFF8FF),
        muted: hex(0xA7BDD1),
        line: hex(0x24546B),
        track: hex(0x31566C),
        highlight: hex(0x12364B),
        accent: Some(hex(0x27E8F2)),
        layers: Layers {
            pattern: Pattern::Stars,
            ..Layers::PLAIN
        },
        glass: None,
        design: Design {
            font: Typeface::Saira,
            display: Typeface::Oxanium,
            corners: Corners::Cut,
            gauges: Gauges::VectorCells,
            arrangement: Arrangement {
                side: GaugeSide::Top,
                first: GaugeWidth::Row,
            },
            frames: Frames::Cut,
            lines: Lines {
                form: Form::Steps,
                guides: Guides::Crosses,
                ends: Ends::Squares,
                glow: true,
                ..Lines::PLAIN
            },
            alert: Some(Alert {
                warning: hex(0xFF9B42),
                critical: hex(0xFF4D5E),
                frames: false,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::PulseRibbons,
        palette: ChartPalette::PulseRibbons,
        light: false,
        surface: hex(0x06101A),
        raised: hex(0x102234),
        chrome: hex(0x081522),
        header: hex(0x0A1A28),
        plot: hex(0x03101A),
        selected: hex(0x123B51),
        selected_text: hex(0xF2FBFF),
        segment: hex(0x55ECFF),
        segment_text: hex(0x00151A),
        text: hex(0xF1F8FF),
        muted: hex(0xA6C0D4),
        line: hex(0x2A5970),
        track: hex(0x315B70),
        highlight: hex(0x153D53),
        accent: Some(hex(0x55ECFF)),
        layers: Layers::PLAIN,
        glass: None,
        design: Design {
            font: Typeface::Exo,
            display: Typeface::Exo,
            corners: Corners::Cut,
            gauges: Gauges::PulseRibbon,
            arrangement: Arrangement::at(GaugeSide::Both),
            frames: Frames::Brackets,
            lines: Lines {
                form: Form::Direct,
                guides: Guides::Crosses,
                ends: Ends::Names,
                glow: true,
                fade: true,
                ..Lines::PLAIN
            },
            alert: Some(Alert {
                warning: hex(0xFF9B42),
                critical: hex(0xFF4D74),
                frames: true,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::Synapse,
        palette: ChartPalette::Synapse,
        light: false,
        surface: hex(0x100E1B),
        raised: hex(0x1B1930),
        chrome: hex(0x141026),
        header: hex(0x181528),
        plot: hex(0x090A16),
        selected: hex(0x3D3265),
        selected_text: hex(0xF5F1FF),
        segment: hex(0x71FFE5),
        segment_text: hex(0x061719),
        text: hex(0xF2F0FF),
        muted: hex(0xB9B1D2),
        line: hex(0x373250),
        track: hex(0x3E3955),
        highlight: hex(0x272245),
        accent: Some(hex(0x71FFE5)),
        layers: Layers::PLAIN,
        glass: None,
        design: Design {
            font: Typeface::Exo,
            display: Typeface::Oxanium,
            corners: Corners::Round,
            gauges: Gauges::Rings,
            frames: Frames::Wrapped,
            alert: Some(Alert {
                warning: hex(0xFFD47E),
                critical: hex(0xFF8297),
                frames: false,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::Reactor,
        palette: ChartPalette::Reactor,
        light: false,
        surface: hex(0x11151C),
        raised: hex(0x252B37),
        chrome: hex(0x10131A),
        header: hex(0x1A222D),
        plot: hex(0x090E15),
        selected: hex(0x473728),
        selected_text: hex(0xF4F5F5),
        segment: hex(0xFFC16C),
        segment_text: hex(0x101818),
        text: hex(0xF1F4F5),
        muted: hex(0xBFBBC5),
        line: hex(0x384A5B),
        track: hex(0x304354),
        highlight: hex(0x252B37),
        accent: Some(hex(0xFFC16C)),
        layers: Layers::PLAIN,
        glass: None,
        design: Design {
            font: Typeface::Saira,
            display: Typeface::Oxanium,
            corners: Corners::Cut,
            gauges: Gauges::Reactor,
            arrangement: Arrangement::at(GaugeSide::Top),
            frames: Frames::Brackets,
            alert: Some(Alert {
                warning: hex(0xFFF045),
                critical: hex(0xF36D92),
                frames: false,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::Forge,
        palette: ChartPalette::Forge,
        light: false,
        surface: hex(0x1B1C1D),
        raised: hex(0x303234),
        chrome: hex(0x151616),
        header: hex(0x252627),
        plot: hex(0x0E100F),
        selected: hex(0x4B3D1D),
        selected_text: hex(0xF4F5F5),
        segment: hex(0xFFD050),
        segment_text: hex(0x101818),
        text: hex(0xF1F4F5),
        muted: hex(0xBFBDC0),
        line: hex(0x4F4D47),
        track: hex(0x484741),
        highlight: hex(0x303234),
        accent: Some(hex(0xFFD050)),
        layers: Layers::PLAIN,
        glass: None,
        design: Design {
            font: Typeface::Saira,
            display: Typeface::ShareTech,
            corners: Corners::Square,
            gauges: Gauges::Needle,
            arrangement: Arrangement::at(GaugeSide::Bottom),
            frames: Frames::Cut,
            alert: Some(Alert {
                warning: hex(0xFFF045),
                critical: hex(0xF36D92),
                frames: false,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::Topograph,
        palette: ChartPalette::Topograph,
        light: false,
        surface: hex(0x0D1924),
        raised: hex(0x172A33),
        chrome: hex(0x0A141C),
        header: hex(0x142732),
        plot: hex(0x07121D),
        selected: hex(0x213B48),
        selected_text: hex(0xF4F5F5),
        segment: hex(0x75EFEB),
        segment_text: hex(0x101818),
        text: hex(0xF1F4F5),
        muted: hex(0xAABDC6),
        line: hex(0x294453),
        track: hex(0x39525E),
        highlight: hex(0x172A33),
        accent: Some(hex(0x75EFEB)),
        layers: Layers::PLAIN,
        glass: None,
        design: Design {
            font: Typeface::Exo,
            display: Typeface::Saira,
            corners: Corners::Cut,
            gauges: Gauges::Vector,
            arrangement: Arrangement::at(GaugeSide::Top),
            frames: Frames::Cut,
            alert: Some(Alert {
                warning: hex(0xFFF045),
                critical: hex(0xF36D92),
                frames: false,
            }),
            ..Design::PLAIN
        },
    },
    Finish {
        theme: Theme::Gravity,
        palette: ChartPalette::Gravity,
        light: false,
        surface: hex(0x101625),
        raised: hex(0x1C2439),
        chrome: hex(0x0A0F1C),
        header: hex(0x161C30),
        plot: hex(0x080D19),
        selected: hex(0x3D3866),
        selected_text: hex(0xF9F5FF),
        segment: hex(0xCEC2FF),
        segment_text: hex(0x17152B),
        text: hex(0xF2F5FF),
        muted: hex(0xBCC6DB),
        line: hex(0x303C56),
        track: hex(0x3A4765),
        highlight: hex(0x252C44),
        accent: Some(hex(0xD4C7FF)),
        layers: Layers::PLAIN,
        glass: None,
        design: Design {
            font: Typeface::Exo,
            display: Typeface::Saira,
            corners: Corners::Round,
            gauges: Gauges::Rings,
            arrangement: Arrangement::at(GaugeSide::Top),
            frames: Frames::Cut,
            alert: Some(Alert {
                warning: hex(0xFFE986),
                critical: hex(0xFF84AC),
                frames: false,
            }),
            ..Design::PLAIN
        },
    },
];

/// Colors in WinMon's order: CPU, memory, disk, network, GPU, second disk, temperature.
pub struct Colors {
    pub palette: ChartPalette,
    pub name: &'static str,
    pub dark: [Color32; 7],
    pub light: [Color32; 7],
}

/// For themes that are dark in both modes.
const fn same(palette: ChartPalette, name: &'static str, colors: [Color32; 7]) -> Colors {
    Colors {
        palette,
        name,
        dark: colors,
        light: colors,
    }
}

pub static PALETTES: [Colors; 40] = [
    same(
        ChartPalette::Gravity,
        mark("GRAVITY"),
        [
            hex(0xFFC675),
            hex(0x78E8F2),
            hex(0xB6C8EF),
            hex(0x92C7FF),
            hex(0xC0A6FF),
            hex(0xB1ACCF),
            hex(0xF7A8AB),
        ],
    ),
    same(
        ChartPalette::Topograph,
        mark("TOPOGRAPH"),
        [
            hex(0x64EDF2),
            hex(0x7DEDB8),
            hex(0xE4BC75),
            hex(0x77D6BA),
            hex(0xD99EE0),
            hex(0xABA8E1),
            hex(0xF68BAD),
        ],
    ),
    same(
        ChartPalette::Forge,
        mark("FORGE"),
        [
            hex(0xF8C650),
            hex(0xEAA780),
            hex(0xCBC3AA),
            hex(0xA5E7B6),
            hex(0xF9A353),
            hex(0xBDB988),
            hex(0xF7A37D),
        ],
    ),
    same(
        ChartPalette::Reactor,
        mark("REACTOR"),
        [
            hex(0xFFC773),
            hex(0xC9D6E8),
            hex(0xEC9D5B),
            hex(0x68C2ED),
            hex(0x76F4F9),
            hex(0xEBA180),
            hex(0xFA9E86),
        ],
    ),
    same(
        ChartPalette::Synapse,
        mark("SYNAPSE"),
        [
            hex(0x68F3FF),
            hex(0x70FFCC),
            hex(0xF0A9FD),
            hex(0x8AA8FF),
            hex(0xBD9AFF),
            hex(0xF8CB96),
            hex(0xFF9EBD),
        ],
    ),
    same(
        ChartPalette::QuantumColumns,
        mark("Quantum Columns"),
        [
            hex(0x43F2FF),
            hex(0x91A7FF),
            hex(0xFFC857),
            hex(0x62F3C5),
            hex(0xCB8CFF),
            hex(0xDA9DFF),
            hex(0xFF718B),
        ],
    ),
    same(
        ChartPalette::VectorCells,
        mark("Vector Cells"),
        [
            hex(0x2CE9F4),
            hex(0x9C9DFF),
            hex(0xFFD05A),
            hex(0x52F0B0),
            hex(0xE18AFF),
            hex(0xFFB85C),
            hex(0xFF7A83),
        ],
    ),
    same(
        ChartPalette::PulseRibbons,
        mark("Pulse Ribbons"),
        [
            hex(0x55ECFF),
            hex(0x85C9FF),
            hex(0xFF8FA8),
            hex(0x5BF0BD),
            hex(0xC693FF),
            hex(0xFFD05B),
            hex(0xFF718B),
        ],
    ),
    Colors {
        palette: ChartPalette::EventHorizon,
        name: mark("Event Horizon"),
        light: [
            hex(0x007665),
            hex(0x6930BE),
            hex(0xAB5000),
            hex(0x0655CA),
            hex(0xAD2168),
            hex(0x537113),
            hex(0xA32432),
        ],
        dark: [
            hex(0x60FFD4),
            hex(0xBE9AFF),
            hex(0xFFE6AC),
            hex(0x64C6FF),
            hex(0xFF89CA),
            hex(0xD2F780),
            hex(0xFFA285),
        ],
    },
    Colors {
        palette: ChartPalette::PolarVector,
        name: mark("Polar Vector"),
        light: [
            hex(0x0655E5),
            hex(0x008698),
            hex(0x3145D4),
            hex(0x007AA9),
            hex(0x8132E6),
            hex(0x2861BE),
            hex(0xD95800),
        ],
        dark: [
            hex(0x71ACFF),
            hex(0x47E3EB),
            hex(0xA2AFFF),
            hex(0x62CEFF),
            hex(0xD397FF),
            hex(0x98CBFF),
            hex(0xFFAD54),
        ],
    },
    Colors {
        palette: ChartPalette::Studio84,
        name: mark("Studio 84"),
        light: [
            hex(0x6A310C),
            hex(0x275A38),
            hex(0x794015),
            hex(0x255453),
            hex(0x633D1D),
            hex(0x875423),
            hex(0xAC3900),
        ],
        dark: [
            hex(0xFFCE59),
            hex(0xA1F784),
            hex(0xFF9764),
            hex(0x73E1FF),
            hex(0x84FFCF),
            hex(0xFFC394),
            hex(0xFFB624),
        ],
    },
    Colors {
        palette: ChartPalette::Classic,
        name: mark("Classic"),
        dark: [
            hex(0x73FF35),
            hex(0x4285FF),
            hex(0xFF773D),
            hex(0x9B4DCA),
            hex(0x00F0C8),
            hex(0xFFD044),
            hex(0xA18CFF),
        ],
        light: [
            hex(0x36751B),
            hex(0x1469B5),
            hex(0xB8461B),
            hex(0x9B4DCA),
            hex(0x007B83),
            hex(0x876300),
            hex(0x7439B3),
        ],
    },
    Colors {
        palette: ChartPalette::Ocean,
        name: mark("Ocean"),
        dark: [
            hex(0x55CFFF),
            hex(0xB0A0FF),
            hex(0xFFAE70),
            hex(0xFF89B5),
            hex(0x60E0BD),
            hex(0xE5D66A),
            hex(0xB779FF),
        ],
        light: [
            hex(0x006C96),
            hex(0x6745A5),
            hex(0x9E4810),
            hex(0xA02E62),
            hex(0x08765C),
            hex(0x776600),
            hex(0x8C3A9B),
        ],
    },
    Colors {
        palette: ChartPalette::Colorblind,
        name: mark("Colorblind"),
        dark: [
            hex(0x56B4E9),
            hex(0xE69F00),
            hex(0xF0E442),
            hex(0xCC79A7),
            hex(0x3DCCA2),
            hex(0xFF8053),
            hex(0xD8A3FF),
        ],
        light: [
            hex(0x0173B3),
            hex(0xA8733B),
            hex(0x908000),
            hex(0x8C356B),
            hex(0x0A7A59),
            hex(0x973B00),
            hex(0x8C3A9B),
        ],
    },
    Colors {
        palette: ChartPalette::HighContrast,
        name: mark("High contrast"),
        dark: [
            hex(0x05C49A),
            hex(0x5C7CFF),
            hex(0xFC581E),
            hex(0xA67FE0),
            hex(0x87CEFA),
            hex(0xECB925),
            hex(0xFF83CA),
        ],
        light: [
            hex(0x008A6A),
            hex(0x0000CD),
            hex(0xEF4B0E),
            hex(0x663791),
            hex(0x1280C3),
            hex(0x744E00),
            hex(0xA33878),
        ],
    },
    Colors {
        palette: ChartPalette::Sophisticated,
        name: mark("Sophisticated"),
        dark: [
            hex(0xD5E8A3),
            hex(0xC5CBEF),
            hex(0xDFA895),
            hex(0xC99AA4),
            hex(0xB4E3D3),
            hex(0xCDBA96),
            hex(0x91A0FF),
        ],
        light: [
            hex(0x6E8C3F),
            hex(0x6673C2),
            hex(0xBF6F55),
            hex(0xA86478),
            hex(0x3E8F7A),
            hex(0x957A4E),
            hex(0x664EB8),
        ],
    },
    Colors {
        palette: ChartPalette::Vibrant,
        name: mark("Vibrant"),
        dark: [
            hex(0x2E9E5E),
            hex(0x3A9AE0),
            hex(0x4F8F84),
            hex(0x4A7FE8),
            hex(0x8AD6CF),
            hex(0xB8C9A8),
            hex(0xFF83CA),
        ],
        light: [
            hex(0x014421),
            hex(0x0072B5),
            hex(0x2F5F57),
            hex(0x0047AB),
            hex(0x1F8F87),
            hex(0x6B8752),
            hex(0xA33878),
        ],
    },
    Colors {
        palette: ChartPalette::EarthTones,
        name: mark("Earth tones"),
        dark: [
            hex(0x60CA81),
            hex(0xE29F3D),
            hex(0xD7673B),
            hex(0xB7A8E2),
            hex(0xE7CCA3),
            hex(0xCAAF60),
            hex(0x7EA9FF),
        ],
        light: [
            hex(0x428156),
            hex(0xA06D20),
            hex(0x963712),
            hex(0x573669),
            hex(0x6F4E33),
            hex(0x706F33),
            hex(0x3956B8),
        ],
    },
    Colors {
        palette: ChartPalette::CoolTech,
        name: mark("Cool tech"),
        dark: [
            hex(0x00A8E8),
            hex(0x00C9A7),
            hex(0xFF6F59),
            // WinMon has 4B6584, which is hard to read.
            hex(0xA9C4E4),
            hex(0x80ED99),
            hex(0x845EC2),
            hex(0xFFC266),
        ],
        light: [
            hex(0x00A8E8),
            hex(0x00C9A7),
            hex(0xFF6F59),
            hex(0x4B6584),
            hex(0x80ED99),
            hex(0x845EC2),
            hex(0x895B09),
        ],
    },
    Colors {
        palette: ChartPalette::Studio,
        name: mark("Studio"),
        dark: [
            hex(0x59A14F),
            hex(0x4E79A7),
            hex(0xF28E2B),
            hex(0xB07AA1),
            hex(0x76B7B2),
            hex(0xEDC949),
            hex(0xD28DFF),
        ],
        light: [
            hex(0x59A14F),
            hex(0x4E79A7),
            hex(0xF28E2B),
            hex(0xB07AA1),
            hex(0x76B7B2),
            hex(0xEDC949),
            hex(0x7439B3),
        ],
    },
    Colors {
        palette: ChartPalette::Signal,
        name: mark("Signal"),
        dark: [
            hex(0x009E73),
            hex(0x0072B2),
            hex(0xD55E00),
            hex(0xCC79A7),
            hex(0x56B4E9),
            hex(0xE69F00),
            hex(0xFF83CA),
        ],
        light: [
            hex(0x007A57),
            hex(0x0B4F8A),
            hex(0xA33C00),
            hex(0xB0588A),
            hex(0x298DCD),
            hex(0xB57A00),
            hex(0x9A387E),
        ],
    },
    Colors {
        palette: ChartPalette::Botanical,
        name: mark("Botanical"),
        dark: [
            hex(0x66A61E),
            hex(0x7570B3),
            hex(0xD95F02),
            hex(0xE7298A),
            hex(0x1B9E77),
            hex(0xE6AB02),
            hex(0xCC9CFF),
        ],
        light: [
            hex(0x66A61E),
            hex(0x7570B3),
            hex(0xD95F02),
            hex(0xE7298A),
            hex(0x1B9E77),
            hex(0xE6AB02),
            hex(0x7439B3),
        ],
    },
    Colors {
        palette: ChartPalette::Spectrum,
        name: mark("Spectrum"),
        dark: [
            hex(0x22A884),
            hex(0x3A8FA8),
            hex(0x7AD151),
            hex(0x6F75C8),
            hex(0xB06CD8),
            hex(0xFDE725),
            hex(0xF9A17C),
        ],
        light: [
            hex(0x1E8F70),
            hex(0x2A6F8E),
            hex(0x4F8F1F),
            hex(0x3E4A8F),
            hex(0x5A0F6E),
            hex(0x8A7A00),
            hex(0xB4365A),
        ],
    },
    Colors {
        palette: ChartPalette::Neon,
        name: mark("Neon"),
        dark: [
            hex(0x00E5FF),
            hex(0xFF1493),
            hex(0xB6FF00),
            hex(0xFF6D00),
            hex(0xA100FF),
            hex(0xFFE600),
            hex(0xFF86A5),
        ],
        light: [
            hex(0x0090C1),
            hex(0xF0127F),
            hex(0x4E9700),
            hex(0xE55900),
            hex(0x9A00F0),
            hex(0xB07D00),
            hex(0xAD3C61),
        ],
    },
    Colors {
        palette: ChartPalette::Arcade,
        name: mark("Arcade"),
        dark: [
            hex(0xFF1744),
            hex(0x2979FF),
            hex(0x00E676),
            hex(0xFFEA00),
            hex(0xD500F9),
            hex(0xFF9100),
            hex(0x6DD0FF),
        ],
        light: [
            hex(0xF0153F),
            hex(0x2266F0),
            hex(0x009C4E),
            hex(0xB07D00),
            hex(0xB800D9),
            hex(0xC24E00),
            hex(0x2562B7),
        ],
    },
    Colors {
        palette: ChartPalette::Tropical,
        name: mark("Tropical"),
        dark: [
            hex(0xFF3D71),
            hex(0x00B8D9),
            hex(0xFFAB00),
            hex(0x6554FF),
            hex(0x00C896),
            hex(0xFF5630),
            hex(0xA6ADFF),
        ],
        light: [
            hex(0xFF3D71),
            hex(0x00B8D9),
            hex(0xFFAB00),
            hex(0x6554FF),
            hex(0x00C896),
            hex(0xFF5630),
            hex(0x6941C6),
        ],
    },
    Colors {
        palette: ChartPalette::Candy,
        name: mark("Candy"),
        dark: [
            hex(0x7EE36E),
            hex(0x5FA8FF),
            hex(0xFF9C52),
            hex(0xFF7DB8),
            hex(0x45E0C6),
            hex(0xFFD25E),
            hex(0xA18CFF),
        ],
        light: [
            hex(0x1F6A2D),
            hex(0x1265C0),
            hex(0xC2430A),
            hex(0x910B43),
            hex(0x0E7A6C),
            hex(0x694100),
            hex(0x7439B3),
        ],
    },
    Colors {
        palette: ChartPalette::Wildberry,
        name: mark("Wildberry"),
        dark: [
            hex(0x9BD87B),
            hex(0x81A8FF),
            hex(0xFD9E5A),
            hex(0xFF5BA0),
            hex(0xAA7BD6),
            hex(0xFFD56C),
            hex(0x6DD0FF),
        ],
        light: [
            hex(0x4D8A2E),
            hex(0x185BCF),
            hex(0xB4510C),
            hex(0xC2195B),
            hex(0x7436A8),
            hex(0x724700),
            hex(0x17668D),
        ],
    },
    Colors {
        palette: ChartPalette::Copper,
        name: mark("Copper"),
        dark: [
            hex(0x77DC95),
            hex(0xAFC0E5),
            hex(0xF3D447),
            hex(0xFD9CB6),
            hex(0x97F4F0),
            hex(0xC9A9FF),
            hex(0xFF9478),
        ],
        light: [
            hex(0x206B31),
            hex(0x2F60C6),
            hex(0x8A6A00),
            hex(0xB52162),
            hex(0x1A7B87),
            hex(0x602994),
            hex(0xB4365A),
        ],
    },
    Colors {
        palette: ChartPalette::Gunmetal,
        name: mark("Gunmetal"),
        dark: [
            hex(0x5CE47F),
            hex(0x6BB7FA),
            hex(0xFFAF21),
            hex(0xF05FCE),
            hex(0x9A86FD),
            hex(0xFF6B4A),
            hex(0x6DD0FF),
        ],
        light: [
            hex(0x297F3B),
            hex(0x2B60B7),
            hex(0xB66400),
            hex(0xB0257F),
            hex(0x443BBA),
            hex(0xB32F21),
            hex(0x17668D),
        ],
    },
    same(
        ChartPalette::Orbital,
        mark("Orbital"),
        [
            hex(0xFFA04A),
            hex(0x8CCBE0),
            hex(0xE58FB0),
            hex(0x5FC7AE),
            hex(0xF0EBDD),
            hex(0xCDB67E),
            hex(0xC9A2F0),
        ],
    ),
    Colors {
        palette: ChartPalette::Airlock,
        name: mark("Airlock"),
        dark: [
            hex(0x7C9BFF),
            hex(0xBE97FF),
            hex(0xFF9A62),
            hex(0x4FD6C9),
            hex(0xFF86BC),
            hex(0xDDBB4E),
            hex(0xB7C4D6),
        ],
        light: [
            hex(0x1D3FE0),
            hex(0x6A2BC2),
            hex(0xB8420A),
            hex(0x00706A),
            hex(0xB51A63),
            hex(0x5F6B00),
            hex(0x475569),
        ],
    },
    same(
        ChartPalette::Helix,
        mark("Helix"),
        [
            hex(0x7FE6FF),
            hex(0x6FA8FF),
            hex(0xFFC85A),
            hex(0x58E0BC),
            hex(0xEDF8FF),
            hex(0xBBA8FF),
            hex(0xFF9E8A),
        ],
    ),
    same(
        ChartPalette::Photon,
        mark("Photon"),
        [
            hex(0x19E3FF),
            hex(0x4C93FF),
            hex(0xFF8A2B),
            hex(0xF4FCFF),
            hex(0xCB86FF),
            hex(0xFFD84D),
            hex(0xFF7FA8),
        ],
    ),
    same(
        ChartPalette::Lcars,
        "LCARS",
        [
            hex(0xFF9A3C),
            hex(0x9DB4FF),
            hex(0xFFCF87),
            hex(0xCBA2F0),
            hex(0x7FD6C9),
            hex(0xEE8278),
            hex(0xFFF4E2),
        ],
    ),
    Colors {
        palette: ChartPalette::Phosphor,
        name: mark("Phosphor"),
        dark: [
            hex(0xB6FFC4),
            hex(0x3DFF74),
            hex(0x7DDC93),
            hex(0x27B553),
            hex(0x38B05E),
            hex(0x5FC27A),
            hex(0xD8FFB0),
        ],
        light: [
            hex(0x0B4A20),
            hex(0x14733A),
            hex(0x2B6B3E),
            hex(0x1E8A43),
            hex(0x3A7D4F),
            hex(0x4B8A5E),
            hex(0x4F6B12),
        ],
    },
    Colors {
        palette: ChartPalette::PhosphorAmber,
        name: mark("Phosphor Amber"),
        dark: [
            hex(0xFFE6B0),
            hex(0xFFB02E),
            hex(0xE8BE74),
            hex(0xC98518),
            hex(0xBE8328),
            hex(0xD3A052),
            hex(0xFFD9C2),
        ],
        light: [
            hex(0x5A3A06),
            hex(0x8A5A0A),
            hex(0x74501A),
            hex(0x9C6A12),
            hex(0x856022),
            hex(0x8F6A30),
            hex(0x8A4322),
        ],
    },
    same(
        ChartPalette::Singularity,
        mark("Singularity"),
        [
            hex(0xFFA84A),
            hex(0xFFF3DF),
            hex(0xFF7B45),
            hex(0x8CC4FF),
            hex(0xD7A5FF),
            hex(0xBE8D74),
            hex(0xFFD9A8),
        ],
    ),
    same(
        ChartPalette::Corona,
        mark("Corona"),
        [
            hex(0x5CF0A0),
            hex(0xEAF4FF),
            hex(0xFFB36B),
            hex(0x6CC8FF),
            hex(0xC79BFF),
            hex(0xA9BBB4),
            hex(0xFFE08A),
        ],
    ),
    same(
        ChartPalette::SolarStorm,
        mark("Solar Storm"),
        [
            hex(0xFF85CB),
            hex(0xFFF0FA),
            hex(0xFFBE70),
            hex(0x7CCBFF),
            hex(0x7CF2B0),
            hex(0xC4AEC4),
            hex(0xFFE08A),
        ],
    ),
];
