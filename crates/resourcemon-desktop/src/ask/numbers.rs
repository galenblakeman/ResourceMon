//! Whether the numbers of an answer come from its readings: as they are, rounded, in another unit, or worked out from them.
//!
//! Among hundreds of readings some two add up to almost anything. So a sum, difference or percentage counts only between
//! amounts that stand side by side in the answer, or that belong together in the readings, such as the processes of one
//! program.

use std::collections::BTreeMap;

use resourcemon_monitor::format;
use serde_json::Value;

use super::claims::Claims;

const KIB: f64 = 1_024.0;
const MIB: f64 = 1_048_576.0;
const GIB: f64 = 1_073_741_824.0;
const TIB: f64 = 1_099_511_627_776.0;
/// How many amounts before and after a number can be what it was worked out from, other than for a sum.
const NEAR: usize = 3;
/// A minute, an hour and a day.
const UNITS: [f64; 3] = [60.0, 3_600.0, 86_400.0];

/// What an amount measures. Percentages are never bytes, but many fields and most words do not say.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Any,
    Percent,
    Bytes,
    Celsius,
    Seconds,
    /// Such as handles, or watts.
    Other,
}

/// An amount in percent, bytes, seconds and so on.
#[derive(Debug, Clone, Copy)]
pub(super) struct Fact {
    pub(super) value: f64,
    pub(super) kind: Kind,
}

#[derive(Default)]
struct Facts {
    amounts: Vec<Fact>,
    /// Numbers as they are written, for versions and addresses.
    written: Vec<String>,
    /// Times of day.
    clocks: Vec<String>,
    /// Seconds since 1970.
    moments: Vec<f64>,
    /// The spans of time that the chat names, in seconds.
    spans: Vec<f64>,
    /// What belongs together in the readings, worked out.
    totals: Vec<Fact>,
    /// What the rows with one name have together: the name, the field, the amount, and how many rows.
    of_name: BTreeMap<(String, String), (Fact, usize)>,
}

/// A number of an answer.
#[derive(Debug, Clone)]
pub(super) struct Stated {
    pub(super) text: String,
    value: f64,
    /// How far off it can be from rounding.
    slack: f64,
    pub(super) kind: Kind,
    /// What its unit can mean in bytes, seconds and so on.
    scales: Vec<f64>,
    /// Whether an hour of a day can be meant.
    hour: bool,
    /// Which sentence or list it is in.
    part: usize,
}

/// How many earlier answers of a chat a follow-up can be worked out from.
const ANSWERS: usize = 3;

/// What a check of an answer found.
#[derive(Default)]
pub(super) struct Checked {
    /// The numbers that nothing explains, or that the readings have only for something else.
    pub wrong: Vec<String>,
    /// What the readings give instead, as far as the sentences of those numbers tell what they are about.
    pub results: Vec<String>,
}

/// The texts of a message. Claude has them in blocks, and its results of tools too.
fn texts(message: &Value) -> Vec<&str> {
    let content = &message["content"];
    let blocks = content.as_array().into_iter().flatten();
    let blocks = blocks.filter_map(|block| block["text"].as_str().or(block["content"].as_str()));
    let texts = content.as_str().into_iter().chain(blocks);
    texts.filter(|text| !text.is_empty()).collect()
}

/// Checks the numbers of an answer against the conversation before it.
pub(super) fn check(answer: &str, messages: &[Value]) -> Checked {
    let (mut words, mut readings) = (String::new(), Vec::new());
    // What the model said before its tools answered is part of this answer, and no source for it.
    let is_question = |one: &Value| one["role"] == "user" && one["content"].is_string();
    let asked = messages.iter().rposition(is_question).unwrap_or(usize::MAX);
    let sources = messages.iter().enumerate();
    let sources = sources
        .filter(|(at, one)| *at < asked || one["role"] != "assistant" || asked == usize::MAX);
    let sources: Vec<&Value> = sources.map(|(_, one)| one).collect();
    let answers = sources
        .iter()
        .rev()
        .filter(|one| one["role"] == "assistant");
    let earlier: Vec<&str> = answers.flat_map(|one| texts(one)).take(ANSWERS).collect();
    for text in sources.iter().flat_map(|one| texts(one)) {
        match serde_json::from_str::<Value>(text) {
            Ok(reading) if reading.is_object() => readings.push(reading),
            _ => words += &format!("{text}\n"),
        }
    }
    unsourced_after(answer, &words, &earlier, &readings)
}

/// The numbers of an answer that neither the readings nor the words of the chat explain.
#[cfg(test)]
pub(super) fn unsourced(answer: &str, words: &str, readings: &[Value]) -> Vec<String> {
    unsourced_after(answer, words, &[], readings).wrong
}

