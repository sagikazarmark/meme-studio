//! The export sheet owns the prepared files. Changing format cancels the
//! previous render; closing the sheet releases the files and any active worker.

use crate::base::BaseView;
use crate::components::SheetHeading;
use crate::editor::{LayerView, Renderer, caption_name, geometry};
use crate::state::{Data, use_app};
use crate::web::{self, download, js_error};
use dioxus::prelude::*;
use dioxus_icons::lucide::{Copy, Download};
use imgpipe::Format;
use meme_engine::MemeDoc;
use meme_engine::export::{
    ExportRequest, JPEG_QUALITY, WEBP_QUALITY, auto_format, encode_options, file_name, font_ids,
    job, output_size,
};
use wasm_bindgen::prelude::*;
use web_sys::{Blob, Worker, WorkerOptions, WorkerType};

#[wasm_bindgen(module = "/js/web.js")]
extern "C" {
    #[wasm_bindgen(catch)]
    async fn render(worker: &Worker, request: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = canCopy)]
    pub fn can_copy() -> bool;
    #[wasm_bindgen(catch, js_name = copyImage)]
    fn copy_image(png: &JsValue) -> Result<js_sys::Promise, JsValue>;
}

struct Codec(Worker);

impl Drop for Codec {
    fn drop(&mut self) {
        self.0.terminate();
    }
}

struct Prepared {
    settings: Options,
    name: String,
    file: Blob,
    png: Option<Blob>,
}

#[derive(Clone, Copy, PartialEq)]
struct Options {
    format: Format,
    scale: u8,
    jpeg: u8,
    webp: u8,
}

impl Options {
    fn new(format: Format) -> Self {
        Self {
            format,
            scale: 100,
            jpeg: JPEG_QUALITY,
            webp: WEBP_QUALITY,
        }
    }

    fn quality(self) -> Option<u8> {
        match self.format {
            Format::Jpeg => Some(self.jpeg),
            Format::Webp => Some(self.webp),
            _ => None,
        }
    }
}

/// Start the clipboard write during the click, even on browsers that
/// require transient user activation. ClipboardItem accepts a promised Blob.
#[component]
pub fn QuickCopy(data: Data, base: BaseView, editor: Signal<meme_engine::Editor>) -> Element {
    let mut pending = use_signal(|| false);
    let mut message = use_signal(|| None::<&'static str>);
    let mut reset = use_signal(|| None::<dioxus::dioxus_core::Task>);
    rsx! {
        button {
            id: "copy-image", class: "btn btn-primary", disabled: pending(),
            aria_label: "Copy image", title: "Copy image as PNG",
            onclick: move |_| {
                if let Some(task) = reset.take() {
                    task.cancel();
                }
                pending.set(true);
                message.set(None);
                let (data, base, doc) = (data.clone(), base.clone(), editor.peek().doc().clone());
                let png = wasm_bindgen_futures::future_to_promise(async move {
                    prepare(&data, &base, &doc, Options::new(Format::Png), false)
                        .await.map(|p| p.file.into()).map_err(JsValue::from_str)
                });
                let started = copy_image(&png);
                spawn(async move {
                    let copied = match started {
                        Ok(write) => write.await.is_ok(),
                        Err(_) => false,
                    };
                    pending.set(false);
                    message.set(Some(if copied { "Image copied" } else { "Couldn’t copy. Try Export instead." }));
                    reset.set(Some(spawn(async move {
                        gloo_timers::future::TimeoutFuture::new(if copied { 2200 } else { 5000 }).await;
                        message.set(None);
                    })));
                });
            },
            if pending() {
                span { class: "loading loading-sm", aria_hidden: "true" }
            } else {
                Copy { size: 18, "aria-hidden": "true" }
            }
            span { "Copy image" }
        }
        if let Some(text) = message() {
            div { class: "copy-feedback", role: "status", "{text}" }
        }
    }
}

const STARTUP: &str =
    "The image renderer couldn’t start. Try again, or reload the page after your draft is saved.";
const COMPOSE: &str =
    "Couldn’t render this layout. Check your image and text layers, then try again.";
const ENCODE: &str = "Couldn’t encode the image. Choose another format and try again.";

async fn prepare(
    data: &Data,
    base: &BaseView,
    doc: &MemeDoc,
    settings: Options,
    copy: bool,
) -> Result<Prepared, &'static str> {
    let format = settings.format;
    let mut output = encode_options(format);
    if let Some(q) = settings.quality() {
        output = output.quality(q);
    }
    let mut outputs = vec![output];
    if copy && format != Format::Png {
        outputs.push(encode_options(Format::Png));
    }
    let mut job = job(doc, base.size, &data.catalog.styles, outputs).map_err(|_| COMPOSE)?;
    job.scale_percent = settings.scale;
    let fonts = font_ids(&job)
        .into_iter()
        .filter_map(|id| {
            let font = data.catalog.fonts.iter().find(|f| f.id == id)?;
            Some((id, data.url(&font.file)))
        })
        .collect();
    let request = ExportRequest {
        job,
        base: base.export_url.clone(),
        fonts,
    };
    let json = serde_json::to_string(&request).map_err(|_| COMPOSE)?;
    let options = WorkerOptions::new();
    options.set_type(WorkerType::Module);
    let codec =
        Codec(Worker::new_with_options("/workers/codec.js", &options).map_err(|_| STARTUP)?);
    let files = render(&codec.0, &json)
        .await
        .map_err(|err| match js_error(err).as_str() {
            "asset" => {
                "Couldn’t load the original image or a font. Check your connection and try again."
            }
            "encode" => ENCODE,
            "compose" => COMPOSE,
            _ => STARTUP,
        })?;
    let files = js_sys::Array::from(&files);
    let file = files.get(0).dyn_into::<Blob>().map_err(|_| ENCODE)?;
    let png = files
        .iter()
        .filter_map(|v| v.dyn_into::<Blob>().ok())
        .find(|b| b.type_() == Format::Png.mime());
    Ok(Prepared {
        settings,
        name: file_name(doc, format),
        file,
        png,
    })
}

