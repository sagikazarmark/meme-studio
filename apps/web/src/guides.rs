//! Guide controls and editor-only overlays. Only the guide positions belong
//! to the document; visibility, spacing and snapping follow this browser.

use crate::{components::SheetHeading, web};
use dioxus::prelude::*;
use dioxus_icons::lucide::{Plus, Ruler, X};
use meme_engine::Editor;
use meme_engine::guides::{Axis, Guide, GuideSettings};

const KEY: &str = "meme-studio-guides";
const DIVISIONS: [u8; 6] = [20, 10, 5, 4, 3, 2];

pub fn use_guide_settings() -> Signal<GuideSettings> {
    let settings = use_signal(|| {
        web::storage_get(KEY)
            .and_then(|s| serde_json::from_str::<GuideSettings>(&s).ok())
            .filter(|s| DIVISIONS.contains(&s.divisions))
            .unwrap_or_default()
    });
    use_effect(move || {
        if let Ok(value) = serde_json::to_string(&settings()) {
            web::storage_set(KEY, Some(value));
        }
    });
    settings
}

fn direction(axis: Axis) -> &'static str {
    match axis {
        Axis::Vertical => "Vertical",
        Axis::Horizontal => "Horizontal",
    }
}

fn add_guide(mut editor: Signal<Editor>, mut settings: Signal<GuideSettings>, guide: Guide) {
    editor.write().edit(None, |doc| {
        if !doc.guides.contains(&guide) {
            doc.guides.push(guide);
        }
    });
    settings.write().custom = true;
}

#[component]
pub fn GuideMenu(editor: Signal<Editor>, settings: Signal<GuideSettings>) -> Element {
    let mut open = use_signal(|| false);
    rsx! {
        button {
            id: "guides", class: "ghost", aria_haspopup: "dialog", aria_expanded: open(),
            onclick: move |_| open.set(true),
            Ruler { size: 17, "aria-hidden": "true" }
            "Guides"
        }
        if open() {
            GuideSheet { editor, settings, onclose: move |_| open.set(false) }
        }
    }
}

