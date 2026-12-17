//! The preview (per-layer region rasters composited by the browser) and the
//! export (the full document at master size) must show the same layout.

use imgpipe::overlay::{FontRegistry, TextRenderer, draw_onto};
use imgpipe::{Format, Rgba8};
use meme_engine::export::{compose, encode_options, job};
use meme_engine::guides::{Axis, Guide};
use meme_engine::render::{canvas_width, clipped, rasterize, region};
use meme_engine::{Base, MemeDoc, StyleSheet};
use meme_engine::{Geometry, edit, layer_box, render};

fn fonts() -> FontRegistry {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/fonts");
    let mut f = FontRegistry::new();
    for id in ["anton", "oswald-bold", "inter-bold"] {
        f.register(id, std::fs::read(format!("{dir}/{id}.ttf")).unwrap())
            .unwrap();
    }
    f
}

fn styles() -> StyleSheet {
    toml::from_str(include_str!("fixtures/styles.toml")).unwrap()
}

const BASE: [u32; 2] = [800, 600];
const BASE_COLOR: [u8; 4] = [90, 120, 160, 255];

/// Two classic captions, a rotated label and a caption bar with modern text.
fn doc() -> MemeDoc {
    let mut d = MemeDoc::new(Base::Template { id: "t".into() });
    let top = edit::add_text(&mut d, "classic");
    edit::set_rect(&mut d, top, [0.03, 0.02, 0.94, 0.25], 0.0);
    edit::set_text(&mut d, top, "When the export matches the preview");
    let bottom = edit::add_text(&mut d, "classic");
    edit::set_rect(&mut d, bottom, [0.03, 0.73, 0.94, 0.25], 0.0);
    edit::set_text(&mut d, bottom, "Árvíztűrő tükörfúrógép");
    let label = edit::add_text(&mut d, "classic-label");
    edit::set_rect(&mut d, label, [0.35, 0.4, 0.3, 0.15], -18.0);
    edit::set_text(&mut d, label, "rotated label");
    let bar = edit::add_caption_bar(&mut d, BASE);
    edit::set_text(
        &mut d,
        bar,
        "Me explaining why the caption bar needs two lines of text",
    );
    d
}

/// Straight-alpha `src` over opaque `dst`.
fn over(dst: [u8; 4], src: [u8; 4]) -> [u8; 4] {
    let a = src[3] as u32;
    let mix = |s: u8, d: u8| ((s as u32 * a + d as u32 * (255 - a) + 127) / 255) as u8;
    [
        mix(src[0], dst[0]),
        mix(src[1], dst[1]),
        mix(src[2], dst[2]),
        255,
    ]
}

#[test]
fn clipping_checks_rotated_ink_not_empty_box_corners() {
    let fonts = fonts();
    let styles = styles();
    let mut renderer = TextRenderer::new();
    let mut d = edit::blank("");
    let aspect = 1.5;
    for (text, angle, cut) in [
        ("Wide caption", 0.0, false),
        ("Wide caption", 45.0, true),
        ("Wide caption", -45.0, true),
        ("I", 45.0, false),
    ] {
        edit::set_text(&mut d, 0, text);
        edit::set_rect(&mut d, 0, [0.05, 0.01, 0.9, 0.16], angle);
        let tb = layer_box(&d, d.text_layer(0).unwrap(), &styles).unwrap();
        let layout = render::layout(&mut renderer, &tb, &fonts, aspect).unwrap();
        assert!(!layout.overflow);
        assert_eq!(
            clipped(&mut renderer, &fonts, &tb, &layout, aspect),
            cut,
            "{text}: {angle}"
        );
    }
}

#[test]
fn custom_guides_round_trip_in_drafts_but_never_enter_export_jobs() {
    let mut doc = doc();
    let styles = styles();
    let before = job(&doc, BASE, &styles, vec![]).unwrap();
    doc.guides.push(Guide {
        axis: Axis::Vertical,
        position: 0.35,
    });
    let json = serde_json::to_string(&doc).unwrap();
    let restored: MemeDoc = serde_json::from_str(&json).unwrap();
    assert_eq!(restored.guides, doc.guides);
    assert_eq!(job(&restored, BASE, &styles, vec![]).unwrap(), before);
}

