//! Chats that are kept on this computer: questions and answers in one file, and the readings of each chat in another, as
//! they are long and only needed when it is opened.

use std::{
    fs, io,
    path::{Path, PathBuf},
    thread::{self, JoinHandle},
    time::SystemTime,
};

use resourcemon_core::milliseconds;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{diagnostics::Diagnostics, provider::Tokens, seen::Seen, talk::Reading};
use crate::settings::replace;
use crate::{
    lang::{self, tr},
    tf,
};

const MAX_CHATS: usize = 100;
/// Longer chats are slow and costly. A new one starts fresh.
pub const MAX_TURNS: usize = 50;
const MAX_FILE: u64 = 16 << 20;
/// How many bytes of readings are kept for one chat.
const MAX_READINGS: usize = 2 << 20;
/// How much of a chat goes to a model that did not take part in it so far.
const MAX_RETOLD: usize = 100_000;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Turn {
    /// In milliseconds since 1970.
    pub asked: i64,
    pub question: String,
    pub answer: String,
    pub note: String,
    /// The provider and the model.
    pub by: String,
    #[serde(skip_serializing_if = "is_false")]
    pub local: bool,
    pub tokens: Tokens,
    pub requests: u32,
    #[serde(skip_serializing_if = "Diagnostics::is_empty")]
    pub diagnostics: Diagnostics,
    /// The names of what was read.
    pub read: Vec<String>,
    /// The file name of an incident that was recorded for it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub incident: Option<String>,
    #[serde(skip)]
    pub readings: Vec<Reading>,
    #[serde(skip)]
    pub seen: Seen,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Chat {
    /// When it began, which no two of them share.
    pub id: i64,
    pub turns: Vec<Turn>,
}

impl Chat {
    pub fn new() -> Self {
        Self {
            id: milliseconds(SystemTime::now()),
            turns: Vec::new(),
        }
    }

    pub fn title(&self) -> &str {
        self.turns.first().map_or("", |turn| &turn.question)
    }

    pub fn updated(&self) -> i64 {
        self.turns.last().map_or(self.id, |turn| turn.asked)
    }

    /// The answered questions as plain messages, which every provider understands. The newest, if there are many.
    pub fn retold(&self, room: usize, include_local: bool) -> Vec<Value> {
        let mut messages = Vec::new();
        let mut length = 0;
        for turn in self.turns.iter().rev() {
            // Claude refuses a chat with a blank message.
            if turn.answer.trim().is_empty() || (turn.local && !include_local) {
                continue;
            }
            length += turn.question.len() + turn.answer.len();
            if length > room.min(MAX_RETOLD) {
                break;
            }
            messages.push(json!({ "role": "assistant", "content": turn.answer }));
            messages.push(json!({ "role": "user", "content": turn.question }));
        }
        messages.reverse();
        messages
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Puts a chat first, and forgets the oldest when there are too many.
pub fn keep(chats: &mut Vec<Chat>, chat: &Chat) {
    chats.retain(|other| other.id != chat.id);
    chats.insert(0, chat.clone());
    chats.truncate(MAX_CHATS);
}

pub fn load(path: &Path) -> Result<Vec<Chat>, String> {
    let read = || -> io::Result<Vec<Chat>> {
        if fs::metadata(path)?.len() > MAX_FILE {
            return Err(io::Error::other(tr("the file is too large")));
        }
        let mut chats: Vec<Chat> = serde_json::from_slice(&fs::read(path)?)?;
        chats.truncate(MAX_CHATS);
        Ok(chats)
    };
    match read() {
        Ok(chats) => Ok(chats),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => {
            // Keep the file for repair; saving would otherwise overwrite it.
            let kept = set_aside(path);
            kept.map_err(|_| tf!("Earlier chats cannot be read: {error}", error))?;
            Ok(Vec::new())
        }
    }
}

/// Renames a damaged file, and moves the readings of its chats away too, which saving would otherwise delete.
fn set_aside(path: &Path) -> io::Result<()> {
    // The readings first. If that fails or is interrupted, the damaged file is still there at the next start.
    move_readings(path)?;
    fs::rename(path, path.with_extension("invalid.json"))
}

fn move_readings(path: &Path) -> io::Result<()> {
    let files = match fs::read_dir(path.with_file_name("chat-readings")) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        files => files?,
    };
    let aside = path.with_file_name("chat-readings.invalid");
    fs::create_dir_all(&aside)?;
    for file in files {
        let file = file?;
        fs::rename(file.path(), aside.join(file.file_name()))?;
    }
    Ok(())
}

/// Work on the files of the chats, one after the other. A drive can be slow, and the window must not wait for it.
#[derive(Default)]
pub struct Saving(Option<JoinHandle<Result<(), String>>>);

impl Saving {
    pub fn start(&mut self, work: impl FnOnce() -> Result<(), String> + Send + 'static) {
        let mut before = Self(self.0.take());
        let language = lang::chosen();
        self.0 = Some(thread::spawn(move || {
            lang::choose(language);
            let before = before.wait().map_or(Ok(()), Err);
            work().and(before)
        }));
    }

    /// What went wrong, once all is done.
    pub fn problem(&mut self) -> Option<String> {
        let done = self.0.as_ref().is_some_and(JoinHandle::is_finished);
        done.then(|| self.wait())?
    }

    /// Waits until all is done, and returns what went wrong.
    pub fn wait(&mut self) -> Option<String> {
        let ended = self.0.take()?.join();
        ended
            .unwrap_or_else(|_| Err(tr("The work ended unexpectedly.").into()))
            .err()
    }
}

impl Drop for Saving {
    fn drop(&mut self) {
        self.wait();
    }
}

pub fn save(path: &Path, mut chats: Vec<Chat>) -> Result<(), String> {
    loop {
        let bytes = serde_json::to_vec(&chats).map_err(|error| error.to_string())?;
        if bytes.len() as u64 > MAX_FILE && chats.pop().is_some() {
            continue;
        }
        replace(path, &bytes).map_err(|error| tf!("Chats are not saved: {error}", error))?;
        return forget_readings(path, &chats).map_err(|error| {
            tf!(
                "Readings of a deleted chat are still on this computer: {error}",
                error
            )
        });
    }
}

fn readings_file(path: &Path, id: i64) -> PathBuf {
    path.with_file_name("chat-readings")
        .join(format!("{id}.json"))
}

/// Keeps the readings of the newest answers, as many as there is room for.
pub fn save_readings(path: &Path, chat: &Chat) -> Result<(), String> {
    if chat.turns.iter().all(|turn| turn.readings.is_empty()) {
        return Ok(());
    }
    let mut room = MAX_READINGS;
    let mut kept = Vec::new();
    for turn in chat.turns.iter().rev() {
        let text = serde_json::to_string(&turn.readings).map_err(|error| error.to_string())?;
        // The older ones are left out too, so that no answer in between is without.
        room = room.saturating_sub(text.len());
        kept.push(if room > 0 { text } else { "[]".into() });
    }
    kept.reverse();
    let text = format!("[{}]", kept.join(","));
    replace(&readings_file(path, chat.id), text.as_bytes())
        .map_err(|error| tf!("Chats are not saved: {error}", error))
}

/// Gives an earlier chat its readings, and with them its charts and buttons. Without them it still has the names.
pub fn load_readings(path: &Path, chat: &mut Chat) {
    let read = || -> Option<Vec<Vec<Reading>>> {
        let file = readings_file(path, chat.id);
        let fits = fs::metadata(&file).ok()?.len() <= 2 * MAX_READINGS as u64;
        serde_json::from_slice(&fits.then(|| fs::read(&file).ok())??).ok()
    };
    let Some(readings) = read() else {
        return;
    };
    for (turn, readings) in chat.turns.iter_mut().zip(readings) {
        let same = turn
            .read
            .iter()
            .eq(readings.iter().map(|reading| &reading.tool));
        if same && turn.readings.is_empty() {
            turn.seen = Seen::of(&readings, &turn.answer);
            turn.readings = readings;
        }
    }
}

/// Deletes the readings of all chats but these. One that cannot be deleted does not keep the others.
fn forget_readings(path: &Path, chats: &[Chat]) -> io::Result<()> {
    let files = match fs::read_dir(path.with_file_name("chat-readings")) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        files => files?,
    };
    let mut done = Ok(());
    for file in files {
        let file = file?.path();
        let name = file.file_name().and_then(|name| name.to_str());
        let id = name.and_then(|name| name.split_once('.')?.0.parse::<i64>().ok());
        if id.is_some_and(|id| chats.iter().all(|chat| chat.id != id)) {
            done = done.and(fs::remove_file(file));
        }
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(id: i64, answers: &[&str]) -> Chat {
        let turn = |answer: &&str| Turn {
            question: format!("Question {id}"),
            answer: (*answer).into(),
            read: vec!["list_processes".into()],
            readings: vec![Reading {
                tool: "list_processes".into(),
                arguments: String::new(),
                result: "private.exe".into(),
            }],
            ..Default::default()
        };
        Chat {
            id,
            turns: answers.iter().map(turn).collect(),
        }
    }

    #[test]
    fn work_is_done_in_order_and_tells_every_problem() {
        let (sender, done) = std::sync::mpsc::channel();
        let mut saving = Saving::default();
        for number in 0..3_u64 {
            let sender = sender.clone();
            saving.start(move || {
                // Without an order the later ones would overtake.
                thread::sleep(std::time::Duration::from_millis(30 - 10 * number));
                sender.send(number).unwrap();
                if number == 1 {
                    Err("full".into())
                } else {
                    Ok(())
                }
            });
        }
        assert_eq!(saving.wait().as_deref(), Some("full"));
        assert_eq!(done.try_iter().collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!((saving.problem(), saving.wait()), (None, None));
    }

    #[test]
    fn the_newest_chats_are_kept() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("chats.json");
        assert_eq!(load(&path), Ok(Vec::new()));
        let mut chats = Vec::new();
        for id in 0..MAX_CHATS as i64 + 5 {
            keep(&mut chats, &chat(id, &["Yes"]));
        }
        keep(&mut chats, &chat(50, &["Yes", "No"]));
        save(&path, chats).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("private.exe"));
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.len(), MAX_CHATS);
        assert_eq!((loaded[0].id, loaded[0].turns.len()), (50, 2));
        assert_eq!(loaded.iter().filter(|chat| chat.id == 50).count(), 1);
    }

    #[test]
    fn a_chat_gets_its_readings_back_until_it_is_deleted() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("chats.json");
        let mut chats = vec![chat(1, &["It is private.exe."]), chat(2, &["Yes"])];
        chats[0].turns[0].readings[0].result =
            json!({ "processes": [{ "name": "private.exe", "cpu_percent": 5.0 }] }).to_string();
        save(&path, chats.clone()).unwrap();
        for chat in &chats {
            save_readings(&path, chat).unwrap();
        }
        let mut opened = load(&path).unwrap().remove(0);
        assert!(opened.turns[0].readings.is_empty());
        load_readings(&path, &mut opened);
        assert_eq!(opened.turns[0].readings, chats[0].turns[0].readings);
        assert_eq!(opened.turns[0].seen.programs, ["private.exe"]);

        // They belong to another answer.
        let mut other = load(&path).unwrap().remove(1);
        other.turns[0].read = vec!["get_usage".into()];
        load_readings(&path, &mut other);
        assert!(other.turns[0].readings.is_empty());

        // A file of the user stays.
        let notes = folder.path().join("chat-readings").join("notes.txt");
        fs::write(&notes, "").unwrap();
        save(&path, chats[1..].to_vec()).unwrap();
        assert!(!readings_file(&path, 1).exists());
        assert!(readings_file(&path, 2).exists() && notes.exists());
    }

    #[test]
    fn the_oldest_readings_of_a_long_chat_are_left_out() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("chats.json");
        let mut long = chat(1, &["A", "B", "C"]);
        for turn in &mut long.turns {
            turn.readings[0].result = "x".repeat(MAX_READINGS * 2 / 5);
        }
        save_readings(&path, &long).unwrap();
        for turn in &mut long.turns {
            turn.readings.clear();
        }
        load_readings(&path, &mut long);
        let kept = long.turns.iter().map(|turn| turn.readings.len());
        assert_eq!(kept.collect::<Vec<_>>(), [0, 1, 1]);
    }

    #[test]
    fn a_damaged_file_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("chats.json");
        fs::write(&path, "[{").unwrap();
        assert_eq!(load(&path), Ok(Vec::new()));
        assert!(folder.path().join("chats.invalid.json").exists());

        // So are the readings of its chats, which are not in the list any more.
        let (old, new) = (chat(1, &["Yes"]), chat(2, &["Yes"]));
        save_readings(&path, &old).unwrap();
        fs::write(&path, "[{").unwrap();
        assert_eq!(load(&path), Ok(Vec::new()));
        save(&path, vec![new.clone()]).unwrap();
        save_readings(&path, &new).unwrap();
        let aside = folder.path().join("chat-readings.invalid");
        assert!(aside.join("1.json").exists() && !aside.join("2.json").exists());
        assert!(readings_file(&path, 2).exists());
    }

    #[test]
    fn a_damaged_file_stays_until_its_readings_are_moved() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("chats.json");
        save_readings(&path, &chat(1, &["Yes"])).unwrap();
        fs::write(&path, "[{").unwrap();
        // The readings cannot go into a folder that is a file.
        let aside = folder.path().join("chat-readings.invalid");
        fs::write(&aside, "").unwrap();
        assert!(load(&path).is_err());
        assert!(path.exists() && readings_file(&path, 1).exists());
        fs::remove_file(&aside).unwrap();
        assert_eq!(load(&path), Ok(Vec::new()));
        assert!(aside.join("1.json").exists());
    }

    #[test]
    fn retelling_leaves_out_what_was_not_answered() {
        let retold = chat(1, &["A", "", "\n\n", "B"]).retold(usize::MAX, false);
        let roles: Vec<_> = retold.iter().map(|message| &message["role"]).collect();
        assert_eq!(roles, ["user", "assistant", "user", "assistant"]);
        assert_eq!(retold[3]["content"], "B");
        let long = "x".repeat(MAX_RETOLD / 2);
        let long = chat(1, &[&long, &long, &long]);
        assert_eq!(long.retold(usize::MAX, false).len(), 2);
        assert_eq!(long.retold(100, false).len(), 0);

        let mut local = chat(1, &["model answer", "local telemetry"]);
        local.turns[1].local = true;
        assert_eq!(local.retold(usize::MAX, false).len(), 2);
        assert_eq!(
            local.retold(usize::MAX, true)[3]["content"],
            "local telemetry"
        );
    }
}