fn human_size(bytes: u64) -> String {
    if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1e6)
    } else {
        format!("{} KB", bytes.div_ceil(1000))
    }
}

fn formats() -> Vec<(Format, &'static str, &'static str)> {
    let mut formats = vec![
        (Format::Jpeg, "JPEG", "Photos and broad compatibility"),
        (Format::Png, "PNG", "Lossless, sharp text and graphics"),
    ];
    if option_env!("MEME_WEBP") == Some("true") {
        formats.push((Format::Webp, "WebP", "Compact files for the web"));
    }
    formats
}

#[component]
pub fn ExportSheet(
    data: Data,
    base: BaseView,
    doc: MemeDoc,
    views: Vec<LayerView>,
    onclose: EventHandler,
) -> Element {
    crate::drafts::use_pause_deletions();
    let mut settings = use_signal(|| Options::new(auto_format(&doc)));
    let original = geometry(&doc, base.size).export_px().0;
    let [width, height] = output_size(original, settings().scale);
    let mut toast = use_signal(|| None::<Result<String, String>>);
    let copy = use_hook(can_copy);
    let app = use_app();
    let renderer = use_context::<Renderer>();
    let aspect = geometry(&doc, base.size).aspect();
    let clipped = use_memo(use_reactive((&views,), move |(views,)| {
        let fonts = app.fonts.read();
        let Some(Some(Ok(fonts))) = &*fonts else {
            return Vec::new();
        };
        let mut renderer = renderer.0.borrow_mut();
        views
            .iter()
            .filter(|v| {
                !v.tb.text.trim().is_empty()
                    && meme_engine::render::clipped(&mut renderer, fonts, &v.tb, &v.layout, aspect)
            })
            .map(|v| v.id)
            .collect::<Vec<_>>()
    }));
    let warnings = doc
        .text_layers()
        .enumerate()
        .filter_map(|(n, layer)| {
            if layer.text.is_empty() {
                return None;
            }
            let mut messages = Vec::new();
            let cut_off = clipped.read().contains(&layer.id);
            if cut_off {
                messages.push("Part of this caption is outside the image. Move it inward or reduce the rotation.".to_owned());
            }
            if let Some(view) = views.iter().find(|v| v.id == layer.id) {
                if view.layout.overflow {
                    messages.push("The text doesn’t fit.".to_owned());
                }
                if !view.layout.missing.is_empty() {
                    let missing = view
                        .layout
                        .missing
                        .iter()
                        .map(char::to_string)
                        .collect::<Vec<_>>()
                        .join(" ");
                    messages.push(format!("These characters can’t be shown: {missing}"));
                }
            } else {
                messages.push("Couldn’t check how this text will appear.".to_owned());
            }
            (!messages.is_empty()).then(|| (layer.id, caption_name(layer, n + 1, &doc), messages.join(" "), cut_off))
        })
        .collect::<Vec<_>>();
    let close = move || {
        web::close_sheet();
        onclose.call(());
    };
    let mut prepared = use_resource(move || {
        let (data, base, doc) = (data.clone(), base.clone(), doc.clone());
        let options = settings();
        async move {
            // Coalesce slider movement before spinning up a new codec worker.
            if options.quality().is_some()
                && options.quality() != Options::new(options.format).quality()
            {
                gloo_timers::future::TimeoutFuture::new(150).await;
            }
            prepare(&data, &base, &doc, options, copy).await
        }
    });

    // Resources retain the previous value while loading. Never offer the
    // previous format for download while its replacement is pending.
    let pending = *prepared.state().read() == UseResourceState::Pending;
    let result = prepared.read();
    let ready = result.as_ref().filter(|_| !pending);
    let file = ready
        .and_then(|r| r.as_ref().ok())
        .filter(|p| p.settings == settings());
    let save = move |_| {
        if let Some(Ok(p)) = &*prepared.peek()
            && p.settings == settings()
        {
            toast.set(Some(match download(&p.name, &p.file) {
                Ok(()) => Ok("Download started.".into()),
                Err(_) => Err(
                    "Couldn’t start the download. Allow downloads for this site and try again."
                        .into(),
                ),
            }));
        }
    };
    let copy_png = move |_| {
        let result = prepared.peek();
        let Some(Ok(p)) = &*result else { return };
        if p.settings != settings() {
            return;
        }
        let Some(png) = &p.png else { return };
        // Safari requires clipboard.write inside the click, before any await.
        let started = copy_image(png);
        spawn(async move {
            let result = match started {
                Ok(promise) => promise.await,
                Err(e) => Err(e),
            };
            toast.set(Some(match result {
                Ok(_) => Ok("Copied. Paste it anywhere.".into()),
                Err(_) => Err(
                    "Couldn’t copy the image. Allow clipboard access or choose Download.".into(),
                ),
            }));
        });
    };

    rsx! {
        dialog {
            class: "sheet-backdrop", aria_labelledby: "export-title",
            onmounted: move |_| web::show_sheet("export"),
            onclick: move |_| close(),
            div {
                class: "sheet",
                onclick: move |e| e.stop_propagation(),
                SheetHeading { id: "export-title", title: "Export image", onclose: move |_| close() }
                fieldset {
                    legend { "Format" }
                    for (f, name, description) in formats() {
                        label { class: "radio",
                            input {
                                r#type: "radio", name: "format", checked: settings().format == f,
                                onchange: move |_| {
                                    toast.set(None);
                                    settings.write().format = f;
                                },
                            }
                            strong { "{name}" }
                            span { class: "muted", " {description}" }
                        }
                    }
                }
                div { class: "export-options mt-2 grid gap-2 tabular-nums",
                    label { class: "font-semibold", "Output size"
                        select {
                            id: "output-size",
                            onchange: move |e| {
                                if let Ok(scale) = e.value().parse() {
                                    toast.set(None);
                                    settings.write().scale = scale;
                                }
                            },
                            for scale in [100, 75, 50, 25] {
                                {
                                    let [w, h] = output_size(original, scale);
                                    rsx! { option { value: "{scale}", selected: settings().scale == scale,
                                        "{w} × {h} px ({scale}%)"
                                    } }
                                }
                            }
                        }
                    }
                    if let Some(q) = settings().quality() {
                        label { class: "grid min-h-11 grid-cols-[auto_1fr_3rem] items-center gap-3 font-semibold",
                            "Quality"
                            span { class: "text-right", aria_hidden: "true", "{q}%" }
                            input {
                                id: "export-quality", class: "range range-primary range-sm col-start-2 row-start-1 w-full min-w-0",
                                r#type: "range", min: "1", max: "100", value: "{q}",
                                aria_valuetext: "{q}%", aria_describedby: "quality-hint",
                                oninput: move |e| {
                                    if let Ok(value) = e.value().parse() {
                                        toast.set(None);
                                        let mut options = settings.write();
                                        match options.format {
                                            Format::Jpeg => options.jpeg = value,
                                            Format::Webp => options.webp = value,
                                            _ => {}
                                        }
                                    }
                                },
                            }
                        }
                        p { id: "quality-hint", class: "muted small", "Lower quality usually makes a smaller file." }
                    }
                }
                for (id, name, message, cut_off) in warnings {
                    div { class: "warning export-warning flex flex-wrap items-center gap-2", key: "{id}",
                        p { class: "flex-[1_1_14rem]", role: "alert", "{name}: {message}" }
                        if cut_off {
                            button {
                                onclick: move |_| {
                                    close();
                                    web::focus_box(id);
                                    web::show_stage();
                                },
                                "Reposition {name}"
                            }
                        }
                        button {
                            onclick: move |_| {
                                close();
                                web::reveal_field(id);
                            },
                            "Edit {name}"
                        }
                    }
                }
                div { class: "export-status my-1.5 text-sm/[1.5] tabular-nums", role: "status", aria_live: "polite",
                    match ready {
                        Some(Ok(p)) if p.settings == settings() => rsx! {
                            p { class: "muted", "{p.name} · {width} × {height} px · {human_size(p.file.size() as u64)}" }
                        },
                        Some(Err(message)) => rsx! {
                            p { class: "error", "{message}" }
                            button { onclick: move |_| prepared.restart(), "Try again" }
                        },
                        _ => rsx! {
                            p { class: "muted", span { class: "loading loading-sm mr-2", aria_hidden: "true" } "Preparing your meme…" }
                        },
                    }
                }
                div { class: "export-actions flex flex-wrap justify-end gap-3",
                    button { class: "primary", disabled: file.is_none(), onclick: save,
                        Download { size: 18, "aria-hidden": "true" }
                        "Download"
                    }
                    if copy {
                        button { disabled: file.is_none_or(|p| p.png.is_none()), onclick: copy_png,
                            Copy { size: 18, "aria-hidden": "true" }
                            "Copy image (PNG)"
                        }
                    }
                }
                match toast() {
                    Some(Ok(m)) => rsx! { p { class: "toast", role: "status", "{m}" } },
                    Some(Err(m)) => rsx! { p { class: "toast error", role: "alert", "{m}" } },
                    None => rsx! {},
                }
            }
        }
    }
}