#[test]
fn hard_breaks_leave_no_missing_glyphs_in_preview_or_export() {
    let fonts = fonts();
    let mut renderer = TextRenderer::new();
    let mut doc = edit::blank("");
    edit::set_rect(&mut doc, 0, [0.1, 0.1, 0.8, 0.8], 0.0);
    edit::set_text(&mut doc, 0, "Test\nTest\r\n\nTest");
    let job = job(&doc, BASE, &styles(), vec![]).unwrap();
    let tb = &job.boxes[0];
    let layout = render::layout(&mut renderer, tb, &fonts, job.aspect).unwrap();
    assert_eq!(layout.break_signature(), [4, 4, 0, 4]);
    assert!(layout.missing.is_empty());

    // The exported pixels must match the clean preview, including the blank line.
    let mut expected = Rgba8::filled(BASE[0], BASE[1], job.background.0);
    draw_onto(&mut expected, [(tb, &layout)], &fonts, &mut renderer).unwrap();
    let export = compose(&job, None, &fonts, &mut renderer).unwrap();
    assert!(expected.data() == export.data());

    let mut unsupported = tb.clone();
    unsupported.text = "A\u{10ffff}\nB".into();
    let layout = render::layout(&mut renderer, &unsupported, &fonts, job.aspect).unwrap();
    assert_eq!(layout.missing, ['\u{10ffff}']);
    assert_eq!(layout.break_signature(), [2, 1]);
    assert_eq!(layout.lines[0].glyphs[1].glyph, 0);
}

#[test]
fn preview_equals_export() {
    let fonts = fonts();
    let styles = styles();
    let d = doc();
    let g = Geometry::new(BASE, d.canvas.pad);
    let aspect = g.aspect();
    let mut renderer = TextRenderer::new();

    // Export at full size: 800 x 780.
    let job = job(&d, BASE, &styles, vec![encode_options(Format::Png)]).unwrap();
    assert_eq!(job.size, [800, 780]);
    let base = Rgba8::filled(BASE[0], BASE[1], BASE_COLOR);
    let export = compose(&job, Some(&base), &fonts, &mut renderer).unwrap();

    // Preview at exactly half size, composited the way the browser does.
    let h = 390;
    let w = canvas_width(aspect, h);
    assert_eq!(w, 400);
    let mut preview = Rgba8::filled(w, h, [255, 255, 255, 255]);
    let [bx, by, bw, bh] = g.base_rect();
    for y in (by * h as f32).round() as u32..((by + bh) * h as f32).round() as u32 {
        for x in (bx * w as f32).round() as u32..((bx + bw) * w as f32).round() as u32 {
            preview.set_pixel(x, y, BASE_COLOR);
        }
    }
    for l in d.text_layers() {
        let tb = layer_box(&d, l, &styles).unwrap();
        let layout = render::layout(&mut renderer, &tb, &fonts, aspect).unwrap();
        assert!(!layout.overflow, "{:?} overflows", l.text);
        let px = rasterize(&mut renderer, &fonts, &tb, &layout, aspect, h).unwrap();
        let r = px.rect;
        for y in 0..r.height {
            for x in 0..r.width {
                let i = ((y * r.width + x) * 4) as usize;
                let src: [u8; 4] = px.rgba[i..i + 4].try_into().unwrap();
                let dst = preview.pixel(r.x + x, r.y + y);
                preview.set_pixel(r.x + x, r.y + y, over(dst, src));
            }
        }
    }

    // Export box-downscaled 2:1 (sRGB average, as coverage AA blends).
    let mut total = 0u64;
    let mut worst = 0u8;
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 3];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let p = export.pixel(2 * x + dx, 2 * y + dy);
                for c in 0..3 {
                    sum[c] += p[c] as u32;
                }
            }
            let p = preview.pixel(x, y);
            for c in 0..3 {
                let e = ((sum[c] + 2) / 4) as u8;
                let diff = e.abs_diff(p[c]);
                total += diff as u64;
                worst = worst.max(diff);
            }
        }
    }
    let mean = total as f64 / (w * h * 3) as f64;
    assert!(mean < 1.0, "mean difference {mean:.3} (worst {worst})");
}

