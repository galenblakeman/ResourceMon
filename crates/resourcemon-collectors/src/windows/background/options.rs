//! What the user lets the service do.
//!
//! Windows keeps it as words in the command line of the service, which only administrators can change. So the service
//! still takes no requests, and there is no file of settings to protect.

use resourcemon_core::{TREND_DAYS, USAGE_DAYS};

/// Everything is on until the user turns it off, but what names the programs of others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Count what each program sends and receives.
    pub network: bool,
    /// Count which program uses which disk.
    pub disks: bool,
    /// Read the processor and the main board.
    pub sensors: bool,
    /// Record history.
    pub record: bool,
    /// Start with Windows. Windows itself keeps this too, and what it says counts.
    pub automatic: bool,
    /// For how many days history is kept: one of [`TREND_DAYS`] and one of [`USAGE_DAYS`].
    pub trend_days: u32,
    pub usage_days: u32,
    /// Keep the seconds around peaks, with the programs of everyone who uses the computer, for as long as the trends.
    pub spikes: bool,
    /// Keep the busiest programs of each minute, also of everyone and for as long as the trends.
    pub minutes: bool,
}

/// The words for those that are off at first.
const SPIKES: &str = "keep-spikes";
const MINUTES: &str = "keep-minutes";

impl Default for Options {
    fn default() -> Self {
        Self {
            network: true,
            disks: true,
            sensors: true,
            record: true,
            automatic: true,
            trend_days: TREND_DAYS[TREND_DAYS.len() - 1],
            usage_days: USAGE_DAYS[USAGE_DAYS.len() - 1],
            spikes: false,
            minutes: false,
        }
    }
}

impl Options {
    /// The word for each when it is off.
    fn switches(&mut self) -> [(&'static str, &mut bool); 5] {
        [
            ("no-network", &mut self.network),
            ("no-disks", &mut self.disks),
            ("no-sensors", &mut self.sensors),
            ("no-record", &mut self.record),
            ("manual", &mut self.automatic),
        ]
    }

    /// The word before each number of days, and what can be chosen.
    fn days(&mut self) -> [(&'static str, &mut u32, [u32; 3]); 2] {
        [
            ("trend-days=", &mut self.trend_days, TREND_DAYS),
            ("usage-days=", &mut self.usage_days, USAGE_DAYS),
        ]
    }

    /// Leaves out words that it does not know, which can be from a newer version.
    pub fn read<'a>(words: impl IntoIterator<Item = &'a str>) -> Self {
        let mut options = Self::default();
        for word in words {
            options.spikes |= word == SPIKES;
            options.minutes |= word == MINUTES;
            for (name, on) in options.switches() {
                *on &= name != word;
            }
            for (name, days, choices) in options.days() {
                let number = word.strip_prefix(name).and_then(|text| text.parse().ok());
                *days = number.filter(|one| choices.contains(one)).unwrap_or(*days);
            }
        }
        options
    }

    /// Those of a service with this command line.
    pub(super) fn of(command: &str) -> Self {
        // The program is in quotes. After it come "run" and the user.
        let rest = command.rsplit('"').next().unwrap_or_default();
        Self::read(rest.split_whitespace().skip(2))
    }

    pub(super) fn words(mut self) -> Vec<String> {
        let switches = self.switches().into_iter();
        let off = switches.filter(|(_, on)| !**on);
        let mut words: Vec<String> = off.map(|(name, _)| name.into()).collect();
        let days = self.days().into_iter();
        // The longest ones go without saying.
        let shorter = days.filter(|(_, days, choices)| Some(&**days) != choices.last());
        words.extend(shorter.map(|(name, days, _)| format!("{name}{days}")));
        words.extend(self.spikes.then(|| SPIKES.into()));
        words.extend(self.minutes.then(|| MINUTES.into()));
        words
    }

    /// Whether the service has anything to do.
    pub fn any(&self) -> bool {
        self.network || self.disks || self.sensors || self.record
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_survive_the_command_line_of_the_service() {
        let program =
            r#""C:\Program Files\ResourceMon Background\resourcemon-service.exe" run S-1-5-21-1"#;
        assert_eq!(Options::of(program), Options::default(), "from 8.3.1");
        for off in 0..32_u32 {
            let mut options = Options::default();
            for (place, (_, on)) in options.switches().into_iter().enumerate() {
                *on = off & (1 << place) == 0;
            }
            let words = options.words();
            assert_eq!(words.len(), off.count_ones() as usize);
            let command = format!("{program} {} from-the-future", words.join(" "));
            assert_eq!(Options::of(&command), options);
            assert_eq!(options.any(), off & 15 != 15);
        }
        assert_eq!(Options::of(""), Options::default());
        let shorter = Options {
            trend_days: 3,
            usage_days: 14,
            spikes: true,
            minutes: true,
            ..Options::default()
        };
        let words = [
            "trend-days=3",
            "usage-days=14",
            "keep-spikes",
            "keep-minutes",
        ];
        assert_eq!(shorter.words(), words);
        assert_eq!(Options::read(words), shorter);
        let first = Options::default();
        assert!(
            !first.spikes && !first.minutes,
            "they name programs of others"
        );
        let wrong = ["trend-days=0", "trend-days=x", "usage-days=36"];
        assert_eq!(Options::read(wrong), Options::default());
    }
}
