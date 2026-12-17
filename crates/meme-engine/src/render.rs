//! Preview rasterizing: each text layer is drawn into a pixmap that covers
//! only its own region, so a keystroke re-rasterizes one small area. Thin
//! names over [`imgpipe::overlay`]'s incremental drawing.

use imgpipe::overlay::{FontRegistry, TextBox, TextError, TextLayout, TextRenderer};

/// A pixel rectangle on the canvas.
pub use imgpipe::overlay::PixelRect as Region;
/// One rasterized layer: straight-alpha RGBA for its `rect`, ready for `ImageData`.
pub use imgpipe::overlay::RasterizedText as LayerPixels;
/// Canvas width in px for a canvas `height` px tall.
pub use imgpipe::overlay::frame_width as canvas_width;

/// Lay out captions identically for the editor, draft thumbnails and export.
pub fn layout(
    renderer: &mut TextRenderer,
    tb: &TextBox,
    fonts: &FontRegistry,
    aspect: f32,
) -> Result<TextLayout, TextError> {
    let mut layout = renderer.layout(tb, fonts, aspect)?;
    // imgpipe 0.2 breaks lines correctly but also places .notdef (glyph 0)
    // for the break characters. Keep the baselines, including blank lines.
    const HARD_BREAKS: [char; 7] = ['\n', '\r', '\x0b', '\x0c', '\u{85}', '\u{2028}', '\u{2029}'];
    if tb.text.contains(HARD_BREAKS) {
        for line in &mut layout.lines {
            let Some(first) = line.glyphs.first() else {
                continue;
            };
            // Width excludes trailing whitespace. Keep actual unsupported
            // characters inside it, allowing for rounding in pen positions.
            let end = first.x + line.width - 0.01;
            line.glyphs
                .retain(|g| g.glyph != 0 || (!layout.missing.is_empty() && g.x < end));
        }
    }
    Ok(layout)
}

/// The pixels a layer's text can touch, on a canvas `height` px tall.
/// `None` when there is nothing to draw.
pub fn region(tb: &TextBox, layout: &TextLayout, aspect: f32, height: u32) -> Option<Region> {
    layout.pixel_bounds(tb, aspect, height)
}

/// Check ink, not the corners of the (often mostly empty) rotated text box.
/// imgpipe clamps pixel_bounds to the frame, so give edge layers a gutter and
/// look for nontransparent pixels there. Keep the original line breaks and
/// glyph positions: fitting a second time could pick a different font size.
pub fn clipped(
    renderer: &mut TextRenderer,
    fonts: &FontRegistry,
    tb: &TextBox,
    layout: &TextLayout,
    aspect: f32,
) -> bool {
    if !aspect.is_finite() || !(0.0..=8192.0).contains(&aspect) {
        return false;
    }
    let height = (1024.0 / aspect.max(1.0)).round().max(1.0) as u32;
    let width = canvas_width(aspect, height);
    if let Some(r) = region(tb, layout, aspect, height)
        && r.x > 0
        && r.y > 0
        && r.x + r.width < width
        && r.y + r.height < height
    {
        return false;
    }

    // The layout coordinate system is 1000 units high. A square gutter
    // accommodates even a quarter turn on a panoramic canvas.
    let pad = width.max(height);
    let padded_h = height + 2 * pad;
    let scale = height as f32 / padded_h as f32;
    let shift = pad as f32 / padded_h as f32;
    let padded_aspect = aspect * scale + 2.0 * shift;
    let [x, y, w, h] = tb.rect;
    let mut frame = tb.clone();
    frame.text.clear();
    frame.rect = [
        (x * aspect * scale + shift) / padded_aspect,
        y * scale + shift,
        w * aspect * scale / padded_aspect,
        h * scale,
    ];
    let Ok(mut padded) = renderer.layout(&frame, fonts, padded_aspect) else {
        return false;
    };
    padded.size = layout.size * scale;
    padded.lines.clone_from(&layout.lines);
    for line in &mut padded.lines {
        line.width *= scale;
        line.baseline = line.baseline * scale + shift * 1000.0;
        for glyph in &mut line.glyphs {
            glyph.x = glyph.x * scale + shift * 1000.0;
        }
    }
    let Some(px) = rasterize(renderer, fonts, &frame, &padded, padded_aspect, padded_h) else {
        return false;
    };
    let r = px.rect;
    px.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .any(|(i, pixel)| {
            if pixel[3] == 0 {
                return false;
            }
            let x = r.x + i as u32 % r.width;
            let y = r.y + i as u32 / r.width;
            x < pad || y < pad || x >= pad + width || y >= pad + height
        })
}

/// Rasterizes one laid-out layer for a canvas `height` px tall.
pub fn rasterize(
    renderer: &mut TextRenderer,
    fonts: &FontRegistry,
    tb: &TextBox,
    layout: &TextLayout,
    aspect: f32,
    height: u32,
) -> Option<LayerPixels> {
    renderer.rasterize(tb, layout, fonts, aspect, height)
}
