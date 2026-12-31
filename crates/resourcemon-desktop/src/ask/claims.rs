//! Whether a number that a reading does have is told of the right thing. The highest load of a drive is no present one, and
//! what all programs used is not what two of them did.
//!
//! Only what a sentence says plainly counts against a number: a program or device that the readings name, "now" or
//! "peak", a resource, or the last so many hours. Where it says nothing, or two things at once, the number stays.

use resourcemon_monitor::format;
use serde_json::Value;

use super::numbers::{Fact, Kind, Stated, field, numbers, unit};

#[derive(Debug, Clone, Copy, PartialEq)]
enum What {
    Cpu,
    Memory,
    Gpu,
    Disk,
    Network,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum How {
    Now,
    Peak,
    Average,
}

/// What the readings and the sentence say about an amount.
#[derive(Debug, Clone, Default)]
struct About {
    /// A program or device, in small letters and without its ending.
    subject: Option<String>,
    what: Option<What>,
    how: Option<How>,
    /// The seconds that it covers.
    span: Option<f64>,
}

#[derive(Debug, Clone)]
struct Known {
    fact: Fact,
    field: String,
    about: About,
}

/// Every amount of the readings with what it is about.
#[derive(Default)]
pub(super) struct Claims {
    known: Vec<Known>,
    /// The names as they are written, by those in [`About`].
    names: Vec<(String, String)>,
}

/// How many programs a result names, and how many results are worked out.
const NAMED: usize = 4;
const RESULTS: usize = 4;

const NOW: &[&str] = &[
    "now",
    "currently",
    "at the moment",
    "at present",
    "derzeit",
    "aktuell",
    "momentan",
    "jetzt",
    "ahora",
    "actualmente",
    "en este momento",
    "actuellement",
    "en ce moment",
    "maintenant",
    "obecnie",
    "teraz",
    "agora",
    "atualmente",
    "no momento",
    "сейчас",
    "現在",
    "현재",
    "지금",
    "当前",
    "目前",
    "现在",
];
const PEAK: &[&str] = &[
    "peak",
    "maximum",
    "highest",
    "spike",
    "spitze",
    "höchst",
    "maximal",
    "pico",
    "máxim",
    "pic de",
    "un pic",
    "szczyt",
    "maksym",
    "пик",
    "максим",
    "ピーク",
    "最大",
    "최대",
    "최고",
    "峰值",
    "最高",
];
const AVERAGE: &[&str] = &[
    "average",
    "avg",
    "durchschnitt",
    "im mittel",
    "promedio",
    "en moyenne",
    "moyenne",
    "średni",
    "em média",
    "в среднем",
    "средн",
    "平均",
    "평균",
];
const CPU: &[&str] = &[
    "cpu",
    "processor",
    "prozessor",
    "procesador",
    "processeur",
    "procesor",
    "processador",
    "процессор",
    "プロセッサ",
    "프로세서",
    "处理器",
];
const MEMORY: &[&str] = &[
    "memory",
    "ram",
    "arbeitsspeicher",
    "memoria",
    "mémoire",
    "pamię",
    "memória",
    "памят",
    "メモリ",
    "메모리",
    "内存",
];
const GPU: &[&str] = &["gpu", "graphics", "grafik", "видеокарт"];
const DISK: &[&str] = &[
    "disk",
    "drive",
    "datenträger",
    "laufwerk",
    "disco",
    "disque",
    "dysk",
    "диск",
    "ディスク",
    "디스크",
    "磁盘",
];
const NETWORK: &[&str] = &[
    "network",
    "netzwerk",
    "réseau",
    "sieci",
    "сет",
    "ネットワーク",
    "네트워크",
    "网络",
];
/// What says that a number is about everything.
const ALL: &[&str] = &[
    "all programs",
    "all processes",
    "all apps",
    "all of them",
    "whole",
    "entire",
    "machine",
    "computer",
    "system",
    "alle programme",
    "gesamte",
    "todos los programas",
    "tous les programmes",
    "wszystkie programy",
    "todos os programas",
    "все программы",
    "всех программ",
    "すべてのプログラム",
    "全体",
    "모든 프로그램",
    "전체",
    "所有程序",
    "整个",
];
/// What stands before the whole that a part is of.
const OF: &[&str] = &["of", "out of", "of the", "von", "de", "sur", "z", "из"];
const LAST: &[&str] = &[
    "last",
    "past",
    "letzten",
    "letzte",
    "vergangenen",
    "últimas",
    "últimos",
    "última",
    "último",
    "dernières",
    "derniers",
    "dernière",
    "ostatnich",
    "ostatnie",
    "последние",
    "последних",
    "過去",
    "지난",
    "过去",
    "最近",
];

/// Whether a text has a word, or one that begins with it. Japanese and Chinese have no spaces.
fn has(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let wide = word.starts_with(|c| u32::from(c) >= 0x2e80);
        // "now" is a whole word, and "peak" also begins "peaked".
        let ends = word.len() > 3 || !text[at + word.len()..].starts_with(char::is_alphanumeric);
        wide || (ends && before.is_none_or(|c| !c.is_alphanumeric()))
    })
}

