use super::js_error;
use dioxus::prelude::*;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use web_sys::{AbortController, Blob, File};

#[wasm_bindgen(module = "/js/web.js")]
extern "C" {
    #[wasm_bindgen(js_name = listenForImages)]
    fn listen_for_images(take: &Closure<dyn Fn(File)>) -> AbortController;
    #[wasm_bindgen(catch, js_name = imageSize)]
    async fn image_size(file: &Blob) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = encodeImage)]
    async fn encode_image(
        file: &File,
        w: u32,
        h: u32,
        check_alpha: bool,
    ) -> Result<JsValue, JsValue>;
}

/// Paste and drop use the same Rust callback as the file picker, and only
/// listen while the picker is mounted.
pub fn use_image_input(import: Callback<File>) {
    dioxus::dioxus_core::use_hook_with_cleanup(
        || {
            let take = Rc::new(Closure::<dyn Fn(File)>::new(move |file| import.call(file)));
            (listen_for_images(&take), take)
        },
        |(controller, _)| controller.abort(),
    );
}

pub struct Imported {
    pub blob: Blob,
    pub size: [u32; 2],
}

pub(super) async fn dimensions(blob: &Blob) -> Result<[u32; 2], String> {
    let size = js_sys::Array::from(&image_size(blob).await.map_err(js_error)?);
    let w = size.get(0).as_f64().ok_or("broken")? as u32;
    let h = size.get(1).as_f64().ok_or("broken")? as u32;
    if w == 0 || h == 0 {
        return Err("broken".into());
    }
    Ok([w, h])
}

pub async fn import_image(file: File) -> Result<Imported, String> {
    let mime = file.type_().to_ascii_lowercase();
    let name = file.name().to_ascii_lowercase();
    let ext = name.rsplit_once('.').map_or("", |(_, ext)| ext);
    let heic = mime.contains("heic") || mime.contains("heif") || matches!(ext, "heic" | "heif");
    if mime == "image/gif" || ext == "gif" {
        return Err("gif".into());
    }
    if !mime.starts_with("image/")
        && !heic
        && !matches!(ext, "png" | "jpg" | "jpeg" | "webp" | "avif" | "bmp")
    {
        return Err("not_image".into());
    }
    if file.size() > 50_000_000.0 {
        return Err("too_large".into());
    }

    let failure = if heic { "heic" } else { "broken" };
    let [w, h] = dimensions(&file).await.map_err(|_| failure)?.map(f64::from);
    let scale = (1600.0 / w.max(h)).min(1.0);
    let width = (w * scale).round().max(1.0) as u32;
    let height = (h * scale).round().max(1.0) as u32;
    let check_alpha = matches!(mime.as_str(), "image/png" | "image/webp");
    let blob = encode_image(&file, width, height, check_alpha)
        .await
        .map_err(|_| failure)?
        .dyn_into::<Blob>()
        .map_err(|_| "broken")?;
    Ok(Imported {
        blob,
        size: [width, height],
    })
}
