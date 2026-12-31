//! What the user chose about collecting, watching and keeping readings. The app adds its own settings in the same file.

use std::{
    fs,
    io::{self, Write},
    ops::RangeInclusive,
    path::{Path, PathBuf},
    time::Duration,
};

use resourcemon_core::{MAX_TARGETS, Rule, TREND_DAYS, USAGE_DAYS, is_program, is_target};
use resourcemon_storage::Kept;
use serde::{Deserialize, Serialize};

pub const INTERVALS_MS: [u32; 4] = [500, 1_000, 2_000, 5_000];
/// How long readings can be kept, and the time a chart can cover.
pub const HISTORY_MINUTES: [u32; 4] = [2, 10, 30, 60];
pub const COOLDOWN_MINUTES: RangeInclusive<u32> = 1..=1_440;
/// The value of `second_disk` that hides it.
pub const NO_DISK: &str = "none";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Monitoring {
    pub interval_ms: u32,
    pub history_minutes: u32,
    /// Whether readings of the last run return at the next start.
    pub keep_history: bool,
    /// Whether one-minute averages are kept, and for how many days: one of [`TREND_DAYS`].
    pub keep_trends: bool,
    pub keep_trend_days: u32,
    /// Whether it is kept what each program used, and for how many days: one of [`USAGE_DAYS`].
    pub keep_usage: bool,
    pub keep_usage_days: u32,
    /// Whether events of the log are kept, and for how many days: one of [`USAGE_DAYS`].
    pub keep_events: bool,
    pub keep_event_days: u32,
    /// Whether the seconds around peaks are kept with their programs, and for how many days: one of [`TREND_DAYS`]. The app
    /// saves none until it has told the user.
    pub keep_spikes: bool,
    pub keep_spike_days: u32,
    /// Whether the busiest programs of each minute are kept, and for how many days, as above.
    pub keep_minutes: bool,
    pub keep_minute_days: u32,
    /// Whether the addresses in `probe_targets` are asked in turn if they answer.
    pub probe: bool,
    pub probe_targets: Vec<String>,
    /// Whether any of `rules` is watched.
    pub capture: bool,
    /// Where incidents go instead of beside the settings, or empty.
    pub capture_folder: String,
    /// How long a rule waits after it fired.
    pub cooldown_minutes: u32,
    /// Whether a capture is also announced outside the window. Alerts always are.
    pub notify: bool,
    /// The volume of the first disk gauge, or empty for the first one.
    pub disk: String,
    /// The volume of the second disk gauge, empty for the next one, or [`NO_DISK`].
    pub second_disk: String,
    /// The volumes of the third and the fourth disk gauge. Empty for none, as nothing else chooses one.
    pub third_disk: String,
    pub fourth_disk: String,
    /// Empty follows the busiest interface.
    pub network: String,
    /// Empty follows the busiest GPU.
    pub gpu: String,
    pub rules: Vec<Rule>,
}

impl Default for Monitoring {
    fn default() -> Self {
        Self {
            interval_ms: 1_000,
            history_minutes: 30,
            keep_history: false,
            keep_trends: true,
            keep_trend_days: Kept::default().trends,
            keep_usage: true,
            keep_usage_days: Kept::default().usage,
            keep_events: false,
            keep_event_days: Kept::default().events,
            keep_spikes: true,
            keep_spike_days: Kept::default().spikes,
            keep_minutes: true,
            keep_minute_days: Kept::default().minutes,
            probe: false,
            probe_targets: Vec::new(),
            capture: false,
            capture_folder: String::new(),
            cooldown_minutes: 5,
            notify: false,
            disk: String::new(),
            second_disk: String::new(),
            third_disk: String::new(),
            fourth_disk: String::new(),
            network: String::new(),
            gpu: String::new(),
            rules: Rule::defaults(),
        }
    }
}

/// Whether two rules are about the same thing.
pub fn same(one: &Rule, other: &Rule) -> bool {
    one.metric == other.metric && is_program(&one.program, &other.program)
}

