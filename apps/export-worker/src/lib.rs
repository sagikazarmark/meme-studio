//! One full-resolution render per worker. The browser caches the assets;
//! terminating the worker frees the renderer's entire wasm heap.

use futures_util::future::{try_join, try_join_all};
use gloo_net::http::Request;
use imgpipe::overlay::{FontRegistry, TextRenderer};
use meme_engine::export::{ExportRequest, RenderError, render};
use wasm_bindgen::prelude::*;
use web_sys::{Blob, BlobPropertyBag};

async fn fetch(url: &str) -> Result<Vec<u8>, JsError> {
    let response = Request::get(url).send().await?;
    if !response.ok() {
        return Err(JsError::new(&format!("{url}: HTTP {}", response.status())));
    }
    Ok(response.binary().await?)
}

#[wasm_bindgen]
pub async fn export_meme(request: String) -> Result<js_sys::Array, JsValue> {
    let req: ExportRequest = serde_json::from_str(&request).map_err(JsError::from)?;
    let base = async {
        match req.base {
            Some(url) => fetch(&url).await.map(Some),
            None => Ok(None),
        }
    };
    let fonts = try_join_all(req.fonts.iter().map(|(_, url)| fetch(url)));
    let (base, files) = try_join(base, fonts).await.map_err(|_| "asset")?;
    let mut fonts = FontRegistry::new();
    for ((id, _), bytes) in req.fonts.into_iter().zip(files) {
        fonts.register(id, bytes).map_err(|_| "asset")?;
    }
    let outputs = render(&req.job, base.as_deref(), &fonts, &mut TextRenderer::new()).map_err(
        |e| match e {
            RenderError::Decode(_) => "asset",
            RenderError::Compose(_) => "compose",
            RenderError::Encode(_) => "encode",
        },
    )?;
    let blobs = js_sys::Array::new();
    for (format, bytes) in outputs {
        let options = BlobPropertyBag::new();
        options.set_type(format.mime());
        let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes.as_slice()));
        let blob = Blob::new_with_u8_array_sequence_and_options(&parts, &options)?;
        blobs.push(&blob);
    }
    Ok(blobs)
}
