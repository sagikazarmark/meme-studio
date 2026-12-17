//! Document edits. Each is a plain function on [`MemeDoc`]; the
//! [`Editor`](crate::Editor) records undo snapshots around them.

use crate::catalog::CatalogTemplate;
use crate::geometry::Geometry;
use crate::style::Style;
use crate::{Base, Layer, MemeDoc, Pad, Rect, Size, StyleSheet, TextLayer};

/// A new document on a template: one empty text layer per box. From here on
/// the layers are independent of the template.
pub fn from_template(t: &CatalogTemplate) -> MemeDoc {
    let mut doc = MemeDoc::new(Base::Template { id: t.id.clone() });
    for (i, b) in t.boxes.iter().enumerate() {
        doc.layers.push(Layer::Text(TextLayer {
            id: i as u32,
            rect: b.rect,
            rotation_deg: b.rotation_deg,
            locked: false,
            text: String::new(),
            lang: None,
            style: b.style.clone(),
            overrides: b.overrides.clone(),
            role: Some(b.role.clone()),
            max_chars: Some(b.max_chars),
        }));
    }
    doc
}

fn text_layer(id: u32, rect: Rect, style: &str, role: Option<&str>) -> Layer {
    Layer::Text(TextLayer {
        id,
        rect,
        rotation_deg: 0.0,
        locked: false,
        text: String::new(),
        lang: None,
        style: style.to_owned(),
        overrides: Style::default(),
        role: role.map(str::to_owned),
        max_chars: None,
    })
}

/// A new document on an uploaded image: the classic top and bottom captions.
pub fn from_upload(blob: &str, size: [u32; 2], top_role: &str, bottom_role: &str) -> MemeDoc {
    let mut doc = MemeDoc::new(Base::Upload {
        blob: blob.to_owned(),
        size,
    });
    doc.layers.push(text_layer(
        0,
        [0.03, 0.02, 0.94, 0.24],
        "classic",
        Some(top_role),
    ));
    doc.layers.push(text_layer(
        1,
        [0.03, 0.74, 0.94, 0.24],
        "classic",
        Some(bottom_role),
    ));
    doc
}

/// Size of a new blank canvas, px.
pub const BLANK_SIZE: [u32; 2] = [1200, 1200];

/// A new blank (white) canvas with one dark text layer in the middle.
pub fn blank(role: &str) -> MemeDoc {
    let mut doc = MemeDoc::new(Base::Blank {
        size: BLANK_SIZE,
        color: crate::Color::WHITE,
    });
    doc.layers
        .push(text_layer(0, [0.06, 0.3, 0.88, 0.4], "modern", Some(role)));
    doc
}

/// The base image's size in px: the template's (from the catalog), or the
/// one recorded in the document.
pub fn base_size(doc: &MemeDoc, template: Option<&CatalogTemplate>) -> Option<[u32; 2]> {
    match &doc.base {
        Base::Template { .. } => template.map(|t| t.size),
        Base::Upload { size, .. } | Base::Blank { size, .. } => Some(*size),
    }
}

/// Fills every layer with the template's example captions (layers in
/// template order, as [`from_template`] made them).
pub fn fill_example(doc: &mut MemeDoc, captions: &[String]) {
    for (i, caption) in captions.iter().enumerate() {
        set_text(doc, i as u32, caption);
    }
}

fn clamp_rect(r: Rect) -> Rect {
    let w = r[2].clamp(0.02, 1.0);
    let h = r[3].clamp(0.02, 1.0);
    [r[0].clamp(0.0, 1.0 - w), r[1].clamp(0.0, 1.0 - h), w, h]
}

/// Moves a layer's rect, keeping it on the canvas.
pub fn set_rect(doc: &mut MemeDoc, id: u32, rect: Rect, rotation_deg: f32) {
    if let Some(l) = doc.text_layer_mut(id).filter(|l| !l.locked) {
        l.rect = clamp_rect(rect);
        l.rotation_deg = normalize_angle(rotation_deg);
    }
}

/// Into -180..180, with near-zero snapped to zero.
pub fn normalize_angle(deg: f32) -> f32 {
    let mut d = deg % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d < -180.0 {
        d += 360.0;
    }
    if d.abs() < 0.01 { 0.0 } else { d }
}

pub fn set_text(doc: &mut MemeDoc, id: u32, text: &str) {
    if let Some(l) = doc.text_layer_mut(id).filter(|l| !l.locked) {
        l.text = text.to_owned();
    }
}