/// `earlier` are the last answers, the newest first. A follow-up can be worked out from the amounts in them.
fn unsourced_after(answer: &str, words: &str, earlier: &[&str], readings: &[Value]) -> Checked {
    let mut facts = Facts::default();
    let (mut told, mut claims) = (Facts::default(), Claims::default());
    facts.read_text(words, false);
    told.read_text(words, false);
    for reading in readings {
        facts.read(reading, "", Kind::Any, 1.0);
        claims.read(reading);
    }
    // A day, an hour, a minute, and the 15 minutes of which there is every second.
    facts
        .amounts
        .extend([86_400.0, 3_600.0, 60.0, 900.0].map(|value| Fact {
            value,
            kind: Kind::Seconds,
        }));
    let earlier: Vec<Vec<Stated>> = earlier
        .iter()
        .map(|text| {
            let text = plain(text);
            let stated = numbers(&text)
                .into_iter()
                .filter_map(|(end, number)| Stated::new(&number.replace(',', ""), &text[end..]));
            stated.take(NEAR).collect()
        })
        .collect();
    let answer = plain(answer);
    let mut totals = facts.of_named(&plain(words));
    totals.extend(&facts.totals);

    let named = facts.of_named(&answer);
    let places = numbers(&answer);
    let ends: Vec<usize> = places.iter().map(|(end, _)| *end).collect();
    let stated: Vec<Result<Stated, String>> = places
        .into_iter()
        .map(|(end, text)| {
            let rest = &answer[end..];
            let mut all: Vec<Stated> = meanings(text)
                .iter()
                .filter_map(|text| Stated::new(text, rest))
                .collect();
            let is_known = |one: &Stated| {
                let mut totals = totals.iter().chain(&named);
                facts.has(one) || totals.any(|fact| one.is(*fact))
            };
            let known = all.iter().position(is_known).unwrap_or(0);
            let mut one = (known < all.len()).then(|| all.swap_remove(known));
            if let Some(one) = &mut one {
                one.part = parts(&answer[..end]);
            }
            one.ok_or_else(|| text.to_owned())
        })
        .collect();
    let mut results = Vec::new();
    let mut known: Vec<bool> = stated
        .iter()
        .zip(&ends)
        .map(|(one, end)| match one {
            Err(text) if text.contains(':') => facts.has_clock(text),
            Err(text) => facts.written.contains(text),
            Ok(one) => {
                // Counting, and small numbers match something anyway.
                if one.value <= 12.0 && !one.text.contains('.') {
                    return true;
                }
                let is_known =
                    facts.has(one) || totals.iter().chain(&named).any(|fact| one.is(*fact));
                is_known && (told.has(one) || !claims.contradict(&answer, *end, one, &mut results))
            }
        })
        .collect();
    // A percentage can be of a sum that the answer has worked out before.
    loop {
        let sourced = |index: usize| match (&stated[index], known[index]) {
            (Ok(one), true) => Some(one),
            _ => None,
        };
        let next = (0..stated.len()).find(|&index| {
            let Ok(one) = &stated[index] else {
                return false;
            };
            // In 1 hour, 9 minutes and 27 seconds, the 27 belongs to all of it.
            let mut whole = one.clone();
            let mut start = index;
            while let Some(Ok(more)) = start.checked_sub(1).map(|before| &stated[before])
                && [one.kind, more.kind] == [Kind::Seconds; 2]
                && more.part == one.part
                && more.scales[0] > stated[start].as_ref().map_or(0.0, |next| next.scales[0])
            {
                whole.value += more.value * more.scales[0] / one.scales[0];
                start -= 1;
            }
            let before: Vec<&Stated> = (0..start).rev().filter_map(sourced).collect();
            let after: Vec<&Stated> = (index + 1..stated.len()).filter_map(sourced).collect();
            let one = &whole;
            !known[index]
                && ((start < index && facts.has(one))
                    || facts.explains(one, &before, &after)
                    || facts.follows(one, &earlier, &before, &after)
                    || facts.paces(one, &earlier, &before, &after))
        });
        match next {
            Some(index) => known[index] = true,
            None => break,
        }
    }
    for ((one, end), _) in stated
        .iter()
        .zip(&ends)
        .zip(&known)
        .filter(|(_, known)| !**known)
    {
        if let Ok(one) = one {
            claims.calculate(&answer, *end, one, &mut results);
        }
    }
    if !known.contains(&false) {
        results.clear();
    }
    let mut wrong: Vec<String> = stated
        .into_iter()
        .zip(known)
        .filter(|(_, known)| !known)
        .map(|(one, _)| one.map_or_else(|text| text, |one| one.text))
        .collect();
    wrong.dedup();
    Checked { wrong, results }
}

impl Facts {
    /// `kind` and `scale` are those of the values without a unit in their name.
    fn read(&mut self, value: &Value, key: &str, kind: Kind, scale: f64) {
        let (own, own_scale) = field(key).unwrap_or((kind, scale));
        match value {
            Value::Number(number) => {
                let value = number.as_f64().unwrap_or_default();
                self.amounts.push(Fact {
                    // An answer says that something fell by 5, not by -5.
                    value: value.abs() * own_scale,
                    kind: own,
                });
                self.written.push(number.to_string());
            }
            Value::String(text) => self.read_text(text, true),
            Value::Array(list) => {
                self.add_up(list, kind, scale);
                for one in list {
                    self.read(one, key, kind, scale);
                }
            }
            Value::Object(fields) => {
                let unit = ["metric", "unit"].iter().find_map(|name| {
                    let text = fields.get(*name)?.as_str()?;
                    field(text).or_else(|| unit(text).map(|(kind, scales)| (kind, scales[0])))
                });
                let (kind, scale) = unit.unwrap_or((kind, scale));
                self.relate(fields);
                for (name, one) in fields {
                    self.read(one, name, kind, scale);
                }
            }
            _ => {}
        }
    }

    fn read_text(&mut self, text: &str, is_reading: bool) {
        let mut kind = Kind::Any;
        if is_reading && let Ok(time) = format::from_utc(text) {
            let since = time.duration_since(std::time::UNIX_EPOCH);
            self.moments.extend(since.map(|since| since.as_secs_f64()));
            // The year is no amount.
            kind = Kind::Other;
        }
        // Times in readings begin with a date.
        let text = plain(&text.replace('T', " "));
        for (end, number) in numbers(&text) {
            if number.contains(':') {
                self.clocks.push(number.into());
                continue;
            }
            self.written.push(number.into());
            // The 24 hours of a question are not 24%.
            let unit = unit(text[end..].trim_start()).filter(|_| !is_reading);
            let (kind, scale) = unit.map_or((kind, 1.0), |(kind, scales)| (kind, scales[0]));
            let value = number.replace(',', "").parse::<f64>();
            if kind == Kind::Seconds {
                self.spans.extend(value.iter().map(|value| value * scale));
            }
            self.amounts.extend(value.map(|value| Fact {
                value: value * scale,
                kind,
            }));
        }
    }

