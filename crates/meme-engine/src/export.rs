//! The export: the same document rendered at full size. The job is a plain
//! serde value, so it crosses to the codec worker as one message; the worker
//! (or a desktop build) runs [`render`] with the `export` feature.

use crate::geometry::Geometry;
use crate::layout::layer_box;
use crate::{MemeDoc, StyleSheet};
use imgpipe::overlay::TextBox;
use imgpipe::{Color, EncodeOptions, Format};
use serde::{Deserialize, Serialize};

/// One worker message, with URLs for the base image and each font by id.
#[derive(Serialize, Deserialize)]
pub struct ExportRequest {
    pub job: ExportJob,
    pub base: Option<String>,
    pub fonts: Vec<(String, String)>,
}

/// Everything needed to render and encode one meme, besides the base image
/// and the fonts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExportJob {
    /// Full-resolution composition size in px, including padding.
    pub size: [u32; 2],
    /// Downsample the finished composition so padding and text scale together.
    pub scale_percent: u8,
    /// Where the base image's top-left corner goes, px.
    pub base_at: [u32; 2],
    /// Padding colour.
    pub background: Color,
    /// The canvas aspect the preview laid out with; the export uses the same
    /// value, so lines break identically.
    pub aspect: f32,
    pub boxes: Vec<TextBox>,
    /// One output file per entry.
    pub outputs: Vec<EncodeOptions>,
}

/// Font files the job's boxes refer to.
pub fn font_ids(job: &ExportJob) -> Vec<String> {
    let mut ids: Vec<String> = job.boxes.iter().flat_map(|b| b.fonts.clone()).collect();
    ids.sort();
    ids.dedup();
    ids
}

/// JPEG for photos (templates, uploads), PNG for flat images (blank canvases).
pub fn auto_format(doc: &MemeDoc) -> Format {
    match doc.base {
        crate::Base::Template { .. } | crate::Base::Upload { .. } => Format::Jpeg,
        crate::Base::Blank { .. } => Format::Png,
    }
}

/// Quality used for JPEG exports.
pub const JPEG_QUALITY: u8 = 90;
/// Quality used for (lossy) WebP exports.
pub const WEBP_QUALITY: u8 = 85;

pub fn encode_options(format: Format) -> EncodeOptions {
    match format {
        Format::Jpeg => EncodeOptions::new(Format::Jpeg).quality(JPEG_QUALITY),
        Format::Webp => EncodeOptions::new(Format::Webp).quality(WEBP_QUALITY),
        f => EncodeOptions::new(f),
    }
}

pub fn output_size(size: [u32; 2], percent: u8) -> [u32; 2] {
    size.map(|px| ((px * u32::from(percent.clamp(1, 100)) + 50) / 100).max(1))
}

/// The export job for `doc` on a base image of `base` px.
pub fn job(
    doc: &MemeDoc,
    base: [u32; 2],
    styles: &StyleSheet,
    outputs: Vec<EncodeOptions>,
) -> Result<ExportJob, String> {
    let g = Geometry::new(base, doc.canvas.pad);
    let (size, base_at) = g.export_px();
    let boxes = doc
        .text_layers()
        .filter(|l| !l.text.trim().is_empty())
        .map(|l| layer_box(doc, l, styles))
        .collect::<Result<_, _>>()?;
    Ok(ExportJob {
        size,
        scale_percent: 100,
        base_at,
        background: Color(doc.canvas.color.0),
        aspect: g.aspect(),
        boxes,
        outputs,
    })
}

/// Composes the base image and the text at full size.
#[cfg(feature = "export")]
pub fn compose(
    job: &ExportJob,
    base: Option<&imgpipe::Rgba8>,
    fonts: &imgpipe::overlay::FontRegistry,
    renderer: &mut imgpipe::overlay::TextRenderer,
) -> Result<imgpipe::Rgba8, String> {
    let [w, h] = job.size;
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return Err(format!("export size {w}x{h} is out of range"));
    }
    let mut img = imgpipe::Rgba8::filled(w, h, job.background.0);
    let [ox, oy] = job.base_at;
    let empty = imgpipe::Rgba8::filled(0, 0, [0; 4]);
    let base = base.unwrap_or(&empty);
    for y in 0..base.height().min(h.saturating_sub(oy)) {
        for x in 0..base.width().min(w.saturating_sub(ox)) {
            let src = base.pixel(x, y);
            let px = if src[3] == 255 {
                src
            } else {
                let dst = img.pixel(ox + x, oy + y);
                let a = src[3] as u32;
                let mix = |s: u8, d: u8| ((s as u32 * a + d as u32 * (255 - a) + 127) / 255) as u8;
                [
                    mix(src[0], dst[0]),
                    mix(src[1], dst[1]),
                    mix(src[2], dst[2]),
                    255,
                ]
            };
            img.set_pixel(ox + x, oy + y, px);
        }
    }
    let laid = job
        .boxes
        .iter()
        .map(|b| {
            crate::render::layout(renderer, b, fonts, job.aspect)
                .map(|layout| (b, layout))
                .map_err(|e| e.to_string())
        })
        .collect::<Result<Vec<_>, String>>()?;
    imgpipe::overlay::draw_onto(&mut img, laid.iter().map(|(b, l)| (*b, l)), fonts, renderer)
        .map_err(|e| e.to_string())?;
    Ok(img)
}

