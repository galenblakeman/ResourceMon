//! Preferences, kept in a small TOML file.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use resourcemon_core::{SortKey, View};
pub use resourcemon_monitor::settings::{
    COOLDOWN_MINUTES, HISTORY_MINUTES, INTERVALS_MS, Monitoring, NO_DISK, default_path, replace,
};
use resourcemon_monitor::{measures::Part, reading::Reading};
use serde::{Deserialize, Serialize};

use crate::{
    activity::Tab,
    ask::Ask,
    chart::ChartKind,
    finishes::Design,
    layouts::{self, SavedLayout},
    palettes::{CustomPalette, MAX_PALETTES},
    picture::is_stored,
    resources::{Devices, Resource},
    tray,
};
use crate::{
    lang::{self, mark, tr},
    tf,
};

pub const PEAK_MINUTES: [u32; 4] = [1, 2, 5, 10];
pub const PICTURE_OPACITY: std::ops::RangeInclusive<u8> = 5..=40;
pub const PROCESS_TOP: [usize; 5] = [0, 5, 10, 20, 50];
/// A limit for a file edited by hand.
const MAX_PINNED: usize = 500;
/// More would leave too little room for the chart and the lists.
pub const MAX_GAUGES: usize = 12;
pub const MIN_WINDOW: [f32; 2] = [600.0, 480.0];
/// The width of the compact view as a column. It has no other.
pub const COMPACT_COLUMN: f32 = 200.0;
pub const MAX_WINDOW: f32 = 16_384.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    System,
    // Frost was a theme until 26 December 2026.
    #[serde(alias = "frost")]
    Light,
    Dark,
    Candy,
    Copper,
    Crystal,
    Evergreen,
    Gunmetal,
    Midnight,
    Porcelain,
    Prism,
    Sapphire,
    Slate,
    Wildberry,
    // With a design of their own.
    Orbital,
    Airlock,
    Helix,
    Photon,
    Lcars,
    Phosphor,
    PhosphorAmber,
    Singularity,
    Corona,
    SolarStorm,
    PolarVector,
    Studio84,
    EventHorizon,
    QuantumColumns,
    VectorCells,
    PulseRibbons,
    Synapse,
    Reactor,
}

impl Theme {
    pub const ALL: [Self; 32] = [
        Self::System,
        Self::Light,
        Self::Dark,
        Self::Candy,
        Self::Copper,
        Self::Crystal,
        Self::Evergreen,
        Self::Gunmetal,
        Self::Midnight,
        Self::Porcelain,
        Self::Prism,
        Self::Sapphire,
        Self::Slate,
        Self::Wildberry,
        Self::Orbital,
        Self::Airlock,
        Self::Helix,
        Self::Photon,
        Self::Lcars,
        Self::Phosphor,
        Self::PhosphorAmber,
        Self::Singularity,
        Self::Corona,
        Self::SolarStorm,
        Self::PolarVector,
        Self::Studio84,
        Self::EventHorizon,
        Self::QuantumColumns,
        Self::VectorCells,
        Self::PulseRibbons,
        Self::Synapse,
        Self::Reactor,
    ];

    /// In the order of a list: the plain ones, then the others by their names in the language of the window.
    pub fn listed() -> [Self; Self::ALL.len()] {
        // shortcut: compares letters by their codes, so Łupek comes last in Polish; needs a collator if that bothers.
        let mut themes = Self::ALL;
        themes[3..].sort_by_cached_key(|theme| theme.name().to_lowercase());
        themes
    }

    /// Those of each style, in the same order. System has none, as it is one of two themes.
    pub fn grouped() -> [(&'static str, Vec<Self>); 4] {
        let themes = Self::listed();
        ThemeStyle::ALL.map(|(style, name)| {
            let own = themes.iter().filter(|one| one.style() == Some(style));
            (name, own.copied().collect())
        })
    }

    pub fn style(self) -> Option<ThemeStyle> {
        Some(match self {
            Self::System => return None,
            Self::Light
            | Self::Dark
            | Self::Candy
            | Self::Crystal
            | Self::Evergreen
            | Self::Gunmetal
            | Self::Midnight
            | Self::Porcelain
            | Self::Prism
            | Self::Sapphire
            | Self::Slate
            | Self::Wildberry => ThemeStyle::Classic,
            Self::Airlock
            | Self::Helix
            | Self::Photon
            | Self::PolarVector
            | Self::PulseRibbons
            | Self::QuantumColumns
            | Self::Reactor
            | Self::Synapse
            | Self::VectorCells => ThemeStyle::Futuristic,
            Self::Corona
            | Self::EventHorizon
            | Self::Orbital
            | Self::Singularity
            | Self::SolarStorm => ThemeStyle::Space,
            Self::Copper | Self::Lcars | Self::Phosphor | Self::PhosphorAmber | Self::Studio84 => {
                ThemeStyle::Retro
            }
        })
    }

    /// The chart that choosing the theme also chooses. It is there for all other themes too.
    pub fn chart(self) -> Option<ChartKind> {
        match self {
            Self::Synapse => Some(ChartKind::SystemMap),
            Self::Reactor => Some(ChartKind::LoadDial),
            _ => None,
        }
    }

    pub fn name(self) -> String {
        match self {
            Self::Lcars => "LCARS".into(),
            Self::PhosphorAmber => tr("Phosphor Amber").into(),
            Self::PolarVector => tr("Polar Vector").into(),
            Self::EventHorizon => tr("Event Horizon").into(),
            Self::QuantumColumns => tr("Quantum Columns").into(),
            Self::VectorCells => tr("Vector Cells").into(),
            Self::PulseRibbons => tr("Pulse Ribbons").into(),
            Self::Studio84 => tr("Studio 84").into(),
            Self::SolarStorm => tr("Solar Storm").into(),
            theme => tr(&format!("{theme:?}")).into(),
        }
    }
}

/// How a theme looks, besides whether it is light, dark or glass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThemeStyle {
    Classic,
    Futuristic,
    Space,
    Retro,
}

impl ThemeStyle {
    pub const ALL: [(Self, &str); 4] = [
        (Self::Classic, mark("Classic")),
        (Self::Futuristic, mark("Futuristic")),
        (Self::Space, mark("Space")),
        (Self::Retro, mark("Retro")),
    ];
}

/// How settings say to follow the system.
pub const SYSTEM_LANGUAGE: &str = "system";

/// The colors of resources in gauges and charts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChartPalette {
    /// The one that belongs to the theme.
    Theme,
    Classic,
    Ocean,
    Colorblind,
    HighContrast,
    Sophisticated,
    Vibrant,
    EarthTones,
    CoolTech,
    Studio,
    Signal,
    Botanical,
    Spectrum,
    Neon,
    Arcade,
    Tropical,
    Candy,
    Wildberry,
    Copper,
    Gunmetal,
    Orbital,
    Airlock,
    Helix,
    Photon,
    Lcars,
    Phosphor,
    PhosphorAmber,
    Singularity,
    Corona,
    SolarStorm,
    PolarVector,
    Studio84,
    EventHorizon,
    QuantumColumns,
    VectorCells,
    PulseRibbons,
    Synapse,
    Reactor,
}

impl ChartPalette {
    pub const ALL: [Self; 38] = [
        Self::Theme,
        Self::Classic,
        Self::Ocean,
        Self::Colorblind,
        Self::HighContrast,
        Self::Sophisticated,
        Self::Vibrant,
        Self::EarthTones,
        Self::CoolTech,
        Self::Studio,
        Self::Signal,
        Self::Botanical,
        Self::Spectrum,
        Self::Neon,
        Self::Arcade,
        Self::Tropical,
        Self::Candy,
        Self::Wildberry,
        Self::Copper,
        Self::Gunmetal,
        Self::Orbital,
        Self::Airlock,
        Self::Helix,
        Self::Photon,
        Self::Lcars,
        Self::Phosphor,
        Self::PhosphorAmber,
        Self::Singularity,
        Self::Corona,
        Self::SolarStorm,
        Self::PolarVector,
        Self::Studio84,
        Self::EventHorizon,
        Self::QuantumColumns,
        Self::VectorCells,
        Self::PulseRibbons,
        Self::Synapse,
        Self::Reactor,
    ];
}

/// How current values are drawn above the chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Gauges {
    /// Those that belong to the theme.
    Theme,
    Bowl,
    Needle,
    SegmentedArc,
    LeftBar,
    BottomBar,
    SegmentedBar,
    HistoryLine,
    HistoryBars,
    HistoryBackdrop,
    Range,
    Orbit,
    Rings,
    Trail,
    Blocks,
    /// Chronos was a style for a day after 8.4.0, and settings can still name it.
    #[serde(alias = "chronos")]
    Geiger,
    Cockpit,
    Thermometer,
    Turbine,
    Mirror,
    DoubleBar,
    Honeycomb,
    Tape,
    CoreMap,
    BlackHole,
    Corona,
    Ribbon,
    Vector,
    Vu,
    Reactor,
    QuantumColumn,
    VectorCells,
    PulseRibbon,
    Prism,
    /// Numbers without a drawing.
    #[serde(alias = "values")]
    None,
}