impl Monitoring {
    /// What shows the given volumes, an empty one meaning none. Without any, the first ones are shown.
    pub fn with_volumes(volumes: &[String]) -> Self {
        let volume = |at: usize| volumes.get(at).cloned().unwrap_or_default();
        let mut second_disk = volume(1);
        if !volumes.is_empty() && second_disk.is_empty() {
            second_disk = NO_DISK.into();
        }
        Self {
            disk: volume(0),
            second_disk,
            third_disk: volume(2),
            fourth_disk: volume(3),
            ..Default::default()
        }
    }

    /// Whether two of the disks are the same. `first` is the first volume, which is shown unless another is chosen.
    pub fn has_a_disk_twice(&self, first: Option<&str>) -> bool {
        let disk = Some(&*self.disk).filter(|id| !id.is_empty());
        let all = [
            disk.or(first).unwrap_or_default(),
            &self.second_disk,
            &self.third_disk,
            &self.fourth_disk,
        ];
        let chosen: Vec<&str> = all.into_iter().filter(|id| !id.is_empty()).collect();
        (1..chosen.len()).any(|at| chosen[at] != NO_DISK && chosen[..at].contains(&chosen[at]))
    }

    /// Turns a rule on in place of the one for the same metric and program, and captures with it.
    pub fn add_rule(&mut self, rule: &Rule) {
        self.rules.retain(|other| !same(other, rule));
        // The first ones stay when there are too many.
        self.rules.insert(
            0,
            Rule {
                on: true,
                ..rule.clone()
            },
        );
        self.rules = Rule::sanitize(&self.rules);
        self.capture = true;
    }

    /// The rule about the same thing, which [`Self::add_rule`] would replace.
    pub fn rule_like(&self, rule: &Rule) -> Option<&Rule> {
        self.rules.iter().find(|other| same(other, rule))
    }

    /// Where incidents go, with the folder of the settings.
    pub fn incidents(&self, beside: &Path) -> PathBuf {
        if self.capture_folder.is_empty() {
            beside.join("captures")
        } else {
            self.capture_folder.clone().into()
        }
    }

