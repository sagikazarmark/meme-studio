//! Placement of selected caption boxes in normalized canvas coordinates.
use crate::{Layer, MemeDoc, Rect};

/// Unrotated bounds, consistent with the numeric position controls.
fn bounds(doc: &MemeDoc, ids: &[u32]) -> Option<Rect> {
    let mut boxes = doc
        .text_layers()
        .filter(|l| !l.locked && ids.contains(&l.id));
    let [x, y, w, h] = boxes.next()?.rect;
    let (mut left, mut top, mut right, mut bottom) = (x, y, x + w, y + h);
    for layer in boxes {
        let [x, y, w, h] = layer.rect;
        left = left.min(x);
        top = top.min(y);
        right = right.max(x + w);
        bottom = bottom.max(y + h);
    }
    Some([left, top, right - left, bottom - top])
}

/// Clamp one shared offset, so a group stops at the edge without bunching up.
pub fn translation(doc: &MemeDoc, ids: &[u32], delta: [f32; 2]) -> [f32; 2] {
    let Some(b) = bounds(doc, ids) else {
        return [0.0; 2];
    };
    [0, 1].map(|i| delta[i].clamp((-b[i]).min(0.0), (1.0 - b[i] - b[i + 2]).max(0.0)))
}

pub fn translate(doc: &mut MemeDoc, ids: &[u32], delta: [f32; 2]) {
    let [dx, dy] = translation(doc, ids, delta);
    for Layer::Text(layer) in &mut doc.layers {
        if !layer.locked && ids.contains(&layer.id) {
            layer.rect[0] += dx;
            layer.rect[1] += dy;
        }
    }
}

/// Align to an edge (0 or 1) or midpoint (0.5) on the chosen axis.
pub fn align(doc: &mut MemeDoc, ids: &[u32], vertical: bool, anchor: f32, canvas: bool) {
    let Some(mut target) = bounds(doc, ids) else {
        return;
    };
    if canvas {
        target = [0.0, 0.0, 1.0, 1.0];
    }
    let i = usize::from(vertical);
    for Layer::Text(layer) in &mut doc.layers {
        if !layer.locked && ids.contains(&layer.id) {
            layer.rect[i] = target[i] + (target[i + 2] - layer.rect[i + 2]) * anchor;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Editor, edit};

    #[test]
    fn move_as_one_and_align_without_touching_locked_layers() {
        let mut doc = edit::blank("");
        let b = edit::add_text(&mut doc, "classic");
        let c = edit::add_text(&mut doc, "classic");
        let ids = [0, b, c];
        doc.text_layer_mut(c).unwrap().locked = true;
        let fixed = doc.text_layer(c).unwrap().clone();
        let mut editor = Editor::new(doc.clone());
        editor.edit(None, |d| translate(d, &ids, [1.0, -1.0]));
        let a = editor.doc().text_layer(0).unwrap().rect;
        let second = editor.doc().text_layer(b).unwrap().rect;
        assert!((a[0] + a[2] - 1.0).abs() < 1e-6 && a[1] == 0.0);
        assert!((second[1] - a[1] - 0.1).abs() < 1e-6);
        editor.undo();
        assert_eq!(editor.doc(), &doc);
        align(&mut doc, &ids, true, 1.0, false);
        assert!((doc.text_layer(b).unwrap().rect[1] - 0.5).abs() < 1e-6);
        align(&mut doc, &ids, false, 0.0, true);
        assert_eq!(doc.text_layer(b).unwrap().rect[0], 0.0);
        edit::delete(&mut doc, c);
        edit::set_text(&mut doc, c, "changed");
        assert_eq!(doc.text_layer(c), Some(&fixed));
    }
}
