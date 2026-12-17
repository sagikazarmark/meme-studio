//! The meme document: everything the editor edits and autosaves.

use crate::style::Style;
use crate::{Color, MEME_DOC_VERSION, Rect};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MemeDoc {
    /// Schema version ([`MEME_DOC_VERSION`]).
    pub v: u16,
    /// Default language of the text layers (casing, line breaking).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    pub base: Base,
    #[serde(default)]
    pub canvas: Canvas,
    /// Drawn in order.
    pub layers: Vec<Layer>,
    /// Editing aids saved with the draft, never part of a render job.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guides: Vec<crate::guides::Guide>,
}

impl MemeDoc {
    pub fn new(base: Base) -> Self {
        Self {
            v: MEME_DOC_VERSION,
            lang: None,
            base,
            canvas: Canvas::default(),
            layers: Vec::new(),
            guides: Vec::new(),
        }
    }

    /// The template this document was made from, if any.
    pub fn template_id(&self) -> Option<&str> {
        match &self.base {
            Base::Template { id } => Some(id),
            Base::Upload { .. } | Base::Blank { .. } => None,
        }
    }

    /// The uploaded image this document is drawn on, if any.
    pub fn upload_id(&self) -> Option<&str> {
        match &self.base {
            Base::Upload { blob, .. } => Some(blob),
            _ => None,
        }
    }

    pub fn text_layers(&self) -> impl Iterator<Item = &TextLayer> {
        self.layers.iter().map(|l| match l {
            Layer::Text(t) => t,
        })
    }

    pub fn text_layer(&self, id: u32) -> Option<&TextLayer> {
        self.text_layers().find(|t| t.id == id)
    }

    pub fn text_layer_mut(&mut self, id: u32) -> Option<&mut TextLayer> {
        self.layers.iter_mut().find_map(|l| match l {
            Layer::Text(t) if t.id == id => Some(t),
            Layer::Text(_) => None,
        })
    }

    /// A layer id not used yet.
    pub fn next_layer_id(&self) -> u32 {
        self.text_layers().map(|t| t.id + 1).max().unwrap_or(0)
    }
}

/// What the layers are drawn on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Base {
    /// A catalog template, resolved by id (templates are never removed).
    Template { id: String },
    /// An image the user added, kept on the device (`BlobStore`), already
    /// downscaled to at most 1600 px and re-encoded without metadata.
    Upload {
        blob: String,
        /// Size in px.
        size: [u32; 2],
    },
    /// A plain colour of the given size (px).
    Blank { size: [u32; 2], color: Color },
}

/// Padding around the base image, e.g. the modern style's caption band.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Canvas {
    #[serde(default, skip_serializing_if = "Pad::is_zero")]
    pub pad: Pad,
    /// Stable even when the caption is moved or restacked. Older drafts
    /// may have top padding without a known caption layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption_layer: Option<u32>,
    #[serde(default = "white")]
    pub color: Color,
}

fn white() -> Color {
    Color::WHITE
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            pad: Pad::default(),
            caption_layer: None,
            color: Color::WHITE,
        }
    }
}

/// Padding on each side, as fractions of the base image's height.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pad {
    #[serde(default)]
    pub top: f32,
    #[serde(default)]
    pub right: f32,
    #[serde(default)]
    pub bottom: f32,
    #[serde(default)]
    pub left: f32,
}

impl Pad {
    pub fn is_zero(&self) -> bool {
        *self == Pad::default()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Layer {
    Text(TextLayer),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextLayer {
    /// Unique within the document; stable across edits.
    pub id: u32,
    /// x, y, w, h normalized to the canvas (base image plus padding).
    pub rect: Rect,
    /// Clockwise, around the box centre.
    #[serde(default)]
    pub rotation_deg: f32,
    /// Protect this caption from edits. Older drafts are unlocked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    /// Style name from the catalog's style sheet.
    pub style: String,
    #[serde(default, skip_serializing_if = "is_default_style")]
    pub overrides: Style,
    /// What goes in the box (the field's placeholder), from the template.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// Suggested length in grapheme clusters, from the template.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_chars: Option<u32>,
}

fn is_default_style(s: &Style) -> bool {
    *s == Style::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_shape() {
        let mut doc = MemeDoc::new(Base::Template { id: "drake".into() });
        doc.layers.push(Layer::Text(TextLayer {
            id: 0,
            rect: [0.5, 0.0, 0.5, 0.5],
            rotation_deg: 0.0,
            locked: false,
            text: "Hi".into(),
            lang: None,
            style: "classic".into(),
            overrides: Style::default(),
            role: Some("the rejected thing".into()),
            max_chars: Some(40),
        }));
        let json = serde_json::to_string(&doc).unwrap();
        assert_eq!(
            json,
            r##"{"v":1,"base":{"kind":"template","id":"drake"},"canvas":{"color":"#ffffff"},"layers":[{"type":"text","id":0,"rect":[0.5,0.0,0.5,0.5],"rotation_deg":0.0,"text":"Hi","style":"classic","role":"the rejected thing","max_chars":40}]}"##
        );
        assert_eq!(serde_json::from_str::<MemeDoc>(&json).unwrap(), doc);
        assert_eq!(doc.next_layer_id(), 1);
    }
}
