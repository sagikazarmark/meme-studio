//! The built catalog the app loads (`dist/catalog/`).

use crate::{Rect, Style, StyleSheet};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Supported wire format. Content-only releases change `version` instead.
pub const SCHEMA_VERSION: u32 = 1;

/// `latest.json`: the only file that is not cached as immutable.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Latest {
    pub schema_version: u32,
    pub version: String,
    /// File names, relative to the catalog base URL.
    pub catalog: String,
}

impl Latest {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(format!(
                "unsupported catalog schema {}",
                self.schema_version
            ));
        }
        if self.version.is_empty()
            || !self
                .version
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
            || self.catalog != format!("catalog.{}.json", self.version)
        {
            return Err("invalid catalog release name".into());
        }
        Ok(())
    }
}

/// Image files of one template, relative to the catalog base URL.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Images {
    pub master: String,
    pub editor: String,
    pub thumb: String,
    pub card: String,
}

/// App-facing fields of a template.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CatalogTemplate {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    pub format: JokeFormat,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    pub popularity: u32,
    pub meaning: String,
    pub when_to_use: String,
    pub size: [u32; 2],
    pub boxes: Vec<BoxSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<Example>,
    pub links: Links,
    pub images: Images,
    /// Retired: resolvable by id, hidden from the picker.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

/// A web font the styles refer to: a static, Latin-only instance.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CatalogFont {
    pub id: String,
    /// Relative to the catalog base URL.
    pub file: String,
    /// SPDX id, e.g. `OFL-1.1`.
    pub licence: String,
    /// The licence text, shipped next to the font as the licence requires.
    pub licence_file: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Catalog {
    pub schema_version: u32,
    pub version: String,
    pub styles: StyleSheet,
    pub fonts: Vec<CatalogFont>,
    pub templates: Vec<CatalogTemplate>,
}

impl Catalog {
    pub fn validate(&self, latest: &Latest) -> Result<(), String> {
        latest.validate()?;
        if self.schema_version != latest.schema_version || self.version != latest.version {
            return Err("catalog version mismatch".into());
        }
        let fonts: BTreeSet<_> = self.fonts.iter().map(|font| &font.id).collect();
        if fonts.len() != self.fonts.len() {
            return Err("duplicate font ID".into());
        }
        let check_style = |name: &str, overrides: &Style| {
            for id in self.styles.resolve(name, overrides)?.fonts {
                if !fonts.contains(&id) {
                    return Err(format!("unknown font {id:?} in style {name:?}"));
                }
            }
            Ok(())
        };
        // Uploads and blank canvases use these even if no template does.
        for name in ["classic", "modern"]
            .into_iter()
            .chain(self.styles.0.keys().map(String::as_str))
        {
            check_style(name, &Style::default())?;
        }
        if self.templates.is_empty() {
            return Err("empty catalog".into());
        }
        let mut ids = BTreeSet::new();
        for template in &self.templates {
            if template.id.is_empty() || !ids.insert(&template.id) || template.size.contains(&0) {
                return Err(format!("invalid or duplicate template {:?}", template.id));
            }
            for b in &template.boxes {
                check_style(&b.style, &b.overrides)?;
            }
        }
        Ok(())
    }

    pub fn template(&self, id: &str) -> Option<&CatalogTemplate> {
        self.templates.iter().find(|t| t.id == id)
    }
}

/// The joke shape used by the picker chips.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JokeFormat {
    Preference,
    Escalation,
    Choice,
    Labeling,
    Reaction,
    Dialogue,
    Statement,
    TopBottom,
    Contrast,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoxSpec {
    /// What goes in the box, e.g. "the rejected thing". Doubles as the
    /// editor's placeholder.
    pub role: String,
    /// x, y, w, h normalized to the base image (not a padded canvas).
    pub rect: Rect,
    /// Clockwise, around the box centre.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rotation_deg: f32,
    /// Counted in grapheme clusters.
    pub max_chars: u32,
    pub style: String,
    /// Per-box overrides of the style (fill, align, uppercase, ...).
    #[serde(default, skip_serializing_if = "is_default_style")]
    pub overrides: Style,
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}
fn is_default_style(s: &Style) -> bool {
    *s == Style::default()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Example {
    /// One caption per box.
    pub captions: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Links {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub know_your_meme: Option<String>,
}