#[cfg(feature = "export")]
#[derive(Debug)]
pub enum RenderError {
    Decode(String),
    Compose(String),
    Encode(String),
}

/// Decodes the base image (none for a blank canvas), composes and encodes
/// every requested output.
#[cfg(feature = "export")]
pub fn render(
    job: &ExportJob,
    base: Option<&[u8]>,
    fonts: &imgpipe::overlay::FontRegistry,
    renderer: &mut imgpipe::overlay::TextRenderer,
) -> Result<Vec<(Format, Vec<u8>)>, RenderError> {
    let decoded = base
        .map(|b| imgpipe::decode(b, &imgpipe::DecodeOptions::default()))
        .transpose()
        .map_err(|e| RenderError::Decode(e.to_string()))?;
    let img = compose(job, decoded.as_ref().map(|f| f.first()), fonts, renderer)
        .map_err(RenderError::Compose)?;
    let mut frames = imgpipe::Frames::still(img);
    let [width, height] = output_size(job.size, job.scale_percent);
    if [width, height] != job.size {
        let resize = imgpipe::steps::Resize {
            width: Some(width),
            height: Some(height),
            fit: imgpipe::steps::Fit::Exact,
            ..Default::default()
        };
        frames = imgpipe::Pipeline::new(vec![imgpipe::Step::Resize(resize)])
            .run(frames, &imgpipe::Ctx::new())
            .map_err(|e| RenderError::Compose(e.to_string()))?;
    }
    let encoders = imgpipe::Encoders::builtin();
    job.outputs
        .iter()
        .map(|o| {
            encoders
                .encode(&frames, o)
                .map(|bytes| (o.format, bytes))
                .map_err(|e| RenderError::Encode(e.to_string()))
        })
        .collect()
}

/// `drake-hotline-bling-when-the-code-works.jpg`: the template id and a
/// short slug of the first caption.
pub fn file_name(doc: &MemeDoc, format: Format) -> String {
    let stem = doc.template_id().unwrap_or("meme");
    let caption = doc
        .text_layers()
        .map(|l| l.text.trim())
        .find(|t| !t.is_empty())
        .unwrap_or("");
    let mut slug = String::new();
    for c in caption.chars().flat_map(fold) {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
        if slug.len() > 48 {
            break;
        }
    }
    // At most 32 characters, cut at a word boundary.
    if slug.len() > 32 {
        let cut = slug[..=32].rfind('-').unwrap_or(32);
        slug.truncate(cut);
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        format!("{stem}.{}", format.extension())
    } else {
        format!("{stem}-{slug}.{}", format.extension())
    }
}

/// Latin letters with diacritics → their base letter (for slugs and search).
pub fn fold(c: char) -> impl Iterator<Item = char> {
    let s: &str = match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'Á' | 'À' | 'Â' | 'Ä' | 'Ã' | 'Å' | 'Ā' | 'Ă' | 'Ą' => "A",
        'é' | 'è' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
        'É' | 'È' | 'Ê' | 'Ë' | 'Ē' | 'Ė' | 'Ę' | 'Ě' => "E",
        'í' | 'ì' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => "i",
        'Í' | 'Ì' | 'Î' | 'Ï' | 'Ī' | 'Į' | 'İ' => "I",
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ő' | 'ø' | 'ō' => "o",
        'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' | 'Ő' | 'Ø' | 'Ō' => "O",
        'ú' | 'ù' | 'û' | 'ü' | 'ű' | 'ū' | 'ů' | 'ų' => "u",
        'Ú' | 'Ù' | 'Û' | 'Ü' | 'Ű' | 'Ū' | 'Ů' | 'Ų' => "U",
        'ç' | 'ć' | 'č' => "c",
        'Ç' | 'Ć' | 'Č' => "C",
        'ñ' | 'ń' | 'ň' => "n",
        'Ñ' | 'Ń' | 'Ň' => "N",
        'š' | 'ś' | 'ş' | 'ș' => "s",
        'Š' | 'Ś' | 'Ş' | 'Ș' => "S",
        'ž' | 'ź' | 'ż' => "z",
        'Ž' | 'Ź' | 'Ż' => "Z",
        'ř' => "r",
        'Ř' => "R",
        'ý' | 'ÿ' => "y",
        'Ý' => "Y",
        'ł' => "l",
        'Ł' => "L",
        'ď' => "d",
        'Ď' => "D",
        'ť' | 'ț' => "t",
        'Ť' | 'Ț' => "T",
        'ğ' => "g",
        'Ğ' => "G",
        'ß' => "ss",
        _ => "",
    };
    let one = s.is_empty().then_some(c);
    one.into_iter().chain(s.chars())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Base;

    #[test]
    fn names() {
        let mut d = MemeDoc::new(Base::Template { id: "drake".into() });
        crate::edit::add_text(&mut d, "classic");
        assert_eq!(file_name(&d, Format::Jpeg), "drake.jpg");
        crate::edit::set_text(
            &mut d,
            0,
            "  Árvíztűrő tükörfúrógép!! — és még ennél is hosszabb",
        );
        assert_eq!(
            file_name(&d, Format::Png),
            "drake-arvizturo-tukorfurogep-es-meg.png"
        );
    }
}
