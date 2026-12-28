//! The languages of the app. Texts are looked up by their English wording, so whatever has no translation stays English.
//!
//! The language belongs to a thread. Only the threads that work for the window of the app choose one, so the command line,
//! the MCP server and files stay English.

use std::{
    cell::Cell,
    collections::{BTreeMap, HashMap},
    fmt::Display,
    sync::{Mutex, PoisonError},
};

/// The names in settings and files, and how speakers call them.
pub const LANGUAGES: [(&str, &str); 10] = [
    ("en", "English"),
    ("de", "Deutsch"),
    ("es", "Español"),
    ("fr", "Français"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("pl", "Polski"),
    ("pt-BR", "Português (Brasil)"),
    ("ru", "Русский"),
    ("zh-Hans", "简体中文"),
];

fn file(language: &str) -> Option<&'static str> {
    Some(match language {
        "de" => include_str!("lang/de.json"),
        "es" => include_str!("lang/es.json"),
        "fr" => include_str!("lang/fr.json"),
        "ja" => include_str!("lang/ja.json"),
        "ko" => include_str!("lang/ko.json"),
        "pl" => include_str!("lang/pl.json"),
        "pt-BR" => include_str!("lang/pt-BR.json"),
        "ru" => include_str!("lang/ru.json"),
        "zh-Hans" => include_str!("lang/zh-Hans.json"),
        _ => return None,
    })
}

type Table = HashMap<String, String>;

/// Each language is read once, and kept because texts can be in use anywhere.
static TABLES: Mutex<BTreeMap<&str, &Table>> = Mutex::new(BTreeMap::new());

fn table(language: &'static str) -> Option<&'static Table> {
    let text = file(language)?;
    let mut tables = TABLES.lock().unwrap_or_else(PoisonError::into_inner);
    Some(tables.entry(language).or_insert_with(|| {
        // A test reads every file.
        Box::leak(Box::new(serde_json::from_str(text).unwrap_or_default()))
    }))
}

#[derive(Clone, Copy)]
struct Current {
    language: &'static str,
    texts: Option<&'static Table>,
}

const ENGLISH: Current = Current {
    language: "en",
    texts: None,
};

thread_local! {
    static CURRENT: Cell<Current> = const { Cell::new(ENGLISH) };
}

/// The language that fits a name such as `de-AT` or `zh_CN.UTF-8` best.
pub fn closest(name: &str) -> &'static str {
    let name = name.split(['.', '@']).next().unwrap_or_default();
    let mut parts = name.split(['-', '_']);
    let language = parts.next().unwrap_or_default().to_lowercase();
    let rest: Vec<String> = parts.map(str::to_lowercase).collect();
    let has = |part: &str| rest.iter().any(|other| other == part);
    let wanted = match language.as_str() {
        // Traditional characters are another translation, which there is none of.
        "zh" if has("hant")
            || (!has("hans") && ["tw", "hk", "mo"].iter().any(|place| has(place))) =>
        {
            "en"
        }
        "zh" => "zh-Hans",
        "pt" if rest.is_empty() || has("br") => "pt-BR",
        other => other,
    };
    let mut known = LANGUAGES.iter().map(|(name, _)| *name);
    known.find(|name| *name == wanted).unwrap_or("en")
}

/// Changes the language of this thread.
pub fn choose(language: &str) {
    let language = closest(language);
    CURRENT.set(Current {
        language,
        texts: table(language),
    });
}

/// The language of this thread.
pub fn chosen() -> &'static str {
    CURRENT.get().language
}

/// Does something in English, such as what is for a program or for a file.
pub fn in_english<T>(work: impl FnOnce() -> T) -> T {
    let before = CURRENT.replace(ENGLISH);
    let done = work();
    CURRENT.set(before);
    done
}

/// A text in the language of this thread.
pub fn tr(text: &str) -> &str {
    let texts = CURRENT.get().texts;
    texts
        .and_then(|texts| texts.get(text))
        .map_or(text, |text| text)
}

/// Texts of crates that know no languages, for whoever translates them where they are shown.
pub const ELSEWHERE: &[&str] = &[
    // Themes, which are shown by their names in the code.
    "System",
    "Light",
    "Dark",
    "Candy",
    "Copper",
    "Crystal",
    "Evergreen",
    "Gunmetal",
    "Midnight",
    "Porcelain",
    "Prism",
    "Sapphire",
    "Slate",
    "Wildberry",
    "Orbital",
    "Airlock",
    "Helix",
    "Photon",
    "Phosphor",
    "Phosphor Amber",
    "Singularity",
    "Corona",
    "Polar Vector",
    "Studio 84",
    "Event Horizon",
    "Solar Storm",
    // Kinds of reliability events.
    "App crashed",
    "App stopped responding",
    "Unexpected shutdown",
    "Hardware error",
    "Disk error",
    "File system error",
    "Display driver restarted",
    "Service ended unexpectedly",
    "Memory ran low",
    "Processor slowed by firmware",
    "Update failed",
    "Update installed",
    "Shutdown or restart",
    // Services.
    "automatic",
    "automatic, delayed",
    "manual",
    "disabled",
    "running",
    "stopped",
    "failed",
    "exited",
    "starting",
    "stopping",
    "resuming",
    "pausing",
    "paused",
    // Places that start programs.
    "registry, this user",
    "registry, all users",
    "registry once, this user",
    "registry once, all users",
    "Startup folder, this user",
    "Startup folder, all users",
    "packaged app",
    "scheduled task",
    "scheduled task of Windows",
    "autostart folder, this user",
    "autostart folder, all users",
    "LaunchAgents, this user",
    "LaunchAgents, all users",
    "LaunchDaemons",
    "LaunchAgents of macOS",
    "LaunchDaemons of macOS",
    // Health of drives.
    "healthy",
    "warning",
    "unhealthy",
    // Connections.
    "established",
    "opening",
    "answering",
    "waiting after closing",
    "closed",
    "closed by the other side",
    "listening",
    "closing",
];

