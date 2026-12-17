//! `/settings`: draft backups and credits.

use crate::{APP_NAME, Loading, Route, state, web};
use dioxus::prelude::*;
use dioxus_icons::lucide::{ArrowLeft, Download, Upload};

#[component]
pub fn Settings(query: String) -> Element {
    use_effect(|| web::set_title(&format!("Settings · {APP_NAME}")));
    let mut catalog = state::use_app().catalog;
    let back = match query
        .strip_prefix("back=")
        .and_then(|path| path.parse::<Route>().ok())
    {
        Some(route @ (Route::Drafts {} | Route::Edit { .. } | Route::EditNew { .. })) => route,
        _ => Route::Picker {},
    };

    rsx! {
        header { class: "bar",
            Link { class: "btn btn-ghost btn-square", to: back, aria_label: "Back", title: "Back",
                ArrowLeft { size: 20, "aria-hidden": "true" }
            }
            crate::components::PageTitle { title: "Settings" }
            crate::ThemeToggle {}
        }
        main { class: "page narrow",
            DraftsSection {}
            section {
                h2 { "Credits" }
                match &*catalog.read() {
                    None => rsx! { Loading {} },
                    Some(Err(_)) => rsx! {
                        p { class: "muted", "Credits are unavailable until the template list loads." }
                        button { onclick: move |_| catalog.restart(), "Retry loading templates" }
                    },
                    Some(Ok(data)) => {
                        let names = data.catalog.fonts.iter().map(|f| f.id.as_str()).collect::<Vec<_>>().join(", ");
                        rsx! {
                            p { class: "font-credits", "Fonts: Inter, {names}. Licensed under the SIL Open Font License." }
                            ul { class: "licences",
                                li { class: "flex items-center justify-between gap-3",
                                    span { "Inter (UI)" }
                                    a { class: "py-3", href: asset!("/assets/fonts/inter-licence.txt"), aria_label: "Inter licence", "Licence" }
                                }
                                for f in data.catalog.fonts.iter() {
                                    li { class: "flex items-center justify-between gap-3",
                                        span { "{f.id} ({f.licence})" }
                                        a { class: "py-3", href: data.url(&f.licence_file), aria_label: "{f.id} licence", "Licence" }
                                    }
                                }
                            }
                            p { "Template images come from memegen.link and similar public collections. Their rights belong to their owners." }
                            h3 { "Software" }
                            ul { class: "muted small",
                                li { "This software is based in part on the work of the Independent JPEG Group." }
                                li { "libwebp © Google Inc. (BSD-3-Clause)" }
                                li { "HarfRust, read-fonts, tiny-skia, Dioxus, imgpipe and the Rust crates they use (MIT / Apache-2.0 and compatible licences)" }
                            }
                        }
                    },
                }
            }
        }
    }
}

fn backup_message(action: &str, result: Result<usize, String>) -> String {
    match result {
        Ok(1) => format!("{action} one draft."),
        Ok(n) => format!("{action} {n} drafts."),
        Err(e) => e,
    }
}

/// Backup of drafts and uploads: browsers (Safari above all) may delete
/// site data, so the user can keep a copy.
#[component]
fn DraftsSection() -> Element {
    let mut message = use_signal(|| None::<String>);
    let mut pending = use_signal(|| None::<&'static str>);
    let mut partial = use_signal(|| None::<web::drafts::PreparedBackup>);
    let mut imported = use_signal(Vec::<String>::new);
    let busy = pending().is_some();
    let persisted = use_resource(web::drafts::storage_persisted);
    let status = match *persisted.read() {
        Some(true) => "The browser keeps your drafts until you delete them.",
        Some(false) => {
            "The browser may delete your drafts when space runs low or after a while without a visit. Export them to keep a copy."
        }
        None => "",
    };
    rsx! {
        section {
            h2 { "Drafts" }
            p { "{status}" }
            p { "Importing adds copies and keeps your current drafts." }
            div { class: "actions mt-2.5 flex flex-wrap gap-3", aria_busy: busy,
                button {
                    class: "primary",
                    disabled: busy,
                    onclick: move |_| async move {
                        if pending().is_some() { return; }
                        partial.set(None);
                        pending.set(Some("Exporting drafts…"));
                        imported.write().clear();
                        match web::drafts::prepare_backup().await {
                            Ok(backup) if !backup.skipped.is_empty() => {
                                message.set(Some(if backup.count == 0 {
                                    "No drafts could be backed up. Try importing an earlier backup.".into()
                                } else {
                                    "Review the drafts that will be left out of this backup.".into()
                                }));
                                partial.set(Some(backup));
                            }
                            Ok(backup) if backup.count == 0 => message.set(Some("No drafts to export yet.".into())),
                            Ok(backup) => message.set(Some(backup_message("Exported", backup.download()))),
                            Err(_) => message.set(Some("Couldn’t read drafts for backup. Allow site storage and try again.".into())),
                        }
                        pending.set(None);
                    },
                    Download { size: 18, "aria-hidden": "true" }
                    "Export drafts"
                }
                input {
                    r#type: "file",
                    id: "import-drafts",
                    class: "sr-only",
                    accept: "application/json,.json",
                    disabled: busy,
                    onchange: move |_| async move {
                        if pending().is_some() { return; }
                        partial.set(None);
                        pending.set(Some("Importing drafts…"));
                        let result = web::drafts::import("import-drafts").await;
                        imported.set(result.as_ref().cloned().unwrap_or_default());
                        message.set(Some(backup_message("Imported", result.map(|ids| ids.len()))));
                        pending.set(None);
                    },
                }
                label { class: "button", r#for: "import-drafts",
                    Upload { size: 18, "aria-hidden": "true" }
                    "Import drafts"
                }
            }
            p { role: "status",
                if let Some(action) = pending() {
                    span { class: "loading loading-sm mr-2", aria_hidden: "true" }
                    "{action}"
                } else if let Some(m) = message() {
                    "{m}"
                }
            }
            if !busy && !imported.read().is_empty() {
                button {
                    class: "primary",
                    onclick: move |_| {
                        if let Ok(ids) = serde_json::to_string(&*imported.read()) {
                            web::tab_set("view-imported", &ids);
                            web::tab_set("meme-studio-position:/drafts", "null");
                        }
                        navigator().push(Route::Drafts {});
                    },
                    "View imported drafts"
                }
            }
            if let Some(backup) = &*partial.read() {
                div { class: "backup-review wrap-anywhere",
                    h3 { "Excluded from backup ({backup.skipped.len()})" }
                    ul {
                        for item in &backup.skipped {
                            li { dir: "auto", "{item}" }
                        }
                    }
                    div { class: "actions mt-2.5 flex flex-wrap gap-3",
                        button {
                            onclick: move |_| {
                                partial.set(None);
                                message.set(None);
                            },
                            "Cancel"
                        }
                        if backup.count > 0 {
                            button {
                                class: "primary",
                                onclick: move |_| {
                                    if let Some(reviewed) = partial.write().take() {
                                        message.set(Some(backup_message("Exported", reviewed.download())));
                                    }
                                },
                                if backup.count == 1 { "Export 1 recoverable draft" }
                                else { "Export {backup.count} recoverable drafts" }
                            }
                        }
                    }
                }
            }
        }
    }
}
