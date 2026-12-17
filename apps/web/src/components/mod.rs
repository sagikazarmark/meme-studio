// Components from sagikazarmark/dioxus-daisyui-components
// at 706c7a0916b7a6450cd90c059a7395a47672ddbc. Keep the registry's full prop API.
#[allow(dead_code)]
pub mod button;
#[allow(dead_code)]
pub mod kbd;

use dioxus::prelude::*;
use dioxus_icons::lucide::{Search, X};

#[component]
pub fn Brand() -> Element {
    rsx! {
        span { class: "brand flex items-center gap-2 whitespace-nowrap font-extrabold tracking-[-.04em]",
            img { class: "max-[44rem]:size-7.5 max-[22rem]:size-6.5", src: "/icons/brand.svg", width: "31", height: "31", alt: "" }
            "{crate::APP_NAME}"
        }
    }
}

#[component]
pub fn PageTitle(title: String) -> Element {
    rsx! {
        Brand {}
        h1 { class: "title", title: "{title}", "{title}" }
    }
}

#[component]
pub fn SearchField(
    id: &'static str,
    label: &'static str,
    placeholder: &'static str,
    mut query: Signal<String>,
) -> Element {
    rsx! {
        div { class: "search relative flex min-w-0 flex-1 items-center",
            Search { size: 18, class: "absolute left-4 muted pointer-events-none", "aria-hidden": "true" }
            input {
                class: "w-full min-w-0 tracking-[-.015em]",
                r#type: "search", id, aria_label: label, placeholder, autocomplete: "off",
                value: "{query}", oninput: move |e| query.set(e.value()),
            }
            if !query.read().is_empty() {
                button {
                    class: "ghost icon absolute right-0", aria_label: "Clear search", title: "Clear search",
                    onclick: move |_| {
                        query.set(String::new());
                        crate::web::focus_without_scroll(id);
                    },
                    X { size: 18, "aria-hidden": "true" }
                }
            }
        }
    }
}

#[component]
pub fn SheetHeading(id: &'static str, title: String, onclose: EventHandler) -> Element {
    rsx! {
        div { class: "sheet-heading sticky top-0 z-1 -mr-2.5 flex items-center justify-between gap-3 bg-base-100 pt-3.5 pb-1.5",
            h2 { id, tabindex: "-1", autofocus: true, "{title}" }
            button { class: "ghost icon", aria_label: "Close", title: "Close", onclick: move |_| onclose.call(()),
                X { size: 20, "aria-hidden": "true" }
            }
        }
    }
}