#[test]
fn regions_contain_every_drawn_pixel() {
    let fonts = fonts();
    let styles = styles();
    let d = doc();
    let aspect = Geometry::new(BASE, d.canvas.pad).aspect();
    let mut renderer = TextRenderer::new();
    for h in [390, 780, 1333] {
        let w = canvas_width(aspect, h);
        for l in d.text_layers() {
            let tb = layer_box(&d, l, &styles).unwrap();
            let layout = render::layout(&mut renderer, &tb, &fonts, aspect).unwrap();
            let r = region(&tb, &layout, aspect, h).unwrap();
            let mut full = imgpipe::Rgba8::new(w, h);
            draw_onto(
                &mut full,
                [(&tb, &layout)],
                &fonts,
                &mut TextRenderer::new(),
            )
            .unwrap();
            let data = full.data();
            for y in 0..h {
                for x in 0..w {
                    let inside = x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
                    let a = data[((y * w + x) * 4 + 3) as usize];
                    assert!(
                        inside || a == 0,
                        "{:?} at {h}px: pixel ({x}, {y}) is outside {r:?}",
                        l.text
                    );
                }
            }
        }
    }
}

#[test]
fn layout_is_resolution_independent() {
    let fonts = fonts();
    let styles = styles();
    let d = doc();
    let aspect = Geometry::new(BASE, d.canvas.pad).aspect();
    let mut renderer = TextRenderer::new();
    for l in d.text_layers() {
        let tb = layer_box(&d, l, &styles).unwrap();
        // The export lays out with the job's aspect, which is the preview's.
        let job = job(&d, BASE, &styles, vec![]).unwrap();
        assert_eq!(job.aspect, aspect);
        let a = render::layout(&mut renderer, &tb, &fonts, aspect).unwrap();
        let b = render::layout(&mut renderer, &tb, &fonts, job.aspect).unwrap();
        assert_eq!(a.break_signature(), b.break_signature());
        assert_eq!(a.size, b.size);
    }
}

#[test]
fn blank_canvas_exports_without_a_base_image() {
    let fonts = fonts();
    let styles = styles();
    let mut d = edit::blank("the text");
    edit::set_text(&mut d, 0, "Plain text on white");
    let size = edit::base_size(&d, None).unwrap();
    let job = job(&d, size, &styles, vec![encode_options(Format::Png)]).unwrap();
    let mut renderer = TextRenderer::new();
    let img = compose(&job, None, &fonts, &mut renderer).unwrap();
    assert_eq!([img.width(), img.height()], edit::BLANK_SIZE);
    // White background, dark text somewhere in the middle band.
    assert_eq!(img.pixel(5, 5), [255, 255, 255, 255]);
    let dark = (0..img.width())
        .flat_map(|x| (300..900).map(move |y| (x, y)))
        .filter(|&(x, y)| img.pixel(x, y)[0] < 64)
        .count();
    assert!(dark > 1000, "{dark} dark pixels");
}

#[test]
fn uploads_keep_their_size_and_get_two_captions() {
    let d = edit::from_upload("b1", [1600, 900], "top", "bottom");
    assert_eq!(edit::base_size(&d, None), Some([1600, 900]));
    assert_eq!(d.upload_id(), Some("b1"));
    assert_eq!(d.text_layers().count(), 2);
    let json = serde_json::to_string(&d.base).unwrap();
    assert_eq!(json, r#"{"kind":"upload","blob":"b1","size":[1600,900]}"#);
}
