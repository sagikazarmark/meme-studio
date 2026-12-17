//! `/`: upload or blank canvas, search, format chips and the popular grid.

use crate::components::button::{Button, ButtonColor};
use crate::components::{SearchField, SheetHeading};
use crate::drafts::DraftList;
use crate::state::Data;
use crate::{APP_NAME, Route, WithCatalog, web};
use dioxus::prelude::*;
use dioxus_icons::lucide::{
    ChevronDown, FolderOpen, ImageUp, Info, Settings, SlidersHorizontal, Square, X,
};
use meme_engine::JokeFormat;
use meme_engine::catalog::CatalogTemplate;

const SHOW_RECENT_DRAFTS: bool = false;

fn format_label(f: JokeFormat) -> &'static str {
    match f {
        JokeFormat::Preference => "Pick one",
        JokeFormat::Escalation => "Escalating",
        JokeFormat::Choice => "Tough choice",
        JokeFormat::Labeling => "Labels",
        JokeFormat::Reaction => "Reactions",
        JokeFormat::Dialogue => "Dialogue",
        JokeFormat::Statement => "Statements",
        JokeFormat::TopBottom => "Top & bottom",
        JokeFormat::Contrast => "Contrast",
    }
}

#[component]
pub fn Picker() -> Element {
    use_effect(|| web::set_title(APP_NAME));
    let settings = crate::use_settings_route();
    rsx! {
        header { class: "bar",
            h1 { crate::components::Brand {} }
            Link { id: "drafts-link", class: "btn btn-ghost", to: Route::Drafts {}, title: "Drafts", aria_label: "Drafts",
                FolderOpen { size: 19, "aria-hidden": "true" }
                span { "Drafts" }
            }
            crate::ThemeToggle {}
            Link {
                id: "settings",
                class: "btn btn-ghost btn-square",
                to: settings,
                aria_label: "Settings",
                title: "Settings",
                Settings { size: 20, "aria-hidden": "true" }
            }
        }
        WithCatalog { child: move |data: Data| rsx! { PickerBody { data } } }
    }
}

