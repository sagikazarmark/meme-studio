//! Browser APIs used by the editor. The JS module adapts event-based APIs
//! to promises and handles browser-specific behavior.

pub mod drafts;
mod upload;

use dioxus::prelude::{
    ReadableExt, Signal, WritableExt, use_drop, use_effect, use_hook, use_signal,
};
use gloo_net::http::Request;
use serde::{Serialize, de::DeserializeOwned};
use wasm_bindgen::{Clamped, prelude::*};
use web_sys::{
    Blob, CanvasRenderingContext2d, File, HtmlCanvasElement, HtmlInputElement, ImageData,
};

pub use upload::{import_image, use_image_input};

pub fn now() -> f64 {
    js_sys::Date::now()
}

#[wasm_bindgen(module = "/js/web.js")]
extern "C" {
    #[wasm_bindgen(js_name = editedDate)]
    pub fn edited_date(updated: f64) -> String;
    #[wasm_bindgen(js_name = trackBrowsing)]
    fn track_browsing() -> web_sys::AbortController;
    #[wasm_bindgen(js_name = tabGet)]
    pub fn tab_get(key: &str) -> Option<String>;
    #[wasm_bindgen(js_name = tabSet)]
    pub fn tab_set(key: &str, value: &str);
    #[wasm_bindgen(js_name = isIosBrowser)]
    pub fn is_ios_browser() -> bool;
    #[wasm_bindgen(js_name = installViewport)]
    pub fn install_viewport();
    #[wasm_bindgen(js_name = viewportScale)]
    pub fn viewport_scale() -> f32;
    #[wasm_bindgen(js_name = scrollToField)]
    pub fn scroll_to_field(id: u32);
    #[wasm_bindgen(js_name = scrollToTools)]
    pub fn scroll_to_tools(id: u32);
    #[wasm_bindgen(js_name = registerCaptionFont)]
    pub fn register_caption_font(id: &str, bytes: &[u8]);
    #[wasm_bindgen(js_name = listenForEditorKeys)]
    pub fn listen_for_editor_keys() -> web_sys::AbortController;
    #[wasm_bindgen(js_name = finishCaption)]
    pub fn finish_caption();
    #[wasm_bindgen(js_name = showSheet)]
    pub fn show_sheet(trigger_id: &str);
    #[wasm_bindgen(js_name = closeSheet)]
    pub fn close_sheet();
    #[wasm_bindgen(js_name = registerServiceWorker)]
    pub fn register_service_worker();
    #[wasm_bindgen(catch)]
    pub fn download(name: &str, blob: &Blob) -> Result<(), JsValue>;
}

/// Restore focus and scroll once the list is ready, not on subsequent refreshes.
pub fn use_browsing(ready: impl Fn() -> bool + 'static) {
    let mut position = use_signal(|| None::<web_sys::AbortController>);
    use_effect(move || {
        if position.peek().is_none() && ready() {
            position.set(Some(track_browsing()));
        }
    });
    use_drop(move || {
        if let Some(controller) = &*position.peek() {
            controller.abort();
        }
    });
}

