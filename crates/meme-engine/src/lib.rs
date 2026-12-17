//! Everything the meme app does that is not UI and not platform code:
//! documents and their edits, undo, style resolution, preview rasterizing,
//! the export job, lexical search and drafts.
//!
//! No UI framework or platform APIs. Used by the app and its export worker.

pub mod catalog;
mod color;
pub mod doc;
pub mod draft;
pub mod edit;
pub mod export;
pub mod geometry;
pub mod guides;
pub mod history;
mod layout;
pub mod render;
pub mod search;
pub mod selection;
pub mod style;

pub use catalog::JokeFormat;
pub use color::Color;
pub use doc::{Base, Canvas, Layer, MemeDoc, Pad, TextLayer};
pub use edit::from_template;
pub use geometry::Geometry;
pub use history::{Editor, Group};
pub use layout::layer_box;
pub use style::{Align, Size, Stroke, Style, StyleSheet, VAlign};

/// Current `MemeDoc` schema version.
pub const MEME_DOC_VERSION: u16 = 1;

/// x, y, w, h, normalized 0..1.
pub type Rect = [f32; 4];

/// Grapheme clusters in `s`: what `max_chars` counts.
pub fn char_count(s: &str) -> usize {
    use unicode_segmentation::UnicodeSegmentation;
    s.graphemes(true).count()
}
