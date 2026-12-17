//! Home's recent row and the complete, searchable `/drafts` collection.

use crate::components::SearchField;
use crate::editor::Renderer;
use crate::stage::DraftPreview;
use crate::state::Data;
use crate::{APP_NAME, Route, WithCatalog, web};
use dioxus::dioxus_core::{Task, spawn_forever};
use dioxus::prelude::*;
use dioxus_icons::lucide::{ArrowLeft, Trash2, X};
use gloo_timers::future::TimeoutFuture;
use imgpipe::overlay::TextRenderer;
use meme_engine::Base;
use meme_engine::draft::Draft;
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

#[component]
pub fn Drafts() -> Element {
    let settings = crate::use_settings_route();
    use_effect(|| web::set_title(&format!("Drafts · {APP_NAME}")));
    rsx! {
        header { class: "bar",
            Link { class: "btn btn-ghost btn-square", id: "home", to: Route::Picker {}, aria_label: "Home", title: "Home",
                ArrowLeft { size: 20, "aria-hidden": "true" }
            }
            crate::components::PageTitle { title: "Drafts" }
            crate::ThemeToggle {}
            Link { class: "btn btn-ghost px-2", to: settings, "Draft backups" }
        }
        main { class: "page",
            WithCatalog { child: move |data: Data| rsx! { DraftList { data, recent: false } } }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
enum Source {
    #[default]
    All,
    Templates,
    Uploads,
    Blank,
}

impl Source {
    fn matches(self, draft: &Draft, data: &Data, query: &str) -> bool {
        let source = match draft.doc.base {
            Base::Template { .. } => Self::Templates,
            Base::Upload { .. } => Self::Uploads,
            Base::Blank { .. } => Self::Blank,
        };
        (self == Self::All || self == source)
            && (query.is_empty()
                || draft
                    .doc
                    .template_id()
                    .and_then(|id| data.template(id))
                    .is_some_and(|t| t.name.to_lowercase().contains(query))
                || draft
                    .doc
                    .text_layers()
                    .any(|l| l.text.to_lowercase().contains(query)))
    }
}

type DraftsResource = Resource<Result<web::drafts::DraftList, String>>;

#[component]
pub fn DraftList(data: Data, recent: bool) -> Element {
    let settings = crate::use_settings_route();
    let deletions = use_context::<Deletions>();
    let mut drafts = use_resource(move || {
        let _ = (deletions.revision)();
        web::drafts::list()
    });
    use_context_provider(|| Renderer(Rc::new(RefCell::new(TextRenderer::new()))));
    web::use_browsing(move || matches!(&*drafts.read(), Some(Ok(_))));
    let read = drafts.read();
    let result = match &*read {
        None => return rsx! { p { class: "muted", role: "status", "Loading drafts…" } },
        Some(Err(_)) => {
            return rsx! {
                div { class: "banner error", role: "alert",
                    span { "Couldn’t read drafts. Check that your browser allows site storage." }
                    button { onclick: move |_| drafts.restart(), "Try again" }
                }
            };
        }
        Some(Ok(list)) => list,
    };
    let list = &result.drafts;
    let warning = rsx! {
        if !result.unreadable.is_empty() {
            div { class: "banner draft-warning", role: "status",
                span {
                    if result.unreadable.len() == 1 { "One saved draft is unreadable. " }
                    else { "{result.unreadable.len()} saved drafts are unreadable. " }
                    "Import a backup to restore a copy."
                }
                Link { to: settings.clone(), "Draft backups" }
            }
        }
    };
    if list.is_empty() {
        if !result.unreadable.is_empty() {
            return warning;
        }
        return if recent {
            rsx! {}
        } else {
            rsx! {
                div { class: "center", role: "status",
                    h2 { "No drafts yet" }
                    p { "Start a meme on Home. Your edits are saved in this browser." }
                    Link { class: "button primary", to: Route::Picker {}, "Choose a template" }
                    Link { to: settings, "Import a backup" }
                }
            }
        };
    }
    if !recent {
        return rsx! { StorageHint {} {warning} Collection { data, drafts } };
    }
    rsx! {
        section { class: "drafts",
            div { class: "draft-heading",
                h2 { "Continue editing" }
                Link { id: "all-drafts", to: Route::Drafts {}, "View all drafts ({list.len()})" }
            }
            {warning}
            ul { class: "draft-row m-0 flex list-none gap-(--gap) overflow-x-auto p-0",
                for d in list.iter().take(8) {
                    DraftCard {
                        key: "{d.id}", data: data.clone(), draft: d.clone(), recent: true,
                    }
                }
            }
        }
    }
}

#[component]
fn StorageHint() -> Element {
    let mut dismissed = use_signal(|| web::storage_get("ios-hint").is_some());
    rsx! {
        if !dismissed() && web::is_ios_browser() {
            div { class: "banner", role: "note",
                span { "Safari deletes this site’s data after 7 days without a visit. Add the app to your Home Screen, or export your drafts in Settings." }
                button {
                    class: "ghost icon",
                    aria_label: "Close",
                    onclick: move |_| {
                        web::storage_set("ios-hint", Some("1".into()));
                        dismissed.set(true);
                    },
                    X { size: 18, "aria-hidden": "true" }
                }
            }
        }
    }
}

#[component]
fn Collection(data: Data, drafts: DraftsResource) -> Element {
    let (mut query, mut source) = web::use_filters::<Source>("draft-filters");
    let mut imported = use_signal(|| {
        let ids = web::tab_get("view-imported")
            .and_then(|s| serde_json::from_str::<BTreeSet<String>>(&s).ok());
        if ids.is_some() {
            web::tab_set("view-imported", "");
            query.set(String::new());
            source.set(Source::All);
        }
        ids
    });
    let read = drafts.read();
    let Some(Ok(result)) = &*read else {
        return rsx! {};
    };
    let list = &result.drafts;
    let q = query().trim().to_lowercase();
    let selected = source();
    let narrowed = !q.is_empty() || selected != Source::All;
    let imported_ids = imported.read();
    let imported_only = imported_ids.is_some();
    let mut matches: Vec<_> = list
        .iter()
        .filter(|d| imported_ids.as_ref().is_none_or(|ids| ids.contains(&d.id)))
        .collect();
    let total = matches.len();
    matches.retain(|d| selected.matches(d, &data, &q));
    let count = matches.len();
    let sources = [
        (Source::All, "All"),
        (Source::Templates, "Templates"),
        (Source::Uploads, "Uploads"),
        (Source::Blank, "Blank canvases"),
    ];
    rsx! {
        SearchField {
            id: "draft-search", label: "Search drafts",
            placeholder: "Captions or templates", query,
        }
        div { class: "draft-sources flex flex-wrap gap-2 pt-4.5 max-[24rem]:grid max-[24rem]:grid-cols-2", role: "group", aria_label: "Filter drafts by source",
            for (i, (kind, label)) in sources.into_iter().enumerate() {
                button {
                    id: "source-{i}",
                    class: if selected == kind { "chip on" } else { "chip" },
                    aria_pressed: selected == kind,
                    onclick: move |_| source.set(kind),
                    "{label}"
                }
            }
        }
        div { class: "draft-heading",
            p { class: "muted small", role: "status",
                if narrowed { "{count} of {total}" } else { "{count}" }
                if imported_only { " imported" }
                if total == 1 { " draft" } else { " drafts" }
            }
            if narrowed || imported_only {
                button {
                    id: "clear-draft-filters",
                    class: "ghost",
                    onclick: move |_| {
                        query.set(String::new());
                        source.set(Source::All);
                        imported.set(None);
                        web::focus_without_scroll("draft-search");
                    },
                    "Clear filters"
                }
            }
        }
        if matches.is_empty() {
            div { class: "empty-search flex flex-col items-center px-2 py-6 text-center wrap-anywhere",
                h2 { "No matching drafts" }
                p { class: "muted", "Try another caption, template name or source." }
            }
        }
        ul { class: "draft-grid m-0 mt-2 grid list-none p-0",
            for d in matches {
                DraftCard {
                    key: "{d.id}", data: data.clone(), draft: d.clone(), recent: false,
                }
            }
        }
    }
}

/// Timers live above the router. A card can disappear during a search or
/// navigation without losing the deadline or the ability to undo.
#[derive(Clone, Copy)]
struct Deletions {
    entries: Signal<BTreeMap<String, Deletion>>,
    revision: Signal<u32>,
}

struct Deletion {
    title: String,
    updated: f64,
    deadline: Deadline,
    seconds: u32,
    task: Option<Task>,
    inline: bool,
}

// Keep existing absolute timestamps readable. A reload during a modal
// restores only the time that was left when Undo became inaccessible.
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(untagged)]
enum Deadline {
    At(f64),
    Paused { remaining_ms: u32 },
}

impl Deadline {
    fn remaining_ms(self) -> u32 {
        match self {
            Self::At(at) => (at - web::now()).clamp(0.0, 10_000.0).ceil() as u32,
            Self::Paused { remaining_ms } => remaining_ms,
        }
    }

    fn resume(&mut self) {
        if let Self::Paused { remaining_ms } = *self {
            *self = Self::At(web::now() + f64::from(remaining_ms));
        }
    }
}

pub fn use_deletions() {
    let entries = use_signal(BTreeMap::new);
    let revision = use_signal(|| 0);
    let deletions = use_context_provider(|| Deletions { entries, revision });
    use_hook(move || {
        if let Some(saved) = web::tab_get("pending-deletions")
            && let Ok(pending) =
                serde_json::from_str::<BTreeMap<String, (String, f64, Deadline)>>(&saved)
        {
            for (id, (title, updated, mut deadline)) in pending {
                deadline.resume();
                deletions.schedule(id, title, updated, deadline, false);
            }
            deletions.persist();
        }
    });
}

/// Tie the pause to the sheet's lifetime, including navigation away from it.
pub fn use_pause_deletions() {
    let deletions = use_context::<Deletions>();
    use_hook(move || deletions.set_paused(true));
    use_drop(move || deletions.set_paused(false));
}

impl Deletions {
    fn set_paused(mut self, paused: bool) {
        if self.entries.peek().is_empty() {
            return;
        }
        for entry in self.entries.write().values_mut() {
            let Some(task) = entry.task else { continue };
            if entry.seconds == 0 {
                continue; // Already deleting.
            }
            if paused {
                task.pause();
                entry.deadline = Deadline::Paused {
                    remaining_ms: entry.deadline.remaining_ms(),
                };
            } else {
                entry.deadline.resume();
                task.resume();
            }
        }
        self.persist();
    }

    fn start(self, id: String, title: &str, updated: f64) {
        // Copies can share the same first caption. Keep the distinguishing
        // number visible even if a long caption is truncated, and across reloads.
        let mut label = title.to_owned();
        let mut number = 1;
        while self.entries.peek().values().any(|e| e.title == label) {
            number += 1;
            label = format!("{number}: {title}");
        }
        self.schedule(
            id,
            label,
            updated,
            Deadline::At(web::now() + 10_000.0),
            true,
        );
        self.persist();
    }

    fn persist(self) {
        let entries = self.entries.peek();
        let pending: BTreeMap<_, _> = entries
            .iter()
            .filter(|(_, e)| e.task.is_some())
            .map(|(id, e)| (id, (&e.title, e.updated, e.deadline)))
            .collect();
        if let Ok(saved) = serde_json::to_string(&pending) {
            web::tab_set("pending-deletions", &saved);
        }
    }

    fn schedule(
        mut self,
        id: String,
        title: String,
        updated: f64,
        deadline: Deadline,
        inline: bool,
    ) {
        let key = id.clone();
        let task = spawn_forever(async move {
            loop {
                let ms = {
                    let mut entries = self.entries.write();
                    let Some(entry) = entries.get_mut(&key) else {
                        return;
                    };
                    let ms = entry.deadline.remaining_ms();
                    entry.seconds = ms.div_ceil(1000);
                    ms
                };
                if ms == 0 {
                    break;
                }
                TimeoutFuture::new((ms - 1) % 1000 + 1).await;
            }
            if web::drafts::delete(&key, updated).await.is_ok() {
                self.entries.write().remove(&key);
            } else if let Some(entry) = self.entries.write().get_mut(&key) {
                entry.task = None;
            }
            self.persist();
            *self.revision.write() += 1;
        });
        self.entries.write().insert(
            id,
            Deletion {
                title,
                updated,
                deadline,
                seconds: deadline.remaining_ms().div_ceil(1000),
                task: Some(task),
                inline,
            },
        );
    }

    fn dismiss(mut self, id: &str) {
        let mut entries = self.entries.write();
        if let Some(entry) = entries.get(id)
            && entry.seconds == 0
            && entry.task.is_some()
        {
            return; // The write has already started.
        }
        if let Some(task) = entries.remove(id).and_then(|entry| entry.task) {
            task.cancel();
        }
        drop(entries);
        self.persist();
    }
}

#[component]
pub fn DeletionNotices() -> Element {
    let deletions = use_context::<Deletions>();
    let entries = deletions.entries.read();
    rsx! {
        div { class: "deletion-notices fixed inset-x-0 z-12 mx-auto max-h-[35dvh] w-full max-w-120 overflow-y-auto",
            for (id, entry) in entries.iter().filter(|(_, e)| !e.inline || e.task.is_none()) {
                {
                    let id = id.clone();
                    let failed = entry.task.is_none();
                    rsx! {
                        div { key: "{id}", class: "banner",
                            span { role: "status", class: if failed { "wrap-anywhere" } else { "flex-1 truncate" },
                                if failed { "Couldn’t delete “{entry.title}”. Try again from Drafts." }
                                else { "Deleting “{entry.title}”" }
                            }
                            if !failed {
                                span { class: "whitespace-nowrap tabular-nums", aria_hidden: "true", "{entry.seconds} s" }
                            }
                            button {
                                aria_label: if failed { "Dismiss" } else { "Undo deletion: {entry.title}" },
                                disabled: !failed && entry.seconds == 0,
                                onclick: move |_| deletions.dismiss(&id),
                                if failed { "Dismiss" } else { "Undo" }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn DraftCard(data: Data, draft: Draft, recent: bool) -> Element {
    let mut deletions = use_context::<Deletions>();
    let countdown = use_memo({
        let id = draft.id.clone();
        move || {
            deletions
                .entries
                .read()
                .get(&id)
                .and_then(|e| e.task.map(|_| (e.seconds, e.title.clone())))
        }
    });
    use_drop({
        let id = draft.id.clone();
        move || {
            let pending = deletions.entries.peek().contains_key(&id);
            if pending && let Some(entry) = deletions.entries.write().get_mut(&id) {
                entry.inline = false;
            }
        }
    });
    let countdown = countdown();
    let pending = countdown.is_some();
    let (seconds, pending_title) = countdown.unwrap_or_default();
    let summary = draft.summary();
    let source = match &draft.doc.base {
        Base::Template { id } => data.template(id).map_or(id.as_str(), |t| &t.name),
        Base::Upload { .. } => "Your image",
        Base::Blank { .. } => "Blank canvas",
    };
    let title = if summary.is_empty() {
        source.to_owned()
    } else {
        summary
    };
    let id = draft.id;
    let updated = draft.updated;
    let date = web::edited_date(updated);
    let from = if recent {
        String::new()
    } else {
        "drafts".into()
    };
    let to = match draft.doc.template_id() {
        Some(slug) => Route::Edit {
            slug: slug.to_owned(),
            draft: id.clone(),
            from,
        },
        None => Route::EditNew {
            draft: id.clone(),
            from,
        },
    };
    rsx! {
        li { class: "draft relative min-w-0 flex-[0_0_min(48%,11.25rem)] scroll-mt-21 text-sm/[normal]",
            if pending {
                div { class: "delete-pending content-center gap-1 tabular-nums",
                    span { class: "summary max-w-full truncate px-0.5 font-semibold leading-[1.4]", dir: "auto", title: "{pending_title}", "{pending_title}" }
                    span { role: "status",
                        if seconds == 0 { "Deleting…" } else { "Deleting draft" }
                    }
                    if seconds > 0 {
                        span { aria_hidden: "true", "in {seconds} s" }
                    }
                }
            } else {
                Link { class: "relative flex flex-col no-underline", id: "draft-{id}", to, title: "{title}",
                    DraftPreview { key: "{updated}", data: data.clone(), doc: draft.doc.clone(), id: id.clone() }
                    span { class: "summary truncate px-0.5 pt-2.5 font-semibold leading-[1.4]", dir: "auto", "{title}" }
                    for layer in draft.doc.text_layers().filter(|l| !l.text.trim().is_empty()).skip(1) {
                        span { class: "sr-only", " {layer.text}" }
                    }
                    span { class: "muted flex min-h-11 items-center pr-11 pl-0.5 text-[.8rem] tabular-nums wrap-anywhere", title: "Last edited {date}",
                        span { class: "sr-only", "Last edited " }
                        "{date}"
                    }
                }
            }
            button {
                id: "delete-{id}",
                class: if pending { "primary" } else { "delete ghost icon absolute right-0 bottom-0" },
                aria_label: if pending { "Undo deletion: {pending_title}" } else { "Delete draft: {title}" },
                title: if pending { "Undo deletion: {pending_title}" } else { "Delete draft" },
                disabled: pending && seconds == 0,
                onvisible: {
                    let id = id.clone();
                    move |event| {
                        if pending && let Some(entry) = deletions.entries.write().get_mut(&id) {
                            entry.inline = event.is_intersecting().unwrap_or(true);
                        }
                    }
                },
                onclick: move |_| {
                    if pending {
                        deletions.dismiss(&id);
                    } else {
                        deletions.start(id.clone(), &title, updated);
                    }
                },
                if pending {
                    "Undo"
                } else {
                    Trash2 { size: 18, "aria-hidden": "true" }
                }
            }
        }
    }
}