/// Marks a text that is translated where it is shown, because a constant cannot depend on the language.
pub const fn mark(text: &'static str) -> &'static str {
    text
}

/// Puts values in place of their names in braces.
pub fn fill(text: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut filled = String::with_capacity(text.len() + 16 * values.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        filled += before;
        let Some((name, after)) = after.split_once('}') else {
            rest = after;
            break;
        };
        if let Some((_, value)) = values.iter().find(|(other, _)| *other == name) {
            filled += &value.to_string();
        } else {
            debug_assert!(false, "no value for {name}");
        }
        rest = after;
    }
    filled + rest
}

/// `tf!("{name} has ended", name)` or `tf!("{count} rows", count = list.len())`.
#[macro_export]
macro_rules! tf {
    (@value $name:ident) => { &$name };
    (@value $name:ident $value:expr) => { &$value };
    ($text:literal $(, $name:ident $(= $value:expr)?)* $(,)?) => {
        $crate::lang::fill(
            $crate::lang::tr($text),
            &[$((stringify!($name), $crate::tf!(@value $name $($value)?) as &dyn std::fmt::Display)),*],
        )
    };
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, fs, path::Path};

    use super::*;

    /// The texts that a source file asks for, as the compiler reads them.
    fn asked(source: &str, all: &mut BTreeSet<String>) {
        for call in ["tr(", "mark(", "tf!("] {
            for (at, _) in source.match_indices(call) {
                if source[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '.') {
                    continue;
                }
                let Some(rest) = source[at + call.len()..].trim_start().strip_prefix('"') else {
                    continue;
                };
                let (mut text, mut rest) = (String::new(), rest.chars());
                while let Some(c) = rest.next().filter(|c| *c != '"') {
                    if c != '\\' {
                        text.push(c);
                        continue;
                    }
                    match rest.next() {
                        Some('n') => text.push('\n'),
                        // The rest of the text is on the next line.
                        Some('\r' | '\n') => {
                            rest = rest.as_str().trim_start().chars();
                        }
                        Some(c) => text.push(c),
                        None => {}
                    }
                }
                all.insert(text);
            }
        }
    }

    fn sources(folder: &Path, all: &mut BTreeSet<String>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, all);
            } else if path.extension().is_some_and(|ending| ending == "rs")
                && !path.ends_with("lang.rs")
            {
                asked(&fs::read_to_string(path).unwrap(), all);
            }
        }
    }

    fn places(text: &str) -> BTreeSet<&str> {
        let parts = text.split('{').skip(1);
        parts
            .filter_map(|part| part.split_once('}'))
            .map(|(name, _)| name)
            .collect()
    }

    #[test]
    fn every_language_has_every_text() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let mut all: BTreeSet<String> = ELSEWHERE.iter().map(|text| text.to_string()).collect();
        for name in ["resourcemon-desktop", "resourcemon-monitor"] {
            sources(&crates.join(name).join("src"), &mut all);
        }
        assert!(all.len() > 700, "{}", all.len());
        for (language, _) in &LANGUAGES[1..] {
            let texts = table(language).unwrap();
            for text in &all {
                let Some(translated) = texts.get(text) else {
                    panic!("{language} has no translation of {text:?}");
                };
                assert_eq!(places(text), places(translated), "{language}: {text:?}");
                let edges = |text: &str| (text.starts_with(' '), text.ends_with(' '));
                assert_eq!(edges(text), edges(translated), "{language}: {text:?}");
                assert!(!translated.trim().is_empty(), "{language}: {text:?}");
            }
            let unused = texts.keys().find(|text| !all.contains(*text));
            assert_eq!(unused, None, "{language} has a text that nothing shows");
        }
    }

    #[test]
    fn finds_the_language_of_the_system() {
        for (name, language) in [
            ("de-AT", "de"),
            ("zh_CN.UTF-8", "zh-Hans"),
            ("zh-Hant-TW", "en"),
            ("zh-TW", "en"),
            ("pt", "pt-BR"),
            ("pt-PT", "en"),
            ("nl-NL", "en"),
            ("C", "en"),
            ("", "en"),
        ] {
            assert_eq!(closest(name), language, "{name}");
        }
    }

    #[test]
    fn values_take_their_places_in_any_order() {
        assert_eq!(
            fill("{b} of {a}, {b}", &[("a", &1), ("b", &"x{a}")]),
            "x{a} of 1, x{a}"
        );
        assert_eq!(fill("no {end", &[]), "no end");
        choose("de");
        assert_eq!(tr("Memory"), "Speicher");
        assert_eq!(tr("No such text"), "No such text");
        assert_eq!(in_english(chosen), "en");
        assert_eq!(chosen(), "de");
    }
}
