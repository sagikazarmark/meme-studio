use crate::MemeDoc;
use serde::{Deserialize, Serialize};

/// An autosaved document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    pub id: String,
    /// Milliseconds since the Unix epoch.
    pub updated: f64,
    pub doc: MemeDoc,
}

impl Draft {
    /// The first non-empty caption, for lists.
    pub fn summary(&self) -> String {
        self.doc
            .text_layers()
            .map(|l| l.text.trim())
            .find(|t| !t.is_empty())
            .unwrap_or("")
            .to_owned()
    }
}