impl Gauges {
    /// Without [`Self::Theme`], which has no name of its own.
    pub const ALL: [(Self, &str); 34] = [
        (Self::Bowl, mark("Bowl")),
        (Self::Needle, mark("Needle")),
        (Self::SegmentedArc, mark("Segmented arc")),
        (Self::LeftBar, mark("Left bar")),
        (Self::BottomBar, mark("Bottom bar")),
        (Self::DoubleBar, mark("Double bar")),
        (Self::SegmentedBar, mark("Segmented bar")),
        (Self::HistoryLine, mark("History line")),
        (Self::HistoryBars, mark("History bars")),
        (Self::HistoryBackdrop, mark("History backdrop")),
        (Self::Range, mark("Range")),
        (Self::Orbit, mark("Orbit")),
        (Self::Rings, mark("Rings")),
        (Self::Trail, mark("Light trail")),
        (Self::Blocks, mark("Blocks")),
        (Self::Geiger, mark("Geiger")),
        (Self::Cockpit, mark("Cockpit")),
        (Self::Thermometer, mark("Thermometer")),
        (Self::Turbine, mark("Turbine")),
        (Self::Mirror, mark("Mirror")),
        (Self::Honeycomb, mark("Honeycomb")),
        (Self::Tape, mark("Tape")),
        (Self::CoreMap, mark("Core map")),
        (Self::BlackHole, mark("Black hole")),
        (Self::Corona, mark("Corona")),
        (Self::Ribbon, mark("Ribbon")),
        (Self::Vector, mark("Segmented ring")),
        (Self::Reactor, mark("Reactor core")),
        (Self::QuantumColumn, mark("Quantum column")),
        (Self::VectorCells, mark("Vector cells")),
        (Self::PulseRibbon, mark("Pulse ribbon")),
        (Self::Prism, mark("Prism lens")),
        (Self::Vu, mark("VU meter")),
        (Self::None, mark("Numbers only")),
    ];

    /// By what a style looks like.
    pub const GROUPS: [(&str, &[Self]); 4] = [
        (
            mark("Dials"),
            &[
                Self::Bowl,
                Self::SegmentedArc,
                Self::Needle,
                Self::Geiger,
                Self::Vu,
                Self::Cockpit,
                Self::Rings,
                Self::Vector,
                Self::Prism,
            ],
        ),
        (
            mark("Bars"),
            &[
                Self::None,
                Self::LeftBar,
                Self::BottomBar,
                Self::DoubleBar,
                Self::SegmentedBar,
                Self::Blocks,
                Self::Trail,
                Self::Tape,
                Self::Thermometer,
            ],
        ),
        (
            mark("History"),
            &[
                Self::HistoryLine,
                Self::HistoryBars,
                Self::HistoryBackdrop,
                Self::Range,
                Self::Mirror,
            ],
        ),
        (
            mark("Illustrated"),
            &[
                Self::Honeycomb,
                Self::CoreMap,
                Self::Turbine,
                Self::Orbit,
                Self::BlackHole,
                Self::Corona,
                Self::Ribbon,
                Self::Reactor,
                Self::QuantumColumn,
                Self::VectorCells,
                Self::PulseRibbon,
            ],
        ),
    ];

    /// The groups without the styles that a reading cannot have, or all of them for all gauges.
    pub fn groups_for(of: Option<Reading>) -> [(&'static str, Vec<Self>); 4] {
        Self::GROUPS.map(|(group, styles)| {
            let styles = styles.iter().copied();
            let suits = |style: &Self| of.is_none_or(|of| style.for_reading(of) == *style);
            (group, styles.filter(suits).collect())
        })
    }

    /// Styles whose drawings need a particular reading.
    pub fn for_reading(self, reading: Reading) -> Self {
        match (self, reading) {
            (Self::CoreMap, Reading::Whole(Resource::Cpu)) => self,
            (Self::CoreMap, _) => Self::Honeycomb,
            (Self::Mirror, Reading::Whole(Resource::Network | Resource::Disk(_))) => self,
            (Self::Mirror, _) => Self::HistoryBars,
            _ => self,
        }
    }

    pub fn name(self) -> &'static str {
        let named = Self::ALL.iter().find(|(gauges, _)| *gauges == self);
        named.map_or("", |(_, name)| name)
    }

    /// What suits a reading, or [`Self::Theme`] where that is what all gauges have.
    fn suited(part: Part) -> Self {
        match part {
            Part::Temperature => Self::Thermometer,
            Part::Fan => Self::Turbine,
            Part::Power | Part::PowerShare => Self::Tape,
            Part::Memory | Part::Committed => Self::Honeycomb,
            _ => Self::Theme,
        }
    }

    /// These, or those of the theme.
    pub fn or(self, theme: Self) -> Self {
        if self == Self::Theme { theme } else { self }
    }
}

/// Where the gauges are in the window. Files from before there was a choice have them at the top.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GaugeSide {
    /// Where the theme has them.
    Theme,
    #[default]
    Top,
    Bottom,
    Left,
    Right,
    /// The first ones at the left and the others at the right.
    Both,
}

impl GaugeSide {
    pub const ALL: [(Self, &str); 5] = [
        (Self::Top, mark("At the top")),
        (Self::Bottom, mark("At the bottom")),
        (Self::Left, mark("At the left")),
        (Self::Right, mark("At the right")),
        (Self::Both, mark("At both sides")),
    ];

    pub fn name(self) -> &'static str {
        let named = Self::ALL.iter().find(|(side, _)| *side == self);
        named.map_or("", |(_, name)| name)
    }

    /// This one, or that of the theme.
    pub fn or(self, theme: Self) -> Self {
        if self == Self::Theme { theme } else { self }
    }

    /// Whether the gauges are beside the chart and the lists.
    pub fn is_beside(self) -> bool {
        matches!(self, Self::Left | Self::Right | Self::Both)
    }
}

/// How high the log at the right is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LogHeight {
    /// Beside the strip of gauges.
    Gauges,
    /// Beside the chart, and beside the gauges above it.
    #[default]
    Chart,
    Window,
}

impl LogHeight {
    pub const ALL: [(Self, &str); 3] = [
        (Self::Gauges, mark("As high as the gauges")),
        (Self::Chart, mark("As high as the chart")),
        (Self::Window, mark("As high as the window")),
    ];
}

/// The size of a gauge.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GaugeWidth {
    #[default]
    Normal,
    /// Twice as wide in a row, and twice as high beside the chart.
    Double,
    /// A row without others. With gauges beside the chart, it is above all of that.
    Row,
}

impl GaugeWidth {
    pub const ALL: [(Self, &str); 3] = [
        (Self::Normal, mark("Normal size")),
        (Self::Double, mark("Large")),
        (Self::Row, mark("A row of its own")),
    ];
}

/// One gauge of the dashboard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownGauge {
    /// As [`Reading::key`] writes it.
    pub reading: String,
    /// [`Gauges::Theme`] is what all gauges have.
    pub style: Gauges,
    #[serde(default)]
    pub width: GaugeWidth,
    /// Whether it begins a new row.
    #[serde(default)]
    pub new_row: bool,
}

impl ShownGauge {
    pub fn new(reading: Reading) -> Self {
        Self {
            reading: reading.key().into(),
            style: Gauges::suited(reading.part()),
            width: GaugeWidth::Normal,
            new_row: false,
        }
    }
}

/// The view to start with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StartView {
    Last,
    Full,
    Compact,
}

impl StartView {
    pub const ALL: [(Self, &str); 3] = [
        (Self::Last, mark("Last used")),
        (Self::Full, mark("Full")),
        (Self::Compact, mark("Compact")),
    ];
}

/// The order and the filters of the lists. What was searched for is not kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListChoices {
    pub sort: SortKey,
    pub view: View,
    pub apps_only: bool,
    pub pinned_only: bool,
    /// The number of a column from 1, or 0 for the name.
    pub service_sort: usize,
    /// As services call it, or empty for all.
    pub service_state: String,
    pub service_workers: bool,
    pub services_pinned_only: bool,
    pub connection_sort: usize,
    pub connections_pinned_only: bool,
    pub usage_sort: usize,
    /// One of [`crate::activity::STARTUP_STATES`].
    pub startup_state: usize,
    pub connections_apps_only: bool,
    pub usage_apps_only: bool,
    /// Over how long traffic is added up, or 0 for since the start.
    pub traffic_minutes: u32,
    /// Whether the user knows that nobody counts traffic.
    pub no_traffic_hint: bool,
}

impl Default for ListChoices {
    fn default() -> Self {
        Self {
            sort: SortKey::Cpu,
            view: View::Individual,
            apps_only: false,
            pinned_only: false,
            service_sort: 2,
            service_state: String::new(),
            service_workers: true,
            services_pinned_only: false,
            connection_sort: 5,
            connections_pinned_only: false,
            usage_sort: 1,
            startup_state: 0,
            connections_apps_only: false,
            usage_apps_only: false,
            traffic_minutes: 5,
            no_traffic_hint: false,
        }
    }
}

