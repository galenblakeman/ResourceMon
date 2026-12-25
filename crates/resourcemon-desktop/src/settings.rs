//! Preferences, kept in a small TOML file.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub use resourcemon_monitor::settings::{
    COOLDOWN_MINUTES, HISTORY_MINUTES, INTERVALS_MS, Monitoring, NO_DISK, default_path, replace,
};
use serde::{Deserialize, Serialize};

use crate::{
    activity::Tab,
    ask::Ask,
    chart::ChartKind,
    palettes::{CustomPalette, MAX_PALETTES},
    picture::is_stored,
    resources::Resource,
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
pub const MIN_WINDOW: [f32; 2] = [600.0, 480.0];
pub const MAX_WINDOW: f32 = 16_384.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    System,
    Light,
    Dark,
    Candy,
    Copper,
    Crystal,
    Evergreen,
    Frost,
    Gunmetal,
    Midnight,
    Porcelain,
    Prism,
    Sapphire,
    Slate,
    Wildberry,
}

impl Theme {
    pub const ALL: [Self; 15] = [
        Self::System,
        Self::Light,
        Self::Dark,
        Self::Candy,
        Self::Copper,
        Self::Crystal,
        Self::Evergreen,
        Self::Frost,
        Self::Gunmetal,
        Self::Midnight,
        Self::Porcelain,
        Self::Prism,
        Self::Sapphire,
        Self::Slate,
        Self::Wildberry,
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
}

impl ChartPalette {
    pub const ALL: [Self; 20] = [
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
    ];
}

/// How current values are drawn above the chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Gauges {
    Bowl,
    Needle,
    SegmentedArc,
    LeftBar,
    BottomBar,
    SegmentedBar,
    HistoryLine,
    HistoryBars,
    HistoryBackdrop,
    /// Numbers without a drawing.
    #[serde(alias = "values")]
    None,
}

impl Gauges {
    pub const ALL: [(Self, &str); 10] = [
        (Self::Bowl, mark("Bowl")),
        (Self::Needle, mark("Needle")),
        (Self::SegmentedArc, mark("Segmented arc")),
        (Self::LeftBar, mark("Left bar")),
        (Self::BottomBar, mark("Bottom bar")),
        (Self::SegmentedBar, mark("Segmented bar")),
        (Self::HistoryLine, mark("History line")),
        (Self::HistoryBars, mark("History bars")),
        (Self::HistoryBackdrop, mark("History backdrop")),
        (Self::None, mark("None")),
    ];

    pub fn name(self) -> &'static str {
        let named = Self::ALL.iter().find(|(gauges, _)| *gauges == self);
        named.map_or("", |(_, name)| name)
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// One of [`lang::LANGUAGES`], or [`SYSTEM_LANGUAGE`].
    pub language: String,
    pub theme: Theme,
    pub palette: ChartPalette,
    pub gauges: Gauges,
    pub window: [f32; 2],
    /// Only the gauges, in a window as high as they are.
    pub compact: bool,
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
    pub gauge_details: bool,
    /// Shows temperatures in Fahrenheit. Rules and files stay in Celsius.
    pub fahrenheit: bool,
    /// Whether the menus replace the title of the window. Only on Linux, as Windows always has them there.
    pub menu_in_title: bool,
    /// Whether minimizing hides the window, so that only the icon in the notification area is left.
    pub to_tray: bool,
    /// Looks for a new version once a day. Only a released build does.
    pub check_updates: bool,
    /// The version of the app that already offered to update the background service.
    pub service_offered: String,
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
    pub palettes: Vec<CustomPalette>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: SYSTEM_LANGUAGE.into(),
            theme: Theme::System,
            palette: ChartPalette::Theme,
            gauges: Gauges::Bowl,
            window: [1_000.0, 860.0],
            compact: false,
            compact_width: 1_000.0,
            start_view: StartView::Last,
            on_top: false,
            process_top: 0,
            pinned: Vec::new(),
            pinned_services: Vec::new(),
            pinned_connections: Vec::new(),
            chart: ChartKind::Overlay,
            chart_hidden: Vec::new(),
            chart_focus: Resource::Cpu,
            chart_minutes: 2,
            peak_minutes: 2,
            chart_share: 1.0 / 2.25,
            chart_collapsed: false,
            activity_collapsed: false,
            activity: Tab::Processes,
            gauge_details: false,
            fahrenheit: false,
            menu_in_title: false,
            to_tray: false,
            check_updates: true,
            service_offered: String::new(),
            shortcut: tray::DEFAULT.into(),
            picture: String::new(),
            picture_opacity: 20,
            custom_palette: String::new(),
            monitoring: Monitoring::default(),
            ask: Ask::default(),
            palettes: Vec::new(),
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