    /// Reads the settings of the app, or the defaults if it has none.
    pub fn load(path: &Path) -> io::Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => {
                let invalid = |error: toml::de::Error| {
                    io::Error::new(io::ErrorKind::InvalidData, error.message().to_owned())
                };
                toml::from_str::<Self>(&text)
                    .map(Self::sanitized)
                    .map_err(invalid)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    pub fn kept(&self) -> Kept {
        Kept {
            trends: self.keep_trend_days,
            usage: self.keep_usage_days,
            events: self.keep_event_days,
            spikes: self.keep_spike_days,
            minutes: self.keep_minute_days,
        }
    }

    pub fn interval(&self) -> Duration {
        Duration::from_millis(self.interval_ms.into())
    }

    pub fn cooldown(&self) -> Duration {
        Duration::from_secs(u64::from(self.cooldown_minutes) * 60)
    }

    pub fn history(&self) -> Duration {
        Duration::from_secs(u64::from(self.history_minutes) * 60)
    }

    /// The addresses to ask now.
    pub fn probed(&self) -> &[String] {
        if self.probe { &self.probe_targets } else { &[] }
    }

    /// Replaces values that do not fit, such as after a hand edit.
    pub fn sanitized(mut self) -> Self {
        let defaults = Self::default();
        if !INTERVALS_MS.contains(&self.interval_ms) {
            self.interval_ms = defaults.interval_ms;
        }
        if !HISTORY_MINUTES.contains(&self.history_minutes) {
            self.history_minutes = defaults.history_minutes;
        }
        if !TREND_DAYS.contains(&self.keep_trend_days) {
            self.keep_trend_days = defaults.keep_trend_days;
        }
        if !USAGE_DAYS.contains(&self.keep_usage_days) {
            self.keep_usage_days = defaults.keep_usage_days;
        }
        if !USAGE_DAYS.contains(&self.keep_event_days) {
            self.keep_event_days = defaults.keep_event_days;
        }
        if !TREND_DAYS.contains(&self.keep_spike_days) {
            self.keep_spike_days = defaults.keep_spike_days;
        }
        if !TREND_DAYS.contains(&self.keep_minute_days) {
            self.keep_minute_days = defaults.keep_minute_days;
        }
        let mut targets: Vec<String> = Vec::new();
        for target in &self.probe_targets {
            let target = target.trim().to_ascii_lowercase();
            if is_target(&target) && !targets.contains(&target) && targets.len() < MAX_TARGETS {
                targets.push(target);
            }
        }
        self.probe_targets = targets;
        // Another folder would depend on where the program was started.
        if !Path::new(&self.capture_folder).is_absolute() {
            self.capture_folder.clear();
        }
        self.rules = Rule::sanitize(&self.rules);
        self.cooldown_minutes = self
            .cooldown_minutes
            .clamp(*COOLDOWN_MINUTES.start(), *COOLDOWN_MINUTES.end());
        self
    }
}

/// `RESOURCEMON_SETTINGS` names another file, which keeps tests and benchmarks away from real preferences. History and
/// captures are in the same folder.
pub fn default_path() -> Option<PathBuf> {
    match std::env::var_os("RESOURCEMON_SETTINGS") {
        Some(path) => Some(path.into()),
        None => Some(
            dirs::config_dir()?
                .join("ResourceMon")
                .join("settings.toml"),
        ),
    }
}

/// Replaces a file in one step, so that a crash or a power cut leaves either the old one or the new one.
pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    resourcemon_storage::replace(path, |mut file| file.write_all(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_replaces_one_for_the_same_program_with_or_without_its_ending() {
        let rule = |program: &str, limit| Rule {
            program: program.into(),
            ..Rule::new(resourcemon_core::Metric::ProgramCpu, limit, 10)
        };
        let mut settings = Monitoring::default();
        settings.add_rule(&rule("code.exe", 50.0));
        let newer = rule("Code", 70.0);
        assert_eq!(settings.rule_like(&newer).unwrap().limit, 50.0);
        settings.add_rule(&newer);
        let named = settings.rules.iter().filter(|one| !one.program.is_empty());
        let named: Vec<f64> = named.map(|one| one.limit).collect();
        assert_eq!(named, [70.0]);
    }

    #[test]
    fn the_first_volume_cannot_be_chosen_again() {
        let mut settings = Monitoring::default();
        assert!(!settings.has_a_disk_twice(Some("C:\\")));
        settings.third_disk = "C:\\".into();
        assert!(settings.has_a_disk_twice(Some("C:\\")));
        assert!(!settings.has_a_disk_twice(None), "nobody knows it yet");
        settings.disk = "D:\\".into();
        assert!(!settings.has_a_disk_twice(Some("C:\\")));
        settings.fourth_disk = "D:\\".into();
        assert!(settings.has_a_disk_twice(Some("C:\\")));
    }

    #[test]
    fn only_three_different_addresses_are_kept() {
        let targets = [" Router ", "a b", "router", "1.1.1.1", "::1", "8.8.8.8"];
        let mut settings = Monitoring {
            probe_targets: targets.map(String::from).into(),
            ..Default::default()
        }
        .sanitized();
        assert_eq!(settings.probe_targets, ["router", "1.1.1.1", "::1"]);
        assert!(settings.probed().is_empty(), "it is off at first");
        settings.probe = true;
        assert_eq!(settings.probed().len(), 3);
    }

    #[test]
    fn settings_of_the_app_are_read_without_its_own_parts() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        assert_eq!(Monitoring::load(&path).unwrap(), Monitoring::default());
        let text =
            "theme = 'slate'\nkeep_history = true\ninterval_ms = 3\n[[palettes]]\nname = 'x'";
        fs::write(&path, text).unwrap();
        let expected = Monitoring {
            keep_history: true,
            ..Default::default()
        };
        assert_eq!(Monitoring::load(&path).unwrap(), expected);
        assert_eq!(
            expected.incidents(folder.path()),
            folder.path().join("captures")
        );
        for (chosen, used) in [
            (folder.path(), folder.path()),
            (Path::new("x"), Path::new("captures")),
        ] {
            fs::write(&path, format!("capture_folder = '{}'", chosen.display())).unwrap();
            let settings = Monitoring::load(&path).unwrap();
            assert_eq!(settings.incidents(Path::new("")), used);
        }
        fs::write(&path, "interval_ms = [broken").unwrap();
        assert!(Monitoring::load(&path).is_err());
    }
}