    /// The totals of a list, and of the rows with the same name.
    fn add_up(&mut self, list: &[Value], kind: Kind, scale: f64) {
        let mut sums: BTreeMap<(&str, &str), (f64, usize)> = BTreeMap::new();
        for row in list.iter().filter_map(Value::as_object) {
            let name = row.get("name").and_then(Value::as_str);
            for (key, value) in row {
                let Some(value) = value.as_f64() else {
                    continue;
                };
                for name in std::iter::once("").chain(name) {
                    let sum = sums.entry((name, key)).or_default();
                    *sum = (sum.0 + value, sum.1 + 1);
                }
            }
        }
        for ((name, key), (sum, count)) in sums {
            let (kind, scale) = field(key).unwrap_or((kind, scale));
            let fact = Fact {
                value: sum * scale,
                kind,
            };
            if !name.is_empty() {
                let name = name.to_lowercase();
                let stem = name.strip_suffix(".exe").unwrap_or(&name);
                let place = (stem.to_owned(), key.to_owned());
                self.of_name.insert(place, (fact, count));
            } else if count > 1 {
                self.totals.push(fact);
            }
        }
    }

    /// The totals of each program or device that a text names, what all of them have together, and how two of them differ.
    fn of_named(&self, text: &str) -> Vec<Fact> {
        let mut totals = Vec::new();
        let mut fields: BTreeMap<&str, Vec<Fact>> = BTreeMap::new();
        for ((name, field), (fact, count)) in &self.of_name {
            if text.contains(name) {
                fields.entry(field).or_default().push(*fact);
                totals.extend((*count > 1).then_some(*fact));
            }
        }
        for facts in fields.values() {
            let value = match facts[..] {
                [a, b] => vec![a.value + b.value, (a.value - b.value).abs()],
                [_, _, ..] => vec![facts.iter().map(|fact| fact.value).sum()],
                _ => continue,
            };
            let kind = facts[0].kind;
            totals.extend(value.into_iter().map(|value| Fact { value, kind }));
        }
        totals
    }

    /// What two fields of one thing give: shares, such as timeouts of all answers, traffic both ways, and used space.
    fn relate(&mut self, fields: &serde_json::Map<String, Value>) {
        let numbers = fields
            .iter()
            .filter_map(|(key, value)| Some((key.as_str(), value.as_f64()?)));
        let numbers: Vec<(&str, f64)> = numbers.collect();
        let last = |key: &str| key.rsplit('_').next().unwrap_or_default().to_owned();
        for (part, some) in &numbers {
            for (whole, all) in &numbers {
                if part != whole && *all > 0.0 && some <= all && last(part) == last(whole) {
                    let share = 100.0 * some / all;
                    self.totals.extend([share, 100.0 - share].map(|value| Fact {
                        value,
                        kind: Kind::Percent,
                    }));
                }
            }
            for (one, other, sign) in [
                ("read_", "write_", 1.0),
                ("receive_", "send_", 1.0),
                ("received_", "sent_", 1.0),
                ("total_", "available_", -1.0),
            ] {
                let other = part.replacen(one, other, 1);
                if part.starts_with(one)
                    && let Some((_, more)) = numbers.iter().find(|(key, _)| *key == other)
                    && let Some((kind, scale)) = field(part)
                {
                    self.totals.push(Fact {
                        value: (some + sign * more) * scale,
                        kind,
                    });
                }
            }
        }
    }

    fn has(&self, one: &Stated) -> bool {
        if self.amounts.iter().any(|fact| one.is(*fact)) {
            return true;
        }
        if one.hour {
            let hour = format!("{:02}:", one.value);
            return self.clocks.iter().any(|clock| clock.starts_with(&hour));
        }
        // How long ago something was, or how long it lasted.
        let now = self.moments.iter().copied().fold(0.0, f64::max);
        one.kind == Kind::Seconds
            && one.scales.iter().any(|scale| {
                let apart = |moment: &f64| ((now - moment) / scale - one.value).abs() <= 1.0;
                self.moments.iter().any(apart)
            })
    }

    fn has_clock(&self, text: &str) -> bool {
        let Some((hour, minutes)) = text.split_once(':') else {
            return false;
        };
        let hour: u32 = hour.parse().unwrap_or(99);
        [hour, hour + 12, hour.wrapping_sub(12)].iter().any(|hour| {
            let clock = format!("{hour:02}:{minutes}");
            // Rounded up, such as 9:43 for 9:42:51, and 9:42:52 for 9:42:51.9.
            let (start, last) = clock.split_at(clock.len().saturating_sub(2));
            let before = match last.parse::<u32>() {
                Ok(last) if last > 0 => format!("{start}{:02}", last - 1),
                _ => clock.clone(),
            };
            let mut known = self.clocks.iter();
            known.any(|known| known.starts_with(&clock) || known.starts_with(&before))
        })
    }