#[component]
fn GuideSheet(
    mut editor: Signal<Editor>,
    mut settings: Signal<GuideSettings>,
    onclose: EventHandler,
) -> Element {
    crate::drafts::use_pause_deletions();
    let mut axis = use_signal(|| Axis::Vertical);
    let mut position = use_signal(|| "50".to_string());
    let guides = editor.read().doc().guides.clone();
    let prefs = settings();
    let close = move || {
        web::close_sheet();
        onclose.call(());
    };
    rsx! {
        dialog {
            class: "sheet-backdrop guide-backdrop", aria_labelledby: "guides-title",
            onmounted: move |_| web::show_sheet("guides"),
            onclick: move |_| close(),
            div { class: "sheet guide-menu", onclick: move |e| e.stop_propagation(),
                SheetHeading { id: "guides-title", title: "Guides", onclose: move |_| close() }
                label { class: "guide-toggle",
                    "Show grid"
                    input { id: "show-grid", r#type: "checkbox", checked: prefs.grid,
                        onchange: move |e| settings.write().grid = e.checked() }
                }
                if prefs.grid || prefs.snap_grid {
                    label { class: "guide-toggle",
                        "Grid spacing"
                        select {
                            id: "grid-spacing",
                            onchange: move |e| {
                                if let Ok(n) = e.value().parse() {
                                    settings.write().divisions = n;
                                }
                            },
                            for n in DIVISIONS {
                                option { value: "{n}", selected: prefs.divisions == n,
                                    if n == 3 { "⅓" } else { "{100 / n}%" }
                                }
                            }
                        }
                    }
                }
                label { class: "guide-toggle",
                    "Show rulers"
                    input { id: "show-rulers", r#type: "checkbox", checked: prefs.rulers,
                        onchange: move |e| settings.write().rulers = e.checked() }
                }
                label { class: "guide-toggle",
                    "Show custom guides"
                    input { id: "show-custom", r#type: "checkbox", checked: prefs.custom,
                        onchange: move |e| settings.write().custom = e.checked() }
                }
                label { class: "guide-toggle guide-section",
                    "Snapping"
                    input { id: "snapping", r#type: "checkbox", checked: prefs.snapping,
                        onchange: move |e| settings.write().snapping = e.checked() }
                }
                fieldset { class: "grid grid-cols-2 gap-x-1.5 disabled:opacity-60", disabled: !prefs.snapping,
                    legend { "Snap to" }
                    label { input { id: "snap-image", r#type: "checkbox", checked: prefs.snap_image,
                        onchange: move |e| settings.write().snap_image = e.checked() }
                        "Image centerlines" }
                    label { input { id: "snap-boxes", r#type: "checkbox", checked: prefs.snap_boxes,
                        onchange: move |e| settings.write().snap_boxes = e.checked() }
                        "Other text boxes" }
                    label { input { id: "snap-custom", r#type: "checkbox", checked: prefs.snap_custom,
                        onchange: move |e| settings.write().snap_custom = e.checked() }
                        "Custom guides" }
                    label { input { id: "snap-grid", r#type: "checkbox", checked: prefs.snap_grid,
                        onchange: move |e| settings.write().snap_grid = e.checked() }
                        "Grid lines" }
                }
                p { class: "muted guide-key", "Hold Alt or Option while dragging to bypass snapping." }
                div { class: "guide-section guide-custom",
                    h3 { "Custom guides" }
                    if prefs.rulers {
                        p { class: "muted", "Drag from a ruler to add a guide. Drag it back to remove it." }
                    }
                    form {
                        class: "guide-row",
                        onsubmit: move |e| {
                            e.prevent_default();
                            if let Some(percent) = parse_percent(&position()) {
                                add_guide(editor, settings, Guide { axis: axis(), position: percent });
                            }
                        },
                        select {
                            id: "guide-axis", aria_label: "Guide direction",
                            onchange: move |e| axis.set(if e.value() == "vertical" { Axis::Vertical } else { Axis::Horizontal }),
                            option { value: "vertical", "Vertical" }
                            option { value: "horizontal", "Horizontal" }
                        }
                        label { class: "guide-percent relative flex items-center",
                            input {
                                id: "guide-position", r#type: "number", min: "0", max: "100", step: "any",
                                required: true, aria_label: "Guide position in percent", value: "{position}",
                                oninput: move |e| position.set(e.value()),
                            }
                        }
                        button { class: "primary", id: "add-guide", r#type: "submit",
                            Plus { size: 16, "aria-hidden": "true" }
                            "Add guide"
                        }
                    }
                    for (i, guide) in guides.iter().copied().enumerate() {
                        div { key: "{i}", class: "guide-row",
                            span { "{direction(guide.axis)}" }
                            GuidePosition { editor, index: i, position: guide.position }
                            button {
                                class: "ghost icon justify-self-end", aria_label: "Remove guide {i + 1}", title: "Remove guide",
                                onclick: move |_| { editor.write().edit(None, |d| { d.guides.remove(i); }); },
                                X { size: 16, "aria-hidden": "true" }
                            }
                        }
                    }
                    if !guides.is_empty() {
                        button { class: "ghost mt-1.5 w-full", id: "clear-guides",
                            onclick: move |_| { editor.write().edit(None, |d| d.guides.clear()); },
                            "Clear custom guides"
                        }
                    }
                }
            }
        }
    }
}

fn parse_percent(input: &str) -> Option<f32> {
    let n: f32 = input.parse().ok()?;
    (0.0..=100.0).contains(&n).then_some(n / 100.0)
}

/// Keep partial input out of undo and restore the saved position on invalid input.
#[component]
fn GuidePosition(mut editor: Signal<Editor>, index: usize, position: f32) -> Element {
    let mut pending = use_signal(|| None::<String>);
    let value = pending().unwrap_or_else(|| format!("{:.1}", position * 100.0));
    rsx! {
        label { class: "guide-percent relative flex items-center",
            input {
                r#type: "number", min: "0", max: "100", step: "any",
                aria_label: "Guide {index + 1} position in percent",
                value: "{value}",
                oninput: move |e| pending.set(Some(e.value())),
                onchange: move |e| {
                    if let Some(value) = parse_percent(&e.value()) {
                        editor.write().edit(None, |d| d.guides[index].position = value);
                    }
                    pending.set(None);
                },
                onblur: move |_| pending.set(None),
            }
        }
    }
}

#[derive(Clone, Copy)]
struct GuideDrag {
    pointer: i32,
    index: Option<usize>,
    axis: Axis,
    origin: f64,
    length: f64,
    position: f32,
}

impl GuideDrag {
    fn at(&self, event: &PointerEvent) -> f32 {
        let p = event.client_coordinates();
        let px = [p.x, p.y][self.axis.index()];
        ((px - self.origin) / self.length) as f32
    }
}

