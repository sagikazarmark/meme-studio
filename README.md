# Meme Studio

A browser-based meme editor built with Dioxus and [imgpipe](https://crates.io/crates/imgpipe).
Pick a template, open a local image or start with a blank canvas. Editing,
drafts, backups and image export all run in the browser.

## Run locally

Enter `devenv shell` at the repository root. For hot reload, run `just dev`
in the catalog project and `just dev` here. Open http://localhost:8080.
Dioxus proxies `/catalog/` to `http://127.0.0.1:8790/catalog/`.

Use Tailwind utilities in `apps/web/src/` for component layout and spacing.
Keep daisyUI themes, shared styles and editor-specific rules (such as drag
handles and on-screen keyboard layout) in `apps/web/style.css`.

`just dev` watches both and generates `apps/web/assets/studio.css`, the
stylesheet bundled by Dioxus. `just build` and `just check-wasm` also run
`just build-css`; run it first if invoking Cargo or `dx` directly. The
[Dioxus daisyUI registry](https://github.com/sagikazarmark/dioxus-daisyui-components)
installs components into `apps/web/src/components/` so Tailwind scans their
classes alongside the app. Icons come from `dioxus-icons`.

The app always fetches `/catalog/latest.json`, the referenced catalog JSON,
fonts and images from the same origin. The [catalog schema](crates/meme-engine/src/catalog.rs)
lives in the engine.

## Build and test

```sh
just check                 # Engine and rendering tests
just check-wasm            # Browser app and export worker
CATALOG_DIR=/path/to/catalog just check-catalog  # Read and validate a built release
just build                 # Static app only; the host supplies /catalog/
just sizes                 # Sizes of the built modules
```

For a complete static site, set `CATALOG_DIR` to the directory containing
`latest.json`. Each command below validates and copies that snapshot alongside
the app in `target/preview/`:

```sh
export CATALOG_DIR=/path/to/catalog
just build-preview            # Self-contained files for static hosting
just preview-app              # Serve at http://127.0.0.1:8788
just e2e                      # Chromium smoke tests on the same port
just deploy-app-preview demo  # Upload a Cloudflare preview with alias demo
```

The smoke tests expect a snapshot containing Drake Hotline Bling.

## Structure

- `apps/web`: Dioxus editor and offline service worker.
- `apps/web/index.html`: Dioxus template that preloads the app WASM and `/catalog/latest.json`.
- `apps/export-worker`: browser Web Worker that renders and encodes full-size JPEG, PNG and WebP images in a separate WASM module.
- `crates/meme-engine`: shared document and catalog types, editing, search, rendering and export.
- `xtask`: `just build` runs `cargo xtask prepare-app <public-dir>` after `dx build` to generate `sw.js` with the shell version and precache list.

See [DEPLOY.md](DEPLOY.md) for hosting and catalog options.

## License

Copyright (c) 2026 Márk Sági-Kazár <mark.sagikazar@gmail.com>

Licensed under the GNU Affero General Public License, Version 3 only
([LICENSE](LICENSE) or <https://www.gnu.org/licenses/agpl-3.0.html>).

The [UI font license](apps/web/assets/fonts/inter-licence.txt) ships with the web app.
The [rendering test fonts](crates/meme-engine/tests/fixtures/fonts/) include their
licenses. A separately supplied catalog has its own terms.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you shall be licensed as above, without any
additional terms or conditions.