    /// Whether a number is worked out from the amounts around it. The nearest come first in both lists.
    fn explains(&self, one: &Stated, before: &[&Stated], after: &[&Stated]) -> bool {
        // Such as 8 hours beside 28,800 seconds.
        let again = |other: &Stated| {
            one.is(Fact {
                value: other.value * other.scales[0],
                kind: other.kind,
            })
        };
        let same = |list: &[&Stated]| -> Vec<Stated> {
            let same = list
                .iter()
                .filter(|other| other.goes_with(one) && !again(other));
            same.map(|other| (*other).clone()).collect()
        };
        for run in [same(before), same(after)] {
            // As they are written, or as exactly as they were read.
            let written = run.iter().map(|other| other.value * other.scales[0]);
            let exact = run.iter().map(|other| self.exact(other)[0]);
            for values in [written.collect::<Vec<f64>>(), exact.collect()] {
                let mut sum = 0.0;
                let inner = inner(&values);
                for (index, value) in values.iter().enumerate() {
                    sum += if inner[index] { 0.0 } else { *value };
                    let sum = Fact {
                        value: sum,
                        kind: run[index].kind,
                    };
                    // Part of an earlier sentence or list is no sum of anything.
                    let is_whole = |next: &Stated| next.part != run[index].part;
                    let is_whole =
                        run[index].part == one.part || run.get(index + 1).is_none_or(is_whole);
                    if index > 0 && is_whole && one.is(sum) {
                        return true;
                    }
                }
            }
        }
        let around: Vec<&Stated> = before
            .iter()
            .take(NEAR)
            .chain(after.iter().take(NEAR))
            .copied()
            .collect();
        let mut differences = same(before);
        differences.truncate(NEAR);
        differences.extend(same(after).into_iter().take(NEAR));
        let pairs = |list: &[Stated], found: &dyn Fn(f64, f64, Kind) -> bool| {
            list.iter().enumerate().any(|(index, a)| {
                list[..index].iter().any(|b| {
                    let (some, others) = (self.exact(a), self.exact(b));
                    // As in 14,880 seconds (14,400 from one and 480 from the other), which is 3.2%.
                    let is_share = one.kind == Kind::Percent
                        && a.kind != b.kind
                        && [a.kind, b.kind].contains(&Kind::Any)
                        && a.part == b.part;
                    (a.goes_with(b) || is_share)
                        && some
                            .iter()
                            .any(|a_| others.iter().any(|b_| found(*a_, *b_, a.kind)))
                })
            })
        };
        let differs = |a: f64, b: f64, kind| {
            one.is(Fact {
                value: (a - b).abs(),
                kind,
            })
        };
        if pairs(&differences, &differs) {
            return true;
        }
        let around: Vec<Stated> = around.into_iter().cloned().collect();
        if pairs(&around, &|a, b, kind| {
            let bytes = Stated {
                kind,
                ..one.clone()
            };
            a.min(b) > 0.0 && is_duration(one, &bytes, a.max(b) / a.min(b))
        }) {
            return true;
        }
        match one.kind {
            // A share, or how much more or less.
            Kind::Percent => pairs(&around, &|a, b, _| {
                let (less, more) = (a.min(b), a.max(b));
                less > 0.0
                    && [
                        100.0 * less / more,
                        100.0 - 100.0 * less / more,
                        100.0 * more / less - 100.0,
                    ]
                    .iter()
                    .any(|value| (value - one.value).abs() <= one.slack)
            }),
            // How many times as much.
            Kind::Any => pairs(&around, &|a, b, _| {
                let (less, more) = (a.min(b), a.max(b));
                less > 0.0 && (more / less - one.value).abs() <= one.slack
            }),
            _ => false,
        }
    }

    /// Whether a number is worked out from the earlier answers, or from one of their amounts and one beside it.
    fn follows(
        &self,
        one: &Stated,
        earlier: &[Vec<Stated>],
        before: &[&Stated],
        after: &[&Stated],
    ) -> bool {
        // What all those answers were about, such as the memory of three programs.
        let mut sum = 0.0;
        let firsts = earlier.iter().filter_map(|answer| answer.first());
        for (index, first) in firsts.enumerate() {
            sum += self.exact(first)[0];
            let kind = first.kind;
            if index > 0 && one.goes_with(first) && one.is(Fact { value: sum, kind }) {
                return true;
            }
        }
        let known: Vec<&Stated> = earlier.iter().flatten().collect();
        let beside = before.iter().take(NEAR).chain(after.iter().take(NEAR));
        let others: Vec<&Stated> = known.iter().chain(beside).copied().collect();
        known.iter().enumerate().any(|(index, a)| {
            let mut others = others[index + 1..].iter();
            others.any(|b| self.is_of_two(one, a, b))
        })
    }

    /// Whether a number is what bytes per second make in a minute, hour or day, or what a total is for each of them.
    fn paces(
        &self,
        one: &Stated,
        earlier: &[Vec<Stated>],
        before: &[&Stated],
        after: &[&Stated],
    ) -> bool {
        let is = |value: f64| {
            one.is(Fact {
                value,
                kind: one.kind,
            })
        };
        let beside = before.iter().take(NEAR).chain(after.iter().take(NEAR));
        let mut amounts = earlier.iter().flatten().chain(beside.copied());
        [Kind::Bytes, Kind::Seconds].contains(&one.kind)
            && amounts.any(|a| {
                a.kind == one.kind
                    && self.exact(a).iter().any(|amount| {
                        UNITS.iter().any(|unit| {
                            let mut spans = self.spans.iter().filter(|span| *span > unit);
                            (one.kind == Kind::Bytes && is(amount * unit))
                                || spans.any(|span| is(amount * unit / span))
                        })
                    })
            })
    }

    /// Whether a number is the sum, difference, share or multiple of two amounts, or how long one lasts at the rate of the other.
    fn is_of_two(&self, one: &Stated, a: &Stated, b: &Stated) -> bool {
        let is = |value: f64, kind| one.is(Fact { value, kind });
        self.exact(a).iter().any(|&a_| {
            self.exact(b).iter().any(|&b_| {
                let (less, more) = (a_.min(b_), a_.max(b_));
                if !a.goes_with(b) || less <= 0.0 {
                    return false;
                }
                let share = 100.0 * less / more;
                (one.goes_with(a) && (is(more - less, a.kind) || is(more + less, a.kind)))
                    || (one.kind == Kind::Percent
                        && [share, 100.0 - share]
                            .iter()
                            .any(|value| is(*value, Kind::Percent)))
                    || (one.kind == Kind::Any && (more / less - one.value).abs() <= one.slack)
                    || is_duration(one, a, more / less)
            })
        })
    }

