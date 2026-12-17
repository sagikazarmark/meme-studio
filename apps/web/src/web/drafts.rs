//! IndexedDB stores one JSON document per draft and one Blob per upload.
//! Portable backups embed each referenced image once as a data URL.

mod autosave;
pub use autosave::{SaveState, use_autosave};

use super::{download, import_image, js_error, now, random_id, take_file, upload};
use crate::base::OpenError;
use gloo_net::http::Request;
use js_sys::{Array, Map};
use meme_engine::draft::Draft;
use meme_engine::{Base, MEME_DOC_VERSION, edit};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use wasm_bindgen::prelude::*;
use web_sys::{Blob, BlobPropertyBag, File};

#[wasm_bindgen(module = "/js/web.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = draftInsert)]
    async fn draft_insert(documents: &Array, images: &Map) -> Result<(), JsValue>;
    #[wasm_bindgen(catch, js_name = blobUrl)]
    async fn blob_url(id: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = draftGet)]
    async fn draft_get(id: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = draftList)]
    async fn draft_list() -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = draftDelete)]
    async fn draft_delete(id: &str, updated: f64) -> Result<(), JsValue>;
    #[wasm_bindgen(catch, js_name = blobDataUrl)]
    async fn blob_data_url(id: &str, width: u32, height: u32) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = storagePersisted)]
    async fn storage_persisted_js() -> JsValue;
}

pub async fn storage_persisted() -> bool {
    storage_persisted_js().await.is_truthy()
}

pub async fn image_url(id: &str) -> Result<Option<String>, String> {
    Ok(blob_url(id).await.map_err(js_error)?.as_string())
}

async fn insert(drafts: &[Draft], images: &Map) -> Result<(), String> {
    let rows = Array::new();
    for draft in drafts {
        rows.push(
            &serde_json::to_string(draft)
                .map_err(|e| e.to_string())?
                .into(),
        );
    }
    draft_insert(&rows, images).await.map_err(js_error)
}

/// Store the base image and its first draft together, or neither.
pub async fn create(file: Option<File>) -> Result<String, String> {
    let images = Map::new();
    let doc = if let Some(file) = file {
        let image = import_image(file).await?;
        let id = random_id();
        images.set(&JsValue::from_str(&id), &image.blob);
        edit::from_upload(&id, image.size, "top text", "bottom text")
    } else {
        edit::blank("your text")
    };
    let id = random_id();
    insert(
        &[Draft {
            id: id.clone(),
            updated: now(),
            doc,
        }],
        &images,
    )
    .await
    .map_err(|_| "storage")?;
    Ok(id)
}

fn valid(draft: &Draft) -> bool {
    let mut layers = BTreeSet::new();
    !draft.id.is_empty()
        && draft.doc.v == MEME_DOC_VERSION
        && !draft.doc.layers.is_empty()
        && draft
            .doc
            .guides
            .iter()
            .all(|g| (0.0..=1.0).contains(&g.position))
        && draft
            .doc
            .text_layers()
            .all(|l| l.id != u32::MAX && layers.insert(l.id))
        && match &draft.doc.base {
            Base::Template { id } => !id.is_empty(),
            Base::Upload { blob, size } => !blob.is_empty() && !size.contains(&0),
            Base::Blank { size, .. } => !size.contains(&0),
        }
}

fn parse(id: &str, value: JsValue) -> Option<Draft> {
    let draft: Draft = serde_json::from_str(&value.as_string()?).ok()?;
    (draft.id == id && valid(&draft)).then_some(draft)
}

pub async fn get(id: &str) -> Result<Draft, OpenError> {
    let value = draft_get(id).await.map_err(|_| OpenError::Storage)?;
    if value.is_undefined() {
        return Err(OpenError::MissingDraft);
    }
    let pair = Array::from(&value);
    let key = pair.get(0).as_string().ok_or(OpenError::InvalidDraft)?;
    parse(&key, pair.get(1)).ok_or(OpenError::InvalidDraft)
}

pub struct DraftList {
    pub drafts: Vec<Draft>,
    pub unreadable: Vec<String>,
}

pub async fn list() -> Result<DraftList, String> {
    let rows = Array::from(&draft_list().await.map_err(js_error)?);
    let mut drafts = Vec::new();
    let mut unreadable = Vec::new();
    for row in rows.iter() {
        let pair = Array::from(&row);
        let id = pair.get(0).as_string().unwrap_or_default();
        if let Some(draft) = parse(&id, pair.get(1)) {
            drafts.push(draft);
        } else {
            unreadable.push(if id.is_empty() {
                "Unknown draft".into()
            } else {
                id
            });
        }
    }
    drafts.sort_by(|a, b| b.updated.total_cmp(&a.updated));
    Ok(DraftList { drafts, unreadable })
}

pub async fn delete(id: &str, updated: f64) -> Result<(), String> {
    draft_delete(id, updated).await.map_err(js_error)
}

const BACKUP_FORMAT: &str = "meme-studio-drafts";

#[derive(Serialize, Deserialize)]
struct Backup {
    format: String,
    version: u8,
    exported: f64,
    drafts: Vec<Draft>,
    #[serde(default)]
    blobs: BTreeMap<String, String>,
}