#[component]
fn PickerBody(data: Data) -> Element {
    let (mut query, mut chip) = web::use_filters::<Option<JokeFormat>>("home-filters");
    // When enabled, the recent row restores the page after its cards load.
    web::use_browsing(|| !SHOW_RECENT_DRAFTS);
    let mut info = use_signal(|| None::<String>);
    let mut expanded = use_signal(|| false);

    let q = query();
    let mut listed: Vec<&CatalogTemplate> = if q.trim().is_empty() {
        data.catalog
            .templates
            .iter()
            .filter(|t| !t.hidden)
            .collect()
    } else {
        data.index
            .search(&q)
            .into_iter()
            .map(|i| &data.catalog.templates[i])
            .collect()
    };
    let total = listed.len();
    if let Some(format) = chip() {
        listed.retain(|t| t.format == format);
    }
    let count = listed.len();
    let selected = chip().map_or("All", format_label);
    let mut formats: Vec<JokeFormat> = data
        .catalog
        .templates
        .iter()
        .filter(|t| !t.hidden)
        .map(|t| t.format)
        .collect();
    formats.sort();
    formats.dedup();
    let info_template = info().and_then(|id| data.template(&id).cloned());

    rsx! {
        main { class: "page",
            Create {}
            if SHOW_RECENT_DRAFTS {
                DraftList { data: data.clone(), recent: true }
            }
            div { class: "template-heading flex flex-wrap items-center gap-4 max-[56rem]:justify-between max-[56rem]:gap-x-2 max-[56rem]:gap-y-3",
                h2 {
                    if q.trim().is_empty() { "Popular templates" } else { "Matching templates" }
                }
                span { class: "muted small tabular-nums min-[56rem]:mr-auto", role: "status", aria_atomic: "true",
                    if count == 1 { "1 template" } else { "{count} templates" }
                    if chip().is_some() { span { " in {selected}" } }
                }
                div { class: "flex basis-104 gap-3 max-[56rem]:flex-[1_0_100%]",
                    SearchField {
                        id: "search", label: "Search templates",
                        placeholder: "Search templates", query,
                    }
                    Button {
                        id: "format-toggle", class: "format-toggle btn-outline",
                        aria_label: "Format: {selected}", title: "Format: {selected}",
                        aria_controls: "formats", aria_expanded: expanded(),
                        onclick: move |_| expanded.toggle(),
                        SlidersHorizontal { size: 18, "aria-hidden": "true" }
                        span { "Format" }
                        ChevronDown { size: 16, "aria-hidden": "true" }
                    }
                }
            }
            div { class: "flex flex-wrap gap-2 pt-4.5", id: "formats", role: "group", aria_label: "Filter templates by format",
                button {
                    id: "format-all",
                    class: if chip().is_none() { "chip on" } else { "chip" },
                    aria_pressed: chip().is_none(),
                    onclick: move |_| chip.set(None),
                    "All"
                }
                for f in formats {
                    button {
                        id: "format-{f:?}",
                        class: if chip() == Some(f) { "chip on" } else { "chip" },
                        aria_pressed: chip() == Some(f),
                        onclick: move |_| chip.set(if chip() == Some(f) { None } else { Some(f) }),
                        "{format_label(f)}"
                    }
                }
            }
            if listed.is_empty() {
                div { class: "empty-search flex flex-col items-center px-2 py-6 text-center wrap-anywhere", role: "status",
                    if total > 0 {
                        p { "No matches for “{q}” in {selected}." }
                        p { class: "muted", "Remove the format filter to see matches in other formats." }
                    } else {
                        p { "No templates match “{q}”." }
                        p { class: "muted", "Try another word or reset the filters to see all templates." }
                    }
                    div { class: "mt-4 flex flex-wrap justify-center gap-3",
                        if total > 0 {
                            Button {
                                id: "show-all-formats",
                                color: ButtonColor::Primary,
                                onclick: move |_| {
                                    chip.set(None);
                                    web::focus_without_scroll("search");
                                },
                                "Show all formats"
                            }
                        } else {
                            UploadLabel {}
                        }
                        button {
                            onclick: move |_| {
                                query.set(String::new());
                                chip.set(None);
                                web::focus_without_scroll("search");
                            },
                            "Reset filters"
                        }
                    }
                }
            }
            ul { class: "template-grid grid list-none m-0 mt-4.5 p-0 md:mt-6",
                for t in listed {
                    li { key: "{t.id}", class: "tile grid grid-cols-1 grid-rows-[auto_1fr] gap-y-1.5 min-w-0",
                        Link {
                            id: "template-{t.id}",
                            class: "grid grid-rows-subgrid col-start-1 row-start-1 row-span-2",
                            to: Route::Edit { slug: t.id.clone(), draft: String::new(), from: String::new() },
                            span { class: "thumbnail w-full aspect-6/5",
                                img {
                                    class: "absolute inset-0 size-full object-contain",
                                    src: data.url(&t.images.thumb),
                                    alt: "",
                                    loading: "lazy",
                                    decoding: "async",
                                }
                            }
                            span { class: "name self-center py-2 pr-11 pl-0.5 text-sm leading-5 font-semibold wrap-anywhere",
                                "{t.name}"
                            }
                        }
                        Button {
                            id: "about-{t.id}",
                            class: "info btn-ghost btn-square col-start-1 row-start-2 justify-self-end self-center",
                            aria_label: "About {t.name}",
                            aria_haspopup: "dialog",
                            title: "What {t.name} means and when to use it",
                            onclick: {
                                let id = t.id.clone();
                                move |_| info.set(Some(id.clone()))
                            },
                            Info { size: 17, "aria-hidden": "true" }
                        }
                    }
                }
            }
        }
        if let Some(t) = info_template {
            TemplateInfo { data: data.clone(), template: t, onclose: move |_| info.set(None) }
        }
    }
}

fn upload_error(kind: &str) -> String {
    match kind {
        "gif" => "GIFs aren’t supported yet. Upload a PNG or JPEG.".into(),
        "heic" => {
            "This browser can’t open HEIC photos. Use Safari, or convert the photo to JPEG.".into()
        }
        "broken" => "That image couldn’t be opened. It may be damaged.".into(),
        "too_large" => "That image is too large (over 50 MB).".into(),
        "not_image" => "That file isn’t an image.".into(),
        "storage" => "Couldn’t save a new draft. Allow site storage and free up space on this device, then try again.".into(),
        _ => "Couldn’t open this image. Try another PNG or JPEG.".into(),
    }
}