    /// What a number of the answer was before it was rounded, and as it is written.
    fn exact(&self, one: &Stated) -> Vec<f64> {
        const MOST: usize = 24;
        let mut values: Vec<f64> = self
            .amounts
            .iter()
            .filter(|fact| fact.kind == one.kind && one.is(**fact))
            .map(|fact| fact.value)
            .collect();
        let written = one.value * one.scales[0];
        values.push(written);
        values.sort_by(|a, b| (a - written).abs().total_cmp(&(b - written).abs()));
        values.dedup();
        // The nearest that is not just as it is written.
        if values.len() > 1 && values[0] == written {
            values.swap(0, 1);
        }
        values.truncate(MOST);
        values
    }
}

impl Stated {
    /// Nothing for times, versions and addresses. `rest` is what follows.
    pub(super) fn new(text: &str, rest: &str) -> Option<Self> {
        let value: f64 = text.parse().ok()?;
        let places = text.split_once('.').map_or(0, |(_, places)| places.len());
        let mut slack = 10_f64.powi(-(places as i32)) * 0.501;
        if places > 1 {
            // Many cut off instead.
            slack *= 2.0;
        } else if value > 100.0 && places == 0 {
            // Such as about 800 for 812, and over 200 for 227.
            let zeros = text.len() - text.trim_end_matches('0').len();
            slack *= 10_f64.powi(zeros as i32);
        }
        let word = rest.trim_start();
        let hour = ["uhr", "時", "时", "点", "h", "pm", "am", "p.m", "a.m"];
        // Such as 300 CPU seconds.
        let of_cpu = ["cpu ", "cpu-", "processor "];
        let of_cpu = of_cpu.iter().find_map(|cpu| word.strip_prefix(cpu));
        let (kind, scales) = unit(word)
            .or_else(|| unit(of_cpu?).filter(|(kind, _)| *kind == Kind::Seconds))
            .unwrap_or((Kind::Any, vec![1.0]));
        Some(Self {
            text: text.into(),
            value,
            slack,
            kind,
            scales,
            part: 0,
            hour: places == 0 && value < 24.0 && hour.iter().any(|unit| word.starts_with(unit)),
        })
    }

    /// Whether this can be that amount.
    pub(super) fn is(&self, fact: Fact) -> bool {
        const ANY: [f64; 14] = [
            1.0,
            1e3,
            1e6,
            1e9,
            KIB,
            MIB,
            GIB,
            60.0,
            3_600.0,
            86_400.0,
            1.0 / 60.0,
            1e-3,
            1e6 / 8.0,
            1e3 / 8.0,
        ];
        const BYTES: [f64; 11] = [
            1.0,
            1e3,
            1e6,
            1e9,
            1e12,
            KIB,
            MIB,
            GIB,
            TIB,
            1e6 / 8.0,
            1e9 / 8.0,
        ];
        const SECONDS: [f64; 5] = [1.0, 1e-3, 60.0, 3_600.0, 86_400.0];
        let close = |scale: &f64| {
            let more = fact.value / scale - self.value;
            // About 50 for 50.5 is cut off, not rounded.
            let is_cut = !self.text.contains('.') && (0.0..1.0).contains(&more);
            more.abs() <= self.slack || is_cut
        };
        let left = || (100.0 - fact.value - self.value).abs() <= self.slack;
        match (fact.kind, self.kind) {
            (Kind::Percent, Kind::Percent | Kind::Any) => close(&1.0) || left(),
            (Kind::Any, Kind::Percent) => close(&1.0) || left(),
            (Kind::Any, Kind::Any) => ANY.iter().any(close) || left(),
            (Kind::Any, _) => self.scales.iter().chain(&ANY).any(close),
            (Kind::Bytes, Kind::Any) => BYTES.iter().any(close),
            (Kind::Seconds, Kind::Any) => SECONDS.iter().any(close),
            // Such as MHz in GHz.
            (Kind::Other, Kind::Any | Kind::Other) => close(&1.0) || close(&1e3),
            (Kind::Celsius, Kind::Any) => close(&1.0),
            (one, other) => one == other && self.scales.iter().any(close),
        }
    }

    /// Whether both measure the same, so that they can be added or compared.
    fn goes_with(&self, other: &Self) -> bool {
        self.kind == other.kind
    }
}

/// Whether a number is how long some bytes take at so many for each second, minute, hour or day.
fn is_duration(one: &Stated, other: &Stated, times: f64) -> bool {
    let kind = Kind::Seconds;
    // GB can mean GiB or not.
    let is = |unit: &f64| {
        [1.0, 1e9 / GIB].iter().any(|size| {
            one.is(Fact {
                value: times * unit * size,
                kind,
            })
        })
    };
    one.kind == kind && other.kind == Kind::Bytes && (is(&1.0) || UNITS.iter().any(is))
}

/// What the name of a field or a metric says about its unit.
pub(super) fn field(name: &str) -> Option<(Kind, f64)> {
    let has = |part: &str| name.contains(part);
    let is = |names: &[&str]| names.contains(&name);
    Some(if has("percent") {
        (Kind::Percent, 1.0)
    } else if name.ends_with("_gib") {
        (Kind::Bytes, GIB)
    } else if has("bytes") {
        (Kind::Bytes, 1.0)
    } else if has("bits_per_second") {
        (Kind::Bytes, 0.125)
    } else if has("celsius") {
        (Kind::Celsius, 1.0)
    } else if has("milliseconds") {
        (Kind::Seconds, 1e-3)
    } else if name.ends_with("seconds") {
        (Kind::Seconds, 1.0)
    } else if name.ends_with("minutes") {
        (Kind::Seconds, 60.0)
    } else if name.ends_with("hours") {
        (Kind::Seconds, 3_600.0)
    } else if has("per_second")
        || has("timeouts")
        || has("replies")
        || ["_mhz", "_watts", "_rpm", "_count"]
            .iter()
            .any(|unit| name.ends_with(unit))
        || is(&[
            "pid",
            "threads",
            "handles",
            "processes",
            "observations",
            "samples",
            "running",
            "matching",
            "rpm",
            "volts",
        ])
    {
        (Kind::Other, 1.0)
    } else {
        return None;
    })
}

