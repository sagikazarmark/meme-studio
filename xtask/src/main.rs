use std::{env, fs, path::Path};

use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use walkdir::WalkDir;

const WORKER: &str = include_str!("../../apps/web/js/sw.js");

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [task, out] if task == "prepare-app" => prepare_app(Path::new(out)),
        _ => bail!("Usage: cargo xtask prepare-app <public-dir>"),
    }
}

fn prepare_app(out: &Path) -> Result<()> {
    ensure!(
        !out.join("catalog").try_exists()?,
        "Add the catalog only after building the app shell"
    );
    ensure!(out.join("index.html").is_file(), "Missing index.html");

    // Hash URLs and contents in a stable order, including unversioned export worker files.
    let mut digest = Sha256::new();
    let mut shell = Vec::new();
    let mut wasm_count = 0;
    for entry in WalkDir::new(out).sort_by_file_name() {
        let entry = entry?;
        if !entry.file_type().is_file()
            || entry.file_name() == "_headers"
            || entry.file_name() == "sw.js"
        {
            continue;
        }
        let path = entry.path();
        let relative = path.strip_prefix(out)?;
        if relative.parent() == Some(Path::new("assets"))
            && relative.extension().is_some_and(|ext| ext == "wasm")
        {
            wasm_count += 1;
        }
        let url = if relative == Path::new("index.html") {
            String::from("/")
        } else {
            let name = relative.to_str().context("Non-UTF-8 asset path")?;
            format!("/{}", name.replace(std::path::MAIN_SEPARATOR, "/"))
        };
        digest.update(&url);
        digest.update(fs::read(path).with_context(|| format!("Reading {}", path.display()))?);
        shell.push(url);
    }
    ensure!(wasm_count == 1, "Expected one app WASM file in assets/");

    let hash = format!("{:x}", digest.finalize());
    let version = &hash[..16];
    let precache = serde_json::to_string(&shell)?;
    let script =
        format!("const SHELL_VERSION = \"{version}\";\nconst PRECACHE = {precache};\n{WORKER}");
    fs::write(out.join("sw.js"), script).context("Writing sw.js")
}