fn any(text: &str, words: &[&str]) -> bool {
    words.iter().any(|word| has(text, word))
}

/// The only one of some that a text speaks of.
fn only<T: Copy>(text: &str, all: &[(T, &[&str])]) -> Option<T> {
    let mut found = all.iter().filter(|(_, words)| any(text, words));
    let first = found.next()?;
    found.next().is_none().then_some(first.0)
}

fn how(text: &str) -> Option<How> {
    only(
        text,
        &[(How::Now, NOW), (How::Peak, PEAK), (How::Average, AVERAGE)],
    )
}

/// The time that a text names, such as the last 24 hours, in seconds.
fn span(text: &str) -> Option<f64> {
    // One of several times can be about another number.
    let mut named = LAST.iter().flat_map(|word| text.match_indices(word));
    if named.nth(1).is_some() {
        return None;
    }
    let after = LAST.iter().filter_map(|word| {
        let at = text.find(word).filter(|_| has(text, word))?;
        Some(text[at + word.len()..].trim_start())
    });
    after.into_iter().find_map(|rest| {
        let seconds = |text: &str| {
            let (kind, scales) = unit(text.trim_start())?;
            (kind == Kind::Seconds).then(|| scales[0])
        };
        match numbers(rest).first() {
            Some((end, number)) if *end == number.len() => {
                Some(number.parse::<f64>().ok()? * seconds(&rest[*end..])?)
            }
            _ => seconds(rest),
        }
    })
}

/// What the name of a field says.
fn what_of(name: &str) -> Option<What> {
    let has = |parts: &[&str]| parts.iter().any(|part| name.contains(part));
    if has(&["gpu"]) {
        Some(What::Gpu)
    } else if has(&["cpu"]) {
        Some(What::Cpu)
    } else if has(&["memory", "private_"]) {
        Some(What::Memory)
    } else if has(&["disk", "read_bytes", "write_bytes", "active_percent"]) {
        Some(What::Disk)
    } else if has(&["network", "receive", "sent_", "send_"]) {
        Some(What::Network)
    } else {
        None
    }
}

fn how_of(name: &str) -> Option<How> {
    let is = |parts: &[&str]| name.split('_').any(|part| parts.contains(&part));
    if is(&["peak", "most", "highest"]) {
        Some(How::Peak)
    } else if is(&["average"]) {
        Some(How::Average)
    } else if is(&["now", "current", "latest"]) {
        Some(How::Now)
    } else {
        None
    }
}

fn short(name: &str) -> String {
    let name = name.trim().to_lowercase();
    let name = name.trim_end_matches('\\');
    name.strip_suffix(".exe").unwrap_or(name).to_owned()
}

impl Claims {
    pub(super) fn read(&mut self, reading: &Value) {
        self.collect(reading, "", None, &About::default());
    }

