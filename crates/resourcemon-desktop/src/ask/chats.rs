//! Chats that are kept on this computer: questions, answers, and which readings were used, but not the readings.

use std::{fs, io, path::Path, time::SystemTime};

use resourcemon_core::milliseconds;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{provider::Tokens, seen::Seen, talk::Reading};
use crate::settings::replace;
use crate::{lang::tr, tf};

const MAX_CHATS: usize = 100;
/// Longer chats are slow and costly. A new one starts fresh.
pub const MAX_TURNS: usize = 50;
const MAX_FILE: u64 = 16 << 20;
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
    pub tokens: Tokens,
    pub requests: u32,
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
    pub fn retold(&self) -> Vec<Value> {
        let mut messages = Vec::new();
        let mut length = 0;
        for turn in self.turns.iter().rev() {
            if turn.answer.is_empty() {
                continue;
            }
            length += turn.question.len() + turn.answer.len();
            if length > MAX_RETOLD {
                break;
            }
            messages.push(json!({ "role": "assistant", "content": turn.answer }));
            messages.push(json!({ "role": "user", "content": turn.question }));
        }
        messages.reverse();
        messages
    }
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
            let kept = fs::rename(path, path.with_extension("invalid.json"));
            kept.map_err(|_| tf!("Earlier chats cannot be read: {error}", error))?;
            Ok(Vec::new())
        }
    }
}

pub fn save(path: &Path, chats: &[Chat]) -> Result<(), String> {
    let mut chats = chats.to_vec();
    loop {
        let bytes = serde_json::to_vec(&chats).map_err(|error| error.to_string())?;
        if bytes.len() as u64 > MAX_FILE && chats.pop().is_some() {
            continue;
        }
        return replace(path, &bytes).map_err(|error| tf!("Chats are not saved: {error}", error));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(id: i64, answers: &[&str]) -> Chat {
        let turn = |answer: &&str| Turn {
            question: format!("Question {id}"),
            answer: (*answer).into(),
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
    fn chats_return_without_their_readings() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("chats.json");
        assert_eq!(load(&path), Ok(Vec::new()));
        let mut chats = Vec::new();
        for id in 0..MAX_CHATS as i64 + 5 {
            keep(&mut chats, &chat(id, &["Yes"]));
        }
        keep(&mut chats, &chat(50, &["Yes", "No"]));
        save(&path, &chats).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("private.exe"));
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.len(), MAX_CHATS);
        assert_eq!((loaded[0].id, loaded[0].turns.len()), (50, 2));
        assert_eq!(loaded.iter().filter(|chat| chat.id == 50).count(), 1);
    }

    #[test]
    fn a_damaged_file_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("chats.json");
        fs::write(&path, "[{").unwrap();
        assert_eq!(load(&path), Ok(Vec::new()));
        assert!(folder.path().join("chats.invalid.json").exists());
    }

    #[test]
    fn retelling_leaves_out_what_was_not_answered() {
        let retold = chat(1, &["A", "", "B"]).retold();
        let roles: Vec<_> = retold.iter().map(|message| &message["role"]).collect();
        assert_eq!(roles, ["user", "assistant", "user", "assistant"]);
        assert_eq!(retold[3]["content"], "B");
        let long = "x".repeat(MAX_RETOLD / 2);
        assert_eq!(chat(1, &[&long, &long, &long]).retold().len(), 2);
    }
}