#[component]
pub fn GuideOverlay(
    mut editor: Signal<Editor>,
    settings: Signal<GuideSettings>,
    size: (f64, f64),
    matches: [Option<Guide>; 2],
) -> Element {
    let mut drag = use_signal(|| None::<GuideDrag>);
    let prefs = settings();
    let custom = editor.read().doc().guides.clone();
    let mut start = move |event: PointerEvent, axis: Axis, index: Option<usize>| {
        if drag().is_some() || !event.is_primary() {
            return;
        }
        event.prevent_default();
        event.stop_propagation();
        let Some(bounds) = web::capture_guide(event.pointer_id()) else {
            return;
        };
        let i = axis.index();
        let mut d = GuideDrag {
            pointer: event.pointer_id(),
            index,
            axis,
            origin: [bounds.left(), bounds.top()][i],
            length: [bounds.width(), bounds.height()][i].max(1.0),
            position: 0.0,
        };
        d.position = d.at(&event);
        if let Some(index) = index {
            // Keep the grab offset so pressing near a line never nudges it.
            let position = editor.peek().doc().guides[index].position;
            d.origin += (d.position - position) as f64 * d.length;
            d.position = position;
        }
        drag.set(Some(d));
    };
    let live = drag();
    rsx! {
        div {
            id: "guide-overlay", class: "pointer-events-none absolute inset-0", aria_hidden: "true",
            onpointermove: move |e| {
                if let Some(mut d) = drag() && d.pointer == e.pointer_id() {
                    d.position = d.at(&e);
                    drag.set(Some(d));
                }
            },
            onpointercancel: move |e| {
                if drag().is_some_and(|d| d.pointer == e.pointer_id()) {
                    drag.set(None);
                }
            },
            onpointerup: move |e| {
                let Some(d) = drag().filter(|d| d.pointer == e.pointer_id()) else { return };
                drag.set(None);
                let position = d.at(&e);
                let inside = (0.0..=1.0).contains(&position);
                if let Some(index) = d.index {
                    editor.write().edit(None, |doc| {
                        if let Some(guide) = doc.guides.get_mut(index) {
                            if inside {
                                guide.position = position;
                            } else {
                                doc.guides.remove(index);
                            }
                        }
                    });
                } else if inside {
                    add_guide(editor, settings, Guide { axis: d.axis, position });
                }
            },
            if prefs.grid {
                div { class: "guide-grid absolute inset-0 opacity-65", style: "--step: {100.0 / prefs.divisions as f32}%;" }
            }
            if prefs.rulers {
                for (axis, side, length) in [(Axis::Horizontal, "top", size.0), (Axis::Vertical, "left", size.1)] {
                    div {
                        class: "guide-ruler ruler-{side} pointer-events-auto absolute touch-none overflow-hidden tabular-nums",
                        title: "Drag onto the canvas to add a guide",
                        onpointerdown: move |e| start(e, axis, None),
                        for tick in (0..100).step_by(if length < 200.0 { 50 } else if length < 400.0 { 20 } else { 10 }) {
                            span { class: "pointer-events-none absolute", style: "--at: {tick}%;", "{tick}" }
                        }
                    }
                }
            }
            if prefs.custom {
                for (i, guide) in custom.iter().copied().enumerate() {
                    if live.and_then(|d| d.index) != Some(i) {
                        div {
                            key: "{i}", class: "guide-line custom-guide pointer-events-auto touch-none {direction(guide.axis)}",
                            style: "--at: {guide.position * 100.0}%;",
                            title: "{direction(guide.axis)} guide at {guide.position * 100.0:.1}%. Drag off the canvas to remove.",
                            onpointerdown: move |e| start(e, guide.axis, Some(i)),
                        }
                    }
                }
            }
            if let Some(d) = live {
                div {
                    class: "guide-line live-guide z-3 {direction(d.axis)}",
                    style: "--at: {d.position.clamp(0.0, 1.0) * 100.0}%;",
                    span { class: "absolute rounded-[5px] bg-[#14213d] px-2 py-1.25 text-xs/[normal] font-semibold text-white tabular-nums",
                        if (0.0..=1.0).contains(&d.position) {
                            "{d.position * 100.0:.1}%"
                        } else if d.index.is_some() {
                            "Remove"
                        } else {
                            "Cancel"
                        }
                    }
                }
            }
            for guide in matches.into_iter().flatten() {
                div {
                    class: "guide-line snap-line z-3 {direction(guide.axis)}",
                    style: "--at: {guide.position * 100.0}%;",
                }
            }
        }
    }
}