pub fn use_filters<T>(key: &'static str) -> (Signal<String>, Signal<T>)
where
    T: Default + Copy + Serialize + DeserializeOwned + 'static,
{
    let (text, filter) = use_hook(|| {
        tab_get(key)
            .and_then(|s| serde_json::from_str::<(String, T)>(&s).ok())
            .unwrap_or_default()
    });
    let query = use_signal(|| text);
    let kind = use_signal(|| filter);
    use_effect(move || {
        if let Ok(value) = serde_json::to_string(&(&*query.read(), kind())) {
            tab_set(key, &value);
        }
    });
    (query, kind)
}

pub fn js_error(error: JsValue) -> String {
    error
        .as_string()
        .or_else(|| {
            js_sys::Reflect::get(&error, &"message".into())
                .ok()?
                .as_string()
        })
        .unwrap_or_else(|| format!("{error:?}"))
}

pub async fn fetch_bytes(url: &str) -> Result<Vec<u8>, String> {
    let mut request = Request::get(url);
    if url.ends_with("latest.json") {
        request = request.cache(web_sys::RequestCache::NoCache);
    }
    let response = request.send().await.map_err(|e| e.to_string())?;
    if !response.ok() {
        return Err(format!("HTTP {}", response.status()));
    }
    response.binary().await.map_err(|e| e.to_string())
}

fn window() -> web_sys::Window {
    web_sys::window().expect("browser window")
}

fn document() -> web_sys::Document {
    window().document().expect("browser document")
}

pub fn hide_conflict_notice() {
    if let Some(el) = document().get_element_by_id("conflict-notice") {
        let _ = el.set_attribute("hidden", "");
    }
}

pub fn take_file(id: &str) -> Option<File> {
    let input = document()
        .get_element_by_id(id)?
        .dyn_into::<HtmlInputElement>()
        .ok()?;
    let file = input.files()?.get(0);
    input.set_value("");
    file
}

pub fn random_id() -> String {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut bytes = [0; 9];
    window()
        .crypto()
        .unwrap()
        .get_random_values_with_u8_array(&mut bytes)
        .unwrap();
    bytes
        .into_iter()
        .map(|b| CHARS[b as usize % CHARS.len()] as char)
        .collect()
}

pub fn storage_get(key: &str) -> Option<String> {
    window().local_storage().ok()??.get_item(key).ok()?
}

pub fn storage_set(key: &str, value: Option<String>) {
    if let Ok(Some(storage)) = window().local_storage() {
        let _ = match value {
            Some(value) => storage.set_item(key, &value),
            None => storage.remove_item(key),
        };
    }
}

const THEME_KEY: &str = "meme-studio-theme";

// Without an explicit choice, daisyUI follows the system, including live changes.
pub fn restore_theme() {
    if let Some(theme @ ("light" | "dark")) = storage_get(THEME_KEY).as_deref()
        && let Some(root) = document().document_element()
    {
        let _ = root.set_attribute("data-theme", theme);
    }
}

pub fn toggle_theme() {
    if let Some(root) = document().document_element()
        && let Ok(Some(style)) = window().get_computed_style(&root)
    {
        let theme = match style.get_property_value("color-scheme").as_deref() {
            Ok("dark") => "light",
            _ => "dark",
        };
        let _ = root.set_attribute("data-theme", theme);
        storage_set(THEME_KEY, Some(theme.to_owned()));
    }
}

pub fn is_online() -> bool {
    window().navigator().on_line()
}

pub fn replace_url(url: &str) {
    if let Ok(history) = window().history() {
        let _ = history.replace_state_with_url(&history.state().unwrap_or_default(), "", Some(url));
    }
}

pub fn set_title(title: &str) {
    document().set_title(title);
}

pub fn device_pixel_ratio() -> f64 {
    window().device_pixel_ratio()
}

// Focus synchronously for touch keyboards. Field scrolls after selection renders.
pub fn reveal_field(id: u32) {
    focus_without_scroll(&format!("field-{id}"));
}

pub fn focus_box(id: u32) {
    focus_without_scroll(&format!("hit-{id}"));
}

pub fn leaves_caption(event: &dioxus::prelude::FocusEvent, id: u32) -> bool {
    use dioxus::web::WebEventExt;
    let event = event.as_web_event();
    let caption = |target: Option<web_sys::EventTarget>| {
        target?
            .dyn_into::<web_sys::Element>()
            .ok()?
            .closest("[data-caption]")
            .ok()??
            .get_attribute("data-caption")?
            .parse::<u32>()
            .ok()
    };
    caption(event.target()) == Some(id) && caption(event.related_target()) != Some(id)
}

pub fn show_stage() {
    if let Ok(Some(stage)) = document().query_selector(".stage-wrap") {
        stage.scroll_into_view_with_bool(false);
    }
}

pub fn focus_without_scroll(id: &str) {
    if let Some(el) = document()
        .get_element_by_id(id)
        .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok())
    {
        let options = web_sys::FocusOptions::new();
        options.set_prevent_scroll(true);
        let _ = el.focus_with_options(&options);
    }
}

pub fn element_center(id: &str) -> [f64; 2] {
    let Some(el) = document().get_element_by_id(id) else {
        return [0.0; 2];
    };
    let r = el.get_bounding_client_rect();
    [r.left() + r.width() / 2.0, r.top() + r.height() / 2.0]
}

/// Keep receiving this pointer even beyond the image or over caption fields.
pub fn capture_guide(pointer: i32) -> Option<web_sys::DomRect> {
    let overlay = document().get_element_by_id("guide-overlay")?;
    overlay.set_pointer_capture(pointer).ok()?;
    Some(overlay.get_bounding_client_rect())
}

pub fn layer_key(id: &str) -> Option<String> {
    document().get_element_by_id(id)?.get_attribute("data-key")
}

pub fn paint_layer(id: &str, width: u32, height: u32, rgba: &[u8], key: &str) -> bool {
    let Some(el) = document().get_element_by_id(id) else {
        return false;
    };
    let canvas: HtmlCanvasElement = el.unchecked_into();
    if canvas.width() != width {
        canvas.set_width(width);
    }
    if canvas.height() != height {
        canvas.set_height(height);
    }
    if width > 0 && height > 0 {
        let Ok(Some(ctx)) = canvas.get_context("2d") else {
            return false;
        };
        let ctx: CanvasRenderingContext2d = ctx.unchecked_into();
        let Ok(data) = ImageData::new_with_u8_clamped_array_and_sh(Clamped(rgba), width, height)
        else {
            return false;
        };
        if ctx.put_image_data(&data, 0.0, 0.0).is_err() {
            return false;
        }
    }
    let _ = canvas.set_attribute("data-key", key);
    true
}