/// Hold the exact snapshot the user reviews until they choose to download it.
pub struct PreparedBackup {
    pub skipped: Vec<String>,
    pub count: usize,
    file: Blob,
}

pub async fn prepare_backup() -> Result<PreparedBackup, String> {
    let list = list().await?;
    let mut skipped: Vec<_> = list
        .unreadable
        .into_iter()
        .map(|id| format!("Draft {id}: unreadable data"))
        .collect();
    let mut drafts = Vec::new();
    let mut blobs = BTreeMap::new();
    let mut checked = BTreeMap::new();
    for draft in list.drafts {
        if let Base::Upload { blob, size } = &draft.doc.base {
            // Copies can share an image. Check each distinct reference once,
            // including failures, and never write an unimportable reference.
            let key = (blob.clone(), *size);
            let available = if let Some(&known) = checked.get(&key) {
                known
            } else {
                let url = blob_data_url(blob, size[0], size[1])
                    .await
                    .ok()
                    .and_then(|v| v.as_string());
                let available = url.is_some();
                if let Some(url) = url {
                    blobs.insert(blob.clone(), url);
                }
                checked.insert(key, available);
                available
            };
            if !available {
                let summary = draft.summary();
                let name = if summary.is_empty() {
                    "Your image"
                } else {
                    &summary
                };
                skipped.push(format!(
                    "{name} ({}): missing or unreadable image",
                    draft.id
                ));
                continue;
            }
        }
        drafts.push(draft);
    }
    let backup = Backup {
        format: BACKUP_FORMAT.into(),
        version: 1,
        exported: now(),
        drafts,
        blobs,
    };
    let text = serde_json::to_string(&backup).map_err(|e| e.to_string())?;
    let options = BlobPropertyBag::new();
    options.set_type("application/json");
    let parts = js_sys::Array::of1(&text.into());
    let file = Blob::new_with_str_sequence_and_options(&parts, &options).map_err(js_error)?;
    Ok(PreparedBackup {
        skipped,
        count: backup.drafts.len(),
        file,
    })
}

impl PreparedBackup {
    pub fn download(&self) -> Result<usize, String> {
        let date = js_sys::Date::new_0().to_iso_string().slice(0, 10);
        download(&format!("{BACKUP_FORMAT}-{date}.json"), &self.file).map_err(
            |_| "Couldn’t download the backup. Allow downloads for this site and try again.",
        )?;
        Ok(self.count)
    }
}

pub async fn import(input_id: &str) -> Result<Vec<String>, String> {
    let file = take_file(input_id).ok_or("Choose a backup file to import.")?;
    let text = file
        .text()
        .await
        .ok()
        .and_then(|value| value.as_string())
        .ok_or(
            "Couldn’t read this file. Check that it’s available on this device and try again.",
        )?;
    let (drafts, images) = decode_backup(&text).await.map_err(|_| {
        "This isn’t a complete Meme Studio backup. Choose the .json file created with Export drafts in Settings."
    })?;
    insert(&drafts, &images).await.map_err(|_| {
        "Couldn’t save the imported drafts. Check browser storage and available space, then try again."
    })?;
    Ok(drafts.into_iter().map(|d| d.id).collect())
}

async fn decode_backup(text: &str) -> Result<(Vec<Draft>, Map), String> {
    let mut backup: Backup = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if backup.format != BACKUP_FORMAT || backup.version != 1 {
        return Err("not a supported drafts file".into());
    }
    // Restore as copies: existing work is never overwritten, and shared
    // uploads still have exactly one copy in the restored set.
    let mut ids = BTreeSet::new();
    let mut uploads = BTreeMap::new();
    for draft in &mut backup.drafts {
        if !valid(draft) || !ids.insert(draft.id.clone()) {
            return Err("invalid or duplicate draft".into());
        }
        draft.id = random_id();
        if let Base::Upload { blob, size } = &mut draft.doc.base {
            let (new_id, expected) = uploads
                .entry(blob.clone())
                .or_insert_with(|| (random_id(), *size));
            if size != expected || !backup.blobs.contains_key(blob) {
                return Err("missing or inconsistent draft image".into());
            }
            blob.clone_from(new_id);
        }
    }
    // Decode and check everything before opening the write transaction.
    let images = Map::new();
    for (id, url) in backup.blobs {
        let (new_id, expected) = uploads.get(&id).ok_or("unreferenced draft image")?;
        if !url.starts_with("data:image/jpeg;base64,") && !url.starts_with("data:image/png;base64,")
        {
            return Err("invalid draft image".into());
        }
        let response = Request::get(&url).send().await.map_err(|e| e.to_string())?;
        let blob = web_sys::Response::from(response)
            .blob()
            .map_err(js_error)?
            .await
            .map_err(js_error)?
            .dyn_into::<Blob>()
            .map_err(js_error)?;
        if upload::dimensions(&blob).await? != *expected {
            return Err("incorrect draft image dimensions".into());
        }
        images.set(&JsValue::from_str(new_id), &blob);
    }
    Ok((backup.drafts, images))
}
