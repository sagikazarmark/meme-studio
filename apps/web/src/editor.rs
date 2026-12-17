//! `/t/:slug` and `/new`: the editor. One text field per layer beside or below the canvas; the
//! canvas itself is in `stage.rs`, the export sheet in `export_sheet.rs`.

use crate::base::{BaseView, OpenError};
use crate::components::button::Button;
use crate::components::kbd::Kbd;
use crate::export_sheet::{ExportSheet, QuickCopy, can_copy};
use crate::guides::{GuideMenu, use_guide_settings};
use crate::selection::SelectionTools;
use crate::stage::Stage;
use crate::state::{Data, use_app};
use crate::web::drafts::SaveState;
use crate::{APP_NAME, Loading, MissingPage, Route, WithCatalog, web};
use dioxus::prelude::*;
use dioxus_icons::lucide::{
    ArrowLeft, ArrowRight, BringToFront, Copy, Download, ExternalLink, Keyboard,
    LaptopMinimalCheck, Move, PanelTop, Plus, Redo2, SendToBack, SlidersHorizontal, Trash2,
    TriangleAlert, Undo2,
};
use imgpipe::overlay::{FontRegistry, TextBox, TextLayout, TextRenderer};
use meme_engine::draft::Draft;
use meme_engine::{Editor, Geometry, Group, char_count, edit, from_template, layer_box};
use meme_engine::{MemeDoc, TextLayer};
use std::cell::RefCell;
use std::rc::Rc;

/// The editor's text renderer (caches shaping and outlines across keystrokes).
#[derive(Clone)]
pub struct Renderer(pub Rc<RefCell<TextRenderer>>);

/// One text layer, laid out (resolution-independent).
#[derive(Clone, Debug, PartialEq)]
pub struct LayerView {
    pub id: u32,
    pub tb: TextBox,
    pub layout: TextLayout,
}

impl LayerView {
    pub fn layout(
        doc: &MemeDoc,
        layer: &TextLayer,
        data: &Data,
        aspect: f32,
        fonts: &FontRegistry,
        renderer: &mut TextRenderer,
    ) -> Option<Self> {
        let tb = layer_box(doc, layer, &data.catalog.styles).ok()?;
        let layout = meme_engine::render::layout(renderer, &tb, fonts, aspect).ok()?;
        Some(Self {
            id: layer.id,
            tb,
            layout,
        })
    }
}

fn origin(from: &str) -> Route {
    if from == "drafts" {
        Route::Drafts {}
    } else {
        Route::Picker {}
    }
}

#[component]
pub fn Edit(slug: String, draft: String, from: String) -> Element {
    rsx! {
        WithCatalog {
            child: move |data: Data| {
                let Some(t) = data.template(&slug) else {
                    return rsx! { TemplateNotFound { slug: slug.clone(), back: origin(&from) } };
                };
                if draft.is_empty() {
                    let base = BaseView::template(&data, t);
                    return rsx! { EditorView { key: "{slug}", data, base, initial: None, back: origin(&from) } };
                }
                rsx! {
                    EditorLoader { key: "{slug}/{draft}", data, slug: Some(slug.clone()), draft: draft.clone(), back: origin(&from) }
                }
            },
        }
    }
}

#[component]
fn TemplateNotFound(slug: String, back: Route) -> Element {
    if matches!(back, Route::Drafts {}) {
        return rsx! {
            main { class: "center notice",
                h1 { "This template isn’t available" }
                Link { to: back, "Back to drafts" }
            }
        };
    }
    rsx! { MissingPage { message: "There is no template called “{slug}”." } }
}

/// `/new?draft=`: an upload or a blank canvas, always opened from a draft.
#[component]
pub fn EditNew(draft: String, from: String) -> Element {
    rsx! {
        WithCatalog {
            child: move |data: Data| rsx! {
                EditorLoader { key: "{draft}", data, slug: None, draft: draft.clone(), back: origin(&from) }
            },
        }
    }
}