#[component]
fn UploadLabel() -> Element {
    rsx! {
        label { class: "btn btn-primary", r#for: "upload",
            ImageUp { size: 18, "aria-hidden": "true" }
            "Upload your own"
        }
    }
}

/// "Upload your own" (also paste and drop anywhere on the page) and "Blank canvas".
#[component]
fn Create() -> Element {
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    let create = use_callback(move |file: Option<web_sys::File>| {
        if busy() {
            return;
        }
        busy.set(true);
        error.set(None);
        spawn(async move {
            let result = web::drafts::create(file).await;
            busy.set(false);
            match result {
                Ok(draft) => {
                    navigator().push(Route::EditNew {
                        draft,
                        from: String::new(),
                    });
                }
                Err(kind) => error.set(Some(kind)),
            }
        });
    });
    web::use_image_input(use_callback(move |file| create.call(Some(file))));

    let message = error().as_deref().map(upload_error);
    rsx! {
        div { class: "create mb-6 flex flex-wrap items-center gap-x-2.5 gap-y-4 pb-6 md:mb-7 md:gap-3 md:pb-8",
            div { class: "create-intro flex-auto basis-full md:basis-80",
                h2 { "Create a meme" }
                p { class: "muted small",
                    "Paste or drop an image here. "
                    span { id: "image-privacy", "Your images stay in this browser." }
                }
            }
            input {
                r#type: "file",
                id: "upload",
                class: "sr-only",
                aria_label: "Upload your own image",
                aria_describedby: "image-privacy",
                accept: "image/*",
                disabled: busy(),
                onchange: move |_| {
                    if let Some(file) = web::take_file("upload") {
                        create.call(Some(file));
                    }
                },
            }
            UploadLabel {}
            Button {
                id: "blank",
                class: "btn-outline",
                disabled: busy(),
                onclick: move |_| create.call(None),
                Square { size: 18, "aria-hidden": "true" }
                "Blank canvas"
            }
            if busy() {
                span { class: "muted small basis-full", role: "status",
                    span { class: "loading loading-sm mr-2", aria_hidden: "true" }
                    "Preparing your image…"
                }
            }
        }
        if let Some(m) = message {
            div { class: "banner error", role: "alert",
                span { "{m}" }
                Button { class: "btn-ghost btn-square", aria_label: "Close", onclick: move |_| error.set(None),
                    X { size: 18, "aria-hidden": "true" }
                }
            }
        }
    }
}

#[component]
pub fn TemplateInfo(data: Data, template: CatalogTemplate, onclose: EventHandler) -> Element {
    crate::drafts::use_pause_deletions();
    let t = template;
    let trigger = format!("about-{}", t.id);
    let close = move || {
        web::close_sheet();
        onclose.call(());
    };
    rsx! {
        dialog {
            class: "sheet-backdrop",
            aria_labelledby: "info-title",
            onmounted: move |_| web::show_sheet(&trigger),
            onclick: move |_| close(),
            div {
                class: "sheet",
                onclick: move |e| e.stop_propagation(),
                SheetHeading { id: "info-title", title: "{t.name}", onclose: move |_| close() }
                img { class: "info-image max-h-50 object-contain", src: data.url(&t.images.thumb), alt: "{t.name}" }
                h3 { "What it means" }
                p { "{t.meaning}" }
                h3 { "When to use it" }
                p { "{t.when_to_use}" }
                if !t.examples.is_empty() {
                    h3 { "Examples" }
                    ul { class: "m-0 pl-4.5",
                        for ex in t.examples.iter() {
                            li { "{ex.captions.join(\" / \")}" }
                        }
                    }
                }
                if let Some(kym) = t.links.know_your_meme.clone() {
                    p {
                        a { href: "{kym}", target: "_blank", rel: "noopener", "More on Know Your Meme" }
                    }
                }
                div { class: "mt-4 flex flex-wrap justify-end gap-3",
                    Link {
                        class: "button primary flex-1",
                        to: Route::Edit { slug: t.id.clone(), draft: String::new(), from: String::new() },
                        "Use this template"
                    }
                }
            }
        }
    }
}
