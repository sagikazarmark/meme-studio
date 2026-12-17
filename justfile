set lazy
set default-list
set ignore-comments

set shell := ["bash", "-euo", "pipefail", "-c"]

wasm_target := "wasm32-unknown-unknown"
wasm_profile := "wasm-release"
workers_out := "apps/web/public/workers"
app_out := "target/dx/web/release/web/public"
preview_out := "target/preview"
# Lossy WebP export through libwebp (needs the devenv C toolchain for wasm).
webp := "true"

# Features Rust enables by default on wasm32, plus SIMD (see .cargo/config.toml).
wasm_opt_features := "--enable-simd --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals --enable-reference-types --enable-multivalue"

# Format, lint and test the native crates
check:
    cargo fmt --all --check
    cargo clippy --all-targets -- -D warnings
    cargo test
    cargo test -p meme-engine --features export

# Check a real catalog with the same parser and renderer as the app.
check-catalog:
    test -f "${CATALOG_DIR:?set CATALOG_DIR to a built catalog directory}/latest.json" || { echo "Missing $CATALOG_DIR/latest.json" >&2; exit 1; }
    CATALOG_DIR="$(realpath "$CATALOG_DIR")" cargo test -p meme-engine --test catalog_release -- --ignored

# Lint every crate that ships to wasm, per package, for the wasm target
check-wasm: build-css
    cargo clippy --target {{ wasm_target }} -p meme-engine -- -D warnings
    cargo clippy --target {{ wasm_target }} -p export-worker -- -D warnings
    cargo clippy --target {{ wasm_target }} -p export-worker --features webp -- -D warnings
    cargo clippy --target {{ wasm_target }} -p web -- -D warnings

# Build the export worker into the app's public assets.
build-export-worker:
    rm -rf {{ workers_out }}
    cargo build -p export-worker --target {{ wasm_target }} --profile {{ wasm_profile }} {{ if webp == "true" { "--features webp" } else { "" } }}
    wasm-bindgen --target web --no-typescript --out-dir {{ workers_out }} --out-name codec_worker \
        target/{{ wasm_target }}/{{ wasm_profile }}/export_worker.wasm
    wasm-opt -Oz {{ wasm_opt_features }} -o {{ workers_out }}/codec_worker_bg.wasm {{ workers_out }}/codec_worker_bg.wasm
    cp apps/export-worker/js/codec.js {{ workers_out }}/

# Compile Tailwind utilities and daisyUI components from the web crate.
build-css:
    npm --prefix apps/web ci --no-audit --no-fund
    npm --prefix apps/web run css

# Build the release app without a catalog.
build-app: build-css build-export-worker
    # dx panics (find_main_package) when run inside a workspace member; select it with -p.
    # dx keeps assets from earlier builds; start clean so they are not deployed.
    rm -rf {{ app_out }}
    MEME_WEBP={{ webp }} dx build -p web --platform web --release --profile {{ wasm_profile }}
    cargo xtask prepare-app {{ app_out }}

# Needs port 8788 free and Chromium ($CHROME, PATH, or nixpkgs#chromium).
# End-to-end smoke tests in headless Chromium (--no-build reuses the last build)
e2e *args:
    e2e/run.sh {{ args }}

alias build := build-app

# Serve with hot reload alongside the catalog's development server.
dev: build-css build-export-worker
    #!/usr/bin/env bash
    set -eu
    apps/web/node_modules/.bin/tailwindcss --cwd apps/web -i style.css -o assets/studio.css --watch=always &
    trap 'kill "$!" 2>/dev/null || true' EXIT
    MEME_WEBP={{ webp }} dx serve -p web --platform web --features dev

# Build a self-contained static site with the selected CATALOG_DIR snapshot.
build-preview: check-catalog build-app package-preview

# Compose after hashing the shell so the service worker caches the catalog separately.
[private]
package-preview:
    rm -rf {{ preview_out }}
    cp -R {{ app_out }} {{ preview_out }}
    cp -RL "$CATALOG_DIR" {{ preview_out }}/catalog

# Brotli 11 is a lower bound: Cloudflare compresses on the fly at a lower level (about +15%).
# Print raw, gzip and brotli sizes of the built app and export worker
sizes:
    #!/usr/bin/env bash
    set -euo pipefail
    shopt -s nullglob
    row() { printf '%-62s %9s %9s %9s\n' "$@"; }
    row file raw gzip brotli
    for f in {{ app_out }}/assets/* {{ app_out }}/workers/*.{wasm,js}; do
        row "${f#{{ app_out }}/}" "$(wc -c < "$f")" "$(gzip -9c "$f" | wc -c)" "$(brotli -cq 11 "$f" | wc -c)"
    done
