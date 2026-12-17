//! Per-caption styling, shared by the preview, draft and exported document.
use crate::state::Data;
use dioxus::prelude::*;
use meme_engine::{Align, Color, Editor, Group, Stroke, Style, TextLayer, VAlign};

fn display_name(id: &str) -> String {
    id.split('-')
        .map(|part| {
            let mut letters = part.chars();
            let first = letters.next().unwrap_or_default().to_uppercase();
            format!("{first}{}", letters.as_str())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn change(
    mut editor: Signal<Editor>,
    id: u32,
    group: Option<Group>,
    apply: impl FnOnce(&mut Style),
) {
    editor.write().edit(group, |doc| {
        if let Some(layer) = doc.text_layer_mut(id).filter(|l| !l.locked) {
            apply(&mut layer.overrides);
        }
    });
}

#[component]
pub fn StyleControls(data: Data, layer: TextLayer, editor: Signal<Editor>) -> Element {
    let id = layer.id;
    let styles = &data.catalog.styles;
    let Ok(style) = styles.resolve(&layer.style, &layer.overrides) else {
        return rsx! { p { class: "warning", "Couldn’t load the caption style." } };
    };
    let custom = layer.overrides != Style::default();
    let stroke = layer.overrides.stroke.or(style.stroke).unwrap_or(Stroke {
        color: Color::BLACK,
        width: 0.0,
    });
    let width = stroke.width * 100.0;
    let fonts = style.fonts;

    rsx! {
        h3 { "Text style" }
        div { class: "style-controls grid grid-cols-2 gap-3",
            label { "Preset"
                select { id: "preset-{id}",
                    onchange: move |e| {
                        editor.write().edit(None, |doc| {
                            if let Some(l) = doc.text_layer_mut(id).filter(|l| !l.locked) {
                                l.style = e.value();
                                l.overrides = Style::default();
                            }
                        });
                    },
                    if custom {
                        option { value: "", disabled: true, selected: true, "Custom" }
                    }
                    for preset in styles.0.keys() {
                        option { value: "{preset}", selected: !custom && preset == &layer.style,
                            "{display_name(preset)}"
                        }
                    }
                }
            }
            label { "Font"
                select { id: "font-{id}",
                    onchange: {
                        let fonts = fonts.clone();
                        move |e| {
                            let mut stack = fonts.clone();
                            let font = e.value();
                            stack.retain(|f| f != &font);
                            stack.insert(0, font);
                            change(editor, id, None, |s| s.fonts = Some(stack));
                        }
                    },
                    for font in &data.catalog.fonts {
                        option { value: "{font.id}", selected: font.id == fonts[0],
                            "{display_name(&font.id)}"
                        }
                    }
                }
            }
            for (outline, title, color) in [(false, "Text color", style.fill), (true, "Outline color", stroke.color)] {
                label { "{title}"
                    span { class: "color-choice relative items-center gap-2 tabular-nums",
                        input {
                            r#type: "color", value: "{color}",
                            aria_label: title,
                            oninput: move |e| {
                                if let Some(color) = Color::parse(&e.value()) {
                                    change(editor, id, Some(Group::Slider(id)), |s| {
                                        if outline {
                                            s.stroke = Some(Stroke { color, width: if stroke.width == 0.0 { 0.05 } else { stroke.width } });
                                        } else {
                                            s.fill = Some(color);
                                        }
                                    });
                                }
                            },
                            onchange: move |_| editor.write().end_group(),
                            onblur: move |_| editor.write().end_group(),
                        }
                        span { aria_hidden: "true", "{color}" }
                    }
                }
            }
            label { class: "slider col-span-full",
                span { "Outline" }
                input {
                    id: "outline-{id}", class: "range range-primary range-sm", r#type: "range",
                    min: "0", max: "15", step: "1", value: "{width:.0}",
                    aria_valuetext: if width == 0.0 { "Off" } else { "{width:.0}% of text size" },
                    oninput: move |e| {
                        if let Ok(v) = e.value().parse::<f32>() {
                            change(editor, id, Some(Group::Slider(id)), |s| {
                                s.stroke = Some(Stroke { width: v / 100.0, ..stroke });
                            });
                        }
                    },
                    onchange: move |_| editor.write().end_group(),
                }
                span { class: "tabular-nums text-right", aria_hidden: "true",
                    if width == 0.0 { "Off" } else { "{width:.0}%" }
                }
            }
            label { "Horizontal"
                select { id: "align-{id}",
                    onchange: move |e| change(editor, id, None, |s| {
                        s.align = Some(match e.value().as_str() {
                            "Left" => Align::Left, "Right" => Align::Right, _ => Align::Center,
                        });
                    }),
                    for (a, text) in [(Align::Left, "Left"), (Align::Center, "Center"), (Align::Right, "Right")] {
                        option { selected: style.align == a, "{text}" }
                    }
                }
            }
            label { "Vertical"
                select { id: "valign-{id}",
                    onchange: move |e| change(editor, id, None, |s| {
                        s.valign = Some(match e.value().as_str() {
                            "Top" => VAlign::Top, "Bottom" => VAlign::Bottom, _ => VAlign::Middle,
                        });
                    }),
                    for (a, text) in [(VAlign::Top, "Top"), (VAlign::Middle, "Middle"), (VAlign::Bottom, "Bottom")] {
                        option { selected: style.valign == a, "{text}" }
                    }
                }
            }
            label { class: "col-span-full flex min-h-11 cursor-pointer items-center gap-2",
                input { class: "m-0 size-4.5", r#type: "checkbox", checked: style.uppercase,
                    onchange: move |e| change(editor, id, None, |s| s.uppercase = Some(e.checked())),
                }
                "All caps"
            }
        }
    }
}
