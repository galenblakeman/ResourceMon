//! Chart palettes made by the user, and WinMon's file format for them.

use std::{fs, io, path::Path};

use crate::{lang::tr, settings, tf};
use eframe::egui::Color32;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

pub const EXTENSION: &str = "winmon-palettes.json";
const FORMAT: &str = "winmon.chart-palettes";
const VERSION: u32 = 1;
const MAX_FILE_BYTES: u64 = 1024 * 1024;
const MAX_NAME: usize = 64;
/// More than anyone needs, and few enough for a list.
pub const MAX_PALETTES: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hex(pub Color32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Colors {
    pub cpu: Hex,
    pub memory: Hex,
    pub disk: Hex,
    pub network: Hex,
    pub gpu: Hex,
    pub second_disk: Hex,
    pub temperature: Hex,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomPalette {
    pub name: String,
    pub colors: Colors,
}

#[derive(Serialize, Deserialize)]
struct Document {
    format: String,
    version: u32,
    palettes: Vec<CustomPalette>,
}

impl Serialize for Hex {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let [red, green, blue, _] = self.0.to_array();
        serializer.serialize_str(&format!("#{red:02X}{green:02X}{blue:02X}"))
    }
}

impl<'de> Deserialize<'de> for Hex {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let digits = text.strip_prefix('#').filter(|digits| {
            digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit())
        });
        let number = digits.and_then(|digits| u32::from_str_radix(digits, 16).ok());
        let number =
            number.ok_or_else(|| D::Error::custom(tr("a color must look like #1A2B3C")))?;
        let [_, red, green, blue] = number.to_be_bytes();
        Ok(Self(Color32::from_rgb(red, green, blue)))
    }
}

impl Colors {
    /// In the order of the built-in palettes.
    pub fn all(&self) -> [Color32; 7] {
        let all = [
            self.cpu,
            self.memory,
            self.disk,
            self.network,
            self.gpu,
            self.second_disk,
            self.temperature,
        ];
        all.map(|color| color.0)
    }

    pub fn from_all(colors: [Color32; 7]) -> Self {
        let [cpu, memory, disk, network, gpu, second_disk, temperature] = colors;
        Self {
            cpu: Hex(cpu),
            memory: Hex(memory),
            disk: Hex(disk),
            network: Hex(network),
            gpu: Hex(gpu),
            second_disk: Hex(second_disk),
            temperature: Hex(temperature),
        }
    }

    pub fn named(&mut self) -> [(&'static str, &mut Color32); 7] {
        [
            ("CPU", &mut self.cpu.0),
            (tr("Memory"), &mut self.memory.0),
            (tr("Primary disk"), &mut self.disk.0),
            (tr("Secondary disk"), &mut self.second_disk.0),
            (tr("Network"), &mut self.network.0),
            ("GPU", &mut self.gpu.0),
            (tr("Temperature"), &mut self.temperature.0),
        ]
    }
}

/// A name without anything that could not be shown in a list, or `None` if nothing is left.
pub fn clean_name(name: &str) -> Option<String> {
    let name: String = name.chars().filter(|part| !part.is_control()).collect();
    let name: String = name.trim().chars().take(MAX_NAME).collect();
    (!name.is_empty()).then_some(name)
}

/// The name, with a number behind it if another palette has it already.
pub fn unique_name(name: &str, taken: &[CustomPalette]) -> String {
    let free = |name: &str| {
        let name = name.to_lowercase();
        taken.iter().all(|other| other.name.to_lowercase() != name)
    };
    if free(name) {
        return name.into();
    }
    (2_u32..)
        .map(|number| {
            let start: String = name.chars().take(MAX_NAME - 8).collect();
            format!("{} ({number})", start.trim_end())
        })
        .find(|name| free(name))
        .unwrap_or_default()
}

/// Reads a file that WinMon or this application exported.
pub fn read(path: &Path) -> Result<Vec<CustomPalette>, String> {
    let read = || -> io::Result<Vec<u8>> {
        if fs::metadata(path)?.len() > MAX_FILE_BYTES {
            return Err(io::Error::other(tr("it is too large")));
        }
        fs::read(path)
    };
    let bytes = read().map_err(|error| tf!("The file could not be read: {error}.", error))?;
    parse(&bytes)
}

fn parse(bytes: &[u8]) -> Result<Vec<CustomPalette>, String> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let document: Document = serde_json::from_slice(bytes)
        .map_err(|error| tf!("This is not a palette file: {error}.", error))?;
    if document.format != FORMAT || document.palettes.is_empty() {
        return Err(tr("This is not a palette file.").into());
    }
    if document.version != VERSION {
        return Err(tr("This palette file comes from a newer version.").into());
    }
    if document.palettes.len() > MAX_PALETTES {
        return Err(tf!(
            "The file has more than {MAX_PALETTES} palettes.",
            MAX_PALETTES
        ));
    }
    let palettes = document.palettes.into_iter().map(|palette| {
        let name = clean_name(&palette.name).ok_or(tr("A palette in the file has no name."))?;
        Ok(CustomPalette { name, ..palette })
    });
    palettes.collect()
}

pub fn write(path: &Path, palettes: &[CustomPalette]) -> Result<(), String> {
    let document = Document {
        format: FORMAT.into(),
        version: VERSION,
        palettes: palettes.to_vec(),
    };
    let text = serde_json::to_string_pretty(&document).map_err(|error| error.to_string())?;
    settings::replace(path, text.as_bytes())
        .map_err(|error| tf!("The file could not be written: {error}.", error))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINMON: &str = r##"{
      "format": "winmon.chart-palettes", "version": 1,
      "palettes": [{ "name": " Sunset ", "colors": { "cpu": "#ff8800", "memory": "#112233",
        "disk": "#445566", "network": "#778899", "gpu": "#AABBCC", "secondDisk": "#DDEEFF",
        "temperature": "#FF0000" } }]
    }"##;

    #[test]
    fn palettes_from_winmon_survive_a_round_trip() {
        let with_mark = [b"\xEF\xBB\xBF", WINMON.as_bytes()].concat();
        let palettes = parse(&with_mark).unwrap();
        assert_eq!(palettes[0].name, "Sunset");
        let cpu = Color32::from_rgb(0xFF, 0x88, 0);
        assert_eq!(palettes[0].colors.all()[0], cpu);

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("export.winmon-palettes.json");
        write(&path, &palettes).unwrap();
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("\"secondDisk\": \"#DDEEFF\"")
        );
        assert_eq!(read(&path).unwrap(), palettes);
    }

    #[test]
    fn other_files_are_refused() {
        for (old, new) in [
            ("winmon.chart-palettes", "something"),
            ("\"version\": 1", "\"version\": 2"),
            ("#112233", "#11223"),
            ("#112233", "#+12233"),
            (" Sunset ", " "),
        ] {
            let text = WINMON.replace(old, new);
            assert!(parse(text.as_bytes()).is_err(), "{new}");
        }
        assert!(parse(b"[1, 2").is_err());
        assert!(read(Path::new("does not exist")).is_err());
    }

    #[test]
    fn names_stay_unique_and_short() {
        let mut palettes = parse(WINMON.as_bytes()).unwrap();
        assert_eq!(unique_name("Dawn", &palettes), "Dawn");
        assert_eq!(unique_name("SUNSET", &palettes), "SUNSET (2)");
        palettes[0].name = "x".repeat(MAX_NAME);
        let name = unique_name(&palettes[0].name, &palettes);
        assert!(name.ends_with(" (2)") && name.len() <= MAX_NAME);
        assert_eq!(clean_name("a\n\u{7}b"), Some("ab".into()));
    }
}
