//! App-wide state: the catalog, its search index and the fonts.

use crate::web;
use dioxus::prelude::*;
use imgpipe::overlay::FontRegistry;
use meme_engine::catalog::{Catalog, CatalogTemplate, Latest};
use meme_engine::search::Index;
use std::rc::Rc;

fn catalog_url(path: &str) -> String {
    format!("/catalog/{path}")
}

/// The loaded catalog.
#[derive(Clone)]
pub struct Data {
    pub catalog: Rc<Catalog>,
    pub index: Rc<Index>,
}

impl PartialEq for Data {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.catalog, &other.catalog)
    }
}

impl Data {
    /// Root-relative URL of a catalog file.
    pub fn url(&self, rel: &str) -> String {
        catalog_url(rel)
    }

    pub fn template(&self, id: &str) -> Option<&CatalogTemplate> {
        self.catalog.template(id)
    }
}

pub async fn load_catalog() -> Result<Data, String> {
    let latest: Latest =
        serde_json::from_slice(&web::fetch_bytes(&catalog_url("latest.json")).await?)
            .map_err(|e| e.to_string())?;
    latest.validate()?;
    let catalog: Catalog =
        serde_json::from_slice(&web::fetch_bytes(&catalog_url(&latest.catalog)).await?)
            .map_err(|e| e.to_string())?;
    catalog.validate(&latest)?;
    let index = Index::new(&catalog.templates);
    Ok(Data {
        catalog: Rc::new(catalog),
        index: Rc::new(index),
    })
}

/// Fetches every catalog font in parallel and registers it.
pub async fn load_fonts(data: Data) -> Result<Rc<FontRegistry>, String> {
    let fetches = data.catalog.fonts.iter().map(|f| {
        let url = data.url(&f.file);
        let id = f.id.clone();
        async move { web::fetch_bytes(&url).await.map(|b| (id, b)) }
    });
    let mut registry = FontRegistry::new();
    for (id, bytes) in futures_util::future::try_join_all(fetches).await? {
        web::register_caption_font(&id, &bytes);
        registry.register(id, bytes).map_err(|e| e.to_string())?;
    }
    Ok(Rc::new(registry))
}

/// The catalog, loading or failed.
pub type CatalogState = Resource<Result<Data, String>>;
/// The fonts, once the catalog is in.
pub type FontsState = Resource<Option<Result<Rc<FontRegistry>, String>>>;

#[derive(Clone, Copy)]
pub struct AppState {
    pub catalog: CatalogState,
    pub fonts: FontsState,
}

pub fn use_app() -> AppState {
    use_context::<AppState>()
}
