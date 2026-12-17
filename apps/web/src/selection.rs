use crate::{editor::caption_name, web};
use dioxus::prelude::*;
use dioxus_icons::lucide::Lock;
use meme_engine::{Editor, selection};

/// None is normal text editing. An empty set lets touch users pick the first box.
pub type Selection = Signal<Option<Vec<u32>>>;

pub fn toggle(mut selection: Selection, id: u32) {
    let mut state = selection.write();
    let ids = state.get_or_insert_default();
    if ids.contains(&id) {
        ids.retain(|&other| other != id);
    } else {
        ids.push(id);
    }
}

#[component]
pub fn SelectionTools(editor: Signal<Editor>, selection: Selection) -> Element {
    let mut canvas = use_signal(|| false);
    let ed = editor.read();
    let doc = ed.doc();
    let ids = selection().unwrap_or_default();
    let available: Vec<_> = doc
        .text_layers()
        .filter(|l| !l.locked)
        .map(|l| l.id)
        .collect();
    let count = available.iter().filter(|id| ids.contains(id)).count();
    let all = count == available.len();
    let to_canvas = canvas() || count < 2;
    rsx! {
        div { class: "selection-tools text-sm/[normal]",
            div { class: "selection-summary flex items-center gap-2",
                strong { class: "mr-auto", role: "status", "{count} selected" }
                button {
                    class: "ghost", disabled: available.is_empty(),
                    onclick: move |_| selection.set(Some(if all { vec![] } else { available.clone() })),
                    if all { "Clear" } else { "Select all" }
                }
                button {
                    id: "lock-selected", class: "ghost", disabled: count == 0,
                    onclick: move |_| {
                        editor.write().edit(None, |doc| {
                            for id in selection().unwrap_or_default() {
                                if let Some(l) = doc.text_layer_mut(id) {
                                    l.locked = true;
                                }
                            }
                        });
                        selection.set(None);
                        web::focus_without_scroll("select-layers");
                    },
                    Lock { size: 16, "aria-hidden": "true" }
                    "Lock"
                }
            }
            label { class: "my-2 flex items-center justify-between gap-2 font-[550]", "Align to"
                select { id: "align-target", class: "max-w-[62%]", disabled: count < 2,
                    onchange: move |e| canvas.set(e.value() == "canvas"),
                    option { value: "selection", selected: !to_canvas, "Selection" }
                    option { value: "canvas", selected: to_canvas, "Canvas" }
                }
            }
            div { class: "align-actions grid grid-cols-3 gap-1.5", role: "group", aria_label: "Align caption boxes",
                for (i, label) in ["Left", "Center", "Right", "Top", "Middle", "Bottom"].into_iter().enumerate() {
                    button {
                        id: "align-box-{i}", disabled: count == 0,
                        onclick: move |_| {
                            let ids = selection().unwrap_or_default();
                            editor.write().edit(None, |doc| {
                                selection::align(doc, &ids, i >= 3, (i % 3) as f32 / 2.0, to_canvas);
                            });
                        },
                        "{label}"
                    }
                }
            }
            p { class: "muted small", "Select captions here or on the image. Drag a selected box to move them together." }
            for (n, layer) in doc.text_layers().enumerate() {
                {
                    let id = layer.id;
                    let name = caption_name(layer, n + 1, doc);
                    rsx! {
                        label { class: "select-row flex min-h-12 cursor-pointer items-center gap-2 py-2.5", key: "{id}",
                            input {
                                class: "m-0 size-4.5 flex-none",
                                id: "select-layer-{id}", r#type: "checkbox",
                                disabled: layer.locked, checked: !layer.locked && ids.contains(&id),
                                onchange: move |_| toggle(selection, id),
                            }
                            span { class: "min-w-0 flex-1",
                                strong { class: "block truncate first-letter:uppercase", "{name}" }
                                if !layer.text.is_empty() { span { class: "muted small block truncate", "{layer.text}" } }
                            }
                            if layer.locked { span { class: "muted small", "Locked" } }
                        }
                    }
                }
            }
        }
    }
}
