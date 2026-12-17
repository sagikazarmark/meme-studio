//! Named text styles shipped inside the catalog.

use crate::Color;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VAlign {
    Top,
    #[default]
    Middle,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stroke {
    pub color: Color,
    /// Visible width as a fraction of the font size.
    pub width: f32,
}

/// Font size range, as fractions of frame height.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Size {
    pub min: f32,
    pub max: f32,
}

/// One style. Every field is optional so styles can `inherit` and boxes can
/// override; [`StyleSheet::resolve`] fills the gaps.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Style {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inherit: Option<String>,
    /// Font ids, tried in order per character.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fonts: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<Color>,
    /// `Some(None)` cannot be written in TOML; a zero width means no outline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<Stroke>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uppercase: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<Size>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_height: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<Align>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valign: Option<VAlign>,
}

impl Style {
    /// `self` with every unset field taken from `base`.
    pub fn over(&self, base: &Style) -> Style {
        Style {
            inherit: None,
            fonts: self.fonts.clone().or_else(|| base.fonts.clone()),
            fill: self.fill.or(base.fill),
            stroke: self.stroke.or(base.stroke),
            uppercase: self.uppercase.or(base.uppercase),
            size: self.size.or(base.size),
            line_height: self.line_height.or(base.line_height),
            align: self.align.or(base.align),
            valign: self.valign.or(base.valign),
        }
    }
}

/// A style with every field decided.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedStyle {
    pub fonts: Vec<String>,
    pub fill: Color,
    pub stroke: Option<Stroke>,
    pub uppercase: bool,
    pub size: Size,
    pub line_height: f32,
    pub align: Align,
    pub valign: VAlign,
}

/// All named styles.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StyleSheet(pub BTreeMap<String, Style>);

impl StyleSheet {
    /// Resolves `name` (following `inherit`) with optional per-box overrides.
    pub fn resolve(&self, name: &str, overrides: &Style) -> Result<ResolvedStyle, String> {
        let mut merged = overrides.clone();
        let mut next = Some(name.to_owned());
        let mut seen = Vec::new();
        while let Some(n) = next {
            if seen.contains(&n) {
                return Err(format!("style {n:?} inherits from itself"));
            }
            let style = self
                .0
                .get(&n)
                .ok_or_else(|| format!("unknown style {n:?}"))?;
            merged = merged.over(style);
            next = style.inherit.clone();
            seen.push(n);
        }
        Ok(ResolvedStyle {
            fonts: merged
                .fonts
                .filter(|f| !f.is_empty())
                .ok_or_else(|| format!("style {name:?} has no fonts"))?,
            fill: merged.fill.unwrap_or(Color::WHITE),
            stroke: merged.stroke.filter(|s| s.width > 0.0),
            uppercase: merged.uppercase.unwrap_or(false),
            size: merged.size.unwrap_or(Size {
                min: 0.03,
                max: 0.1,
            }),
            line_height: merged.line_height.unwrap_or(1.2),
            align: merged.align.unwrap_or_default(),
            valign: merged.valign.unwrap_or_default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inherit_and_overrides() {
        let sheet: StyleSheet = toml::from_str(
            r##"
            [modern]
            fonts = ["inter-bold"]
            fill = "#111111"
            size = { min = 0.03, max = 0.07 }
            align = "left"

            [modern-light]
            inherit = "modern"
            fill = "#ffffff"
            "##,
        )
        .unwrap();
        let light = sheet.resolve("modern-light", &Style::default()).unwrap();
        assert_eq!(light.fill, Color::WHITE);
        assert_eq!(light.fonts, vec!["inter-bold".to_string()]);
        assert_eq!(light.align, Align::Left);

        let centred = sheet
            .resolve(
                "modern",
                &Style {
                    align: Some(Align::Center),
                    ..Style::default()
                },
            )
            .unwrap();
        assert_eq!(centred.align, Align::Center);
        assert!(sheet.resolve("missing", &Style::default()).is_err());
    }
}