    fn collect(&mut self, value: &Value, key: &str, unit: Option<(Kind, f64)>, about: &About) {
        match value {
            Value::Number(number) => {
                // How far two values are apart is neither of them.
                if key.contains("minus") || key.contains("change") {
                    return;
                }
                let (kind, scale) = field(key).or(unit).unwrap_or((Kind::Any, 1.0));
                let value = number.as_f64().unwrap_or_default().abs() * scale;
                self.known.push(Known {
                    fact: Fact { value, kind },
                    field: key.into(),
                    about: About {
                        what: what_of(key).or(about.what),
                        how: how_of(key).or(about.how),
                        ..about.clone()
                    },
                });
            }
            Value::Array(list) => {
                let mut about = about.clone();
                if ["points", "intervals", "samples"].contains(&key) {
                    about.span = None;
                }
                self.add_up(list, unit, &about);
                for one in list {
                    self.collect(one, key, unit, &about);
                }
            }
            Value::Object(fields) => {
                let text = |key: &str| fields.get(key).and_then(Value::as_str);
                let mut about = about.clone();
                about.what = what_of(key).or(about.what);
                about.how = how_of(key).or(about.how);
                let mut unit = unit;
                if let Some(metric) = text("metric") {
                    about.what = what_of(metric).or(about.what);
                    unit = field(metric).or(unit);
                }
                let mut names = ["name", "device", "peak_device"].iter();
                let subject = names.find_map(|key| text(key).filter(|name| !name.is_empty()));
                if let Some(name) = subject {
                    let short = short(name);
                    if !self.names.iter().any(|(known, _)| *known == short) {
                        self.names.push((short.clone(), name.into()));
                    }
                    about.subject = Some(short);
                }
                let time = |key| format::from_utc(text(key)?).ok();
                if let Some((from, to)) = time("from_utc").zip(time("to_utc")) {
                    about.span = to.duration_since(from).ok().map(|span| span.as_secs_f64());
                }
                for (key, value) in fields {
                    self.collect(value, key, unit, &about);
                }
            }
            _ => {}
        }
    }

    /// What all rows of a list have together.
    fn add_up(&mut self, list: &[Value], unit: Option<(Kind, f64)>, about: &About) {
        let rows: Vec<_> = list.iter().filter_map(Value::as_object).collect();
        let named = rows.iter().filter(|row| row.contains_key("name")).count();
        if named < 2 {
            return;
        }
        for key in rows[0].keys() {
            let values = rows.iter().filter_map(|row| row.get(key)?.as_f64());
            let sum: f64 = values.sum();
            let (kind, scale) = field(key).or(unit).unwrap_or((Kind::Any, 1.0));
            if sum > 0.0 {
                self.known.push(Known {
                    fact: Fact {
                        value: sum * scale,
                        kind,
                    },
                    field: key.clone(),
                    about: About {
                        what: what_of(key).or(about.what),
                        ..about.clone()
                    },
                });
            }
        }
    }

    /// What a field of these programs or devices has together, each with all of its rows.
    fn together(&self, subjects: &[String], like: &Known) -> Option<Vec<f64>> {
        let mut parts = Vec::new();
        for subject in subjects {
            let same = |known: &&Known| {
                known.about.subject.as_ref() == Some(subject)
                    && known.field == like.field
                    && known.about.how == like.about.how
            };
            let mut values = self.known.iter().filter(same).map(|known| known.fact.value);
            let first = values.next()?;
            parts.push(first + values.sum::<f64>());
        }
        Some(parts)
    }

    /// The programs and devices that a text names.
    fn named(&self, text: &str) -> Vec<String> {
        let names = self.names.iter().map(|(short, _)| short);
        names
            .filter(|name| name.len() > 1 && has(text, name))
            .cloned()
            .collect()
    }