#[component]
fn EditorLoader(data: Data, slug: Option<String>, draft: String, back: Route) -> Element {
    let settings = crate::use_settings_route();
    let mut loaded = use_resource({
        let (slug, data) = (slug.clone(), data.clone());
        move || {
            let (draft, slug, data) = (draft.clone(), slug.clone(), data.clone());
            async move {
                let d = web::drafts::get(&draft).await?;
                if slug.is_some() && d.doc.template_id() != slug.as_deref() {
                    return Err(OpenError::WrongTemplate);
                }
                let base = BaseView::resolve(&data, &d.doc).await?;
                Ok((d, base))
            }
        }
    });
    if *loaded.state().read() == UseResourceState::Pending {
        return rsx! { Loading {} };
    }
    let read = loaded.read();
    match &*read {
        None => rsx! { Loading {} },
        Some(Ok((d, base))) => rsx! {
            EditorView { data, base: base.clone(), initial: Some(d.clone()), back }
        },
        Some(Err(error)) => {
            let message = match error {
                OpenError::Storage => {
                    "Browser storage is unavailable. Allow site data in your browser and try again."
                }
                OpenError::MissingDraft => {
                    "Draft not found here. Try the original browser or import a backup."
                }
                OpenError::MissingUpload => {
                    "This draft’s image is missing from this browser. Import a backup that includes the image."
                }
                OpenError::WrongTemplate => {
                    "This draft belongs to a different template. Open it from Drafts."
                }
                OpenError::InvalidDraft => {
                    "The saved draft is damaged or uses an unsupported format. Try importing a backup."
                }
                OpenError::UnknownTemplate(id) => {
                    return rsx! { TemplateNotFound { slug: id.clone(), back } };
                }
            };
            rsx! {
                main { class: "center notice",
                    h1 { "Couldn’t open this draft" }
                    p { role: "alert", "{message}" }
                    if *error == OpenError::Storage {
                        button { class: "primary", onclick: move |_| loaded.restart(), "Try again" }
                    } else if let Some(slug) = slug {
                        Link { class: "button", to: Route::Edit { slug, draft: String::new(), from: String::new() }, "Start a new meme" }
                    }
                    if matches!(back, Route::Drafts {}) {
                        Link { to: back, "Back to drafts" }
                    } else {
                        Link { to: back, "Back to templates" }
                    }
                    Link { to: settings, "Draft backups" }
                }
            }
        }
    }
}