/// The unit that a text begins with, in the languages of the app, and what one of it can be.
pub(super) fn unit(text: &str) -> Option<(Kind, Vec<f64>)> {
    let begins = |units: &[&str]| units.iter().any(|unit| text.starts_with(unit));
    if begins(&[
        "%",
        "％",
        "percent",
        "pct",
        "prozent",
        "procent",
        "процент",
        "pour cent",
        "por ciento",
        "por cento",
        "パーセント",
        "百分",
        "个百分",
        "퍼센트",
        "point",
        "punkt",
        "punto",
        "ponto",
        "пункт",
        "ポイント",
        "포인트",
        "pp",
    ]) {
        return Some((Kind::Percent, vec![1.0]));
    }
    if begins(&[
        "°",
        "º",
        "℃",
        "度",
        "도",
        "degree",
        "grad",
        "grado",
        "degré",
        "grau",
        "stopni",
        "градус",
        "celsius",
    ]) {
        return Some((Kind::Celsius, vec![1.0]));
    }
    let word: String = text.chars().take_while(|c| c.is_alphabetic()).collect();
    let word = word.as_str();
    let is = |units: &[&str]| units.contains(&word);
    let begins = |units: &[&str]| units.iter().any(|unit| word.starts_with(unit));
    let bytes = |decimal: f64, binary: f64| {
        let scales = [decimal, binary, decimal / 8.0, binary / 8.0];
        Some((Kind::Bytes, scales.to_vec()))
    };
    if is(&["b", "byte", "bytes", "octets", "байт"]) {
        return bytes(1.0, 1.0);
    }
    for (unit, size) in [("kib", KIB), ("mib", MIB), ("gib", GIB), ("tib", TIB)] {
        if word == unit {
            return bytes(size, size);
        }
    }
    if is(&["kb", "ko", "кб", "kbit", "kbps"]) {
        return bytes(1e3, KIB);
    }
    if is(&["mb", "mo", "мб", "mbit", "mbps", "мбит"]) {
        return bytes(1e6, MIB);
    }
    if is(&["gb", "go", "гб", "gbit", "gbps", "гбит"]) {
        // Many models write GB for GiB.
        return bytes(GIB, 1e9);
    }
    if is(&["tb", "to", "тб"]) {
        let mut scales = [TIB, 1e12].to_vec();
        // 3.7 TB for 3,726 GiB.
        scales.push(1e3 * GIB);
        return Some((Kind::Bytes, scales));
    }
    let seconds = |seconds: f64| Some((Kind::Seconds, vec![seconds]));
    if word == "ms" || begins(&["millis", "milis", "миллис", "ミリ秒", "毫秒", "밀리초"])
    {
        return seconds(1e-3);
    }
    if is(&["s", "sec", "secs", "с", "сек"])
        || begins(&["second", "sekund", "segund", "секунд", "秒", "초"])
    {
        return seconds(1.0);
    }
    if is(&["min", "mins", "мин"]) || begins(&["minut", "минут", "分", "분"]) {
        return seconds(60.0);
    }
    if is(&["h", "hr", "hrs", "std", "ч"])
        || begins(&[
            "hour", "stunde", "heure", "hora", "godzin", "час", "時間", "小时", "시간",
        ])
    {
        return seconds(3_600.0);
    }
    if is(&["d", "дн"])
        || begins(&[
            "day", "tag", "jour", "día", "dia", "dni", "dzie", "дн", "ден", "日", "天", "일",
        ])
    {
        return seconds(86_400.0);
    }
    None
}

/// In small letters, without emphasis, and with numbers and times as in English.
pub(super) fn plain(text: &str) -> String {
    let text = text.to_lowercase();
    let text: Vec<char> = text.chars().filter(|c| !"*`".contains(*c)).collect();
    let digits = |from: usize| {
        text.get(from..)
            .unwrap_or_default()
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count()
    };
    // Whether up to three digits end here that are no part of a decimal.
    let group = |end: usize| {
        let start = text[..end].iter().rposition(|c| !c.is_ascii_digit());
        let start = start.map_or(0, |at| at + 1);
        end - start <= 3 && (start == 0 || !".,:".contains(text[start - 1]))
    };
    let mut plain = String::new();
    for (index, &c) in text.iter().enumerate() {
        let next = digits(index + 1);
        let inside = index > 0 && text[index - 1].is_ascii_digit() && next > 0;
        match c {
            '\'' | '’' | '\u{202f}' | '\u{a0}' if inside && next == 3 => {}
            // 1 395 864 370
            ' ' if inside && next == 3 && group(index) => {}
            // Can be either, see `meanings`.
            ',' if inside && next == 3 => plain.push(','),
            ',' if inside => plain.push('.'),
            // 18h41 and 18時41分
            'h' | '時' | '时' | '点' if inside && next <= 2 => {
                plain.push(':');
                if next == 1 {
                    plain.push('0');
                }
            }
            '\u{202f}' | '\u{a0}' => plain.push(' '),
            '’' => plain.push('\''),
            _ => plain.push(c),
        }
    }
    plain
}

/// Numbers as they are written, such as 12, 3.5 and 14:05, each with where it ends. Digits within names do not count.
pub(super) fn numbers(text: &str) -> Vec<(usize, &str)> {
    let mut found = Vec::new();
    let mut before = ' ';
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        if !c.is_ascii_digit() {
            before = c;
            at += c.len_utf8();
            continue;
        }
        let rest = &text[at..];
        let end = rest
            .char_indices()
            .find(|(at, c)| {
                let next = rest[at + c.len_utf8()..].chars().next();
                let inside = ".:,".contains(*c) && next.is_some_and(|c| c.is_ascii_digit());
                !c.is_ascii_digit() && !inside
            })
            .map_or(rest.len(), |(at, _)| at);
        // Japanese and Chinese have no spaces.
        if !(before.is_alphabetic() && u32::from(before) < 0x2e80) && before != '_' {
            found.push((at + end, &rest[..end]));
        }
        before = '0';
        at += end;
    }
    found
}