    /// Whether the readings have this number only for something else than the sentence tells it of. Adds what they
    /// have for that instead to `results`.
    pub(super) fn contradict(
        &self,
        text: &str,
        end: usize,
        one: &Stated,
        results: &mut Vec<String>,
    ) -> bool {
        let candidates: Vec<&Known> = self
            .known
            .iter()
            .filter(|known| one.is(known.fact))
            .collect();
        if candidates.is_empty() {
            return false;
        }
        let start = end - one.text.len().min(end);
        let sentence = part(text, start, end, false);
        let clause = part(text, start, end, true);
        let subjects = self.named(sentence);
        let stated: Vec<Stated> = numbers(sentence)
            .into_iter()
            .filter_map(|(end, number)| Stated::new(&number.replace(',', ""), &sentence[end..]))
            .collect();
        let alike = stated.iter().filter(|other| other.kind == one.kind).count();
        // What the sentence says in another clause can be about its other numbers.
        let how = how(clause).or_else(|| how(sentence).filter(|_| alike == 1));
        let what = only(
            clause,
            &[
                (What::Cpu, CPU),
                (What::Memory, MEMORY),
                (What::Gpu, GPU),
                (What::Disk, DISK),
                (What::Network, NETWORK),
            ],
        );
        let span = span(sentence);
        let before = text[..start].trim_end();
        let of = OF.iter().any(|word| {
            before
                .strip_suffix(word)
                .is_some_and(|rest| rest.ends_with(char::is_whitespace))
        });
        let is_all = of || any(sentence, ALL);

        let right_how = |known: &Known| match (how, known.about.how) {
            (Some(How::Peak), Some(is)) => is == How::Peak,
            (Some(_), Some(is)) => is != How::Peak,
            _ => true,
        };
        let right_what =
            |known: &Known| what.zip(known.about.what).is_none_or(|(one, is)| one == is);
        let right_span = |known: &Known| {
            // A peak of a day can have been in its last hour.
            let covers = known
                .about
                .span
                .filter(|_| known.about.how != Some(How::Peak));
            span.zip(covers)
                .is_none_or(|(one, is)| (one / is.max(1.0) - 1.0).abs() < 0.1)
        };
        let right_subject = |known: &Known| {
            let is_named = known
                .about
                .subject
                .as_ref()
                .is_some_and(|name| subjects.contains(name));
            if subjects.is_empty() || is_named || (known.about.subject.is_none() && is_all) {
                return true;
            }
            let Some(mut own) = self.values(&subjects, known) else {
                // Nobody knows what they have.
                return true;
            };
            own.extend(
                self.together(&subjects, known)
                    .map(|parts| parts.iter().sum::<f64>()),
            );
            let is_own = |other: &Stated| {
                own.iter().any(|value| {
                    other.is(Fact {
                        value: *value,
                        kind: known.fact.kind,
                    })
                })
            };
            // Beside their own value it is there to compare.
            is_own(one) || stated.iter().any(is_own)
        };
        let is_right = |known: &&&Known| {
            right_how(known) && right_what(known) && right_span(known) && right_subject(known)
        };
        if candidates.iter().any(|known| is_right(&known)) {
            return false;
        }
        let known = candidates[0];
        if right_subject(known) {
            self.tell(known, results);
        } else {
            self.work_out(&subjects, known, results);
        }
        true
    }

    /// What each of some programs or devices has of the same resource, in the same unit.
    fn values(&self, subjects: &[String], like: &Known) -> Option<Vec<f64>> {
        let same = |known: &&Known| {
            let subject = known.about.subject.as_ref();
            subject.is_some_and(|name| subjects.contains(name))
                && known.about.what.is_some()
                && known.about.what == like.about.what
                && known.fact.kind == like.fact.kind
        };
        let values: Vec<f64> = self
            .known
            .iter()
            .filter(same)
            .map(|known| known.fact.value)
            .collect();
        (!values.is_empty()).then_some(values)
    }

    /// The averages, peaks and present values of the thing that an amount is about.
    fn tell(&self, like: &Known, results: &mut Vec<String>) {
        let same = |known: &&Known| {
            known.about.how.is_some()
                && known.about.subject == like.about.subject
                && known.about.what == like.about.what
                && known.about.span == like.about.span
                && known.fact.kind == like.fact.kind
        };
        let name = like
            .about
            .subject
            .as_ref()
            .map(|name| format!("{} ", self.written(name)));
        let name = name.unwrap_or_default();
        for known in self.known.iter().filter(same).take(RESULTS) {
            add(
                results,
                format!("{name}{} = {}", known.field, written(known.fact)),
            );
        }
    }

    /// The total, the difference and the share of the programs or devices that a sentence names.
    fn work_out(&self, subjects: &[String], like: &Known, results: &mut Vec<String>) {
        let subjects = &subjects[..subjects.len().min(NAMED)];
        // Of the machine it can have another name than of its programs.
        let own = |known: &&Known| {
            known
                .about
                .subject
                .as_ref()
                .is_some_and(|name| subjects.contains(name))
                && known.about.what == like.about.what
                && known.fact.kind == like.fact.kind
        };
        let Some(own) = self.known.iter().find(own) else {
            return;
        };
        let Some(parts) = self.together(subjects, own) else {
            return;
        };
        let fact = |value| {
            written(Fact {
                value,
                kind: like.fact.kind,
            })
        };
        let names: Vec<String> = subjects.iter().map(|name| self.written(name)).collect();
        let sum: f64 = parts.iter().sum();
        add(results, format!("{} = {}", names.join(" + "), fact(sum)));
        if let ([one, other], [a, b]) = (&parts[..], &names[..]) {
            let (more, less) = if one >= other { (a, b) } else { (b, a) };
            add(
                results,
                format!("{more} - {less} = {}", fact((one - other).abs())),
            );
        }
        if like.about.subject.is_none() && like.fact.value > sum && sum > 0.0 {
            let share = 100.0 * sum / like.fact.value;
            add(
                results,
                format!(
                    "{} / {} = {share:.1}%",
                    names.join(" + "),
                    fact(like.fact.value)
                ),
            );
        }
    }

