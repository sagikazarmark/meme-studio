//! The preview and export use the same style and text layout.

use crate::style::ResolvedStyle;
use crate::{Align, MemeDoc, StyleSheet, TextLayer};
use imgpipe::overlay::{FontSize, HAlign, Stroke, TextBox, VAlign};

fn from_style(rect: [f32; 4], rotation_deg: f32, style: &ResolvedStyle, text: &str) -> TextBox {
    TextBox {
        rect,
        text: text.to_owned(),
        lang: None,
        fonts: style.fonts.clone(),
        size: FontSize::Fit {
            min: style.size.min,
            max: style.size.max,
        },
        fill: imgpipe::Color(style.fill.0),
        stroke: style.stroke.map(|s| Stroke {
            color: imgpipe::Color(s.color.0),
            width: s.width,
        }),
        align: match style.align {
            Align::Left => HAlign::Left,
            Align::Center => HAlign::Center,
            Align::Right => HAlign::Right,
        },
        valign: match style.valign {
            crate::VAlign::Top => VAlign::Top,
            crate::VAlign::Middle => VAlign::Middle,
            crate::VAlign::Bottom => VAlign::Bottom,
        },
        uppercase: style.uppercase,
        line_height: style.line_height,
        rotation_deg,
    }
}

/// A document's text layer (rect relative to the canvas), ready to lay out.
pub fn layer_box(doc: &MemeDoc, layer: &TextLayer, styles: &StyleSheet) -> Result<TextBox, String> {
    let style = styles.resolve(&layer.style, &layer.overrides)?;
    let mut tb = from_style(layer.rect, layer.rotation_deg, &style, &layer.text);
    tb.lang = layer.lang.clone().or_else(|| doc.lang.clone());
    Ok(tb)
}