/// What was last chosen for one kind of chart, or for one resource of Focus.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChartView {
    pub kind: ChartKind,
    pub focus: Option<Resource>,
    pub hidden: Vec<Resource>,
    pub minutes: u32,
}

/// How new lines of the log appear.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Entry {
    AtOnce,
    /// One character after the other, like those of a teletype.
    Typed,
    /// Signs that change until each one settles.
    Decoded,
}

impl Entry {
    pub const ALL: [(Self, &str); 3] = [
        (Self::AtOnce, mark("At once")),
        (Self::Typed, mark("Typed")),
        (Self::Decoded, mark("Decoded")),
    ];
}

/// How fast they do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Pace {
    Slow,
    Normal,
    Fast,
}

impl Pace {
    pub const ALL: [(Self, &str); 3] = [
        (Self::Slow, mark("Slow")),
        (Self::Normal, mark("Normal")),
        (Self::Fast, mark("Fast")),
    ];

    /// Characters in a second.
    pub fn speed(self) -> f64 {
        match self {
            Self::Slow => 10.0,
            Self::Normal => 30.0,
            Self::Fast => 60.0,
        }
    }
}

/// From which percentage on a reading is high. It is kept while it is off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogLimit {
    pub on: bool,
    pub percent: u32,
}

impl Default for LogLimit {
    fn default() -> Self {
        Self {
            on: true,
            percent: 90,
        }
    }
}

/// What the log tells, and how.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogOptions {
    /// Seconds between two lines of averages.
    pub every: u32,
    /// Seconds that something must last to be told, so that a short peak or a lost answer is not.
    pub hold: u32,
    pub entry: Entry,
    pub pace: Pace,
    /// Whether the row of a new event lights up.
    pub flash: bool,
    /// Whether new text begins bright and dims.
    pub afterglow: bool,
    pub missing: bool,
    pub addresses: bool,
    /// What the rules noticed, and their captures.
    pub rules: bool,
    pub cpu: LogLimit,
    pub memory: LogLimit,
    pub disks: LogLimit,
    pub gpu: LogLimit,
}

impl Default for LogOptions {
    fn default() -> Self {
        Self {
            every: 10,
            hold: 5,
            entry: Entry::Decoded,
            pace: Pace::Slow,
            flash: true,
            afterglow: true,
            missing: true,
            addresses: true,
            rules: true,
            cpu: LogLimit::default(),
            memory: LogLimit::default(),
            disks: LogLimit::default(),
            gpu: LogLimit::default(),
        }
    }
}

impl LogOptions {
    pub const EVERY: [u32; 5] = [5, 10, 30, 60, 300];
    pub const HOLD: std::ops::RangeInclusive<u32> = 1..=300;
    /// A reading is normal again some points below its limit, which must not be below zero.
    pub const PERCENT: std::ops::RangeInclusive<u32> = 10..=99;

    /// The percentage that is high for a resource, if the log tells that.
    pub fn limit(&self, resource: Resource) -> Option<f64> {
        let limit = match resource {
            Resource::Cpu => self.cpu,
            Resource::Memory => self.memory,
            Resource::Disk(_) => self.disks,
            Resource::Gpu => self.gpu,
            Resource::Network => return None,
        };
        limit.on.then_some(limit.percent.into())
    }

    fn sanitize(&mut self) {
        if !Self::EVERY.contains(&self.every) {
            self.every = Self::default().every;
        }
        self.hold = self.hold.clamp(*Self::HOLD.start(), *Self::HOLD.end());
        for limit in [
            &mut self.cpu,
            &mut self.memory,
            &mut self.disks,
            &mut self.gpu,
        ] {
            let (least, most) = (*Self::PERCENT.start(), *Self::PERCENT.end());
            limit.percent = limit.percent.clamp(least, most);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// One of [`lang::LANGUAGES`], or [`SYSTEM_LANGUAGE`].
    pub language: String,
    pub theme: Theme,
    pub palette: ChartPalette,
    pub gauges: Gauges,
    /// Whether all gauges have the style of `gauges`. Their own styles are kept for later.
    pub sync_gauges: bool,
    /// The compact view is a column for those beside the chart, and a strip for the others. A file
    /// without it is from before there was a choice, and an update moves nothing.
    #[serde(default)]
    pub gauge_side: GaugeSide,
    /// How many of `shown_gauges` are at the left with gauges at both sides. If it is not set, half of those that are drawn.
    pub gauges_left: Option<usize>,
    /// Whether those at the sides end with the chart, so that the lists below have the whole width. If it is not set, as
    /// in the theme. See [`Settings::beside_chart_only`].
    pub gauges_beside_chart: Option<bool>,
    pub window: [f32; 2],
    /// The corner of the window in pixels of the desktop. Only on Windows.
    pub position: Option<[i32; 2]>,
    /// Only the gauges, in a window as high as they are.
    pub compact: bool,
    /// That of the strip.
    pub compact_width: f32,
    pub start_view: StartView,
    pub on_top: bool,
    /// Rows of the process list, or zero for all.
    pub process_top: usize,
    /// Names of programs that come first in the process list.
    pub pinned: Vec<String>,
    pub pinned_services: Vec<String>,
    /// Names of programs that come first in the list of connections.
    pub pinned_connections: Vec<String>,
    pub chart: ChartKind,
    /// Whether instrument themes open their own view in the chart panel.
    /// Files from before the views of Synapse and Reactor were charts for all themes tell here whether they show.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instrument_view: Option<bool>,
    pub instrument_motion: bool,
    /// Whether the lines of the chart have patterns in every theme.
    pub line_patterns: bool,
    /// Resources left out of the chart.
    pub chart_hidden: Vec<Resource>,
    /// The large one of the Focus chart.
    pub chart_focus: Resource,
    /// The time the chart covers. Never more than `history_minutes`.
    pub chart_minutes: u32,
    /// The time in which a gauge looks for its peak.
    pub peak_minutes: u32,
    /// The part of the space below the gauges that the chart takes.
    pub chart_share: f32,
    pub chart_collapsed: bool,
    pub activity_collapsed: bool,
    pub activity: Tab,
    /// Whether the bar below a list is only a strip with what is selected.
    pub actions_hidden: bool,
    /// How many days the longer trends show: 1 or 7.
    pub trend_days: i64,
    pub gauge_details: bool,
    /// Shows temperatures in Fahrenheit. Rules and files stay in Celsius.
    pub fahrenheit: bool,
    /// Whether the menus replace the title of the window. Only on Linux, as Windows always has them there.
    pub menu_in_title: bool,
    /// Whether minimizing hides the window, so that only the icon in the notification area is left.
    pub to_tray: bool,
    /// Looks for a new version once a day. Only a released build does.
    pub check_updates: bool,
    /// The version of the app that last offered to update the background service.
    pub service_offered: String,
    /// Whether the user was told what is recorded, and chose. Before that, no programs of spikes are saved.
    pub recording_explained: bool,
    /// The same for the programs of each minute, which came later.
    pub minutes_explained: bool,
    /// Shows or hides the window from anywhere, as [`tray::text`] writes it, or [`tray::OFF`].
    pub shortcut: String,
    /// The name of the stored background picture, or empty.
    pub picture: String,
    /// In percent, on charts. Other surfaces show the picture fainter.
    pub picture_opacity: u8,
    /// The name of one of `palettes` to use instead of `palette`, or empty.
    pub custom_palette: String,
    #[serde(flatten)]
    pub monitoring: Monitoring,
    pub ask: Ask,
    /// Whether the log is open.
    pub log: bool,
    pub log_height: LogHeight,
    /// Its width beside the gauges or the chart. As high as the window, it has that of Ask AI.
    pub log_width: f32,
    pub log_options: LogOptions,
    pub palettes: Vec<CustomPalette>,
    pub lists: ListChoices,
    /// The charts that are not shown now. `chart_hidden` and `chart_minutes` belong to the one that is.
    pub chart_views: Vec<ChartView>,
    /// The gauges in their order, at most [`MAX_GAUGES`].
    pub shown_gauges: Vec<ShownGauge>,
    /// Sizes by reading for other themes, and for readings outside the active layout in the current theme.
    pub theme_sizes: BTreeMap<Theme, BTreeMap<String, GaugeWidth>>,
    /// Those that the user saved, in the order of their keys.
    pub layouts: Vec<SavedLayout>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: SYSTEM_LANGUAGE.into(),
            theme: Theme::System,
            palette: ChartPalette::Theme,
            gauges: Gauges::Theme,
            sync_gauges: true,
            gauge_side: GaugeSide::Theme,
            gauges_left: None,
            gauges_beside_chart: None,
            window: [1_000.0, 860.0],
            position: None,
            compact: false,
            compact_width: 1_000.0,
            start_view: StartView::Last,
            on_top: false,
            process_top: 0,
            pinned: Vec::new(),
            pinned_services: Vec::new(),
            pinned_connections: Vec::new(),
            chart: ChartKind::Overlay,
            instrument_view: None,
            instrument_motion: true,
            line_patterns: false,
            chart_hidden: Vec::new(),
            chart_focus: Resource::Cpu,
            chart_minutes: 2,
            peak_minutes: 2,
            chart_share: 1.0 / 2.25,
            chart_collapsed: false,
            activity_collapsed: false,
            activity: Tab::Processes,
            actions_hidden: false,
            trend_days: 1,
            gauge_details: false,
            fahrenheit: false,
            menu_in_title: true,
            to_tray: false,
            check_updates: true,
            service_offered: String::new(),
            recording_explained: false,
            minutes_explained: false,
            shortcut: tray::DEFAULT.into(),
            picture: String::new(),
            picture_opacity: 20,
            custom_palette: String::new(),
            monitoring: Monitoring::default(),
            ask: Ask::default(),
            log: false,
            log_height: LogHeight::default(),
            log_width: 400.0,
            log_options: LogOptions::default(),
            palettes: Vec::new(),
            lists: ListChoices::default(),
            chart_views: Vec::new(),
            shown_gauges: Resource::ALL
                .into_iter()
                .filter(|resource| Devices::default().offers(*resource))
                .map(|resource| ShownGauge::new(Reading::Whole(resource)))
                .collect(),
            theme_sizes: BTreeMap::new(),
            layouts: Vec::new(),
        }
    }
}