    /// The results for a sentence that names two or more, whose number is in no reading.
    pub(super) fn calculate(
        &self,
        text: &str,
        end: usize,
        one: &Stated,
        results: &mut Vec<String>,
    ) {
        let start = end - one.text.len().min(end);
        let subjects = self.named(part(text, start, end, false));
        let clause = part(text, start, end, true);
        let what = only(
            clause,
            &[
                (What::Cpu, CPU),
                (What::Memory, MEMORY),
                (What::Gpu, GPU),
                (What::Disk, DISK),
            ],
        );
        let mut like = self.known.iter().filter(|known| {
            known.fact.kind == one.kind
                && known
                    .about
                    .subject
                    .as_ref()
                    .is_some_and(|name| subjects.contains(name))
                && what.is_none_or(|what| known.about.what == Some(what))
        });
        // With several fields it is not known which one is meant.
        if let Some(first) = like.next()
            && subjects.len() > 1
            && like.all(|known| known.field == first.field || known.about.what == first.about.what)
        {
            self.work_out(&subjects, first, results);
        }
    }

    fn written(&self, short: &str) -> String {
        let name = self.names.iter().find(|(known, _)| known == short);
        name.map_or_else(|| short.to_owned(), |(_, name)| name.clone())
    }
}

fn add(results: &mut Vec<String>, result: String) {
    if results.len() < RESULTS && !results.contains(&result) {
        results.push(result);
    }
}

fn written(fact: Fact) -> String {
    let value = fact.value;
    match fact.kind {
        Kind::Percent => format!("{value:.1}%"),
        Kind::Bytes => format::bytes(Some(value as u64)),
        Kind::Celsius => format!("{value:.1} °C"),
        Kind::Seconds if value < 1.0 => format!("{:.1} ms", value * 1_000.0),
        Kind::Seconds => format!("{} s", format::count(value.round() as u64)),
        _ => format!("{value:.1}"),
    }
}

