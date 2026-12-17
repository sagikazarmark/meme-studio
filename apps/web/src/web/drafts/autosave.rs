//! Bind a draft's lifetime to one editor. The browser owns the pending
//! snapshot and flushes it on page hide or route change.

use crate::{Route, web};
use dioxus::prelude::*;
use meme_engine::Editor;
use meme_engine::draft::Draft;
use std::rc::Rc;
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/js/web.js")]
extern "C" {
    #[derive(Clone)]
    type Autosave;
    #[wasm_bindgen(constructor)]
    fn new(report: &Closure<dyn FnMut(JsValue)>, updated: Option<f64>) -> Autosave;
    #[wasm_bindgen(method)]
    fn schedule(this: &Autosave, json: &str);
    #[wasm_bindgen(method)]
    fn flush(this: &Autosave);
    #[wasm_bindgen(method)]
    fn dispose(this: &Autosave);
}

#[derive(Clone, Copy, PartialEq)]
pub enum SaveState {
    New,
    Saving,
    Saved,
    Failed,
}

pub fn use_autosave(
    editor: Signal<Editor>,
    initial: Option<&Draft>,
) -> (Signal<SaveState>, Callback<()>) {
    let mut state = use_signal(|| {
        if initial.is_some() {
            SaveState::Saved
        } else {
            SaveState::New
        }
    });
    let updated = initial.map(|d| d.updated);
    let (writer, _report) = dioxus::dioxus_core::use_hook_with_cleanup(
        move || {
            let report = Rc::new(Closure::<dyn FnMut(JsValue)>::new(move |e: JsValue| {
                state.set(if e.is_undefined() {
                    SaveState::Saved
                } else {
                    SaveState::Failed
                });
            }));
            (Autosave::new(&report, updated), report)
        },
        |(writer, _)| writer.dispose(),
    );
    let mut id = use_signal(|| initial.map(|d| d.id.clone()));
    let revision = use_memo(move || editor.read().revision());
    let route = use_route::<Route>();
    let retry = use_callback({
        let writer = writer.clone();
        move |()| {
            state.set(SaveState::Saving);
            writer.flush();
        }
    });
    use_effect(move || {
        if revision() == 0 {
            return;
        }
        let id = id
            .write()
            .get_or_insert_with(|| {
                let id = web::random_id();
                // Use the same query parameters as links and reloads, including
                // the originating list, without remounting the active editor.
                let mut url = route.clone();
                if let Route::Edit { draft, .. } | Route::EditNew { draft, .. } = &mut url {
                    draft.clone_from(&id);
                    web::replace_url(&url.to_string());
                }
                id
            })
            .clone();
        let draft = Draft {
            id,
            updated: web::now(),
            doc: editor.peek().doc().clone(),
        };
        match serde_json::to_string(&draft) {
            Ok(json) => {
                state.set(SaveState::Saving);
                writer.schedule(&json);
            }
            Err(_) => state.set(SaveState::Failed),
        }
    });
    (state, retry)
}