impl Settings {
    /// Shows the app in the chosen language and unit from now on.
    pub fn speak(&self) {
        resourcemon_monitor::format::use_fahrenheit(self.fahrenheit);
        if self.language == SYSTEM_LANGUAGE {
            lang::choose(&sys_locale::get_locale().unwrap_or_default());
        } else {
            lang::choose(&self.language);
        }
    }

    /// The gauges to draw with their styles.
    pub fn gauges(&self, devices: &Devices) -> Vec<(Reading, Gauges)> {
        let styled = |(reading, gauge): (Reading, ShownGauge)| {
            let own = if self.sync_gauges {
                Gauges::Theme
            } else {
                gauge.style
            };
            (reading, own.or(self.gauges))
        };
        self.drawn(devices).into_iter().map(styled).collect()
    }

    /// Where the gauges that are drawn are in `shown_gauges`.
    fn places(&self, devices: &Devices) -> Vec<usize> {
        let resources: Vec<Resource> = devices.shown().collect();
        let gauges = self.shown_gauges.iter().enumerate();
        let known = gauges.filter_map(|(at, gauge)| Some((at, Reading::find(&gauge.reading)?)));
        let drawn = known.filter(|(_, reading)| resources.contains(&reading.resource()));
        drawn.map(|(at, _)| at).collect()
    }

    /// Which of the drawn gauges are at the left with gauges at both sides, if the user chose that.
    pub fn on_left(&self, devices: &Devices) -> Option<Vec<bool>> {
        let end = self.gauges_left?;
        let places = self.places(devices).into_iter();
        let left: Vec<bool> = places.map(|at| at < end).collect();
        (!left.is_empty()).then_some(left)
    }

    /// The places of the drawn gauges that have no row of their own, so that they are at a side.
    pub fn sided(&self, devices: &Devices) -> impl Iterator<Item = usize> {
        let places = self.places(devices).into_iter();
        places.filter(|at| self.shown_gauges[*at].width != GaugeWidth::Row)
    }

    /// How many gauges the user chose to have at the left. Those with a row of their own do not count.
    pub fn at_left(&self, devices: &Devices) -> Option<usize> {
        let end = self.gauges_left?;
        Some(self.sided(devices).filter(|at| *at < end).count())
    }

    /// Changes how many that is.
    pub fn set_left(&mut self, devices: &Devices, count: usize) {
        let last = count.checked_sub(1);
        let last = last.and_then(|last| self.sided(devices).nth(last));
        self.gauges_left = Some(last.map_or(0, |last| last + 1));
    }

    /// Adds a gauge after the others.
    pub fn add_gauge(&mut self, devices: &Devices, reading: Reading) {
        // Without any that this computer has, others are drawn, which would go as soon as there is one.
        let drawn = self.drawn(devices).into_iter().map(|(_, gauge)| gauge);
        self.put_gauges(devices, drawn.collect());
        self.shown_gauges.push(ShownGauge::new(reading));
    }

    /// Removes one of `shown_gauges`.
    pub fn remove_gauge(&mut self, at: usize) {
        self.shown_gauges.remove(at);
        if let Some(left) = &mut self.gauges_left {
            *left -= usize::from(at < *left);
        }
    }

    /// Replaces the gauges that are drawn. Those of devices that are not there now keep their places.
    pub fn put_gauges(&mut self, devices: &Devices, drawn: Vec<ShownGauge>) {
        let places = self.places(devices);
        if places.is_empty() {
            self.shown_gauges = drawn;
            return;
        }
        for (at, gauge) in places.into_iter().zip(drawn) {
            self.shown_gauges[at] = gauge;
        }
    }

    /// The gauges to draw. Those of a second disk need one. If none is left, all resources show.
    pub fn drawn(&self, devices: &Devices) -> Vec<(Reading, ShownGauge)> {
        let resources: Vec<Resource> = devices.shown().collect();
        let list = |gauges: &[ShownGauge]| -> Vec<(Reading, ShownGauge)> {
            let known = gauges
                .iter()
                .filter_map(|gauge| Some((Reading::find(&gauge.reading)?, gauge.clone())));
            known
                .filter(|(reading, _)| resources.contains(&reading.resource()))
                .collect()
        };
        let shown = list(&self.shown_gauges);
        if shown.is_empty() {
            list(&Self::default().shown_gauges)
        } else {
            shown
        }
    }

    /// Gives a third or a fourth disk that was not chosen `before` a gauge, and keeps it out of what Focus shows.
    pub fn add_disks(&mut self, before: &Monitoring) {
        let (old, new) = (before, &self.monitoring);
        for (at, is_new) in [
            (2, old.third_disk.is_empty() && !new.third_disk.is_empty()),
            (3, old.fourth_disk.is_empty() && !new.fourth_disk.is_empty()),
        ] {
            if !is_new {
                continue;
            }
            let disk = Resource::Disk(at);
            let is = |gauge: &ShownGauge, one| gauge.reading == Resource::key(one);
            let gauges = &mut self.shown_gauges;
            if !gauges.iter().any(|gauge| is(gauge, disk)) && gauges.len() < MAX_GAUGES {
                let last = gauges
                    .iter()
                    .rposition(|gauge| (0..at).any(|one| is(gauge, Resource::Disk(one))));
                let place = last.map_or(gauges.len(), |last| last + 1);
                gauges.insert(place, ShownGauge::new(Reading::Whole(disk)));
                if let Some(left) = &mut self.gauges_left {
                    *left += usize::from(place < *left);
                }
            }
            let views = self.chart_views.iter_mut();
            let views = views.filter(|view| view.kind == ChartKind::Focus);
            let views = views.map(|view| (view.focus, &mut view.hidden));
            let now = (self.chart == ChartKind::Focus)
                .then_some((Some(self.chart_focus), &mut self.chart_hidden));
            for (focus, hidden) in views.chain(now) {
                if focus != Some(disk) && !hidden.contains(&disk) {
                    hidden.push(disk);
                }
            }
        }
    }

    /// The palette made by the user that is in use, if any.
    pub fn custom(&self) -> Option<&CustomPalette> {
        let mut palettes = self.palettes.iter();
        palettes.find(|palette| palette.name == self.custom_palette)
    }

    /// Shows another chart, or another resource of Focus, with what was last chosen for it.
    pub fn show_chart(&mut self, kind: ChartKind, focus: Resource) {
        let place = |kind, focus| (kind, (kind == ChartKind::Focus).then_some(focus));
        let (before, after) = (place(self.chart, self.chart_focus), place(kind, focus));
        (self.chart, self.chart_focus) = (kind, focus);
        if before == after {
            return;
        }
        let views = &mut self.chart_views;
        let next = views
            .iter()
            .position(|view| (view.kind, view.focus) == after);
        let next = next.map(|at| views.remove(at));
        views.retain(|view| (view.kind, view.focus) != before);
        views.push(ChartView {
            kind: before.0,
            focus: before.1,
            hidden: std::mem::take(&mut self.chart_hidden),
            minutes: self.chart_minutes,
        });
        (self.chart_hidden, self.chart_minutes) = match next {
            Some(view) => (view.hidden, view.minutes),
            None => Self::first_look(kind, focus),
        };
        self.chart_hidden.retain(|one| after.1 != Some(*one));
        if self.chart_minutes > self.monitoring.history_minutes {
            self.chart_minutes = Self::first_look(kind, focus).1;
        }
    }

    /// Whether gauges at the sides end with the chart: what the user chose, or else what the theme has.
    pub fn beside_chart_only(&self, design: &Design) -> bool {
        let own = design.beside_chart_only();
        self.gauges_beside_chart.unwrap_or(own)
    }

    /// Follows the theme again where that is the same.
    pub fn set_beside_chart_only(&mut self, design: &Design, only: bool) {
        let own = design.beside_chart_only();
        self.gauges_beside_chart = (only != own).then_some(only);
    }

