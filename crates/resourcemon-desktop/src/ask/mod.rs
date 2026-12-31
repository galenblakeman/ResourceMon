//! Ask AI: a panel that answers questions about this computer with a model that the user chose. The model reads through
//! the tools of the MCP server, so it gets the same readings, limits and privacy as other agents. See ADR 0009.

mod chats;
mod diagnostics;
mod direct;
#[cfg(test)]
mod eval;
mod evidence;
mod keys;
mod local;
#[cfg(test)]
mod numbers;
mod page;
mod panel;
mod provider;
mod seen;
mod suggestions;
mod talk;
mod text;
mod tools;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use page::AskPage;
pub use panel::{Around, AskPanel, Asked, MAX_WIDTH, MIN_WIDTH, describe};
pub use provider::Provider;

/// Whether the model may read this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Data {
    Off,
    /// The user sees readings before they leave the computer.
    #[default]
    Review,
    Auto,
}

/// How to reach a provider.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Connection {
    /// Only for programs on this computer. Empty means the usual one.
    pub address: String,
    pub model: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ask {
    pub on: bool,
    pub provider: Provider,
    /// The width of the panel.
    pub width: f32,
    /// Whether answers tell what they cost.
    pub show_tokens: bool,
    pub data: BTreeMap<Provider, Data>,
    pub connections: BTreeMap<Provider, Connection>,
}

impl Default for Ask {
    fn default() -> Self {
        Self {
            on: false,
            provider: Provider::Claude,
            width: 400.0,
            show_tokens: true,
            data: BTreeMap::new(),
            connections: BTreeMap::new(),
        }
    }
}

impl Ask {
    /// Readings for a program on this computer stay here, so there is nothing to review.
    pub fn data(&self) -> Data {
        match self.data.get(&self.provider).copied().unwrap_or_default() {
            Data::Review if !self.provider.is_cloud() => Data::Auto,
            data => data,
        }
    }

    /// The chosen connection, with the usual address and model where the user gave none.
    pub fn connection(&self) -> Connection {
        let mut connection = self
            .connections
            .get(&self.provider)
            .cloned()
            .unwrap_or_default();
        if self.provider.is_cloud() || connection.address.trim().is_empty() {
            connection.address = self.provider.address().into();
        }
        if connection.model.is_empty() {
            connection.model = self.provider.model().into();
        }
        connection
    }

    pub fn sanitized(mut self) -> Self {
        self.width = if self.width.is_finite() {
            self.width.clamp(panel::MIN_WIDTH, panel::MAX_WIDTH)
        } else {
            Self::default().width
        };
        for connection in self.connections.values_mut() {
            if !provider::is_model(&connection.model) {
                connection.model.clear();
            }
            connection
                .address
                .truncate(connection.address.floor_char_boundary(200));
        }
        self
    }
}
