//! Exercise the actual release through the app's types, without depending
//! on the authoring workspace. Run with `CATALOG_DIR=... just check-catalog`.

use meme_engine::catalog::{Catalog, Latest};
use meme_engine::{edit, export, render};
use std::{fs, path::PathBuf};

#[test]
#[ignore = "requires a published catalog directory"]
fn release_is_usable_by_the_editor() {
    let root = PathBuf::from(std::env::var_os("CATALOG_DIR").expect("set CATALOG_DIR"))
        .canonicalize()
        .unwrap();
    let asset = |name: &str| {
        let path = root
            .join(name)
            .canonicalize()
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(
            path.starts_with(&root) && path.is_file() && path.metadata().unwrap().len() > 0,
            "{name}"
        );
        path
    };
    let latest: Latest = serde_json::from_slice(&fs::read(asset("latest.json")).unwrap()).unwrap();
    latest.validate().unwrap();
    let mut catalog: Catalog =
        serde_json::from_slice(&fs::read(asset(&latest.catalog)).unwrap()).unwrap();
    catalog.validate(&latest).unwrap();
    let mut fonts = imgpipe::overlay::FontRegistry::new();
    for font in &catalog.fonts {
        fonts
            .register(&font.id, fs::read(asset(&font.file)).unwrap())
            .unwrap();
        asset(&font.licence_file);
    }
    let mut renderer = imgpipe::overlay::TextRenderer::new();
    let mut warnings = Vec::new();
    for template in &catalog.templates {
        let images = &template.images;
        for name in [&images.thumb, &images.editor, &images.master, &images.card] {
            asset(name);
        }
        let mut doc = meme_engine::from_template(template);
        for layer in doc.text_layers() {
            meme_engine::layer_box(&doc, layer, &catalog.styles).unwrap();
        }
        for example in &template.examples {
            assert_eq!(
                example.captions.len(),
                template.boxes.len(),
                "{}",
                template.id
            );
            edit::fill_example(&mut doc, &example.captions);
            let job = export::job(&doc, template.size, &catalog.styles, vec![]).unwrap();
            for tb in &job.boxes {
                let layout = render::layout(&mut renderer, tb, &fonts, job.aspect).unwrap();
                let clipped = render::clipped(&mut renderer, &fonts, tb, &layout, job.aspect);
                if clipped || layout.overflow || !layout.missing.is_empty() {
                    warnings.push(format!(
                        "{} {:?}: clipped={clipped}, overflow={}, missing={:?}",
                        template.id, tb.text, layout.overflow, layout.missing
                    ));
                }
            }
        }
    }
    assert!(
        warnings.is_empty(),
        "Export warnings:\n{}",
        warnings.join("\n")
    );
    catalog.schema_version += 1;
    assert!(catalog.validate(&latest).is_err());
    catalog.schema_version = latest.schema_version;
    catalog.fonts.clear();
    assert!(catalog.validate(&latest).is_err());
}