    /// Gives all gauges the style, the size and the place of the theme. Which there are and their order stay.
    pub fn reset_gauges(&mut self) {
        self.gauges = Gauges::Theme;
        self.sync_gauges = true;
        self.gauge_side = GaugeSide::Theme;
        self.gauges_left = None;
        self.gauges_beside_chart = None;
        for gauge in &mut self.shown_gauges {
            gauge.style = Gauges::Theme;
            gauge.width = GaugeWidth::Normal;
            gauge.new_row = false;
        }
    }

    /// Uses another theme with the sizes that its gauges had there. Without any, they are those of the theme.
    pub fn change_theme(&mut self, theme: Theme) {
        if self.theme == theme {
            return;
        }
        let sizes = self.theme_sizes.entry(self.theme).or_default();
        for gauge in &self.shown_gauges {
            if gauge.width == GaugeWidth::Normal {
                sizes.remove(&gauge.reading);
            } else {
                sizes.insert(gauge.reading.clone(), gauge.width);
            }
        }
        if sizes.is_empty() {
            self.theme_sizes.remove(&self.theme);
        }
        self.theme = theme;
        let own = self.theme_sizes.entry(theme).or_default();
        for gauge in &mut self.shown_gauges {
            gauge.width = own.remove(&gauge.reading).unwrap_or_default();
        }
        if own.is_empty() {
            self.theme_sizes.remove(&theme);
        }
    }

    /// Shows the chart that belongs to the theme, if it was another one `before`. When a theme with a chart of its own
    /// goes, the last one that belongs to none returns.
    pub fn follow_theme(&mut self, before: Theme) {
        if self.theme == before {
            return;
        }
        if let Some(own) = self.theme.chart() {
            self.show_chart(own, self.chart_focus);
        } else if before.chart() == Some(self.chart) {
            let own = |kind| Theme::ALL.iter().any(|theme| theme.chart() == Some(kind));
            let mut views = self.chart_views.iter().rev();
            if let Some(view) = views.find(|view| !own(view.kind)) {
                let (kind, focus) = (view.kind, view.focus);
                self.show_chart(kind, focus.unwrap_or(self.chart_focus));
            }
        }
    }

    /// Forgets what was chosen for each chart.
    pub fn reset_charts(&mut self) {
        self.chart_views.clear();
        (self.chart_hidden, self.chart_minutes) = Self::first_look(self.chart, self.chart_focus);
        // Without any, those of this chart would count for all, as in an old file.
        self.fill_views(&[], self.chart_minutes);
    }

    /// Gives every chart but Focus and the present one the same choices.
    fn fill_views(&mut self, hidden: &[Resource], minutes: u32) {
        let others = ChartKind::ALL.into_iter().map(|(kind, ..)| kind);
        let others = others.filter(|kind| *kind != ChartKind::Focus && *kind != self.chart);
        self.chart_views.extend(others.map(|kind| ChartView {
            kind,
            focus: None,
            hidden: hidden.to_vec(),
            minutes,
        }));
    }

    /// The hidden resources and the minutes of a chart that nothing was chosen for. Focus begins with its resource alone.
    fn first_look(kind: ChartKind, focus: Resource) -> (Vec<Resource>, u32) {
        let mut hidden = Vec::new();
        if kind == ChartKind::Focus {
            hidden.extend(Resource::ALL.into_iter().filter(|one| *one != focus));
        }
        (hidden, 2)
    }

    /// Whether to begin with the compact view.
    pub fn starts_compact(&self) -> bool {
        match self.start_view {
            StartView::Last => self.compact,
            StartView::Full => false,
            StartView::Compact => true,
        }
    }

    /// Replaces values that do not fit, such as after a hand edit or when less history is kept.
    pub fn sanitized(mut self) -> Self {
        let defaults = Self::default();
        let mut languages = lang::LANGUAGES.iter();
        if !languages.any(|(id, _)| *id == self.language) {
            self.language = defaults.language;
        }
        self.monitoring = self.monitoring.sanitized();
        self.ask = self.ask.sanitized();
        if !HISTORY_MINUTES.contains(&self.chart_minutes)
            || self.chart_minutes > self.monitoring.history_minutes
        {
            self.chart_minutes = defaults.chart_minutes;
        }
        // Files from before each chart had its own choices: they were for all. This also fills the views of a new file,
        // so that later choices stay with the chart they were made for.
        if self.chart_views.is_empty() {
            self.fill_views(&self.chart_hidden.clone(), self.chart_minutes);
        }
        self.chart_views
            .retain(|view| HISTORY_MINUTES.contains(&view.minutes));
        self.chart_views
            .truncate(ChartKind::ALL.len() + Resource::ALL.len());
        if self.instrument_view.take() == Some(true)
            && let Some(own) = self.theme.chart()
        {
            let minutes = self.chart_minutes;
            self.show_chart(own, self.chart_focus);
            self.chart_minutes = minutes;
        }
        let mut seen = Vec::new();
        self.shown_gauges.retain(|gauge| {
            let new = Reading::find(&gauge.reading).filter(|one| !seen.contains(one));
            seen.extend(new);
            new.is_some()
        });
        self.shown_gauges.truncate(MAX_GAUGES);
        if self.shown_gauges.is_empty() {
            self.shown_gauges = defaults.shown_gauges;
        }
        if let Some(sizes) = self.theme_sizes.get_mut(&self.theme) {
            for gauge in &self.shown_gauges {
                sizes.remove(&gauge.reading);
            }
        }
        self.theme_sizes.retain(|_, sizes| {
            sizes.retain(|reading, width| {
                *width != GaugeWidth::Normal && Reading::find(reading).is_some()
            });
            !sizes.is_empty()
        });
        let most = self.shown_gauges.len();
        self.gauges_left = self.gauges_left.map(|left| left.min(most));
        if ![1, 7].contains(&self.trend_days) {
            self.trend_days = defaults.trend_days;
        }
        if !PEAK_MINUTES.contains(&self.peak_minutes) {
            self.peak_minutes = defaults.peak_minutes;
        }
        if !PROCESS_TOP.contains(&self.process_top) {
            self.process_top = defaults.process_top;
        }
        if !Tab::available().any(|(tab, _)| tab == self.activity) {
            self.activity = defaults.activity;
        }
        for pinned in [
            &mut self.pinned,
            &mut self.pinned_services,
            &mut self.pinned_connections,
        ] {
            pinned.truncate(MAX_PINNED);
        }
        layouts::sanitize(&mut self.layouts);
        self.log_options.sanitize();
        self.log_width = if self.log_width.is_finite() {
            self.log_width
                .clamp(crate::ask::MIN_WIDTH, crate::ask::MAX_WIDTH)
        } else {
            defaults.log_width
        };
        self.palettes.truncate(MAX_PALETTES);
        if self.custom().is_none() {
            self.custom_palette.clear();
        }
        if self.shortcut != tray::OFF && tray::parse(&self.shortcut).is_none() {
            self.shortcut = tray::DEFAULT.into();
        }
        if !is_stored(&self.picture) {
            self.picture.clear();
        }
        self.picture_opacity = self
            .picture_opacity
            .clamp(*PICTURE_OPACITY.start(), *PICTURE_OPACITY.end());
        self.chart_share = if self.chart_share.is_finite() {
            self.chart_share.clamp(0.1, 0.9)
        } else {
            defaults.chart_share
        };
        self.compact_width = if self.compact_width.is_finite() {
            self.compact_width.clamp(MIN_WINDOW[0], MAX_WINDOW)
        } else {
            defaults.compact_width
        };
        for (size, (least, default)) in self
            .window
            .iter_mut()
            .zip(MIN_WINDOW.into_iter().zip(defaults.window))
        {
            *size = if size.is_finite() {
                size.clamp(least, MAX_WINDOW)
            } else {
                default
            };
        }
        self
    }
}

/// The current settings and where they are kept.
pub struct Store {
    pub settings: Settings,
    /// What the user should know about loading or saving, if anything went wrong.
    pub problem: Option<String>,
    path: Option<PathBuf>,
    saved: Option<Settings>,
    /// Whether `problem` is about the last attempt to save.
    unsaved: bool,
    /// Whether another copy of the app saves its settings and chats here.
    taken: bool,
    /// Held as long as this copy does.
    _lock: Option<File>,
}

impl Store {
    /// Never fails: unusable settings are replaced by defaults and reported.
    pub fn open(path: Option<PathBuf>) -> Self {
        let mut store = Self {
            settings: Settings::default(),
            problem: None,
            path,
            saved: None,
            unsaved: false,
            taken: false,
            _lock: None,
        };
        let Some(path) = &store.path else {
            store.problem =
                Some(tr("No settings folder was found, so changes are not saved.").into());
            return store;
        };
        // Keeps an unusable file for repair; saving would otherwise overwrite it.
        let backup = path.with_extension("invalid.toml");
        match load(path) {
            Ok(Some((settings, None))) => {
                store.saved = Some(settings.clone());
                store.settings = settings.sanitized();
            }
            Ok(Some((settings, Some(error)))) => {
                store.settings = settings.sanitized();
                store.problem = Some(match fs::copy(path, &backup) {
                    Ok(_) => tf!(
                        "Some settings could not be read ({error}). Their defaults are in use, and a copy of the old file is {file}.",
                        error,
                        file = backup.display()
                    ),
                    Err(_) => {
                        store.path = None;
                        tf!(
                            "Settings could not be read ({error}). Defaults are in use and changes are not saved.",
                            error
                        )
                    }
                });
            }
            Ok(None) => {}
            Err(error) => {
                store.problem = Some(match fs::rename(path, &backup) {
                    Ok(()) => tf!(
                        "Settings could not be read ({error}). Defaults are in use, and the old file is now {file}.",
                        error,
                        file = backup.display()
                    ),
                    Err(_) => {
                        let problem = tf!(
                            "Settings could not be read ({error}). Defaults are in use and changes are not saved.",
                            error
                        );
                        store.path = None;
                        problem
                    }
                });
            }
        }
        if let Some(problem) = &store.problem {
            tracing::warn!("{problem}");
        }
        store
    }

