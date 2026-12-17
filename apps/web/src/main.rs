//! Meme Studio: a Dioxus view over `meme-engine`.

mod base;
mod caption_style;
mod components;
mod drafts;
mod editor;
mod export_sheet;
mod guides;
mod picker;
mod selection;
mod settings;
mod stage;
mod state;
mod web;

use dioxus::prelude::*;
use dioxus_icons::lucide::{Moon, Sun};
use state::{AppState, load_catalog, load_fonts};

const APP_NAME: &str = "Meme Studio";
const CSS: Asset = asset!("/assets/studio.css");
const INTER: Asset = asset!("/assets/fonts/inter.woff2");

pub use routes::Route;

mod routes {
    // The derive emits unreachable code after the catch-all route.
    #![allow(unreachable_code)]
    use super::NotFound;
    use crate::drafts::Drafts;
    use crate::editor::{Edit, EditNew};
    use crate::picker::Picker;
    use crate::settings::Settings;
    use dioxus::prelude::*;

    #[derive(Routable, Clone, PartialEq, Debug)]
    #[rustfmt::skip]
    pub enum Route {
    #[route("/")]
    Picker {},
    #[route("/drafts")]
    Drafts {},
    #[route("/t/:slug?:draft&:from")]
    Edit { slug: String, draft: String, from: String },
    #[route("/new?:draft&:from")]
    EditNew { draft: String, from: String },
    #[route("/settings?:..query")]
    Settings { query: String },
    #[route("/:..segments")]
    NotFound { segments: Vec<String> },
    }
}

fn use_settings_route() -> Route {
    let origin = use_route::<Route>();
    Route::Settings {
        query: format!("back={origin}"),
    }
}

fn main() {
    web::restore_theme();
    dioxus::launch(App);
}

#[component]
fn ThemeToggle() -> Element {
    rsx! {
        components::button::Button {
            id: "theme-toggle", class: "btn-ghost btn-square",
            onclick: move |_| web::toggle_theme(),
            span { class: "to-dark", title: "Switch to dark theme",
                Moon { size: 20, "aria-hidden": "true" }
                span { class: "sr-only", "Switch to dark theme" }
            }
            span { class: "to-light", title: "Switch to light theme",
                Sun { size: 20, "aria-hidden": "true" }
                span { class: "sr-only", "Switch to light theme" }
            }
        }
    }
}

#[component]
fn App() -> Element {
    let catalog = use_resource(load_catalog);
    // Fonts load as soon as the catalog is in, on every page, so the editor
    // opens with them ready.
    let fonts = use_resource(move || async move {
        let data = catalog.read().as_ref()?.as_ref().ok()?.clone();
        Some(load_fonts(data).await)
    });
    use_context_provider(|| AppState { catalog, fonts });
    drafts::use_deletions();
    use_hook(web::install_viewport);
    // Once the catalog is in, so its install doesn't compete with the first
    // screen (see `registerServiceWorker` in js/web.js).
    use_effect(move || {
        if matches!(&*catalog.read(), Some(Ok(_))) {
            web::register_service_worker();
        }
    });

    rsx! {
        // Dioxus resolves fingerprinted asset URLs in RSX, not inside CSS files.
        document::Style {
            "@font-face {{
                font-family: 'Studio Inter';
                src: url('{INTER}') format('woff2');
                font-weight: 100 900;
                font-display: swap;
            }}"
        }
        document::Stylesheet { href: CSS }
        document::Meta { name: "theme-color", content: "#3e50dd" }
        document::Link { rel: "manifest", href: "/manifest.webmanifest" }
        document::Link { rel: "icon", href: "/icons/brand.svg", r#type: "image/svg+xml" }
        document::Link { rel: "apple-touch-icon", href: "/icons/icon-180.png" }
        document::Meta { name: "apple-mobile-web-app-capable", content: "yes" }
        div { class: "app min-h-dvh", lang: "en",
            div { id: "conflict-notice", class: "banner", role: "status", hidden: true,
                span { "This draft changed in another tab. Your edits are saved in a separate copy." }
                button {
                    onclick: move |_| web::hide_conflict_notice(),
                    "Dismiss"
                }
            }
            Router::<Route> {}
            drafts::DeletionNotices {}
        }
    }
}

/// Shown while the catalog loads.
#[component]
pub fn Loading() -> Element {
    rsx! {
        div { class: "center muted", role: "status", "Loading…" }
    }
}

/// The catalog could not be loaded: offline on a first visit, or a server error.
#[component]
pub fn CatalogError() -> Element {
    let settings = use_settings_route();
    let mut catalog = state::use_app().catalog;
    let body = if web::is_online() {
        "The editor needs the template list and fonts. Check your connection and try again."
    } else {
        "You’re offline. The editor needs templates and fonts that aren’t available on this device. Reconnect and try again."
    };
    rsx! {
        div { class: "center notice", role: "alert",
            h1 { "Couldn’t load the templates" }
            p { "{body}" }
            button { class: "primary", onclick: move |_| catalog.restart(), "Try again" }
            p { "You can still export or import drafts saved in this browser." }
            Link { to: settings, "Open draft backups" }
        }
    }
}

#[component]
pub fn NotFound(segments: Vec<String>) -> Element {
    rsx! { MissingPage { message: "This page doesn’t exist." } }
}

#[component]
fn MissingPage(message: String) -> Element {
    rsx! {
        div { class: "center notice",
            h1 { "Nothing here" }
            p { "{message}" }
            Link { class: "button primary", to: Route::Picker {}, "Back to Home" }
        }
    }
}

/// Renders `child` with the loaded catalog, or the loading and error states.
#[component]
pub fn WithCatalog(child: Callback<state::Data, Element>) -> Element {
    let app = state::use_app();
    let catalog = app.catalog.read();
    match &*catalog {
        None => rsx! { Loading {} },
        Some(Err(_)) => rsx! { CatalogError {} },
        Some(Ok(data)) => child.call(data.clone()),
    }
}