/// The sentence or row that a number is in, or only its clause.
fn part(text: &str, start: usize, end: usize, clause: bool) -> &str {
    let is_end = |at: usize, c: char| {
        let rest = &text[at..];
        let next = rest.chars().nth(1);
        match c {
            '\n' | ';' | '。' | '；' => true,
            '.' | '!' | '?' => next.is_none_or(char::is_whitespace),
            ',' => clause && next.is_none_or(char::is_whitespace),
            '(' | ')' | '、' | '，' | '|' => clause,
            ' ' if clause => [
                " and ", " but ", " while ", " und ", " y ", " et ", " i ", " e ", " и ",
            ]
            .iter()
            .any(|word| rest.starts_with(word)),
            _ => false,
        }
    };
    let mut before = text[..start].char_indices().rev();
    let from = before
        .find(|(at, c)| is_end(*at, *c))
        .map_or(0, |(at, c)| at + c.len_utf8());
    let mut after = text[end..].char_indices();
    let to = after
        .find(|(at, c)| is_end(end + at, *c))
        .map_or(text.len(), |(at, _)| end + at);
    &text[from..to]
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::numbers::check;
    use super::*;

    fn usage() -> Value {
        json!({
            "from_utc": "2026-12-29T14:00:00Z", "to_utc": "2026-12-30T14:00:00Z",
            "programs": [
                { "name": "render.exe", "cpu_seconds": 14_400, "memory_gib": 3.1 },
                { "name": "chat.exe", "cpu_seconds": 480, "memory_gib": 0.9 },
                { "name": "vmmem", "cpu_seconds": 201_120, "memory_gib": 9.4 },
            ],
        })
    }

    fn drives() -> Value {
        json!({ "metrics": [
            { "metric": "disk_active_percent", "device": "D:\\", "average": 21.4, "peak": 98.7, "now": 3.2,
              "now_minus_peak": -95.5 },
            { "metric": "cpu_percent", "average": 17.3, "peak": 88.1, "now": 23.4 },
        ] })
    }

    fn ask(answer: &str) -> (Vec<String>, Vec<String>) {
        let mut messages = vec![json!({ "role": "user", "content": "What was busy?" })];
        for reading in [usage(), drives()] {
            messages.push(json!({ "role": "tool", "content": reading.to_string() }));
        }
        let checked = check(answer, &messages);
        (checked.wrong, checked.results)
    }

    #[test]
    fn the_total_of_all_programs_is_not_that_of_two() {
        for wrong in [
            "render.exe and chat.exe together used 216,000 CPU seconds.",
            "Together, render.exe and chat.exe used 216,000 seconds in the last 24 hours.",
            "render.exe und chat.exe haben zusammen 216.000 Sekunden genutzt.",
        ] {
            let (numbers, results) = ask(wrong);
            assert_eq!(numbers.len(), 1, "{wrong}");
            assert_eq!(results[0], "render.exe + chat.exe = 14,880 s");
            assert_eq!(results[1], "render.exe - chat.exe = 13,920 s");
            assert_eq!(results[2], "render.exe + chat.exe / 216,000 s = 6.9%");
        }
        for right in [
            "render.exe and chat.exe together used 14,880 CPU seconds.",
            "render.exe and chat.exe together used 14,880 of 216,000 CPU seconds.",
            "All programs together used 216,000 CPU seconds.",
            "All programs, such as render.exe and chat.exe, used 216,000 CPU seconds.",
            "render.exe used 13,920 CPU seconds more than chat.exe.",
            "render.exe used 14,400 and chat.exe 480 CPU seconds.",
        ] {
            assert_eq!(ask(right).0, [""; 0], "{right}");
        }
    }

    #[test]
    fn a_peak_is_not_the_present_value() {
        for (wrong, number) in [
            ("D: is at 98.7% right now.", "98.7"),
            ("Drive D: is currently 98.7% active.", "98.7"),
            ("Right now, D: is 98.7% busy.", "98.7"),
            ("D: ist derzeit zu 98,7 % ausgelastet.", "98.7"),
            ("D: は現在 98.7% です。", "98.7"),
            ("D: peaked at 21.4%.", "21.4"),
        ] {
            let (numbers, results) = ask(wrong);
            assert_eq!(numbers, [number], "{wrong}");
            assert!(results.contains(&"D:\\ now = 3.2%".into()), "{results:?}");
            assert!(results.contains(&"D:\\ peak = 98.7%".into()), "{results:?}");
        }
        for right in [
            "D: peaked at 98.7%.",
            "D: is at 3.2% now, and its peak was 98.7%.",
            "D: is at 3.2% now but was at 98.7% before.",
            "D: averaged 21.4%, with a peak of 98.7%.",
            "| D: | 3.2% | 21.4% | 98.7% |",
        ] {
            assert_eq!(ask(right).0, [""; 0], "{right}");
        }
    }

    #[test]
    fn a_number_belongs_to_its_program_resource_and_time() {
        for (wrong, number) in [
            ("chat.exe used 14,400 CPU seconds.", "14400"),
            ("chat.exe holds 9.4 GiB of memory.", "9.4"),
            ("The processor peaked at 98.7%.", "98.7"),
            (
                "render.exe used 14,400 CPU seconds in the last hour.",
                "14400",
            ),
            (
                "render.exe used 14,400 CPU seconds in the last 7 days.",
                "14400",
            ),
        ] {
            assert_eq!(ask(wrong).0, [number], "{wrong}");
        }
        for right in [
            "render.exe used 14,400 CPU seconds in the last 24 hours.",
            "chat.exe holds 0.9 GiB, far less than the 9.4 GiB of the largest one.",
            "The processor peaked at 88.1% in the last hour.",
            "The largest one holds 9.4 GiB.",
        ] {
            assert_eq!(ask(right).0, [""; 0], "{right}");
        }
    }

    #[test]
    fn a_wrong_total_is_worked_out() {
        let (numbers, results) = ask("render.exe and chat.exe hold 5.7 GiB together.");
        assert_eq!(numbers, ["5.7"]);
        assert_eq!(results[0], "render.exe + chat.exe = 4.0 GiB");
    }

    #[test]
    fn readings_are_found_in_the_messages_of_claude() {
        let content =
            json!([{ "type": "tool_result", "tool_use_id": "t", "content": drives().to_string() }]);
        let messages = [
            json!({ "role": "user", "content": "Is D: busy?" }),
            json!({ "role": "assistant", "content": [{ "type": "text", "text": "Maybe 55.5%. Let me look." }] }),
            json!({ "role": "user", "content": content }),
        ];
        let check = |answer: &str| check(answer, &messages).wrong;
        assert_eq!(check("D: is at 3.2% now."), [""; 0]);
        assert_eq!(check("D: is at 98.7% now."), ["98.7"]);
        assert_eq!(
            check("D: is at 55.5%."),
            ["55.5"],
            "its own guess is no source"
        );
    }
}