    /// The palette made by the user that is in use, if any.
    pub fn custom(&self) -> Option<&CustomPalette> {
        let mut palettes = self.palettes.iter();
        palettes.find(|palette| palette.name == self.custom_palette)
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
}

impl Store {
    /// Never fails: unusable settings are replaced by defaults and reported.
    pub fn open(path: Option<PathBuf>) -> Self {
        let mut store = Self {
            settings: Settings::default(),
            problem: None,
            path,
            saved: None,
        };
        let Some(path) = &store.path else {
            store.problem =
                Some(tr("No settings folder was found, so changes are not saved.").into());
            return store;
        };
        match load(path) {
            Ok(Some(settings)) => {
                store.saved = Some(settings.clone());
                store.settings = settings.sanitized();
            }
            Ok(None) => {}
            Err(error) => {
                // Keep the file for repair; saving would otherwise overwrite it.
                let backup = path.with_extension("invalid.toml");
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

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Writes the settings if they changed since the last time.
    pub fn save(&mut self) {
        let Some(path) = &self.path else { return };
        if self.saved.as_ref() == Some(&self.settings) {
            return;
        }
        match write(path, &self.settings) {
            Ok(()) => {
                self.saved = Some(self.settings.clone());
                self.problem = None;
            }
            Err(error) => {
                tracing::warn!("settings not saved: {error}");
                self.problem = Some(tf!("Settings could not be saved: {error}", error));
            }
        }
    }
}

fn load(path: &Path) -> io::Result<Option<Settings>> {
    match fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).map(Some).map_err(|error| {
            io::Error::new(io::ErrorKind::InvalidData, error.message().to_owned())
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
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
        store.settings.monitoring.keep_history = true;
        store.settings.monitoring.rules.push(Rule {
            program: "backup.exe".into(),
            ..Rule::new(resourcemon_core::Metric::ProgramExit, 1.0, 5)
        });
        store.settings.window = [900.0, 700.0];
        store.settings.custom_palette = "Mine".into();
        store.settings.palettes = vec![CustomPalette {
            name: "Mine".into(),
            colors: Colors::from_resources([eframe::egui::Color32::GOLD; 6]),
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
            "theme = 'light'\ninterval_ms = 0\nhistory_minutes = 4000000000\nchart_minutes = 60\nchart_share = nan\nwindow = [nan, 5.0]\nunknown = 1",
        )
        .unwrap();
        let store = Store::open(Some(path));
        assert_eq!(store.problem, None);
        assert_eq!(
            store.settings,
            Settings {
                theme: Theme::Light,
                window: [1_000.0, 480.0],
                ..Default::default()
            }
        );
    }

    #[test]
    fn an_unreadable_file_is_kept_and_reported() {
        let (_folder, path) = folder();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "interval_ms = [broken").unwrap();
        let mut store = Store::open(Some(path.clone()));
        assert!(store.problem.is_some());
        store.save();
        assert_eq!(
            fs::read_to_string(path.with_extension("invalid.toml")).unwrap(),
            "interval_ms = [broken"
        );
        assert_eq!(Store::open(Some(path)).problem, None);
    }

    #[test]
    fn a_failed_save_is_reported_and_retried() {
        let (folder, path) = folder();
        // A file where the folder should be.
        fs::write(folder.path().join("nested"), "").unwrap();
        let mut store = Store::open(Some(path.clone()));
        store.save();
        assert!(store.problem.is_some());
        fs::remove_file(folder.path().join("nested")).unwrap();
        store.path = Some(path.clone());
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
