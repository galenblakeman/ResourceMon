//! A bounded record of what happened on a turn. It carries no request bodies or tool arguments.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::lang::tr;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Completion {
    #[default]
    Answered,
    Empty,
    ProviderError,
    ParserError,
    Refused,
    CutOff,
    ReadLimit,
}

impl Completion {
    pub fn note(self) -> Option<&'static str> {
        Some(match self {
            Self::Answered => return None,
            Self::Empty => tr("The model gave no answer. Try again, or another model."),
            Self::ProviderError => tr("The model provider could not complete the request."),
            Self::ParserError => tr("The model returned a reply ResourceMon could not read."),
            Self::Refused => super::talk::REFUSED,
            Self::CutOff => tr("The answer was too long and is cut off."),
            Self::ReadLimit => tr(
                "The answer is not finished, because it needed more readings than one question may use.",
            ),
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Diagnostics {
    pub completion: Completion,
    pub rejected: u8,
    pub unavailable: u8,
    /// Numbers of the answer that are in no reading, and cannot be worked out from them.
    pub unchecked: Vec<String>,
    /// Such numbers of a first answer, which the model then corrected.
    pub corrected: Vec<String>,
    /// What the readings give for the totals, shares and values that `unchecked` got wrong.
    pub results: Vec<String>,
}

impl Diagnostics {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    pub fn rejected(&mut self) {
        self.rejected = self.rejected.saturating_add(1);
    }

    pub fn read(&mut self, reading: Option<&str>) {
        let available = reading
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
            .is_some_and(|value| {
                !value.is_null()
                    && value.get("sample") != Some(&Value::Null)
                    && value.get("measurement") != Some(&Value::Null)
                    && value["observations"].as_u64() != Some(0)
                    && value["coverage_percent"].as_f64() != Some(0.0)
            });
        if !available {
            self.unavailable = self.unavailable.saturating_add(1);
        }
    }
}