/// Which amounts are already in another one beside them, such as 0.9 and 0.4 in "1.3 (0.9 and 0.4)".
fn inner(values: &[f64]) -> Vec<bool> {
    let mut inner = vec![false; values.len()];
    for (index, whole) in values.iter().enumerate() {
        let before: Vec<usize> = (0..index).rev().collect();
        let after: Vec<usize> = (index + 1..values.len()).collect();
        for side in [before, after] {
            let mut sum = 0.0;
            for (count, place) in side.iter().enumerate() {
                sum += values[*place];
                if count > 0 && (sum - whole).abs() <= whole * 0.005 {
                    side[..=count].iter().for_each(|place| inner[*place] = true);
                    break;
                }
            }
        }
    }
    inner
}

/// How many sentences and lists end in a text. The point after the number of a list does not end one.
fn parts(text: &str) -> usize {
    let mut last = [' '; 2];
    let ends = text.chars().filter(|&c| {
        let ends = match last {
            [a, '.' | '!' | '?'] => c.is_whitespace() && !a.is_ascii_digit(),
            [_, '\n'] => c == '\n',
            _ => c == '。',
        };
        last = [last[1], c];
        ends
    });
    ends.count()
}

/// What a written number can mean, the likeliest first: 2,311 is 2311 in English and 2.311 in German, and 1.440 the other
/// way round.
fn meanings(number: &str) -> Vec<String> {
    let mark = |mark: char| number.matches(mark).count();
    let mut all = vec![number.replace(',', "")];
    if mark(',') == 1 && mark('.') == 0 {
        all.push(number.replace(',', "."));
    }
    let parts: Vec<&str> = number.split('.').collect();
    let whole = parts.len() > 1
        && (1..=3).contains(&parts[0].len())
        && parts[1..].iter().all(|part| part.len() == 3);
    if whole && mark(',') == 0 {
        all.push(parts.concat());
    }
    all
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn check(answer: &str, readings: &[Value]) -> Vec<String> {
        unsourced(answer, "How is chatterly in the last 24 hours?", readings)
    }

    fn list() -> Value {
        let row = |name: &str, pid: u32, cpu: f64, gib: f64| {
            json!({
                "name": name, "pid": pid, "cpu_percent": cpu, "memory_gib": gib,
                "memory_bytes": gib * GIB, "threads": 12, "handles": 300,
            })
        };
        json!({
            "timestamp_utc": "2026-12-30T14:05:09.123-06:00",
            "processes": [
                row("renderbox.exe", 4_120, 14.2, 3.1),
                row("vmmem", 3_344, 2.6, 2.4),
                row("chatterly.exe", 5_310, 1.9, 0.9),
                row("atlasdb.exe", 2_288, 1.1, 9.4),
                row("chatterly.exe", 5_322, 0.7, 0.4),
                row("notegarden.exe", 7_004, 0.2, 0.3),
            ],
        })
    }

    #[test]
    fn totals_must_be_right_and_of_what_the_answer_names() {
        for right in [
            "Chatterly uses 1.9% and 0.7% CPU, 2.6% together.",
            "Together the chatterly processes hold 1.3 GiB.",
            "| renderbox | 14.2% |\n| chatterly | 1.9% |\n| atlasdb | 1.1% |\nThese add up to 17.2%.",
            "All of them use 20.7% of the processor.",
            "14,2 % und 1,9 % ergeben 16,1 %.",
            "Atlasdb holds 9.4 GiB and chatterly 1.3 GiB (0.9 GiB and 0.4 GiB), 10.7 GiB in total.",
            "Atlasdb and chatterly hold 10.7 GiB.",
            "Atlasdb holds 6.3 GiB more than renderbox.",
        ] {
            assert_eq!(check(right, &[list()]), [""; 0], "{right}");
        }
        for (wrong, number) in [
            // Their mean, and in GiB what they hold together.
            ("Chatterly uses 1.9% and 0.7% CPU, 1.3% together.", "1.3"),
            (
                "Renderbox 14.2%, vmmem 2.6%, chatterly 1.9% (PID 5310) and 0.7% (PID 5322), atlasdb 1.1%, \
                 notegarden 0.2%. Chatterly uses 1.3% in total.",
                "1.3",
            ),
            ("Together the chatterly processes hold 1.4 GiB.", "1.4"),
            ("14.2% and 1.9% make 17.1%.", "17.1"),
        ] {
            assert_eq!(check(wrong, &[list()]), [number], "{wrong}");
        }
    }

    #[test]
    fn follow_ups_are_worked_out_from_earlier_answers() {
        let ask = |answer: &str, earlier: &[&str]| {
            let chat = earlier
                .iter()
                .map(|text| json!({ "role": "assistant", "content": text }));
            let mut messages: Vec<Value> = chat.collect();
            let now = json!({ "temperature_celsius": 58.0, "percent": 23.4 }).to_string();
            messages.push(json!({ "role": "tool", "content": now }));
            super::check(answer, &messages).wrong
        };
        let hot = ["It is at 58.0 °C.", "The hottest was 83.0 °C, 9 hours ago."];
        let used = [
            "render.exe uses 3.1 GiB.",
            "vmmem uses 2.4 GiB.",
            "chat.exe uses 1.3 GiB.",
        ];
        let cpu = ["The CPU is at 23.4%.", "render.exe uses 14.2% of it."];
        let lost = ["33 answers timed out.", "Out of 1,428."];
        let disk = ["There are 96.0 GiB free.", "It is written to at 12 MB/s."];
        let read = ["D: is read at 84 MB/s."];
        let load = ["The download is 2.4 MB/s."];
        let busy = ["atlas.exe used 7,200 CPU seconds in the last 24 hours."];
        let day = ["chat.exe received 1.162 GiB in the last 24 hours."];
        for (right, earlier) in [
            ("It is 25 °C cooler now.", &hot[..]),
            ("Together 5.5 GiB.", &used[..2]),
            ("All three use 6.8 GiB.", &used),
            ("That leaves 9.2%.", &cpu),
            ("That is 2.31%.", &lost),
            ("Full in 2.39 hours.", &disk),
            ("That is 4.69 GiB per minute.", &read),
            ("That is 0.048 GiB per hour.", &day),
            ("At 5 GiB a day it lasts 19.2 days.", &disk[..1]),
            ("That is 300.0 CPU seconds per hour.", &busy),
            (
                "At 2.4 MB/s, 10 GB take 1 hour, 9 minutes, and 27 seconds.",
                &load,
            ),
        ] {
            assert_eq!(ask(right, earlier), [""; 0], "{right}");
        }
        for (wrong, earlier, number) in [
            ("It is 35 °C cooler now.", &hot[..], "35"),
            ("Together 5.9 GiB.", &used[..2], "5.9"),
            (
                "Both use 1.3%.",
                &["One uses 1.9%.", "The other uses 0.7%."],
                "1.3",
            ),
            ("That leaves 11.2%.", &cpu, "11.2"),
            ("That is 3.31%.", &lost, "3.31"),
            ("Full in 77.5 hours.", &disk, "77.5"),
            ("That is 4.92 GiB per minute.", &read, "4.92"),
            ("That is 0.068 GiB per hour.", &day, "0.068"),
            ("Full in 151 days.", &disk, "151"),
            ("That is 340.0 CPU seconds per hour.", &busy, "340.0"),
            (
                "At 2.4 MB/s, 10 GB take 1 hour, 9 minutes, and 47 seconds.",
                &load,
                "47",
            ),
        ] {
            assert_eq!(ask(wrong, earlier), [number], "{wrong}");
        }
        // Without the earlier answers there is nothing that it could come from.
        assert_eq!(ask("It is 25 °C cooler now.", &hot[..1]), ["25"]);
    }

    #[test]
    fn differences_and_percentages_are_worked_out() {
        let compared = json!({
            "metric": "cpu_percent",
            "earlier": { "average": 17.3 },
            "later": { "average": 31.049 },
            "later_minus_earlier_peak": -47.5,
        });
        let lost = json!({ "replies_and_timeouts": 1_440, "timeouts": 36, "replies": 1_404 });
        let disk = json!({ "read_bytes_per_second": 84e6, "write_bytes_per_second": 12e6 });
        let used = json!({ "programs": [
            { "name": "render.exe", "gpu_seconds": 14_400 },
            { "name": "chat.exe", "gpu_seconds": 480 },
        ] });
        let readings = [compared, lost, disk, used];
        for right in [
            "It rose from 17.3% to 31%, by 13.7 points.",
            "It rose from 17% to 31.0%, about 14 percentage points or 79% more.",
            "CPU use is 1.8 times as high: 17.3% before and 31% now.",
            "36 timeouts of 1,440 answers, so 2.5%.",
            "2.5% of the answers were lost, and 97.5% arrived.",
            "D: moves 96 MB/s in all.",
            "The peak fell by 47.5 points.",
            "chat.exe had 480 seconds of 14,880.0 seconds (14,400 from render.exe and 480 from chat.exe), so 3.23%.",
        ] {
            assert_eq!(check(right, &readings), [""; 0], "{right}");
        }
        for (wrong, number) in [
            ("It rose from 17.3% to 31%, by 15.7 points.", "15.7"),
            ("36 timeouts of 1,440 answers, so 3.6%.", "3.6"),
            ("D: moves 72.5 MB/s in all.", "72.5"),
            (
                "chat.exe had 480 seconds of 14,880.0 seconds (14,400 from render.exe and 480 from chat.exe), so 24.0%.",
                "24.0",
            ),
        ] {
            assert_eq!(check(wrong, &readings), [number], "{wrong}");
        }
    }

    #[test]
    fn units_rounding_and_times_are_the_same_number() {
        let reading = json!({
            "timestamp_utc": "2026-12-30T14:05:09.123-06:00",
            "peak_utc": "2026-12-30T13:20:40-06:00", "slow_reads_per_second": 727.0,
            "percent": 23.4, "committed_percent": 50.524, "used_bytes": 20_615_843_021_u64, "used_gib": 19.2,
            "response_milliseconds": 1.3, "temperature_celsius": 58.0, "seconds": 5_400,
            "clock_mhz": 3_800, "reads_per_second": 812.0,
        });
        for right in [
            "The CPU is at **23.4%**, or about 23%.",
            "Es sind 23,4 % und 19,2 GiB um 14:05.",
            "20,616 MB at 2:05 PM, 76.6% free",
            "20\u{202f}616 Mo à 14h05",
            "14時5分に23.4%でした。",
            "58 °C, 3.8 GHz, 1.3 ms, 90 minutes, 812 reads",
            "The peak was 45 minutes ago, about 800 reads.",
            "1. Direct3D12 is used at 58°C",
            "Es sind 20.616 MB und 5.400 s.",
            "Es sind 23,400 % und 1,300 ms.",
            "About 50% is committed.",
            "20 615 843 021 octets, plus de 700 lectures, à 13:21 ou 13:20:41",
        ] {
            assert_eq!(
                check(right, std::slice::from_ref(&reading)),
                [""; 0],
                "{right}"
            );
        }
        for (wrong, numbers) in [
            ("It is 35% or 52% at 14:09.", vec!["35", "52", "14:09"]),
            ("1. Direct3D12 uses 0.55", vec!["0.55"]),
            (
                "The CPU is at 1.3%, and 58% of memory is used.",
                vec!["1.3", "58"],
            ),
            ("The peak was 52 minutes ago.", vec!["52"]),
        ] {
            assert_eq!(
                check(wrong, std::slice::from_ref(&reading)),
                numbers,
                "{wrong}"
            );
        }
    }
}