fn fonts_ready(app: &crate::state::AppState) -> Option<Rc<FontRegistry>> {
    match &*app.fonts.read() {
        Some(Some(Ok(f))) => Some(f.clone()),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Preview {
    Normal,
    Original,
    Unavailable,
}

#[component]
fn EditorView(data: Data, base: BaseView, initial: Option<Draft>, back: Route) -> Element {
    let app = use_app();
    let renderer = use_context_provider(|| Renderer(Rc::new(RefCell::new(TextRenderer::new()))));

    let mut editor = use_signal({
        let (initial, template) = (initial.clone(), base.template.clone());
        move || {
            Editor::new(match (initial, template) {
                (Some(d), _) => d.doc,
                (None, Some(t)) => from_template(&t),
                (None, None) => edit::blank(""),
            })
        }
    });
    let (save_state, retry_save) = web::drafts::use_autosave(editor, initial.as_ref());
    let guides = use_guide_settings();
    let mut selected = use_signal(|| None::<u32>);
    let mut selection = use_signal(|| None::<Vec<u32>>);
    let selecting = selection.read().is_some();
    use_effect(move || {
        if let Some(mut ids) = selection() {
            let ed = editor.read();
            let count = ids.len();
            ids.retain(|&id| ed.doc().text_layer(id).is_some_and(|l| !l.locked));
            if count != ids.len() {
                selection.set(Some(ids));
            }
        }
    });
    let mut advanced = use_signal(|| None::<u32>);
    use_effect(move || {
        if let Some(id) = advanced() {
            web::scroll_to_tools(id);
        }
    });
    let copy = use_hook(can_copy);
    let mut focused = use_signal(|| None::<u32>);
    let mut new_field = use_signal(|| None::<u32>);
    use_effect(move || {
        if let Some(id) = new_field() {
            web::reveal_field(id);
            new_field.set(None);
        }
    });
    dioxus::dioxus_core::use_hook_with_cleanup(web::listen_for_editor_keys, |events| {
        events.abort()
    });
    let mut exporting = use_signal(|| false);
    let mut preview = use_signal(|| Preview::Normal);
    let can_fallback = base.export_url.is_some() && base.export_url != base.preview_url;

    {
        let name = base.name.clone();
        use_effect(move || web::set_title(&format!("{name} · {APP_NAME}")));
    }

    // Layout of every layer; ~0.1 ms each, redone only when the document,
    // the fonts or the catalog change.
    let views = use_memo({
        let (data, size, renderer) = (data.clone(), base.size, renderer.clone());
        move || {
            let Some(fonts) = fonts_ready(&app) else {
                return Vec::new();
            };
            let ed = editor.read();
            let doc = ed.doc();
            let aspect = Geometry::new(size, doc.canvas.pad).aspect();
            let mut r = renderer.0.borrow_mut();
            doc.text_layers()
                .filter_map(|l| LayerView::layout(doc, l, &data, aspect, &fonts, &mut r))
                .collect::<Vec<_>>()
        }
    });

    let ed = editor.read();
    let doc = ed.doc().clone();
    let (can_undo, can_redo) = (ed.can_undo(), ed.can_redo());
    drop(ed);
    let fonts_error = matches!(&*app.fonts.read(), Some(Some(Err(_))));
    let layers: Vec<TextLayer> = doc.text_layers().cloned().collect();
    let base_px = base.size;
    let ([width, height], _) = geometry(&doc, base_px).export_px();
    let example = base
        .template
        .as_ref()
        .filter(|t| {
            t.boxes.iter().enumerate().all(|(i, b)| {
                doc.text_layer(i as u32)
                    .is_some_and(|l| l.role.as_ref() == Some(&b.role))
            })
        })
        .and_then(|t| t.examples.first())
        .map(|e| e.captions.clone());
    let replacing = example.as_ref().is_some_and(|captions| {
        layers
            .iter()
            .any(|l| !l.text.is_empty() && (l.id as usize) < captions.len())
    });

    rsx! {
        div { class: if focused().is_some() { "editor editing" } else { "editor" },
            header { class: "bar",
                Link { class: "btn btn-ghost btn-square", to: back, aria_label: "Back",
                    ArrowLeft { size: 20, "aria-hidden": "true" }
                }
                crate::components::PageTitle { title: base.name.clone() }
                div { class: "save-status muted small flex items-center gap-2 px-3 whitespace-nowrap tabular-nums max-md:px-1", role: "status",
                    if save_state() == SaveState::Saved {
                        LaptopMinimalCheck { size: 17, "aria-hidden": "true" }
                    }
                    match save_state() {
                        SaveState::Saving => "Saving…",
                        SaveState::Saved => "Saved on this device",
                        SaveState::Failed => "Not saved",
                        SaveState::New => "",
                    }
                }
                Button {
                    id: "undo",
                    class: "btn-ghost btn-square",
                    disabled: !can_undo,
                    aria_label: "Undo",
                    title: "Undo",
                    onclick: move |_| {
                        editor.write().undo();
                    },
                    Undo2 { size: 20, "aria-hidden": "true" }
                }
                Button {
                    id: "redo",
                    class: "btn-ghost btn-square",
                    disabled: !can_redo,
                    aria_label: "Redo",
                    title: "Redo",
                    onclick: move |_| {
                        editor.write().redo();
                    },
                    Redo2 { size: 20, "aria-hidden": "true" }
                }
                crate::ThemeToggle {}
                Button {
                    id: "export",
                    class: if copy { "btn-outline" } else { "btn-primary" },
                    onclick: move |_| {
                        // Undock the touch keyboard so the dialog has a
                        // visible opener to restore focus to.
                        focused.set(None);
                        selection.set(None);
                        exporting.set(true);
                    },
                    Download { size: 18, "aria-hidden": "true" }
                    "Export"
                }
                if copy {
                    QuickCopy { data: data.clone(), base: base.clone(), editor }
                }
            }
            if save_state() == SaveState::Failed {
                div { class: "banner error save-error", role: "alert",
                    span { "Couldn’t save. Check browser storage."
                        span { class: "save-detail", " Keep this page open until your edits are saved." }
                    }
                    button {
                        onpointerdown: move |e| e.prevent_default(),
                        onmousedown: move |e| e.prevent_default(),
                        onclick: move |_| retry_save.call(()),
                        "Try again"
                    }
                }
            }
            if fonts_error {
                div { class: "banner error", role: "alert",
                    span { "Couldn’t load fonts to draw the text. Check your connection and try again." }
                    button { onclick: move |_| app.fonts.clone().restart(), "Try again" }
                }
            }
            if preview() != Preview::Normal {
                div { class: "banner preview-notice", role: "status",
                    if preview() == Preview::Original {
                        span { "Couldn’t load the preview. Using the original image instead." }
                    } else if base.template.is_some() {
                        span { "Couldn’t load this template image. Check your connection and retry." }
                    } else {
                        span { "Couldn’t display your image. Retry or restore the draft from a backup." }
                    }
                    button { onclick: move |_| preview.set(Preview::Normal), "Retry preview" }
                }
            }
            main { class: "workspace",
                onkeydown: move |event| {
                    if selecting && event.key() == Key::Escape {
                        selection.set(None);
                        web::focus_without_scroll("select-layers");
                    }
                },
                // A caption's text, handles and advanced controls form one focus
                // group even though they live in different parts of the page.
                onfocusout: move |event| {
                    if let Some(id) = selected() && web::leaves_caption(&event, id) {
                        selected.set(None);
                        advanced.set(None);
                    }
                },
                Stage {
                    guides,
                    base: base.clone(),
                    image: match preview() {
                        Preview::Normal => base.preview_url.clone(),
                        Preview::Original => base.export_url.clone(),
                        Preview::Unavailable => None,
                    },
                    on_image_error: move |_| {
                        preview.set(if preview() == Preview::Normal && can_fallback {
                            Preview::Original
                        } else {
                            Preview::Unavailable
                        });
                    },
                    editor,
                    views,
                    selected,
                    selection,
                    on_tap: move |id: u32| {
                        selected.set(Some(id));
                        web::reveal_field(id);
                    },
                }
                section { class: "editor-controls min-w-0", aria_label: "Captions",
                    onresize: move |_| {
                        if let Some(id) = focused() {
                            web::scroll_to_field(id);
                        }
                    },
                    div { class: "caption-heading mb-4 flex flex-wrap items-center justify-between gap-2",
                        h2 { "Captions" }
                        Button {
                            id: "select-layers", class: "btn-ghost", aria_pressed: selecting,
                            title: "Select and align captions",
                            onclick: move |_| {
                                web::finish_caption();
                                selection.set(if selecting { None } else { Some(Vec::new()) });
                            },
                            if selecting { "Done" } else { "Select" }
                        }
                        if !selecting {
                            Button {
                                id: "add-text", class: "btn-ghost",
                                onclick: move |_| {
                                    let mut id = 0;
                                    editor.write().edit(None, |d| id = edit::add_text(d, "classic"));
                                    new_field.set(Some(id));
                                },
                                Plus { size: 18, "aria-hidden": "true" }
                                "Add text"
                            }
                        }
                    }
                    if selecting {
                        SelectionTools { editor, selection }
                    }
                    div { class: "fields flex flex-col gap-5",
                        for (n, layer) in layers.iter().enumerate() {
                            Field {
                                key: "{layer.id}",
                                n: n + 1,
                                layer: layer.clone(),
                                view: views.read().iter().find(|v| v.id == layer.id).cloned(),
                                editor,
                                selected,
                                advanced,
                                focused,
                                new_field,
                                base_px,
                                data: data.clone(),
                                next: layers[(n + 1) % layers.len()].id,
                                layer_count: layers.len(),
                            }
                        }
                    }
                    div { class: "tools mt-4.5 mb-6 flex flex-wrap gap-1",
                        if doc.canvas.pad.top == 0.0 {
                            Button {
                                id: "add-bar", class: "btn-outline",
                                onclick: move |_| {
                                    let mut id = 0;
                                    editor.write().edit(None, |d| id = edit::add_caption_bar(d, base_px));
                                    new_field.set(Some(id));
                                },
                                PanelTop { size: 18, "aria-hidden": "true" }
                                "Add caption bar"
                            }
                        } else {
                            Button {
                                class: "btn-outline",
                                disabled: doc.canvas.caption_layer.and_then(|id| doc.text_layer(id)).is_some_and(|l| l.locked),
                                onclick: move |_| {
                                    let target = editor.peek().doc().canvas.caption_layer
                                        .and_then(|id| editor.peek().doc().text_layers().position(|l| l.id == id));
                                    editor.write().edit(None, |d| edit::remove_caption_bar(d, base_px));
                                    if let Some(index) = target {
                                        focus_survivor(editor, index);
                                    }
                                },
                                "Remove caption bar"
                            }
                        }
                    }
                    div { class: "tools examples mt-2.5 mb-6 flex flex-wrap gap-1",
                        if let Some(captions) = example {
                            Button {
                                class: "btn-ghost basis-full",
                                disabled: layers.iter().any(|l| l.locked && (l.id as usize) < captions.len()),
                                onclick: move |_| {
                                    web::finish_caption();
                                    editor.write().edit(None, |d| edit::fill_example(d, &captions));
                                },
                                Copy { size: 17, "aria-hidden": "true" }
                                if replacing {
                                    "Replace captions with example"
                                } else {
                                    "Use example"
                                }
                            }
                        }
                        if let Some(url) = base.template.as_ref().and_then(|t| t.links.know_your_meme.as_deref()) {
                            a {
                                class: "inline-flex items-center gap-1.5 text-sm py-3",
                                href: "{url}", target: "_blank", rel: "noopener",
                                "Know Your Meme"
                                ExternalLink { size: 14, "aria-hidden": "true" }
                            }
                        }
                    }
                }
                footer { class: "stage-footer muted relative flex min-h-12.5 items-center gap-5",
                    span { class: "hidden items-center gap-2 xl:flex",
                        Move { size: 16, "aria-hidden": "true" }
                        "Click to edit. Drag a border to move. Shift-click to select multiple."
                    }
                    span { class: "dimensions ml-auto whitespace-nowrap tabular-nums", "{width} × {height} px" }
                    GuideMenu { editor, settings: guides }
                    details { class: "shortcuts text-sm/[normal]",
                        summary { class: "flex min-h-11 cursor-pointer items-center gap-2",
                            Keyboard { size: 18, "aria-hidden": "true" } "Shortcuts"
                        }
                        div { class: "shortcut-list",
                            p {
                                "Click or tap a caption to edit it. Press " Kbd { "Esc" }
                                " to finish. Drag a border to move, a corner to resize or the knob to rotate. Hold "
                                Kbd { "Alt" } " or " Kbd { "Option" } " while dragging to bypass snapping."
                            }
                            p {
                                "Choose Select or hold " Kbd { "Shift" } " and click captions to select several. "
                                "Drag a selected box or use the arrow keys to move them together. "
                                "Use the lock beside a caption to unlock it."
                            }
                            p {
                                "Outside text fields, use "
                                span { class: "whitespace-nowrap", Kbd { "Ctrl" } " + " Kbd { "Z" } }
                                " to undo and "
                                span { class: "whitespace-nowrap",
                                    Kbd { "Ctrl" } " + " Kbd { "Shift" } " + " Kbd { "Z" }
                                }
                                " to redo. On Mac, use " Kbd { "Command" } " instead of " Kbd { "Ctrl" } "."
                            }
                            p { id: "box-shortcuts",
                                "With a box focused, use the " Kbd { "arrow keys" } " to move, "
                                span { class: "whitespace-nowrap", Kbd { "Ctrl" } " + " Kbd { "arrow keys" } }
                                " to resize and "
                                span { class: "whitespace-nowrap", Kbd { "[" } " or " Kbd { "]" } }
                                " to rotate. Hold " Kbd { "Shift" } " for larger steps. Press "
                                Kbd { "Enter" } " to edit in the sidebar."
                            }
                        }
                    }
                }
            }
        }
        if exporting() {
            ExportSheet {
                data: data.clone(),
                base: base.clone(),
                doc: doc.clone(),
                views: views(),
                onclose: move |_| exporting.set(false),
            }
        }
    }
}

fn focus_survivor(editor: Signal<Editor>, index: usize) {
    let id = {
        let ed = editor.peek();
        let doc = ed.doc();
        doc.text_layers()
            .nth(index.min(doc.layers.len().saturating_sub(1)))
            .map(|l| l.id)
    };
    if let Some(id) = id {
        web::reveal_field(id);
    }
}

#[component]
fn Field(
    n: usize,
    layer: TextLayer,
    view: Option<LayerView>,
    editor: Signal<Editor>,
    selected: Signal<Option<u32>>,
    advanced: Signal<Option<u32>>,
    focused: Signal<Option<u32>>,
    new_field: Signal<Option<u32>>,
    base_px: [u32; 2],
    data: Data,
    /// The layer whose field "Next" moves to.
    next: u32,
    layer_count: usize,
) -> Element {
    let id = layer.id;
    let name = caption_name(&layer, n, editor.read().doc());
    let locked = layer.locked;
    let count = char_count(&layer.text);
    let overflow = view.as_ref().is_some_and(|v| v.layout.overflow);
    let smaller = if overflow {
        edit::style_size(&data.catalog.styles, &layer.style).and_then(|base| {
            let min = edit::smaller_minimum(layer.overrides.size.unwrap_or(base).min)?;
            Some((min, min / base.max * 100.0))
        })
    } else {
        None
    };
    let missing: String = view
        .as_ref()
        .map(|v| v.layout.missing.iter().map(|c| format!("{c} ")).collect())
        .unwrap_or_default();
    let is_selected = selected() == Some(id);
    let status_id = format!("field-status-{id}");

    let expanded = !locked && is_selected && advanced() == Some(id);
    use_effect(use_reactive((&n,), move |_| {
        if selected() == Some(id) && advanced() != Some(id) {
            web::scroll_to_field(id);
        }
    }));

    rsx! {
        div {
            "data-caption": "{id}",
            class: "field relative flex flex-col gap-2 wrap-anywhere",
            class: if focused() == Some(id) { "active" } else if is_selected { "selected" },
            div { class: "flex items-baseline justify-between gap-2",
                label { class: "caption-label flex items-start gap-2 text-sm/[1.4] font-semibold", r#for: "field-{id}",
                    PanelTop { class: "mt-0.5 flex-none", size: 16, "aria-hidden": "true" }
                    span { class: "inline-block first-letter:uppercase", "{name}" }
                }
                if let Some(max) = layer.max_chars {
                    span {
                        class: if count > max as usize { "count over" } else { "count" },
                        title: if count > max as usize { "Longer than this template usually takes." } else { "" },
                        "{count} / {max}"
                    }
                }
            }
            div { class: "field-row flex items-start gap-1",
                textarea {
                    class: "min-w-0 flex-1 resize-none field-sizing-content",
                    id: "field-{id}",
                    rows: "1",
                    placeholder: "Add a caption",
                    readonly: locked,
                    value: "{layer.text}",
                    aria_describedby: "{status_id}",
                    aria_invalid: overflow,
                    spellcheck: "true",
                    onresize: move |_| {
                        if focused() == Some(id) {
                            web::scroll_to_field(id);
                        }
                    },
                    oninput: move |e| {
                        let text = e.value();
                        editor.write().edit(Some(Group::Typing(id)), |d| edit::set_text(d, id, &text));
                    },
                    onfocus: move |_| {
                        if !locked {
                            focused.set(Some(id));
                        }
                        selected.set(Some(id));
                    },
                    onblur: move |_| {
                        editor.write().end_group();
                        if focused() == Some(id) {
                            focused.set(None);
                        }
                    },
                }
                Button {
                    id: "text-settings-{id}",
                    class: "text-settings btn-square btn-ghost",
                    aria_label: if locked { "Unlock {name}" } else { "Settings for {name}" },
                    title: if locked { "Unlock {name}" } else { "Settings for {name}" },
                    aria_expanded: expanded,
                    aria_controls: if expanded { "layer-tools-{id}" },
                    onclick: move |_| {
                        web::focus_without_scroll(&format!("text-settings-{id}"));
                        if locked {
                            editor.write().edit(None, |doc| {
                                if let Some(l) = doc.text_layer_mut(id) { l.locked = false; }
                            });
                        } else if expanded {
                            advanced.set(None);
                            selected.set(None);
                        } else {
                            selected.set(Some(id));
                            advanced.set(Some(id));
                        }
                    },
                    if locked {
                        dioxus_icons::lucide::Lock { size: 18, "aria-hidden": "true" }
                    } else {
                        SlidersHorizontal { size: 19, "aria-hidden": "true" }
                    }
                }
                if layer_count > 1 && !locked {
                    Button {
                        id: "delete-text-{id}",
                        class: "delete-text btn-square btn-ghost",
                        aria_label: "Delete {name}",
                        title: "Delete {name}",
                        onclick: move |_| {
                            editor.write().edit(None, |d| {
                                if d.canvas.caption_layer == Some(id) {
                                    edit::remove_caption_bar(d, base_px);
                                } else {
                                    edit::delete(d, id);
                                }
                            });
                            focus_survivor(editor, n - 1);
                        },
                        Trash2 { size: 18, "aria-hidden": "true" }
                    }
                    // Shown while docked above the keyboard (CSS): moves to the
                    // next field without closing the keyboard.
                    button {
                        class: "next ghost icon",
                        aria_label: "Next text",
                        title: "Next text",
                        onpointerdown: move |e| e.prevent_default(),
                        onmousedown: move |e| e.prevent_default(),
                        onclick: move |_| web::reveal_field(next),
                        ArrowRight { size: 20, "aria-hidden": "true" }
                    }
                }
                button {
                    class: "finish-text ghost",
                    onpointerdown: move |e| e.prevent_default(),
                    onmousedown: move |e| e.prevent_default(),
                    onclick: move |_| web::finish_caption(),
                    "Done"
                }
            }
            div { id: "{status_id}", class: "empty:hidden", aria_live: "polite",
                if overflow {
                    div { class: "warning",
                        TriangleAlert { size: 16, class: "align-text-bottom mr-1", "aria-hidden": "true" }
                        if smaller.is_some() {
                            span { "Text doesn’t fit at the current minimum." }
                        } else {
                            span { "The text is as small as allowed. Shorten it or enlarge the box." }
                        }
                        div { class: "fixes mt-2.5 flex flex-wrap gap-2",
                            button {
                                disabled: locked,
                                onmousedown: move |e| e.prevent_default(),
                                onclick: move |_| {
                                    editor.write().edit(None, |d| edit::grow(d, id));
                                },
                                "Enlarge box"
                            }
                            if let Some((min, percent)) = smaller {
                                button {
                                    disabled: locked,
                                    onmousedown: move |e| e.prevent_default(),
                                    onclick: {
                                        let styles = data.catalog.styles.clone();
                                        move |_| {
                                            editor.write().edit(None, |d| edit::set_min_text_size(d, &styles, id, min));
                                        }
                                    },
                                    "Lower minimum to {percent:.0}%"
                                }
                            }
                        }
                    }
                }
                if !missing.is_empty() {
                    div { class: "warning",
                        TriangleAlert { size: 16, class: "align-text-bottom mr-1", "aria-hidden": "true" }
                        "These characters can’t be shown: {missing.trim()}"
                    }
                }
            }
            if expanded {
                LayerTools { n, name: name.clone(), layer: layer.clone(), editor, advanced, new_field, data, layer_count }
            }
        }
    }
}

pub(crate) fn caption_name(layer: &TextLayer, n: usize, doc: &MemeDoc) -> String {
    if doc.canvas.caption_layer == Some(layer.id) {
        return "Caption bar".into();
    }
    if let Some(role) = &layer.role
        && !role.is_empty()
    {
        return role.clone();
    }
    format!("Text {n}")
}

#[component]
fn LayerTools(
    n: usize,
    name: String,
    layer: TextLayer,
    editor: Signal<Editor>,
    advanced: Signal<Option<u32>>,
    new_field: Signal<Option<u32>>,
    data: Data,
    layer_count: usize,
) -> Element {
    let id = layer.id;
    // Moving the field in the DOM can blur its button before it is reinserted.
    let mut restacking = use_signal(|| None::<&'static str>);
    use_effect(use_reactive((&n,), move |_| {
        if let Some(control) = restacking.take() {
            web::focus_without_scroll(&format!("{control}-{id}"));
            web::scroll_to_tools(id);
        }
    }));
    let styles = data.catalog.styles.clone();
    let Some(base) = edit::style_size(&styles, &layer.style) else {
        return rsx! { p { class: "warning", "Couldn’t load the caption style." } };
    };
    let size = layer.overrides.size.unwrap_or(base);
    let scale = size.max / base.max;
    let min_percent = size.min / base.max * 100.0;
    rsx! {
        div {
            class: "layer-tools", id: "layer-tools-{id}", role: "group",
            aria_label: "Settings for {name}", tabindex: "-1",
            onfocusout: move |event| {
                if restacking.peek().is_some() {
                    event.stop_propagation();
                }
            },
            h3 { "Text size" }
            label { class: "slider",
                span { "Maximum" }
                input {
                    id: "size-{id}",
                    r#type: "range",
                    class: "range range-primary range-sm",
                    aria_describedby: "size-hint-{id}",
                    min: "0.4",
                    max: "2",
                    step: "0.05",
                    value: "{scale}",
                    aria_valuetext: format!("{:.0}%", scale * 100.0),
                    oninput: {
                        let styles = styles.clone();
                        move |e: FormEvent| {
                            if let Ok(v) = e.value().parse::<f32>() {
                                editor
                                    .write()
                                    .edit(Some(Group::Slider(id)), |d| edit::set_size_scale(d, &styles, id, v));
                            }
                        }
                    },
                    onchange: move |_| editor.write().end_group(),
                }
                span { class: "tabular-nums text-right", aria_hidden: "true",
                    "{scale * 100.0:.0}%"
                }
            }
            label { class: "slider",
                span { "Minimum" }
                input {
                    id: "min-size-{id}",
                    r#type: "range",
                    class: "range range-primary range-sm",
                    aria_describedby: "size-hint-{id}",
                    min: "{edit::MIN_TEXT_SIZE}",
                    max: "{size.max}",
                    step: "any",
                    value: "{size.min}",
                    aria_valuetext: format!("{min_percent:.0}%"),
                    oninput: move |e| {
                        if let Ok(v) = e.value().parse::<f32>() {
                            editor.write().edit(Some(Group::Slider(id)), |d| edit::set_min_text_size(d, &styles, id, v));
                        }
                    },
                    onchange: move |_| editor.write().end_group(),
                }
                span { class: "tabular-nums text-right", aria_hidden: "true",
                    "{min_percent:.0}%"
                }
            }
            p { class: "size-hint muted small", id: "size-hint-{id}",
                "Text shrinks to fit. 100% is the style’s default maximum."
            }
            h3 { "Position & size" }
            div { class: "transform-grid grid grid-cols-2 gap-3",
                for (i, (label, unit, min, max)) in [
                    ("Left", "%", 0.0, (1.0 - layer.rect[2]).max(0.0) * 100.0),
                    ("Top", "%", 0.0, (1.0 - layer.rect[3]).max(0.0) * 100.0),
                    ("Width", "%", 2.0, 100.0),
                    ("Height", "%", 2.0, 100.0),
                    ("Rotation", "°", -180.0, 180.0),
                ].into_iter().enumerate() {
                    TransformInput {
                        key: "{i}",
                        id: "transform-{id}-{i}",
                        label, unit, min, max,
                        value: layer.rect.get(i).map_or(layer.rotation_deg, |v| v * 100.0),
                        oncommit: move |value: f32| {
                            editor.write().edit(None, |doc| {
                                if let Some(l) = doc.text_layer(id) {
                                    let (mut rect, mut angle) = (l.rect, l.rotation_deg);
                                    if let Some(side) = rect.get_mut(i) {
                                        *side = value / 100.0;
                                    } else {
                                        angle = value;
                                    }
                                    edit::set_rect(doc, id, rect, angle);
                                }
                            });
                        },
                    }
                }
            }
            crate::caption_style::StyleControls { data, layer: layer.clone(), editor }
            h3 { if layer_count > 1 { "Layer order" } else { "Layer" } }
            div { class: "buttons grid grid-cols-2 gap-x-2.5 gap-y-1.5", role: "group", aria_label: "{name} layer",
                if layer_count > 1 {
                    for (forward, control, label, at_edge) in [
                        (false, "send-backward", "Send backward", n == 1),
                        (true, "bring-forward", "Bring forward", n == layer_count),
                    ] {
                        // Keep focus on the control when the layer reaches an edge.
                        Button {
                            id: "{control}-{id}",
                            class: "btn-ghost",
                            aria_disabled: at_edge,
                            onclick: move |_| {
                                if !at_edge {
                                    restacking.set(Some(control));
                                    editor.write().edit(None, |d| edit::restack(d, id, forward));
                                }
                            },
                            if forward {
                                BringToFront { size: 17, "aria-hidden": "true" }
                            } else {
                                SendToBack { size: 17, "aria-hidden": "true" }
                            }
                            "{label}"
                        }
                    }
                }
                Button {
                    id: "lock-text-{id}",
                    class: "btn-ghost",
                    aria_label: "Lock {name}",
                    onclick: move |_| {
                        web::focus_without_scroll(&format!("text-settings-{id}"));
                        advanced.set(None);
                        editor.write().edit(None, |doc| {
                            if let Some(l) = doc.text_layer_mut(id) { l.locked = true; }
                        });
                    },
                    dioxus_icons::lucide::Lock { size: 17, "aria-hidden": "true" }
                    "Lock layer"
                }
                Button {
                    class: "btn-ghost",
                    aria_label: "Duplicate {name}",
                    onclick: move |_| {
                        let mut new = None;
                        editor.write().edit(None, |d| new = edit::duplicate(d, id));
                        new_field.set(new);
                    },
                    Copy { size: 17, "aria-hidden": "true" }
                    "Duplicate"
                }
            }
        }
    }
}

/// Keep partial input (a minus sign or decimal point) out of history.
/// On Enter or blur show the value actually applied by the engine.
#[component]
fn TransformInput(
    id: String,
    label: &'static str,
    unit: &'static str,
    value: f32,
    min: f32,
    max: f32,
    oncommit: EventHandler<f32>,
) -> Element {
    let mut pending = use_signal(|| None::<String>);
    let mut correction = use_signal(|| None::<f32>);
    let display = pending().unwrap_or_else(|| format!("{value:.1}"));
    // Match the displayed precision, including limits derived from float rects.
    let max = (max * 10.0).round() / 10.0;
    let corrected = correction().is_some_and(|v| (value - v).abs() < 0.05);
    rsx! {
        label {
            span { "{label}" }
            span { id: "{id}-hint", class: if corrected { "limit corrected" } else { "limit" }, role: "status",
                if corrected {
                    "Set to {display}{unit}"
                } else if max == min {
                    "{max}{unit}"
                } else if min == -max {
                    "±{max}{unit}"
                } else {
                    "{min}–{max}{unit}"
                }
            }
            input {
                id: "{id}", aria_label: "{label} ({unit})", aria_describedby: "{id}-hint",
                r#type: "number", step: "0.1", min: "{min}", max: "{max}",
                value: "{display}",
                oninput: move |e| {
                    correction.set(None);
                    pending.set(Some(e.value()));
                },
                onchange: move |e| {
                    if let Ok(v) = e.value().parse::<f32>() && v.is_finite() {
                        let applied = v.clamp(min, max);
                        correction.set((v != applied).then_some(applied));
                        oncommit.call(applied);
                    } else {
                        correction.set(Some(value));
                    }
                    pending.set(None);
                },
                onblur: move |_| pending.set(None),
            }
        }
    }
}

/// The document's canvas geometry.
pub fn geometry(doc: &MemeDoc, base: [u32; 2]) -> Geometry {
    Geometry::new(base, doc.canvas.pad)
}
