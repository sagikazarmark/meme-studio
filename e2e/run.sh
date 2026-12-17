#!/usr/bin/env bash
# End-to-end smoke tests: `just e2e [--no-build] [scenario...]`.
#
# Builds the release, then starts:
# - the app under `wrangler dev` on :8788 (as `just preview-app`, without the rebuild)
# - headless Chromium with a fresh profile
# runs e2e/main.py, and stops everything it started on exit.
#
# Chromium: $CHROME, else chromium/google-chrome on PATH, else nixpkgs#chromium.
# Logs: target/e2e/logs/. Failure screenshots: target/e2e/failures/.
set -euo pipefail
set -m # each background job gets its own process group, so cleanup reaches its children

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$root"
export PYTHONDONTWRITEBYTECODE=1 WRANGLER_SEND_METRICS=false

app_port=8788
out=target/e2e
build=1
scenarios=()
for arg in "$@"; do
    case "$arg" in
        --no-build) build=0 ;;
        -h | --help)
            sed -n '2,10s/^# \{0,1\}//p' "$0"
            echo "Scenarios: $(cd e2e && python3 -c 'from scenarios import SCENARIOS; print(" ".join(SCENARIOS))')"
            exit 0
            ;;
        -*) echo "e2e: unknown option $arg" >&2; exit 2 ;;
        *) scenarios+=("$arg") ;;
    esac
done


pids=()
tmp=""
cleanup() {
    local status=$?
    trap - EXIT INT TERM
    for pid in "${pids[@]}"; do kill -TERM -- "-$pid" 2>/dev/null || true; done
    # Give them a moment to exit (frees the ports), then insist.
    for _ in $(seq 50); do
        local alive=0
        for pid in "${pids[@]}"; do kill -0 -- "-$pid" 2>/dev/null && alive=1; done
        [ "$alive" = 0 ] && break
        sleep 0.1
    done
    for pid in "${pids[@]}"; do kill -KILL -- "-$pid" 2>/dev/null || true; done
    if [ -n "$tmp" ]; then rm -rf "$tmp"; fi
    exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

port_in_use() { (exec 3<>"/dev/tcp/127.0.0.1/$1") 2>/dev/null; }

find_chrome() {
    if [ -n "${CHROME:-}" ]; then echo "$CHROME"; return; fi
    local c
    for c in chromium chromium-browser google-chrome-stable google-chrome; do
        if command -v "$c" >/dev/null; then command -v "$c"; return; fi
    done
    c="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
    if [ -x "$c" ]; then echo "$c"; return; fi
    if command -v nix >/dev/null; then
        echo "e2e: no Chromium on PATH; using nixpkgs#chromium (set CHROME to pick one)" >&2
        local path
        path=$(nix build --no-link --print-out-paths nixpkgs#chromium) || return 1
        echo "$path/bin/chromium"
        return
    fi
    echo "e2e: no Chromium found; set CHROME to a Chromium or Chrome binary" >&2
    return 1
}

# Starts a background service with its output in target/e2e/logs/<name>.log.
start() {
    local name=$1
    shift
    "$@" </dev/null >"$out/logs/$name.log" 2>&1 &
    pids+=("$!")
}

if port_in_use "$app_port"; then
    echo "e2e: port $app_port is in use (a running \`just preview-app\`?)" >&2
    exit 1
fi
chrome=$(find_chrome)
mkdir -p "$out/logs"

if [ "$build" = 1 ]; then
    echo "e2e: building the preview (logs in $out/logs/build.log)"
    t0=$SECONDS
    if ! just build-preview >"$out/logs/build.log" 2>&1; then
        tail -30 "$out/logs/build.log" >&2
        echo "e2e: build failed; see $out/logs/build.log" >&2
        exit 1
    fi
    echo "e2e: built in $((SECONDS - t0)) s"
elif [ ! -f target/dx/web/release/web/public/index.html ]; then
    echo "e2e: nothing built yet; run without --no-build first" >&2
    exit 1
else
    just check-catalog package-preview
fi

tmp=$(mktemp -d "${TMPDIR:-/tmp}/meme-studio-e2e.XXXXXX")

start app just serve-app
start chrome "$chrome" --headless=new --remote-debugging-port=0 --user-data-dir="$tmp/profile" \
    --no-first-run --no-default-browser-check --disable-gpu --disable-extensions --disable-sync \
    --disable-background-networking --disable-component-update --password-store=basic \
    --use-mock-keychain --mute-audio about:blank

for _ in $(seq 200); do
    [ -s "$tmp/profile/DevToolsActivePort" ] && break
    sleep 0.1
done
if [ ! -s "$tmp/profile/DevToolsActivePort" ]; then
    tail -20 "$out/logs/chrome.log" >&2
    echo "e2e: Chromium did not start ($chrome)" >&2
    exit 1
fi
cdp_port=$(head -1 "$tmp/profile/DevToolsActivePort")

# In the background plus `wait`, so Ctrl-C or a TERM reaches the trap at once
# (bash runs traps only after a foreground child exits).
python3 e2e/main.py --cdp-port "$cdp_port" \
    --app "http://127.0.0.1:$app_port" --out "$out" --tmp "$tmp" ${scenarios[@]+"${scenarios[@]}"} </dev/null &
pids+=("$!")
wait "$!"