/// Adds a centred text layer in `style` and returns its id.
pub fn add_text(doc: &mut MemeDoc, style: &str) -> u32 {
    let id = doc.next_layer_id();
    doc.layers.push(Layer::Text(TextLayer {
        id,
        rect: [0.1, 0.4, 0.8, 0.2],
        rotation_deg: 0.0,
        locked: false,
        text: String::new(),
        lang: None,
        style: style.to_owned(),
        overrides: Style::default(),
        role: None,
        max_chars: None,
    }));
    id
}

/// Offset the copy down and right, or back into the canvas at an edge.
pub fn duplicate(doc: &mut MemeDoc, id: u32) -> Option<u32> {
    let pos = position(doc, id)?;
    let new_id = doc.next_layer_id();
    let Layer::Text(mut copy) = doc.layers[pos].clone();
    copy.id = new_id;
    copy.locked = false;
    for axis in 0..2 {
        let room = 1.0 - copy.rect[axis + 2] - copy.rect[axis];
        copy.rect[axis] += if room >= 0.03 || room >= copy.rect[axis] {
            0.03
        } else {
            -0.03
        };
    }
    copy.rect = clamp_rect(copy.rect);
    doc.layers.insert(pos + 1, Layer::Text(copy));
    Some(new_id)
}

pub fn delete(doc: &mut MemeDoc, id: u32) {
    if doc.text_layer(id).is_some_and(|l| l.locked) {
        return;
    }
    if doc.canvas.caption_layer == Some(id) {
        doc.canvas.caption_layer = None;
    }
    doc.layers.retain(|l| match l {
        Layer::Text(t) => t.id != id,
    });
}

fn position(doc: &MemeDoc, id: u32) -> Option<usize> {
    doc.layers.iter().position(|l| match l {
        Layer::Text(t) => t.id == id,
    })
}

/// Moves a layer one step up (`forward`, drawn later) or down the stack.
pub fn restack(doc: &mut MemeDoc, id: u32, forward: bool) {
    if doc.text_layer(id).is_some_and(|l| l.locked) {
        return;
    }
    let Some(pos) = position(doc, id) else { return };
    let other = if forward {
        pos + 1
    } else {
        pos.wrapping_sub(1)
    };
    if other < doc.layers.len() {
        doc.layers.swap(pos, other);
    }
}

/// "Make box bigger": grows the box by 15% on each side, within the canvas.
pub fn grow(doc: &mut MemeDoc, id: u32) {
    if let Some(l) = doc.text_layer_mut(id).filter(|l| !l.locked) {
        let [x, y, w, h] = l.rect;
        let (dw, dh) = (w * 0.15, h * 0.15);
        let mut r = [x - dw, y - dh, w + 2.0 * dw, h + 2.0 * dh];
        // Stay on the canvas by shrinking where it would leave it.
        if r[0] < 0.0 {
            r[2] += r[0];
            r[0] = 0.0;
        }
        if r[1] < 0.0 {
            r[3] += r[1];
            r[1] = 0.0;
        }
        r[2] = r[2].min(1.0 - r[0]);
        r[3] = r[3].min(1.0 - r[1]);
        l.rect = r;
    }
}

/// The style's own size range, before the layer's overrides.
pub fn style_size(styles: &StyleSheet, style: &str) -> Option<Size> {
    styles
        .resolve(style, &Style::default())
        .ok()
        .map(|s| s.size)
}

fn current_size(styles: &StyleSheet, l: &TextLayer) -> Option<Size> {
    styles.resolve(&l.style, &l.overrides).ok().map(|s| s.size)
}

/// Smallest font size allowed, as a fraction of frame height.
pub const MIN_TEXT_SIZE: f32 = 0.012;

/// The overflow shortcut lowers the minimum by 40% until it hits the floor.
pub fn smaller_minimum(min: f32) -> Option<f32> {
    (min > MIN_TEXT_SIZE).then(|| (min * 0.6).max(MIN_TEXT_SIZE))
}

/// Set the lower limit for auto-fit without changing the maximum.
pub fn set_min_text_size(doc: &mut MemeDoc, styles: &StyleSheet, id: u32, min: f32) {
    let Some(l) = doc.text_layer_mut(id).filter(|l| !l.locked) else {
        return;
    };
    let Some(size) = current_size(styles, l) else {
        return;
    };
    l.overrides.size = Some(Size {
        min: min.max(MIN_TEXT_SIZE).min(size.max),
        max: size.max,
    });
}

