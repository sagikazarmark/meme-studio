//! What a document is drawn on, resolved for display and export: a catalog
//! template, an upload kept on the device, or a blank canvas.

use crate::state::Data;
use crate::web;
use meme_engine::catalog::CatalogTemplate;
use meme_engine::edit::base_size;
use meme_engine::{Base, MemeDoc};

#[derive(Clone, Debug, PartialEq)]
pub struct BaseView {
    /// Base image size in px.
    pub size: [u32; 2],
    /// Image shown in the editor; `None` for a blank canvas.
    pub preview_url: Option<String>,
    /// Full-size image for the export; `None` for a blank canvas.
    pub export_url: Option<String>,
    /// Shown in the title bar and used in alt text.
    pub name: String,
    pub template: Option<CatalogTemplate>,
}

/// Why a draft or its base can't be opened.
#[derive(Clone, Debug, PartialEq)]
pub enum OpenError {
    /// The template id is not in the catalog.
    UnknownTemplate(String),
    /// The uploaded image is no longer stored on this device.
    MissingUpload,
    Storage,
    MissingDraft,
    InvalidDraft,
    WrongTemplate,
}

impl BaseView {
    pub fn template(data: &Data, t: &CatalogTemplate) -> Self {
        Self {
            size: t.size,
            preview_url: Some(data.url(&t.images.editor)),
            export_url: Some(data.url(&t.images.master)),
            name: t.name.clone(),
            template: Some(t.clone()),
        }
    }

    /// Resolves `doc`'s base; uploads need their object URL from storage.
    pub async fn resolve(data: &Data, doc: &MemeDoc) -> Result<Self, OpenError> {
        match &doc.base {
            Base::Template { id } => data
                .template(id)
                .map(|t| Self::template(data, t))
                .ok_or_else(|| OpenError::UnknownTemplate(id.clone())),
            Base::Upload { blob, .. } => {
                let url = web::drafts::image_url(blob)
                    .await
                    .map_err(|_| OpenError::Storage)?
                    .ok_or(OpenError::MissingUpload)?;
                Ok(Self {
                    size: base_size(doc, None).unwrap_or([1, 1]),
                    preview_url: Some(url.clone()),
                    export_url: Some(url),
                    name: "Your image".into(),
                    template: None,
                })
            }
            Base::Blank { .. } => Ok(Self {
                size: base_size(doc, None).unwrap_or([1, 1]),
                preview_url: None,
                export_url: None,
                name: "Blank canvas".into(),
                template: None,
            }),
        }
    }
}