    /// Lets only the first copy of the app save here, as each would undo the changes of the other.
    #[cfg(any(not(windows), test))]
    pub fn claim(&mut self) {
        let Some(folder) = self.path.as_deref().and_then(Path::parent) else {
            return;
        };
        let lock = fs::create_dir_all(folder).and_then(|()| {
            let mut options = File::options();
            options.create(true).truncate(false).write(true);
            options.open(folder.join("settings.lock"))
        });
        // Some folders on a network have no locks. The app works there too.
        let Ok(lock) = lock else { return };
        let taken = || matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock));
        // One that was just closed can still be saving.
        let mut waited = 0;
        let mut busy = taken();
        while busy && waited < 10 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            waited += 1;
            busy = taken();
        }
        if busy {
            self.taken = true;
            let problem =
                tr("Another copy of ResourceMon is open, so changes made here are not saved.");
            self.problem = Some(problem.into());
        } else if waited > 0 && self.problem.is_none() {
            // The other copy saved after this one had read the file.
            *self = Self::open(self.path.clone());
        }
        self._lock = Some(lock);
    }

    /// Whether another copy of the app saves here, and this one must not.
    pub fn is_taken(&self) -> bool {
        self.taken
    }

    /// Whether the last try to save failed.
    pub fn is_unsaved(&self) -> bool {
        self.unsaved
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Writes the settings if they changed since the last time.
    pub fn save(&mut self) {
        let Some(path) = &self.path else { return };
        if self.taken || self.saved.as_ref() == Some(&self.settings) {
            return;
        }
        match write(path, &self.settings) {
            Ok(()) => {
                self.saved = Some(self.settings.clone());
                // What was wrong with the old file stays, because the user may not have seen it yet.
                if std::mem::take(&mut self.unsaved) {
                    self.problem = None;
                }
            }
            Err(error) => {
                tracing::warn!("settings not saved: {error}");
                self.unsaved = true;
                self.problem = Some(tf!("Settings could not be saved: {error}", error));
            }
        }
    }
}

/// The settings in a file, and what is wrong if it has some that cannot be used.
fn load(path: &Path) -> io::Result<Option<(Settings, Option<String>)>> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let problem = match toml::from_str(&text) {
        Ok(settings) => return Ok(Some((settings, None))),
        Err(error) => error.message().to_owned(),
    };
    let invalid = |error: toml::de::Error| {
        io::Error::new(io::ErrorKind::InvalidData, error.message().to_owned())
    };
    // One unknown value, such as a theme of a newer version, must not cost all others.
    let table: toml::Table = toml::from_str(&text).map_err(invalid)?;
    let is_usable = |key: &str, value: &toml::Value| {
        let alone = toml::Table::from_iter([(key.to_owned(), value.clone())]);
        alone.try_into::<Settings>().is_ok()
    };
    let usable = table.into_iter().filter_map(|(key, mut value)| {
        // Nor the others of its list.
        if !is_usable(&key, &value)
            && let Some(list) = value.as_array_mut()
        {
            list.retain(|one| is_usable(&key, &toml::Value::Array(vec![one.clone()])));
        }
        is_usable(&key, &value).then_some((key, value))
    });
    let settings = toml::Table::from_iter(usable).try_into().map_err(invalid)?;
    Ok(Some((settings, Some(problem))))
}

fn write(path: &Path, settings: &Settings) -> io::Result<()> {
    let text = toml::to_string(settings).map_err(io::Error::other)?;
    replace(path, text.as_bytes())
}

#[cfg(test)]
mod tests {
    use resourcemon_core::Rule;

    use super::*;
    use crate::palettes::Colors;