/// The text-size slider's value: the layer's maximum size relative to its style's.
pub fn size_scale(doc: &MemeDoc, styles: &StyleSheet, id: u32) -> f32 {
    let Some(l) = doc.text_layer(id) else {
        return 1.0;
    };
    match (style_size(styles, &l.style), current_size(styles, l)) {
        (Some(base), Some(cur)) if base.max > 0.0 => cur.max / base.max,
        _ => 1.0,
    }
}

/// Moves the style's maximum size by `scale`, keeping auto-fit.
pub fn set_size_scale(doc: &mut MemeDoc, styles: &StyleSheet, id: u32, scale: f32) {
    let Some(l) = doc.text_layer_mut(id).filter(|l| !l.locked) else {
        return;
    };
    let (Some(base), Some(cur)) = (style_size(styles, &l.style), current_size(styles, l)) else {
        return;
    };
    let max = (base.max * scale).clamp(MIN_TEXT_SIZE, 0.5);
    l.overrides.size = Some(Size {
        min: cur.min.min(max),
        max,
    });
}

/// Caption band height, in base-image heights.
pub const CAPTION_BAR: f32 = 0.3;

/// "Add caption bar": white padding above the image with a modern text layer
/// in it. Returns the new layer's id.
pub fn add_caption_bar(doc: &mut MemeDoc, base: [u32; 2]) -> u32 {
    let before = Geometry::new(base, doc.canvas.pad);
    let after = Geometry::new(
        base,
        Pad {
            top: before.pad.top.max(CAPTION_BAR),
            ..before.pad
        },
    );
    set_pad(doc, base, after.pad);
    let band = after.pad.top / after.units().1;
    let id = doc.next_layer_id();
    doc.canvas.caption_layer = Some(id);
    doc.layers.push(Layer::Text(TextLayer {
        id,
        rect: [0.04, band * 0.08, 0.92, band * 0.84],
        rotation_deg: 0.0,
        locked: false,
        text: String::new(),
        lang: None,
        style: "modern".into(),
        overrides: Style::default(),
        role: None,
        max_chars: None,
    }));
    id
}

/// Remove the band and its own layer in a single edit. Keep unrelated
/// layers (including copies dragged into the band) on the smaller canvas.
pub fn remove_caption_bar(doc: &mut MemeDoc, base: [u32; 2]) {
    if doc.canvas.pad.top == 0.0
        || doc
            .canvas
            .caption_layer
            .and_then(|id| doc.text_layer(id))
            .is_some_and(|l| l.locked)
    {
        return;
    }
    if let Some(id) = doc.canvas.caption_layer.take()
        && doc.layers.len() > 1
    {
        delete(doc, id);
    }
    let mut pad = doc.canvas.pad;
    pad.top = 0.0;
    set_pad(doc, base, pad);
    for Layer::Text(t) in &mut doc.layers {
        let height = t.rect[3].min(1.0);
        t.rect[1] = t.rect[1].clamp(0.0, 1.0 - height);
        t.rect[3] = height;
    }
}

