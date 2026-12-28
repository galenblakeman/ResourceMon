//! What the user lets the service do.
//!
//! Windows keeps it as words in the command line of the service, which only administrators can change. So the service
//! still takes no requests, and there is no file of settings to protect.

/// Everything is on until the user turns it off.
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
}

impl Default for Options {
    fn default() -> Self {
        Self {
            network: true,
            disks: true,
            sensors: true,
            record: true,
            automatic: true,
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

    /// Leaves out words that it does not know, which can be from a newer version.
    pub fn read<'a>(words: impl IntoIterator<Item = &'a str>) -> Self {
        let mut options = Self::default();
        for word in words {
            for (name, on) in options.switches() {
                *on &= name != word;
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

    pub(super) fn words(mut self) -> Vec<&'static str> {
        let switches = self.switches().into_iter();
        switches
            .filter(|(_, on)| !**on)
            .map(|(name, _)| name)
            .collect()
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
    }
}