    #[test]
    fn only_the_first_copy_saves() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        let open = || {
            let mut store = Store::open(Some(path.clone()));
            store.claim();
            store
        };
        let (mut first, mut second) = (open(), open());
        assert!(!first.is_taken() && first.problem.is_none());
        assert!(second.is_taken() && second.problem.is_some());
        first.settings.chart_minutes = 10;
        first.save();
        second.settings.chart_minutes = 5;
        second.save();
        assert!(second.problem.is_some(), "it still says so");
        drop((first, second));
        let next = open();
        assert!(!next.is_taken());
        assert_eq!(next.settings.chart_minutes, 10);
    }

    #[test]
    fn what_a_closing_copy_saves_last_is_not_lost() {
        let (_folder, path) = folder();
        let mut closing = Store::open(Some(path.clone()));
        closing.claim();
        let mut next = Store::open(Some(path));
        let closed = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(150));
            closing.settings.chart_minutes = 10;
            closing.save();
        });
        next.claim();
        closed.join().unwrap();
        assert!(!next.is_taken());
        assert_eq!(next.settings.chart_minutes, 10);
    }

    #[test]
    fn an_unknown_value_costs_only_its_own_setting() {
        let (_folder, path) = folder();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let newer = "theme = \"of tomorrow\"\npinned = [\"a.exe\"]\ninterval_ms = 2000\n";
        fs::write(&path, newer).unwrap();
        let mut store = Store::open(Some(path.clone()));
        assert_eq!(store.settings.theme, Settings::default().theme);
        assert_eq!(store.settings.pinned, ["a.exe"]);
        assert_eq!(store.settings.monitoring.interval_ms, 2_000);
        store.save();
        assert!(store.problem.is_some(), "it still says so");
        let copy = fs::read_to_string(path.with_extension("invalid.toml")).unwrap();
        assert_eq!(copy, newer);
        assert_eq!(Store::open(Some(path.clone())).problem, None);
        // One of a list costs only itself.
        fs::write(&path, "pinned = [\"a.exe\", 5, \"b.exe\"]\n").unwrap();
        assert_eq!(Store::open(Some(path)).settings.pinned, ["a.exe", "b.exe"]);
    }

    #[test]
    fn settings_with_the_removed_theme_open_with_light_and_keep_the_rest() {
        let old = "theme = \"frost\"\npalette = \"ocean\"\nchart_minutes = 10\n";
        let settings: Settings = toml::from_str(old).unwrap();
        assert_eq!(settings.theme, Theme::Light);
        assert_eq!(settings.palette, ChartPalette::Ocean);
        assert_eq!(settings.chart_minutes, 10);
        assert!(
            toml::to_string(&settings)
                .unwrap()
                .contains("theme = \"light\"")
        );
    }

    #[test]
    fn options_of_the_log_have_limits_and_are_kept() {
        let text = "[log_options]\nevery = 7\nhold = 0\n[log_options.cpu]\npercent = 0\n\
            [log_options.gpu]\non = false\npercent = 70\n";
        let settings = toml::from_str::<Settings>(text).unwrap().sanitized();
        let options = settings.log_options;
        assert_eq!((options.every, options.hold), (10, 1));
        assert_eq!(options.limit(Resource::Cpu), Some(10.0));
        assert_eq!(options.limit(Resource::Memory), Some(90.0));
        assert_eq!(options.limit(Resource::Gpu), None);
        assert_eq!(options.limit(Resource::Network), None);
        let again: Settings = toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
        assert_eq!(again.log_options, options);
        assert_eq!(again.log_options.gpu.percent, 70);
    }

    #[test]
    fn every_gauge_style_can_be_chosen_once() {
        let groups = Gauges::GROUPS.iter().flat_map(|(_, styles)| *styles);
        let grouped: Vec<_> = groups.collect();
        assert_eq!(grouped.len(), Gauges::ALL.len());
        for (style, name) in Gauges::ALL {
            assert!(grouped.contains(&&style), "{name}");
        }
    }

    #[test]
    fn a_gauge_is_only_offered_the_styles_that_it_can_have() {
        let hidden = |of: Resource| {
            let groups = Gauges::groups_for(Some(Reading::Whole(of)));
            let offered: Vec<_> = groups.into_iter().flat_map(|(_, styles)| styles).collect();
            let all = Gauges::ALL.into_iter().map(|(style, _)| style);
            all.filter(|style| !offered.contains(style))
                .collect::<Vec<_>>()
        };
        assert_eq!(hidden(Resource::Cpu), [Gauges::Mirror]);
        assert_eq!(hidden(Resource::Memory), [Gauges::Mirror, Gauges::CoreMap]);
        assert_eq!(hidden(Resource::Network), [Gauges::CoreMap]);
        let all = Gauges::groups_for(None).map(|(_, styles)| styles.len());
        assert_eq!(all, [9, 9, 5, 11]);
    }

    #[test]
    fn gauge_styles_are_kept_for_all_gauges_and_for_one() {
        let (_folder, path) = folder();
        let mut store = Store::open(Some(path.clone()));
        store.settings.gauges = Gauges::Geiger;
        store.settings.sync_gauges = false;
        let mut cpu = ShownGauge::new(Reading::Whole(Resource::Cpu));
        cpu.style = Gauges::Prism;
        store.settings.shown_gauges = vec![cpu];
        store.save();
        let read = Store::open(Some(path));
        assert_eq!(read.settings.gauges, Gauges::Geiger);
        assert_eq!(read.settings.shown_gauges[0].style, Gauges::Prism);
        assert!(!read.settings.sync_gauges);
    }

    #[test]
    fn settings_that_name_chronos_get_geiger() {
        let old: Settings = toml::from_str("gauges = \"chronos\"\n").unwrap();
        assert_eq!(old.gauges, Gauges::Geiger);
    }

    #[test]
    fn gauges_end_with_the_chart_in_themes_with_both_sides_unless_the_user_chose() {
        let design = |theme| &crate::theme::finish(theme, true).design;
        let (copper, helix) = (design(Theme::Copper), design(Theme::Helix));
        let mut settings = Settings::default();
        assert!(settings.beside_chart_only(copper) && !settings.beside_chart_only(helix));
        // Off in one theme is off in all of them, until it is taken back.
        settings.set_beside_chart_only(copper, false);
        assert!(!settings.beside_chart_only(copper) && !settings.beside_chart_only(helix));
        settings.set_beside_chart_only(copper, true);
        assert_eq!(settings, Settings::default());
        // Files from before the themes had a default keep what is in them.
        for only in [true, false] {
            let old = format!("gauges_beside_chart = {only}\n");
            let old: Settings = toml::from_str(&old).unwrap();
            assert_eq!(old.beside_chart_only(copper), only);
            assert_eq!(old.beside_chart_only(helix), only);
        }
    }

    #[test]
    fn an_update_leaves_the_gauges_at_the_top_and_new_settings_follow_the_theme() {
        let old: Settings = toml::from_str("theme = \"orbital\"\n").unwrap();
        assert_eq!(old.gauge_side, GaugeSide::Top);
        assert_eq!(old.gauges_beside_chart, None);
        assert_eq!(Settings::default().gauge_side, GaugeSide::Theme);
        for side in [GaugeSide::Theme, GaugeSide::Right, GaugeSide::Both] {
            let settings = Settings {
                gauge_side: side,
                gauges_beside_chart: Some(false),
                ..Default::default()
            };
            let text = toml::to_string(&settings).unwrap();
            let read: Settings = toml::from_str(&text).unwrap();
            assert_eq!(read.gauge_side, side);
            assert_eq!(read.gauges_beside_chart, Some(false));
        }
    }

    #[test]
    fn gauges_keep_their_order_and_what_does_not_fit_is_left_out() {
        let gauge = |reading: &str, style| ShownGauge {
            reading: reading.into(),
            style,
            width: GaugeWidth::Double,
            new_row: true,
        };
        let settings = Settings {
            gauges: Gauges::Needle,
            sync_gauges: false,
            shown_gauges: vec![
                gauge("gpu_power_percent", Gauges::Tape),
                gauge("no_such_reading", Gauges::Tape),
                gauge("cpu", Gauges::Theme),
                gauge("cpu", Gauges::Rings),
                gauge("second-disk", Gauges::Theme),
            ],
            ..Default::default()
        }
        .sanitized();
        // The second disk stays chosen, but has no gauge while there is none.
        assert_eq!(settings.shown_gauges.len(), 3);
        let shown = settings.gauges(&Devices::default());
        let shown: Vec<_> = shown
            .iter()
            .map(|(one, style)| (one.key(), *style))
            .collect();
        assert_eq!(
            shown,
            [("gpu_power_percent", Gauges::Tape), ("cpu", Gauges::Needle)]
        );
        // In step they all have the general style, and keep their own.
        let mut synced = settings.clone();
        synced.sync_gauges = true;
        let all = synced.gauges(&Devices::default());
        assert!(all.iter().all(|(_, style)| *style == Gauges::Needle));
        assert_eq!(synced.shown_gauges, settings.shown_gauges);
        let text = toml::to_string(&settings).unwrap();
        assert_eq!(toml::from_str::<Settings>(&text).unwrap(), settings);
        // Files from before gauges could be chosen, and lists without a usable one.
        for text in ["theme = \"dark\"", "shown_gauges = []"] {
            let settings = toml::from_str::<Settings>(text).unwrap();
            let settings = settings.sanitized();
            assert_eq!(settings.shown_gauges, Settings::default().shown_gauges);
        }
        let many = Settings {
            shown_gauges: Reading::all().map(ShownGauge::new).collect(),
            ..Default::default()
        };
        assert_eq!(many.sanitized().shown_gauges.len(), MAX_GAUGES);
    }

    #[test]
    fn a_new_disk_gets_a_gauge_beside_the_others_and_leaves_focus_alone() {
        let mut settings = Settings::default().sanitized();
        assert_eq!(settings.shown_gauges.len(), 6);
        settings.show_chart(ChartKind::Focus, Resource::Memory);
        settings.show_chart(ChartKind::Focus, Resource::Cpu);
        // As in a file from before there were more disks.
        let is_new = |one: &Resource| matches!(one, Resource::Disk(2..));
        settings.chart_hidden.retain(|one| !is_new(one));
        for view in &mut settings.chart_views {
            view.hidden.retain(|one| !is_new(one));
        }
        let before = settings.monitoring.clone();
        settings.monitoring.third_disk = "F:\\".into();
        settings.monitoring.fourth_disk = "G:\\".into();
        // All but the last are at the left.
        settings.gauges_left = Some(5);
        settings.add_disks(&before);
        assert_eq!(settings.gauges_left, Some(7), "the others stay there");
        let gauges = |settings: &Settings| {
            let gauges = settings.shown_gauges.iter();
            gauges.map(|one| one.reading.clone()).collect::<Vec<_>>()
        };
        let all = Resource::ALL.map(|resource| resource.key().to_owned());
        assert_eq!(gauges(&settings), all);
        assert_eq!(settings.chart_hidden.len(), Resource::ALL.len() - 1);
        for view in &settings.chart_views {
            let hidden = view.hidden.contains(&Resource::Disk(2));
            assert_eq!(hidden, view.kind == ChartKind::Focus);
        }
        // Another volume changes nothing, and a gauge that was removed stays away.
        settings.shown_gauges.remove(4);
        let before = settings.monitoring.clone();
        settings.monitoring.third_disk = "K:\\".into();
        settings.add_disks(&before);
        assert_eq!(settings.shown_gauges.len(), 7);
        let text = toml::to_string(&settings).unwrap();
        assert_eq!(toml::from_str::<Settings>(&text).unwrap(), settings);
    }

    #[test]
    fn charts_that_were_reset_from_focus_show_everything() {
        let mut settings = Settings::default().sanitized();
        settings.show_chart(ChartKind::Focus, Resource::Cpu);
        settings.reset_charts();
        let mut settings = settings.sanitized();
        assert!(!settings.chart_hidden.is_empty());
        settings.show_chart(ChartKind::Overlay, Resource::Cpu);
        assert!(settings.chart_hidden.is_empty());
    }

    #[test]
    fn themes_are_listed_by_name_after_the_plain_ones() {
        let names = Theme::listed().map(Theme::name);
        assert_eq!(names[..3], ["System", "Light", "Dark"]);
        assert_eq!(names[3..6], ["Airlock", "Candy", "Copper"]);
        assert!(names[3..].is_sorted_by_key(|name| name.to_lowercase()));
        assert!(Theme::ALL.iter().all(|theme| names.contains(&theme.name())));
    }

    #[test]
    fn every_theme_but_system_is_listed_once_by_its_style() {
        let groups = Theme::grouped();
        assert_eq!(groups[0].1[..3], [Theme::Light, Theme::Dark, Theme::Candy]);
        let grouped: Vec<Theme> = groups.into_iter().flat_map(|(_, themes)| themes).collect();
        assert_eq!(grouped.len(), Theme::ALL.len() - 1);
        for theme in Theme::ALL {
            assert_eq!(
                grouped.contains(&theme),
                theme != Theme::System,
                "{theme:?}"
            );
        }
    }

    #[test]
    fn a_theme_with_a_chart_of_its_own_brings_it_and_takes_it_away() {
        let mut settings = Settings::default().sanitized();
        settings.show_chart(ChartKind::Heatmap, Resource::Cpu);
        let choose = |settings: &mut Settings, theme| {
            let before = std::mem::replace(&mut settings.theme, theme);
            settings.follow_theme(before);
            settings.chart
        };
        assert_eq!(choose(&mut settings, Theme::Reactor), ChartKind::LoadDial);
        assert_eq!(choose(&mut settings, Theme::Synapse), ChartKind::SystemMap);
        assert_eq!(choose(&mut settings, Theme::Dark), ChartKind::Heatmap);
        // One chosen by hand stays, with the theme or without it.
        choose(&mut settings, Theme::Reactor);
        settings.show_chart(ChartKind::Overlay, Resource::Cpu);
        assert_eq!(choose(&mut settings, Theme::Reactor), ChartKind::Overlay);
        assert_eq!(choose(&mut settings, Theme::Light), ChartKind::Overlay);
        settings.show_chart(ChartKind::LoadDial, Resource::Cpu);
        assert_eq!(choose(&mut settings, Theme::Slate), ChartKind::LoadDial);
    }

    #[test]
    fn each_theme_keeps_its_own_sizes_of_the_gauges() {
        use GaugeWidth::{Double, Normal, Row};
        let sizes = |settings: &Settings| {
            let gauges = settings.shown_gauges.iter().take(3);
            gauges.map(|gauge| gauge.width).collect::<Vec<_>>()
        };
        let mut settings = Settings::default().sanitized();
        settings.change_theme(Theme::Studio84);
        settings.shown_gauges[0].width = Double;
        settings.shown_gauges[1].width = Row;
        settings.change_theme(Theme::Slate);
        assert_eq!(sizes(&settings), [Normal; 3]);
        settings.shown_gauges[2].width = Double;
        let text = toml::to_string(&settings).unwrap();
        let mut settings = toml::from_str::<Settings>(&text).unwrap().sanitized();
        assert_eq!(sizes(&settings), [Normal, Normal, Double]);
        // They stay with their readings in another order.
        settings.shown_gauges.swap(0, 1);
        settings.change_theme(Theme::Studio84);
        assert_eq!(sizes(&settings), [Row, Double, Normal]);
        // Sizes that were taken back do not return.
        for gauge in &mut settings.shown_gauges {
            gauge.width = Normal;
        }
        settings.change_theme(Theme::Dark);
        settings.change_theme(Theme::Studio84);
        assert_eq!(sizes(&settings), [Normal; 3]);
    }

    #[test]
    fn views_from_before_they_were_charts_still_show() {
        for (theme, shown, chart) in [
            ("reactor", true, ChartKind::LoadDial),
            ("synapse", true, ChartKind::SystemMap),
            ("reactor", false, ChartKind::Heatmap),
            ("dark", true, ChartKind::Heatmap),
        ] {
            let (_folder, path) = folder();
            let old = format!(
                "theme = \"{theme}\"\nchart = \"heatmap\"\nchart_minutes = 10\nhistory_minutes = 30\n\
                 instrument_view = {shown}\ninstrument_motion = false\n"
            );
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, old).unwrap();
            let mut store = Store::open(Some(path.clone()));
            let settings = &mut store.settings;
            assert_eq!(
                (settings.chart, settings.chart_minutes),
                (chart, 10),
                "{theme}"
            );
            assert!(!settings.instrument_motion);
            // It only happens once.
            settings.show_chart(ChartKind::Overlay, Resource::Cpu);
            store.save();
            drop(store);
            assert!(
                !fs::read_to_string(&path)
                    .unwrap()
                    .contains("instrument_view")
            );
            assert_eq!(Store::open(Some(path)).settings.chart, ChartKind::Overlay);
        }
    }

    fn folder() -> (tempfile::TempDir, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("nested").join("settings.toml");
        (folder, path)
    }

    #[test]
    fn settings_survive_a_restart() {
        let (_folder, path) = folder();
        let mut store = Store::open(Some(path.clone()));
        assert_eq!(store.settings, Settings::default());
        store.settings.theme = Theme::Slate;
        store.settings.palette = ChartPalette::HighContrast;
        store.settings.gauges = Gauges::HistoryLine;
        store.settings.monitoring.interval_ms = 2_000;
        store.settings.monitoring.history_minutes = 30;
        store.settings.monitoring.keep_usage_days = 14;
        store.settings.monitoring.keep_history = true;
        store.settings.monitoring.rules.push(Rule {
            program: "backup.exe".into(),
            ..Rule::new(resourcemon_core::Metric::ProgramExit, 1.0, 5)
        });
        store.settings.window = [900.0, 700.0];
        store.settings.lists.sort = SortKey::GpuMemory;
        store.settings.lists.view = View::Tree;
        store
            .settings
            .show_chart(ChartKind::Focus, Resource::Network);
        store.settings.custom_palette = "Mine".into();
        store.settings.palettes = vec![CustomPalette {
            name: "Mine".into(),
            colors: Colors::from_all([eframe::egui::Color32::GOLD; 7]),
        }];
        store.save();
        assert_eq!(store.problem, None);
        assert_eq!(Store::open(Some(path)).settings, store.settings);
    }

    #[test]
    fn missing_values_use_defaults_and_bad_ones_are_replaced() {
        let (_folder, path) = folder();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            "theme = 'light'\ninterval_ms = 0\nhistory_minutes = 4000000000\nkeep_trend_days = 0\nkeep_usage_days = 36\nchart_minutes = 60\nchart_share = nan\nwindow = [nan, 5.0]\nunknown = 1",
        )
        .unwrap();
        let store = Store::open(Some(path));
        assert_eq!(store.problem, None);
        assert_eq!(
            store.settings,
            Settings {
                theme: Theme::Light,
                // Where they were before there was a choice.
                gauge_side: GaugeSide::Top,
                window: [1_000.0, 480.0],
                ..Settings::default().sanitized()
            }
        );
    }

    #[test]
    fn a_choice_for_one_chart_stays_with_it_after_a_restart() {
        let mut settings = Settings::default().sanitized();
        settings.chart_hidden.push(Resource::Gpu);
        let mut settings = settings.sanitized();
        settings.show_chart(ChartKind::SmallMultiples, Resource::Cpu);
        assert!(settings.chart_hidden.is_empty());
    }

    #[test]
    fn each_chart_remembers_its_own_resources_and_range() {
        let mut settings = Settings::default();
        settings.chart_hidden.push(Resource::Gpu);
        settings.chart_minutes = 10;
        settings.show_chart(ChartKind::Focus, Resource::Memory);
        assert!(!settings.chart_hidden.contains(&Resource::Memory));
        assert_eq!(settings.chart_hidden.len(), Resource::ALL.len() - 1);
        assert_eq!(settings.chart_minutes, 2);
        settings.chart_hidden.clear();
        settings.show_chart(ChartKind::Focus, Resource::Cpu);
        assert_eq!(settings.chart_hidden.len(), Resource::ALL.len() - 1);
        settings.show_chart(ChartKind::Focus, Resource::Memory);
        assert!(settings.chart_hidden.is_empty());
        settings.show_chart(ChartKind::Overlay, Resource::Memory);
        assert_eq!(settings.chart_hidden, [Resource::Gpu]);
        assert_eq!(settings.chart_minutes, 10);
        // A range that is no longer kept.
        settings.show_chart(ChartKind::Heatmap, Resource::Memory);
        settings.monitoring.history_minutes = 2;
        settings.show_chart(ChartKind::Overlay, Resource::Memory);
        assert_eq!(settings.chart_minutes, 2);
    }

    #[test]
    fn choices_of_an_older_file_stay_for_every_chart() {
        let old =
            "chart = 'heatmap'\nchart_hidden = ['gpu']\nchart_minutes = 10\npinned = ['a.exe']";
        let mut settings: Settings = toml::from_str(old).unwrap();
        settings = settings.sanitized();
        assert_eq!(settings.pinned, ["a.exe"]);
        assert_eq!(settings.lists, ListChoices::default());
        settings.show_chart(ChartKind::Overlay, Resource::Cpu);
        assert_eq!(settings.chart_hidden, [Resource::Gpu]);
        assert_eq!(settings.chart_minutes, 10);
    }

    #[test]
    fn an_unreadable_file_is_kept_and_reported() {
        let (_folder, path) = folder();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "interval_ms = [broken").unwrap();
        let mut store = Store::open(Some(path.clone()));
        assert!(store.problem.is_some());
        store.save();
        assert!(store.problem.is_some(), "it still says so");
        assert_eq!(
            fs::read_to_string(path.with_extension("invalid.toml")).unwrap(),
            "interval_ms = [broken"
        );
        assert_eq!(Store::open(Some(path)).problem, None);
    }

    #[test]
    fn a_failed_save_is_reported_and_retried() {
        let (folder, path) = folder();
        let mut store = Store::open(Some(path.clone()));
        assert_eq!(store.problem, None);
        // A file where the folder should be. Only now, because Linux and macOS could not read the settings either.
        fs::write(folder.path().join("nested"), "").unwrap();
        store.save();
        assert!(store.problem.is_some());
        fs::remove_file(folder.path().join("nested")).unwrap();
        store.save();
        assert_eq!(store.problem, None);
        assert!(path.exists());
    }

    #[test]
    fn works_without_a_settings_folder() {
        let mut store = Store::open(None);
        assert!(store.problem.is_some());
        store.save();
        assert_eq!(store.settings, Settings::default());
    }
}