/// Changes the padding, keeping every layer where it is on the base image.
pub fn set_pad(doc: &mut MemeDoc, base: [u32; 2], pad: Pad) {
    let from = Geometry::new(base, doc.canvas.pad);
    let to = Geometry::new(base, pad);
    for l in &mut doc.layers {
        let Layer::Text(t) = l;
        t.rect = from.remap(t.rect, &to);
    }
    for guide in &mut doc.guides {
        let pos = guide.position;
        guide.position = from.remap([pos, pos, 0.0, 0.0], &to)[guide.axis.index()].clamp(0.0, 1.0);
    }
    doc.canvas.pad = pad;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn styles() -> StyleSheet {
        toml::from_str(
            r##"
            [classic]
            fonts = ["anton"]
            size = { min = 0.04, max = 0.1 }
            [modern]
            fonts = ["inter"]
            size = { min = 0.03, max = 0.07 }
            "##,
        )
        .unwrap()
    }

    fn doc() -> MemeDoc {
        let mut d = MemeDoc::new(Base::Template { id: "t".into() });
        add_text(&mut d, "classic");
        d
    }

    #[test]
    fn size_slider_and_smaller_text() {
        let s = styles();
        let mut d = doc();
        assert_eq!(size_scale(&d, &s, 0), 1.0);
        set_size_scale(&mut d, &s, 0, 1.5);
        assert!((size_scale(&d, &s, 0) - 1.5).abs() < 1e-5);
        let min = smaller_minimum(0.04).unwrap();
        set_min_text_size(&mut d, &s, 0, min);
        let size = d.text_layer(0).unwrap().overrides.size.unwrap();
        assert!((size.min - 0.024).abs() < 1e-6 && (size.max - 0.15).abs() < 1e-6);
        set_min_text_size(&mut d, &s, 0, 0.2);
        let size = d.text_layer(0).unwrap().overrides.size.unwrap();
        assert_eq!(size.min, size.max);
        set_min_text_size(&mut d, &s, 0, 0.0);
        let size = d.text_layer(0).unwrap().overrides.size.unwrap();
        assert_eq!(size.min, MIN_TEXT_SIZE);
        assert_eq!(smaller_minimum(size.min), None);
        set_min_text_size(&mut d, &s, 0, 0.04);
        // Shrinking below the minimum pulls the minimum down with it.
        set_size_scale(&mut d, &s, 0, 0.1);
        let size = d.text_layer(0).unwrap().overrides.size.unwrap();
        assert!(size.min <= size.max);
    }

    #[test]
    fn layer_commands() {
        let mut d = doc();
        let copy = duplicate(&mut d, 0).unwrap();
        assert_eq!(copy, 1);
        assert_eq!(d.layers.len(), 2);
        restack(&mut d, 0, true);
        assert_eq!(d.text_layers().map(|t| t.id).collect::<Vec<_>>(), [1, 0]);
        restack(&mut d, 0, true); // already on top
        assert_eq!(d.text_layers().map(|t| t.id).collect::<Vec<_>>(), [1, 0]);
        grow(&mut d, 1);
        let r = d.text_layer(1).unwrap().rect;
        assert!(r[0] >= 0.0 && r[0] + r[2] <= 1.0001 && r[1] + r[3] <= 1.0001);
        delete(&mut d, 1);
        assert_eq!(d.layers.len(), 1);
    }

    #[test]
    fn duplicate_at_bottom_edge_moves_inward() {
        let mut d = doc();
        set_rect(&mut d, 0, [0.0, 0.8, 1.0, 0.2], 0.0);
        let copy = duplicate(&mut d, 0).unwrap();
        let [x, y, w, h] = d.text_layer(copy).unwrap().rect;
        assert!((0.0..0.8).contains(&y));
        assert_eq!([x, w, h], [0.0, 1.0, 0.2]);
    }

    #[test]
    fn caption_bar_keeps_boxes_on_the_image() {
        let mut d = doc();
        let before = d.text_layer(0).unwrap().rect;
        let id = add_caption_bar(&mut d, [800, 800]);
        assert_eq!(d.canvas.pad.top, CAPTION_BAR);
        let g = Geometry::new([800, 800], d.canvas.pad);
        let base = g.base_rect();
        let after = d.text_layer(0).unwrap().rect;
        assert!((after[1] - (base[1] + before[1] * base[3])).abs() < 1e-6);
        // The new layer sits inside the band.
        let bar = d.text_layer(id).unwrap().rect;
        assert!(bar[1] + bar[3] <= base[1] + 1e-6);
        let copy = duplicate(&mut d, id).unwrap();
        restack(&mut d, id, false);
        remove_caption_bar(&mut d, [800, 800]);
        assert!(d.canvas.pad.is_zero());
        assert!(d.text_layer(id).is_none());
        assert!(d.text_layer(copy).unwrap().rect[1] >= 0.0);
        for (a, b) in before.into_iter().zip(d.text_layer(0).unwrap().rect) {
            assert!((a - b).abs() < 1e-6);
        }
    }

    #[test]
    fn removing_orphaned_padding_keeps_reused_layer_id() {
        let mut d = doc();
        let id = add_caption_bar(&mut d, [600, 800]);
        delete(&mut d, id);
        assert_eq!(add_text(&mut d, "classic"), id);
        remove_caption_bar(&mut d, [600, 800]);
        assert!(d.canvas.pad.is_zero());
        assert!(d.text_layer(id).is_some());
    }

    #[test]
    fn angles() {
        assert_eq!(normalize_angle(370.0), 10.0);
        assert_eq!(normalize_angle(-190.0), 170.0);
        assert_eq!(normalize_angle(0.001), 0.0);
    }
}
