"""The end-to-end scenarios. Each takes a `Run` (see main.py) and raises on
failure; what it returns is printed as the scenario's notes.

Every scenario opens its pages in a fresh browser context, so storage,
service workers and downloads never leak from one to the next.
"""

import json
import os
from pathlib import Path
import time

from support import GIF, CuttableProxy, check, decode_in_browser, image_info, make_png

TEMPLATE = "drake-hotline-bling"
FIELD_PAINTED = "(() => {{ const c = document.getElementById('layer-{n}'); return !!c && c.width > 0; }})()"
EXPORT_INFO = "(() => { const p = document.querySelector('.export-status p.muted'); return !!p && p.textContent.includes('·') && p.textContent; })()"

# Links from the picker carry an empty `draft=` until the first save.
HAS_DRAFT_ID = "/[?&]draft=[^&]/.test(location.search)"
DOWNLOAD = "[...document.querySelectorAll('.export-actions button')].find(b => b.textContent === 'Download')"

SCENARIOS = {}


def scenario(fn):
    SCENARIOS[fn.__name__] = fn
    return fn


def value(page, selector):
    return page.eval(f"document.querySelector({json.dumps(selector)})?.value ?? null")


def open_editor(page, base_url):
    page.goto(f"{base_url}/t/{TEMPLATE}")
    page.wait("!!document.getElementById('field-1')", timeout=30, what="the editor")


def open_export(page):
    page.blur()
    page.click("#export")
    return page.wait(EXPORT_INFO, timeout=45, what="the export to be prepared")


def wait_download(folder, timeout=20):
    """The one complete file in `folder` (each context downloads once)."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        done = [f for f in os.listdir(folder) if not f.endswith(".crdownload")]
        if done:
            path = os.path.join(folder, done[0])
            size = os.path.getsize(path)
            time.sleep(0.2)
            if size > 0 and size == os.path.getsize(path):
                return path
        time.sleep(0.1)
    raise TimeoutError(f"no download in {folder} after {timeout} s")


FORMATS = {"jpeg": ("JPEG", ".jpg"), "png": ("PNG", ".png"), "webp": ("WebP", ".webp")}


def download(page, fmt):
    """Export as `fmt` from the open editor, download it, and check the file:
    its header, the browser's decode of it, and its name. Returns (w, h, bytes).

    Chrome asks before a site's second download (and headless says no), so
    call this once per page from `run.page(downloads=True)`."""
    label, ext = FORMATS[fmt]
    open_export(page)
    labels = page.eval("[...document.querySelectorAll('.sheet .radio')].map(l => l.textContent)")
    index = next((i for i, l in enumerate(labels) if l.startswith(label)), None)
    check(index is not None, f"no {label} option among {labels}")
    page.eval(f"document.querySelectorAll('.sheet .radio input')[{index}].click()")
    page.wait(
        f"(() => {{ const p = document.querySelector('.export-status p.muted'); const b = {DOWNLOAD}; return !!p && p.textContent.includes('{ext} ·') && !!b && !b.disabled; }})()",
        timeout=45,
        what=f"the {label} export",
    )
    page.eval(f"{DOWNLOAD}.click()")
    page.wait("document.querySelector('.toast[role=status]')?.textContent === 'Download started.'",
              what="download acknowledgement")
    path = wait_download(page.downloads)
    data = open(path, "rb").read()
    kind, w, h = image_info(data)
    check(kind == fmt, f"{os.path.basename(path)} is {kind}, not {fmt}")
    check(path.endswith(ext), f"download named {os.path.basename(path)}")
    decoded = decode_in_browser(page, data)
    check(decoded == [w, h], f"{fmt}: header says {w}x{h}, the browser decoded {decoded}")
    return w, h, data


CAPTIONS = ("Writing tests", "Shipping on Friday and hoping for the best")


def caption(page):
    for n, text in enumerate(CAPTIONS):
        page.type(f"#field-{n}", text)
    page.blur()
    for n in range(len(CAPTIONS)):
        page.wait(FIELD_PAINTED.format(n=n), what=f"caption {n + 1} to be drawn")


def base_image(page):
    """The editor's base image, once loaded: [naturalWidth, naturalHeight]."""
    return page.wait(
        "(() => { const i = document.querySelector('.stage img.base'); return !!i && i.complete && i.naturalWidth > 0 && [i.naturalWidth, i.naturalHeight]; })()",
        what="the base image",
    )


@scenario
def catalog_layout(run):
    """Image dimensions must not stretch rows, and theme choices survive navigation."""
    page = run.page()
    page.call("Emulation.setEmulatedMedia", features=[{"name": "prefers-color-scheme", "value": "dark"}])
    page.goto(f"{run.app}/")
    page.wait("document.querySelector('.tile img')?.naturalWidth > 0", what="catalog thumbnails")
    scheme = "getComputedStyle(document.documentElement).colorScheme"
    check(page.eval(scheme) == "dark", "did not use the initial system theme")
    page.click("#theme-toggle")
    page.wait(f"{scheme} === 'light'", what="light theme")
    for width in (320, 768, 1280):
        page.call("Emulation.setDeviceMetricsOverride", width=width, height=800, deviceScaleFactor=1, mobile=False)
        check(page.eval("""document.documentElement.scrollWidth <= innerWidth &&
            [...document.querySelectorAll('.tile')].every(tile => {
                const image = tile.querySelector('img').getBoundingClientRect();
                const name = tile.querySelector('.name').getBoundingClientRect();
                const info = tile.querySelector('.info').getBoundingClientRect();
                return image.height > 0 && info.top > image.bottom &&
                    name.top >= image.bottom && name.top - image.bottom < 44 &&
                    Math.abs((name.top + name.bottom) - (info.top + info.bottom)) < 2;
            })"""), f"misaligned catalog at {width}px")
    open_editor(page, run.app)
    check(page.eval(scheme) == "light", "theme did not persist across page load")
    page.click("#theme-toggle")
    page.wait(f"{scheme} === 'dark'", what="dark theme in the editor")
    return "compact catalog on phone, tablet and desktop; both themes"


@scenario
def export(run):
    """Search the picker, open a template, caption it, download JPEG, PNG and WebP."""
    page = run.page(downloads=True)
    page.goto(f"{run.app}/")
    total = page.wait("document.querySelectorAll('.tile').length", timeout=30, what="the picker")
    page.type("#search", "drake")
    names = page.wait(
        f"(() => {{ const n = [...document.querySelectorAll('.tile .name')].map(e => e.textContent); return n.length < {total} && n; }})()",
        what="search results",
    )
    check(any("Drake" in n for n in names), f"no Drake in the results for 'drake': {names}")
    page.eval("[...document.querySelectorAll('.tile')].find(t => t.textContent.includes('Drake')).querySelector('a').click()")
    page.wait(f"location.pathname === '/t/{TEMPLATE}' && !!document.getElementById('field-1')", what="the editor")
    caption(page)
    stage = base_image(page)

    sizes, notes = set(), []
    for fmt in FORMATS:
        if fmt != "jpeg":  # one download per context
            page = run.page(downloads=True)
            open_editor(page, run.app)
            caption(page)
        w, h, data = download(page, fmt)
        check(min(w, h) >= 300 and max(w, h) <= 4096, f"{fmt}: odd size {w}x{h}")
        check(abs(w / h - stage[0] / stage[1]) < 0.02, f"{fmt}: {w}x{h} is not the template's shape ({stage})")
        sizes.add((w, h))
        notes.append(f"{fmt} {w}x{h} {len(data) // 1000} KB")
    check(len(sizes) == 1, f"formats differ in size: {sizes}")
    return ", ".join(notes)


@scenario
def clipboard(run):
    """Copy the PNG output of a JPEG export without touching the system clipboard."""
    page = run.page()
    open_editor(page, run.app)
    caption(page)
    page.eval("""navigator.clipboard.write = async ([item]) => {
        const png = await item.getType("image/png");
        const image = await createImageBitmap(png);
        window.copied = [png.type, image.width, image.height];
        image.close();
    }""")
    page.click("#copy-image")
    quick = page.wait("window.copied", what="PNG copied from the editor")
    page.eval("window.copied = null")
    info = open_export(page)
    check(".jpg" in info, f"expected JPEG download, got {info}")
    page.eval("[...document.querySelectorAll('.export-actions button')].find(b => b.textContent === 'Copy image (PNG)').click()")
    kind, w, h = page.wait("window.copied", what="PNG on clipboard")
    check(quick == [kind, w, h], "quick copy and export sheet disagree")
    check(kind == "image/png" and min(w, h) >= 300, f"invalid clipboard image: {kind}, {w}x{h}")
    page.eval("navigator.clipboard.write = async () => { throw new DOMException('NotAllowedError'); }")
    page.click(".export-actions button:last-child")
    page.wait("document.querySelector('.toast.error')?.textContent.includes('Download')",
              what="alternative to clipboard access")
    page.click(".sheet .ghost")
    page.click("#copy-image")
    page.wait("document.querySelector('.copy-feedback')?.textContent.includes('Export')",
              what="quick copy fallback")
    return f"{kind} {w}x{h}"


@scenario
def upload(run):
    """Upload errors, a photo downscaled to 1600 px and exported, and a blank canvas."""
    files = {"anim.gif": GIF, "broken.jpg": b"\xff\xd8\xff\xe0" + os.urandom(2000), "photo.png": make_png(2400, 1600)}
    for name, data in files.items():
        with open(os.path.join(run.tmp, name), "wb") as f:
            f.write(data)
    page = run.page(downloads=True)
    page.goto(f"{run.app}/")
    page.wait("!!document.getElementById('upload')", timeout=30, what="the picker")
    for name, message in (("anim.gif", "GIFs aren"), ("broken.jpg", "couldn’t be opened")):
        page.set_files("#upload", [os.path.join(run.tmp, name)])
        shown = page.wait("document.querySelector('.banner.error span')?.textContent", what=f"the {name} error")
        check(message in shown, f"{name}: {shown!r}")
        page.click(".banner.error button")

    page.set_files("#upload", [os.path.join(run.tmp, "photo.png")])
    page.wait("location.pathname === '/new' && !!document.getElementById('field-0')", timeout=20, what="the editor for the upload")
    size = base_image(page)
    check(size[0] == 1600 and abs(size[1] - 1067) <= 1, f"the 2400x1600 upload arrived as {size}")
    page.type("#field-0", "When the upload works")
    page.blur()
    page.wait(FIELD_PAINTED.format(n=0), what="the caption on the upload")
    page.wait(HAS_DRAFT_ID, what="the draft id in the URL")
    w, h, _ = download(page, "jpeg")
    check([w, h] == size, f"the upload exported as {w}x{h}, not {size}")
    page.goto(f"{run.app}/drafts")
    thumb = page.wait("document.querySelector('.draft img')?.src", what="the upload's draft card")
    check(thumb.startswith("blob:"), f"the draft card shows {thumb[:40]}")

    page = run.page(downloads=True)
    page.goto(f"{run.app}/")
    page.wait("!!document.querySelector('.create button')", timeout=30, what="the picker")
    page.click(".create button")
    page.wait("location.pathname === '/new' && !!document.getElementById('field-0')", timeout=15, what="the blank canvas")
    check(not page.eval("!!document.querySelector('.stage img.base')"), "the blank canvas has a base image")
    page.type("#field-0", "Just text on white")
    page.blur()
    page.wait(FIELD_PAINTED.format(n=0), what="text on the blank canvas")
    bw, bh, _ = download(page, "png")
    check((bw, bh) == (1200, 1200), f"the blank canvas exported as {bw}x{bh}")
    return f"errors shown; upload {size[0]}x{size[1]} exported as JPEG; blank {bw}x{bh} PNG"


def stored_drafts(page):
    """The drafts' JSON straight from IndexedDB."""
    return page.eval(
        """new Promise((resolve, reject) => {
            const req = indexedDB.open('meme-studio');
            req.onerror = () => reject(req.error);
            req.onsuccess = () => {
                const d = req.result;
                if (!d.objectStoreNames.contains('drafts')) { d.close(); return resolve([]); }
                const get = d.transaction('drafts').objectStore('drafts').getAll();
                get.onsuccess = () => { d.close(); resolve(get.result.map(r => r.json)); };
                get.onerror = () => reject(get.error);
            };
        })"""
    )


def image_count(page):
    return page.eval("""new Promise((resolve, reject) => {
        const req = indexedDB.open('meme-studio');
        req.onerror = () => reject(req.error);
        req.onsuccess = () => {
            const db = req.result;
            const count = db.transaction('blobs').objectStore('blobs').count();
            count.onsuccess = () => { db.close(); resolve(count.result); };
            count.onerror = () => reject(count.error);
        };
    })""")


def wait_stored(page, present, absent=None, timeout=10):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        drafts = stored_drafts(page)
        if any(present in d and (absent is None or absent not in d) for d in drafts):
            return
        time.sleep(0.1)
    raise TimeoutError(f"no stored draft with {present!r} and without {absent!r}: {drafts}")


@scenario
def drafts(run):
    """Typing autosaves to IndexedDB; undo and redo; the draft survives a reload."""
    page = run.page()
    open_editor(page, run.app)
    undo, redo = "header button[title='Undo']", "header button[title='Redo']"
    check(page.eval(f"document.querySelector(\"{undo}\").disabled"), "undo is enabled on a fresh document")

    page.type("#field-0", "First caption")
    page.blur()
    page.type("#field-1", "Second caption")
    page.blur()
    page.wait(HAS_DRAFT_ID, what="the draft id in the URL")
    wait_stored(page, "Second caption")

    page.click(undo)
    page.wait("document.getElementById('field-1').value === ''", what="undo to clear caption 2")
    check(value(page, "#field-0") == "First caption", f"undo changed caption 1 too: {value(page, '#field-0')!r}")
    page.click(redo)
    page.wait("document.getElementById('field-1').value === 'Second caption'", what="redo")
    page.click(undo)
    page.wait("document.getElementById('field-1').value === ''", what="undo again")
    # The undone state is what gets saved.
    wait_stored(page, "First caption", "Second caption")
    url = page.eval("location.href")

    page.reload()
    page.wait("document.getElementById('field-0')?.value === 'First caption'", timeout=30, what="the draft after reload")
    check(value(page, "#field-1") == "", f"caption 2 came back after reload: {value(page, '#field-1')!r}")
    check(page.eval("location.href") == url, "the URL changed on reload")

    page.goto(f"{run.app}/drafts")
    summaries = page.wait(
        "(() => { const s = [...document.querySelectorAll('.draft .summary')].map(e => e.textContent); return s.length && s; })()",
        what="saved drafts",
    )
    check(any("First caption" in s for s in summaries), f"the draft is not listed: {summaries}")
    page.eval("[...document.querySelectorAll('.draft')].find(d => d.textContent.includes('First caption')).querySelector('a').click()")
    page.wait("document.getElementById('field-0')?.value === 'First caption'", what="the draft from Drafts")
    return f"{len(summaries)} draft(s) listed"


@scenario
def collection(run):
    """Find older versions, resume the right one and keep each list's place."""
    page = run.page(downloads=True)
    page.goto(f"{run.app}/drafts")
    page.wait("document.body.innerText.includes('No drafts yet')", what="empty collection")
    open_editor(page, run.app)
    page.type("#field-0", "Same first caption")
    wait_stored(page, "Same first caption")
    # Make the second layer the only way to distinguish the saved versions.
    page.eval("""new Promise((resolve, reject) => {
        const req = indexedDB.open('meme-studio');
        req.onsuccess = () => {
            const db = req.result;
            const tx = db.transaction('drafts', 'readwrite');
            tx.oncomplete = () => { db.close(); resolve(); };
            tx.onabort = () => reject(tx.error);
            const store = tx.objectStore('drafts');
            const get = store.getAll();
            get.onsuccess = () => {
                const original = JSON.parse(get.result[0].json);
                store.clear();
                store.add({id: 'damaged', json: '{'});
                for (let i = 0; i < 24; ++i) {
                    const d = structuredClone(original);
                    d.id = `version${i}`;
                    d.updated -= 86400000 * i;
                    d.doc.layers[1].text = `Take ${i}`;
                    if (i === 22) {
                        d.doc.base = {kind: 'upload', blob: 'lost', size: [800, 600]};
                    } else if (i === 23) {
                        d.doc.base = {kind: 'blank', size: [800, 600], color: d.doc.canvas.color};
                        for (const l of d.doc.layers) l.text = '';
                    }
                    store.add({id: d.id, updated: d.updated, json: JSON.stringify(d)});
                }
            };
        };
    })""")
    page.click("header a")
    page.wait("!!document.querySelector('#search')", what="Home template search")
    check(page.eval("!document.querySelector('.draft-row, .draft, .draft-warning')"), "drafts shown on Home")
    page.type("#search", "drake")
    page.click("#format-toggle")
    page.click("#format-Preference")
    page.eval("""(() => {
        const getAll = IDBObjectStore.prototype.getAll;
        IDBObjectStore.prototype.getAll = function (...args) {
            IDBObjectStore.prototype.getAll = getAll;
            throw new Error('test read failure');
        };
    })()""")
    page.click("#drafts-link")
    page.wait("!!document.querySelector('.banner.error button')", what="recoverable storage error")
    page.click(".banner.error button")
    page.wait("document.querySelectorAll('.draft-grid .draft').length === 24", what="uncapped grid")
    check("unreadable" in page.text(".draft-warning"), "missing damaged draft notice")
    page.wait("document.querySelectorAll('#draft-version0 canvas[data-key]').length === 2", what="both layers painted")
    check(page.eval("!document.querySelector('#draft-version21 .composition')"), "loaded offscreen preview")
    check(page.eval("document.querySelectorAll('.draft a')[8].id === 'draft-version8'"), "wrong ninth draft")
    page.click("#source-3")
    page.wait("document.querySelector('.summary')?.textContent === 'Blank canvas'", what="source fallback")
    page.click("#source-2")
    page.wait("document.querySelector('.draft a')?.innerText.includes('Preview unavailable')", what="missing upload fallback")
    page.click(".draft .delete")
    page.wait("!!document.querySelector('.delete-pending')", what="pending delete")
    page.click("#source-3")
    page.wait("!!document.querySelector('.deletion-notices button')", what="undo after filtering")
    page.click(".deletion-notices button")
    page.click("#source-2")
    page.wait("!!document.getElementById('draft-version22')", what="undo in collection")
    page.type("#draft-search", "hotline")
    page.wait("!!document.querySelector('.empty-search')", what="combined filters, no matches")
    page.click("#source-1")
    page.wait("document.querySelectorAll('.draft').length === 22", what="matching template name")
    page.eval("window.beforeReload = true; document.getElementById('clear-draft-filters').focus()")
    page.reload()
    page.wait("!window.beforeReload && document.activeElement.id === 'clear-draft-filters' && document.querySelectorAll('.draft').length === 22",
              what="keyboard focus on Clear filters after reload")
    page.click("#clear-draft-filters")
    page.type("#draft-search", "TAKE ")
    page.click("#source-1")
    page.wait("document.querySelector('.draft-heading p')?.textContent === '22 of 24 drafts'", what="caption matches")
    top = page.eval("""(() => {
        const link = document.getElementById('draft-version8');
        link.scrollIntoView({block: 'center'}); link.focus(); return scrollY;
    })()""")
    check(top > 0, "test didn't scroll")
    page.wait("!!document.querySelector('#draft-version8 canvas[data-key]')", what="lazy preview")
    page.click("#draft-version8")
    page.wait("document.querySelector('#field-1')?.value === 'Take 8'", what="the ninth version")
    page.reload()
    page.wait("document.querySelector('#field-1')?.value === 'Take 8'", what="reloaded editor")
    page.type("#field-0", "!")
    page.blur()
    page.click("header a")
    restored = """location.pathname === '/drafts' && document.activeElement.id === 'draft-version8'
        && document.querySelector('#draft-search')?.value === 'TAKE '
        && document.querySelector('#source-1')?.getAttribute('aria-pressed') === 'true'
        && document.activeElement.getBoundingClientRect().top >= document.querySelector('header').getBoundingClientRect().bottom
        && document.activeElement.getBoundingClientRect().bottom <= innerHeight"""
    page.wait(restored, what="origin, search, source, focus and scroll after editing")
    check(page.eval("document.querySelector('.draft a').id === 'draft-version8'"), "edited draft didn't move to first")
    page.reload()
    page.wait(restored, what="draft list after reload")
    page.click("#draft-version8")
    page.wait("document.querySelector('#field-1')?.value === 'Take 8'", what="reopened version")
    page.eval("history.back()")
    page.wait(restored, what="browser Back to drafts")
    page.click("#home")
    page.wait("""document.activeElement.id === 'drafts-link' && document.querySelector('#search')?.value === 'drake'
        && document.querySelector('#format-Preference')?.getAttribute('aria-pressed') === 'true'""",
        what="independent Home state")
    page.click("#settings")
    page.wait("!!document.getElementById('import-drafts')", what="draft settings")
    page.click("section .actions button")
    page.wait("!!document.querySelector('.backup-review .primary')", what="partial backup offer")
    review = page.text(".backup-review")
    check("damaged" in review and "version22" in review and "23" in review, f"incomplete review: {review}")
    check(not os.listdir(page.downloads), "partial backup downloaded without consent")
    page.click(".backup-review .primary")
    backup = Path(wait_download(page.downloads))
    data = json.loads(backup.read_text())
    check(len(data["drafts"]) == 23 and not data["blobs"], "wrong recoverable set")
    page.set_files("#import-drafts", [str(backup)])
    page.wait("document.querySelector('section [role=status]')?.textContent === 'Imported 23 drafts.'",
              what="restorable partial backup")
    return "24 readable drafts, filtered undo, visible focus, 23 recovered from backup"


@scenario
def recovery(run):
    """Broken editor assets, inaccessible storage and missing drafts on a narrow phone."""
    page = run.page()
    page.call("Emulation.setDeviceMetricsOverride", width=320, height=640, deviceScaleFactor=2, mobile=True)
    page.call("Network.setBypassServiceWorker", bypass=True)
    page.call("Network.setCacheDisabled", cacheDisabled=True)
    run.expected_errors.append(r"net::ERR_BLOCKED_BY_CLIENT .*?/templates/drake-hotline-bling/")
    page.call("Network.setBlockedURLs", urls=[f"*/templates/{TEMPLATE}/*"])
    open_editor(page, run.app)
    page.wait("!!document.querySelector('.preview-notice button') && !document.querySelector('.base')",
              what="failed preview and original")
    page.type("#field-0", "Keep this caption")
    page.blur()
    page.call("Network.setBlockedURLs", urls=[f"*/templates/{TEMPLATE}/editor.*"])
    page.click(".preview-notice button")
    page.wait("document.querySelector('.base')?.src.includes('/master.')", what="fallback to original")
    base_image(page)
    page.call("Network.setBlockedURLs", urls=[])
    page.click(".preview-notice button")
    page.wait("document.querySelector('.base')?.src.includes('/editor.') && !document.querySelector('.preview-notice')",
              what="preview restored")
    base_image(page)
    check(value(page, "#field-0") == "Keep this caption", "preview retry lost edits")
    check(page.eval("""document.querySelector('.title').checkVisibility({visibilityProperty: true})
        && document.querySelector('.title').clientWidth > 40 && document.documentElement.scrollWidth <= innerWidth
        && document.querySelector('#export').getBoundingClientRect().right <=
           document.querySelector('#copy-image').getBoundingClientRect().left
        && !document.querySelector('.shortcuts').open"""), "narrow editor header or hints")
    page.eval("""window.realWorker = window.Worker;
        window.Worker = class { constructor() { throw new Error("worker internals"); } }; 1""")
    page.click("#export")
    page.wait("document.querySelector('.export-status .error')?.innerText.includes('renderer couldn’t start')",
              what="render recovery guidance")
    page.eval("window.Worker = window.realWorker; 1")
    page.click(".export-status button")
    page.wait(EXPORT_INFO, what="render retry")

    page.goto(f"{run.app}/t/" + "missing" * 30)
    page.wait("!!document.querySelector('.notice a')", what="missing template")
    check(page.eval("document.documentElement.scrollWidth <= innerWidth"), "long slug widened page")
    page.click(".notice a")
    page.wait("!!document.getElementById('blank')", what="back to Home")
    page.eval("""(() => {
        const add = IDBObjectStore.prototype.add;
        IDBObjectStore.prototype.add = function () {
            IDBObjectStore.prototype.add = add;
            throw new DOMException('storage full', 'QuotaExceededError');
        };
    })()""")
    page.click("#blank")
    page.wait("document.querySelector('.banner.error')?.innerText.includes('free up space')", what="storage guidance")
    page.goto(f"{run.app}/new?draft=absent&from=drafts")
    page.wait("!!document.querySelector('.notice a:last-child') && location.pathname === '/new'", what="missing draft")
    page.click(".notice a:last-child")
    page.wait("!!document.getElementById('import-drafts')", what="settings from missing draft")
    page.eval("window.beforeReload = true")
    page.reload()
    page.wait("!window.beforeReload && !!document.querySelector('header a')", what="settings back link")
    page.click("header a")
    page.wait("""location.pathname === '/new' && new URLSearchParams(location.search).get('draft') === 'absent'
        && document.querySelector('.notice a')?.innerText === 'Back to drafts'""", what="full originating route")
    return "320px: original image fallback, retries, storage guidance, wrapping and Settings return"


@scenario
def transforms(run):
    """Reach a top caption's knob by touch and edit the same box without dragging."""
    page = run.page()
    page.goto(f"{run.app}/")
    page.wait("!!document.querySelector('.chip')", what="template formats")
    check(page.eval("!document.getElementById('formats').checkVisibility()"), "formats not collapsed")
    page.tap("#format-toggle")
    page.wait("document.getElementById('formats').checkVisibility()", what="expanded formats")
    check(page.eval("""[...document.querySelectorAll('.chip')].every(chip => {
        const r = chip.getBoundingClientRect();
        return r.left >= 0 && r.right <= innerWidth && r.height >= 44;
    })"""), "a format needs horizontal scrolling or has a small touch target")
    page.type("#search", "drake")
    page.wait("document.querySelector('.template-heading [role=status]').textContent === '1 template'",
              what="announced match count")
    page.click("#format-Dialogue")
    page.wait("document.querySelector('.empty-search')?.innerText.includes('Dialogue')", what="conflicting format")
    page.click("#show-all-formats")
    page.wait("!!document.querySelector('#template-drake-hotline-bling') && document.querySelector('#search').value === 'drake'",
              what="keep query while clearing format")
    page.click(".create button")
    page.wait("!!document.getElementById('hit-0')", what="blank canvas")
    page.click("#add-bar")
    page.wait("!!document.querySelector('#hit-1 .rotate')", what="caption bar")
    page.tap("#hit-1")
    page.wait("document.activeElement.id === 'inline-1'", what="inline caption")
    page.type("#inline-1", "New caption")
    page.wait("document.getElementById('field-1').value === 'New caption'", what="caption bar sync")
    page.tap(".inline-done")
    page.wait("!document.querySelector('.hit.selected, .inline-caption:focus, .inline-done')",
              what="Done ends editing and clears the selection")
    page.eval("document.getElementById('hit-1').focus(); window.scrollTo(0, 0)")
    page.wait("!!document.querySelector('.rotate')", what="rotation handle after selecting box")
    x, y = page.wait("""(() => {
        const knob = document.querySelector('.rotate');
        const r = knob.getBoundingClientRect();
        const x = r.x + r.width / 2, y = r.y + r.height / 2;
        return r.top >= document.querySelector('header').getBoundingClientRect().bottom &&
            document.elementFromPoint(x, y) === knob && [x, y];
    })()""", what="unobstructed rotation knob")
    page.call("Input.dispatchTouchEvent", type="touchStart", touchPoints=[{"x": x, "y": y}])
    page.call("Input.dispatchTouchEvent", type="touchMove", touchPoints=[{"x": x - 30, "y": y}])
    page.call("Input.dispatchTouchEvent", type="touchEnd", touchPoints=[])
    angle = "parseFloat(document.getElementById('hit-1').style.transform.slice(7))"
    rotated = page.wait(f"{angle} > 0 && {angle}", what="clockwise rotation")
    check(rotated < 45, f"knob jumped to {rotated} degrees")
    page.eval("document.getElementById('hit-1').focus()")
    for key, code, mods in (("ArrowLeft", 37, 2), ("]", 221, 0)):
        for event in ("rawKeyDown", "keyUp"):
            page.call("Input.dispatchKeyEvent", type=event, key=key, windowsVirtualKeyCode=code, modifiers=mods)
    page.wait(f"Math.abs({angle} - {rotated} - 1) < 0.01", what="keyboard rotation")
    for mods, expected in ((2, rotated), (10, rotated + 1)):
        for event in ("rawKeyDown", "keyUp"):
            page.call("Input.dispatchKeyEvent", type=event, key="z", windowsVirtualKeyCode=90, modifiers=mods)
        page.wait(f"Math.abs({angle} - {expected}) < 0.01", what="undo/redo from canvas")
    page.tap("#text-settings-1")
    page.wait("!!document.querySelector('#layer-tools-1 .transform-grid')", what="caption bar settings")
    page.tap("#text-settings-0")
    page.wait("!!document.querySelector('#layer-tools-0')", what="switch settings with one tap")
    page.tap("#text-settings-1")
    page.wait("""(() => {
        const stage = document.querySelector('.stage').getBoundingClientRect();
        const slider = document.querySelector('#min-size-1')?.getBoundingClientRect();
        return slider && stage.height > 100 && stage.top >= document.querySelector('header').getBoundingClientRect().bottom
            && stage.bottom < slider.top && slider.bottom <= innerHeight;
    })()""", what="preview and size sliders visible together after switching back")
    check(float(value(page, ".transform-grid label:nth-child(3) input")) == 91, "keyboard resize failed")
    rotation = ".transform-grid label:last-child input"
    page.eval(f"document.querySelector('{rotation}').select()")
    page.type(rotation, "-17.5")
    page.wait("""(() => {
        const stage = document.querySelector('.stage').getBoundingClientRect();
        const input = document.activeElement.getBoundingClientRect();
        return stage.height > 100 && stage.top >= document.querySelector('header').getBoundingClientRect().bottom
            && stage.bottom < input.top && input.bottom <= innerHeight;
    })()""", what="whole preview and focused rotation control visible together")
    page.blur()
    page.wait(f"{angle} === -17.5", what="numeric rotation")
    page.click('button[aria-label="Undo"]')
    page.wait(f"Math.abs({angle} - {rotated} - 1) < 0.01", what="undo numeric rotation")
    page.tap("#delete-text-1")
    page.wait("!!document.querySelector('#add-bar') && !document.querySelector('#field-1, .delete-text')",
              what="delete bar and protect last caption")
    page.blur()
    page.click("#undo")
    page.wait("document.querySelector('#field-1')?.value === 'New caption' && !document.querySelector('#add-bar')",
              what="undo restores bar and caption together")
    return "phone filters visible; touch, keyboard and precise rotation agree"


@scenario
def guides(run):
    """Snap a box, create and move ruler guides, and separate draft data from preferences."""
    page = run.page()
    page.call("Emulation.setDeviceMetricsOverride", width=1440, height=900, deviceScaleFactor=1, mobile=False)
    page.call("Emulation.setTouchEmulationEnabled", enabled=False)
    page.goto(f"{run.app}/t/distracted-boyfriend")
    page.wait("!!document.querySelector('#hit-0')", what="editable box")
    page.click("#add-bar")
    page.wait("!document.querySelector('#add-bar')", what="caption bar above the image")
    page.blur()
    page.eval("document.fonts.ready.then(() => true)")

    def rect(selector):
        return page.eval(f"document.querySelector('{selector}').getBoundingClientRect().toJSON()")

    def mouse(event, x, y):
        page.call("Input.dispatchMouseEvent", type=event, x=x, y=y, button="left",
                  buttons=0 if event == "mouseReleased" else 1, clickCount=1)

    stage, image, box = rect(".stage"), rect(".stage .base"), rect("#hit-0")
    cx, cy = [image[p] + image[d] / 2 for p, d in (("x", "width"), ("y", "height"))]
    check(cy > stage["y"] + stage["height"] / 2 + 6, "image center must differ from canvas center")
    mouse("mousePressed", box["x"] + box["width"] / 2, box["y"] + 1)
    x, y = cx + 4, cy - box["height"] / 2 + 4
    mouse("mouseMoved", x, y)
    page.wait("document.querySelectorAll('.snap-line').length === 2", what="both centerlines")
    page.call("Input.dispatchKeyEvent", type="rawKeyDown", key="Alt", windowsVirtualKeyCode=18, modifiers=1)
    page.wait("!document.querySelector('.snap-line')", what="temporary bypass")
    check(rect("#hit-0")["x"] > cx - box["width"] / 2 + 2, "Alt kept box snapped")
    page.call("Input.dispatchKeyEvent", type="keyUp", key="Alt", windowsVirtualKeyCode=18)
    page.wait("document.querySelectorAll('.snap-line').length === 2", what="release Alt to resume snapping")
    mouse("mouseReleased", x, y)
    page.wait("!document.querySelector('.snap-line')", what="alignment markers gone")
    moved = rect("#hit-0")
    check(abs(moved["x"] + moved["width"] / 2 - cx) < 1 and
          abs(moved["y"] + moved["height"] / 2 - cy) < 1, "box did not snap to image center")

    page.click("#guides")
    page.wait("!!document.querySelector('.guide-menu')", what="guides menu")
    page.click("#show-rulers")
    page.click("#show-grid")
    check(not page.eval("document.querySelector('#snap-grid').checked"), "showing grid enabled snapping to it")
    page.click("#add-guide")
    page.wait("!!document.querySelector('.custom-guide.Vertical')", what="numeric guide")
    page.click(".guide-menu .sheet-heading button")
    left = stage["x"] + stage["width"] * .08
    for start, end in [(stage["y"] - 10, cy), (cy, cy + 40), (cy + 40, stage["y"] - 10)]:
        mouse("mousePressed", left, start)
        mouse("mouseMoved", left, end)
        page.wait("!!document.querySelector('.live-guide')", what="guide drag")
        mouse("mouseReleased", left, end)
        page.wait("!document.querySelector('.live-guide')", what="guide released")
        if end > stage["y"]:
            r = rect(".custom-guide.Horizontal")
            check(abs(r["y"] + r["height"] / 2 - end) < 2, "guide misplaced")
    check(not page.eval("!!document.querySelector('.custom-guide.Horizontal')"), "drag back did not remove guide")
    page.click("#undo")
    page.wait("document.querySelectorAll('.custom-guide').length === 2", what="undo guide removal")
    wait_stored(page, '"axis":"horizontal"')
    page.reload()
    page.wait("document.querySelectorAll('.custom-guide').length === 2 && !!document.querySelector('.guide-grid')",
              what="saved guide positions and preferences")
    open_editor(page, run.app)
    check(page.eval("!!document.querySelector('.ruler-left') && !document.querySelector('.custom-guide')"),
          "custom guide leaked across documents or preferences lost")
    return "padded image center, Alt bypass, ruler guides, undo, draft reload and local preferences"


@scenario
def guide_controls(run):
    """Use touch and numeric controls to place, edit and clear guides on a phone."""
    page = run.page()
    open_editor(page, run.app)
    page.tap("#guides")
    page.wait("document.querySelector('.guide-menu')?.getAnimations().length === 0", what="guide sheet")
    page.tap("#show-rulers")
    page.eval("document.querySelector('#guide-position').select()")
    page.type("#guide-position", "35")
    page.tap("#add-guide")
    item = "div.guide-row input"
    page.wait(f"document.querySelector('{item}')?.valueAsNumber === 35", what="numeric guide at 35%")
    for entered in ("72", "111"):
        page.eval(f"document.querySelector('{item}').select()")
        page.type(item, entered)
        page.blur()
        page.wait(f"document.querySelector('{item}').valueAsNumber === 72", what="last valid guide position")
    page.tap(".guide-menu .sheet-heading button")
    page.eval("scrollTo(0, 0)")
    x, y, width = page.eval("""(() => {
        const r = document.querySelector('.stage').getBoundingClientRect();
        return [r.left, r.top + r.height / 2, r.width];
    })()""")
    page.call("Input.dispatchTouchEvent", type="touchStart", touchPoints=[{"x": x - 10, "y": y}])
    for step in range(1, 6):
        page.call("Input.dispatchTouchEvent", type="touchMove", touchPoints=[{"x": x + width * step / 20, "y": y}])
    page.call("Input.dispatchTouchEvent", type="touchEnd", touchPoints=[])
    page.wait("document.querySelectorAll('.custom-guide.Vertical').length === 2", what="left ruler guide")
    page.wait("document.querySelector('.save-status').innerText.includes('Saved')", what="guide changes saved")
    saved = json.loads(stored_drafts(page)[0])["doc"]["guides"]
    check(len(saved) == 2 and saved[0]["position"] == .72 and abs(saved[1]["position"] - .25) < .01,
          f"wrong numeric or touch positions: {saved}")
    page.tap("#guides")
    page.wait("document.querySelector('.guide-menu')?.getAnimations().length === 0", what="guide sheet")
    page.tap("#clear-guides")
    page.wait("!document.querySelector('.custom-guide')", what="cleared guides")
    return "touch sheet, numeric corrections, left ruler drag and clear"


@scenario
def editor_zoom(run):
    """Pinch zoom magnifies the composition without resizing it like a keyboard would."""
    for mobile in (False, True):
        page = run.page()
        if not mobile:
            page.call("Emulation.setDeviceMetricsOverride", width=1440, height=900, deviceScaleFactor=1, mobile=False)
            page.call("Emulation.setTouchEmulationEnabled", enabled=False)
        open_editor(page, run.app)
        if mobile:
            page.type("#field-0", "Writing tests")
            page.wait("!!document.querySelector('.editor.editing')", what="docked caption")
        geometry = """[...document.querySelectorAll('.stage, .field.active textarea')].map(e => {
            const r = e.getBoundingClientRect();
            return [r.width, r.height, r.top];
        })"""
        page.eval("document.fonts.ready.then(() => true)")
        before = page.eval(geometry)
        for scale in (3, 1):
            page.call("Emulation.setPageScaleFactor", pageScaleFactor=scale)
            page.eval("new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)))")
            check(page.eval("visualViewport.scale") == scale, f"browser did not zoom to {scale}×")
            after = page.eval(geometry)
            check(after == before, f"{scale}× zoom changed editor layout: {before} → {after}")
    return "3× pinch zoom and reset preserve desktop preview and docked mobile caption"


@scenario
def caption_sizes(run):
    """The overflow shortcut and the sidebar edit the same caption minimum."""
    page = run.page()
    page.goto(f"{run.app}/t/distracted-boyfriend")
    page.wait("!!document.querySelector('#field-0')", what="caption field")
    page.type("#field-0", "asd" * 24)
    page.blur()
    shortcut = "#field-status-0 .fixes button:nth-child(2)"
    page.wait(f"!!document.querySelector('{shortcut}')", what="lower minimum shortcut")
    page.tap(shortcut)
    page.tap("#text-settings-0")
    page.wait("document.querySelector('#min-size-0')?.ariaValueText === '21%'", what="reduced minimum")
    check(value(page, "#size-0") == "1", "lowering the minimum changed the maximum")
    page.eval("document.querySelector('#min-size-0').focus()")
    for key, code in (("End", 35), ("Home", 36)):
        for event in ("rawKeyDown", "keyUp"):
            page.call("Input.dispatchKeyEvent", type=event, key=key, windowsVirtualKeyCode=code)
        expected = "100%" if key == "End" else "17%"
        page.wait(f"document.querySelector('#min-size-0')?.ariaValueText === '{expected}'",
                  what=f"set minimum to {expected}")
    check(not page.eval(f"!!document.querySelector('{shortcut}')"), "offered a no-op below the minimum")
    page.click("#undo")
    page.wait("document.querySelector('#min-size-0')?.ariaValueText === '100%'", what="undo minimum change")
    return "overflow shortcut, minimum slider, lower limit and undo agree"


@scenario
def caption_panel(run):
    """A long layer list scrolls to the chosen caption without moving the preview."""
    page = run.page()
    page.call("Emulation.setDeviceMetricsOverride", width=1280, height=720, deviceScaleFactor=1, mobile=False)
    page.call("Emulation.setTouchEmulationEnabled", enabled=False)
    open_editor(page, run.app)
    stage = "document.querySelector('.stage').getBoundingClientRect()"
    initial = page.wait(f"({stage}.height > 0 && {stage}.toJSON())", what="visible preview")
    check(page.eval("!document.querySelector('.hit.selected, .layer-tools')"), "preselected a caption")
    positions = "[...document.querySelectorAll('.field textarea')].map(e => e.getBoundingClientRect().top)"
    before = page.eval(positions)
    for n in (0, 1):
        page.eval(f"document.getElementById('field-{n}').focus()")
        page.wait(f"document.querySelector('#hit-{n}').classList.contains('selected')", what="selected box")
        check(page.eval("!document.querySelector('.layer-tools')"), "selection opened advanced settings")
        check(page.eval(positions) == before, "focusing a caption moved the fields")
    for event in ("rawKeyDown", "keyUp"):
        page.call("Input.dispatchKeyEvent", type=event, key="Escape", windowsVirtualKeyCode=27)
    page.wait("!document.querySelector('.hit.selected, .field.active, .field.selected, textarea:focus, .hit:focus')",
              what="Escape clears the sidebar and canvas")
    page.click("#text-settings-0")
    page.wait("""document.querySelector('#text-settings-0').ariaExpanded === 'true'
        && document.activeElement.id === 'text-settings-0'
        && document.querySelectorAll('.field:first-child .transform-grid input').length === 5""",
              what="first caption settings with geometry controls")
    check(page.eval("""(() => {
        const name = document.querySelector('.caption-label span').textContent;
        return ['#text-settings-0', '#delete-text-0', '#layer-tools-0 .buttons', '#hit-0', '#inline-0']
            .every(sel => document.querySelector(sel).ariaLabel.includes(name));
    })()"""), "caption controls and canvas use different names")
    left = ".transform-grid label:first-child input"
    page.eval(f"document.querySelector('{left}').select()")
    page.type(left, "110")
    page.eval("document.querySelector('.transform-grid label:nth-child(2) input').focus()")
    page.wait(f"""document.querySelector('{left}').valueAsNumber === Number(document.querySelector('{left}').max)
        && document.querySelector('.transform-grid [role=status]').textContent.includes('Set to')""",
              what="position corrected to the available space with feedback")
    page.click("#text-settings-0")
    page.wait("""document.querySelector('#text-settings-0').ariaExpanded === 'false'
        && !document.querySelector('.layer-tools')""", what="collapse caption settings")
    page.click("#text-settings-1")
    page.wait("!!document.querySelector('#layer-tools-1')", what="second caption settings")
    page.eval("document.getElementById('field-0').focus()")
    page.wait("!document.querySelector('.layer-tools') && document.querySelector('#hit-0.selected') !== null",
              what="switching captions closes advanced controls")
    page.blur()
    page.wait("!document.querySelector('.hit.selected, .field.active, .field.selected')", what="blur deselects")
    for n in range(2, 15):
        page.click("#add-text")
        page.wait(f"document.activeElement.id === 'field-{n}'", what="new text layer ready for typing")

    check(page.eval("document.documentElement.scrollHeight <= innerHeight"), "captions overflow the page")
    for n in (0, 14):
        page.eval(f"document.getElementById('hit-{n}').focus()")
        page.call("Input.dispatchKeyEvent", type="rawKeyDown", key="Enter", code="Enter", windowsVirtualKeyCode=13)
        page.call("Input.dispatchKeyEvent", type="keyUp", key="Enter", code="Enter", windowsVirtualKeyCode=13)
        page.wait(f"""(() => {{
            const field = document.activeElement;
            const rect = field.getBoundingClientRect();
            return field.id === 'field-{n}' && rect.left >= {stage}.right &&
                rect.top >= document.querySelector('header').getBoundingClientRect().bottom &&
                rect.bottom <= innerHeight;
        }})()""", what=f"caption {n + 1} visible beside the preview")
        check(page.eval(f"{stage}.toJSON()") == initial, "the preview moved with the captions")
    # Moving a field can detach the button that keyboard users need for the next step.
    page.click("#text-settings-14")
    for action, position in (("send-backward-14", 14), ("bring-forward-14", 15)):
        page.eval(f"document.getElementById('{action}').focus()")
        page.call("Input.dispatchKeyEvent", type="keyDown", key="Enter", windowsVirtualKeyCode=13, text="\r")
        page.call("Input.dispatchKeyEvent", type="keyUp", key="Enter", windowsVirtualKeyCode=13)
        page.wait(f"""document.querySelector('.field:nth-child({position}) textarea')?.id === 'field-14'
                  && document.activeElement.id === '{action}'""", what=f"focus after {action}")
    page.click("#delete-text-14")
    page.wait("document.activeElement.id === 'field-13' && !document.getElementById('field-14')",
              what="focus on previous caption after deleting last layer")
    return "15 captions reachable; layer order and deletion retain focus"


@scenario
def styled_captions(run):
    """Overrides, presets and a layer lock survive a round trip through storage."""
    page = run.page()
    open_editor(page, run.app)
    page.type("#field-0", "Styled caption")
    page.blur()
    page.tap("#text-settings-0")
    page.wait("!!document.querySelector('#preset-0')", what="style presets")

    def set_value(selector, value, event="change"):
        page.eval(f"""(() => {{
            const el = document.querySelector({json.dumps(selector)});
            el.value = {json.dumps(value)};
            el.dispatchEvent(new Event('{event}', {{bubbles:true}}));
        }})()""")

    set_value("#preset-0", "modern")
    page.wait("document.querySelector('#font-0').value === 'inter-bold'", what="preset applied")
    set_value("#font-0", "oswald-bold")
    set_value("#align-0", "Left")
    set_value("#valign-0", "Top")
    set_value('.style-controls input[type=color]', "#cc2244", "input")
    set_value("#outline-0", "6", "input")
    page.wait("""(() => {
        const s = document.querySelector('#inline-0').style;
        return s.fontFamily.split(',')[0].includes('caption-oswald-bold') && s.textAlign === 'left'
            && s.color === 'rgb(204, 34, 68)' && s.webkitTextStrokeWidth === '0.12em';
    })()""", what="font, color, outline and alignment applied on the canvas")
    page.tap("#lock-text-0")
    page.wait("document.querySelector('#field-0').readOnly && !document.querySelector('#delete-text-0')",
              what="lock protects text and delete action")
    wait_stored(page, '"locked":true')
    page.reload()
    page.wait("document.querySelector('#field-0')?.readOnly", what="saved lock")
    page.tap("#text-settings-0")
    page.wait("!document.querySelector('#field-0').readOnly", what="unlock")
    page.tap("#text-settings-0")
    page.wait("document.querySelector('#valign-0')?.value === 'Top'", what="restored style")
    set_value("#preset-0", "classic")
    page.wait("document.querySelector('#font-0').value === 'anton' && document.querySelector('#outline-0').value === '8'",
              what="preset replaces custom settings")
    page.click("#undo")
    page.wait("document.querySelector('#font-0').value === 'oswald-bold'", what="undo restores custom style")
    return "catalog styles, custom typography, undo, lock, reload and unlock"


@scenario
def multi_select(run):
    """Shift-click and drag on the canvas, then align and lock from the panel."""
    page = run.page()
    page.call("Emulation.setDeviceMetricsOverride", width=1280, height=800, deviceScaleFactor=1, mobile=False)
    page.call("Emulation.setTouchEmulationEnabled", enabled=False)
    open_editor(page, run.app)
    for n in (0, 1):
        x, y = page.eval(f"""(() => {{
            const r = document.querySelector('#hit-{n}').getBoundingClientRect();
            return [r.x + r.width / 2, r.y + r.height / 2];
        }})()""")
        for event in ("mousePressed", "mouseReleased"):
            page.call("Input.dispatchMouseEvent", type=event, x=x, y=y, button="left", modifiers=8, clickCount=1)
        page.wait(f"document.querySelector('#select-layer-{n}')?.checked", what=f"selected caption {n}")
    tops = "[...document.querySelectorAll('.hit')].map(e=>e.getBoundingClientRect().top)"
    before = page.eval(tops)
    page.call("Input.dispatchMouseEvent", type="mousePressed", x=x, y=y, button="left", buttons=1, clickCount=1)
    page.call("Input.dispatchMouseEvent", type="mouseMoved", x=x, y=y+8, buttons=1)
    page.call("Input.dispatchMouseEvent", type="mouseReleased", x=x, y=y+8, button="left")
    page.wait(f"{tops}.every((v,i)=>Math.abs(v-{before}[i]-8)<1)", what="both boxes moved together")
    page.click("#undo")
    page.wait(f"{tops}.every((v,i)=>v==={before}[i])", what="single undo for group drag")
    page.click("#align-box-3")
    page.wait(f"{tops}.every(v=>v==={before[0]})", what="align to top of selection")
    page.eval("const t=document.querySelector('#align-target');t.value='canvas';t.dispatchEvent(new Event('change',{bubbles:true}))")
    page.click("#align-box-0")
    page.wait("[...document.querySelectorAll('.hit')].every(e=>e.style.left==='0%')", what="align to canvas")
    page.click("#lock-selected")
    page.wait("document.querySelectorAll('.field textarea:read-only').length === 2", what="lock both")
    page.click("#undo")
    page.wait("!document.querySelector('.field textarea:read-only')", what="undo both locks")
    return "multi-select, move, align to selection or canvas and lock in one undo step"


@scenario
def export_options(run):
    """Export at half size and verify the actual downloaded file and quality settings."""
    page = run.page(downloads=True)
    open_editor(page, run.app)
    caption(page)
    original = open_export(page)
    full = page.eval("document.querySelector('.dimensions').textContent")
    width, height = (int(n) for n in full.removesuffix(" px").split(" × "))
    expected = [(width + 1) // 2, (height + 1) // 2]
    page.eval("const q=document.querySelector('#export-quality');q.value=25;q.dispatchEvent(new Event('input',{bubbles:true}))")
    page.wait(f"({EXPORT_INFO}) && ({EXPORT_INFO}) !== {json.dumps(original)}", what="new encoded size at lower quality")
    page.click(".sheet .radio:nth-of-type(3) input")
    page.wait("document.querySelector('#export-quality').value === '85'", what="independent WebP quality")
    page.click(".sheet .radio:nth-of-type(2) input")
    page.wait("!document.querySelector('#export-quality')", what="lossless PNG")
    page.click(".sheet .radio:first-of-type input")
    page.wait("document.querySelector('#export-quality')?.value === '25'", what="JPEG quality retained")
    page.eval("const s=document.querySelector('#output-size');s.value=50;s.dispatchEvent(new Event('change',{bubbles:true}))")
    page.wait(f"({EXPORT_INFO})?.includes?.('.jpg · {expected[0]} × {expected[1]} px') && !{DOWNLOAD}.disabled",
              what="scaled export ready", timeout=45)
    page.eval(f"{DOWNLOAD}.click()")
    data = Path(wait_download(page.downloads)).read_bytes()
    check(decode_in_browser(page, data) == expected, "download dimensions differ from the selected size")
    return "format-specific quality and half-size download verified by decoding"


@scenario
def inline_caption(run):
    """Replace part of a caption without dragging the box or splitting undo history."""
    page = run.page()
    page.call("Emulation.setDeviceMetricsOverride", width=1280, height=800, deviceScaleFactor=1, mobile=False)
    page.call("Emulation.setTouchEmulationEnabled", enabled=False)
    open_editor(page, run.app)
    page.type("#field-1", "One two three")
    page.eval("document.getElementById('field-1').select()")
    page.blur()
    page.wait("""(() => {
        const field = document.getElementById('field-1');
        return field.selectionStart === field.selectionEnd && !document.querySelector('.hit.selected');
    })()""", what="blur clears the selected text and box")
    page.wait(FIELD_PAINTED.format(n=1), what="painted caption")
    box = "document.getElementById('hit-1')"
    original = page.eval(f"{box}.getBoundingClientRect().toJSON()")
    x, y = [original[pos] + original[dim] / 2 for pos, dim in (("x", "width"), ("y", "height"))]
    for event in ("mousePressed", "mouseReleased"):
        page.call("Input.dispatchMouseEvent", type=event, x=x, y=y, button="left", clickCount=1)
    page.wait("document.activeElement.id === 'inline-1'", what="editing directly on canvas")
    check(value(page, "#inline-1") == "One two three", "missing text from sidebar")
    page.eval("document.activeElement.setSelectionRange(4, 7)")
    page.type("#inline-1", "new")
    page.wait("document.getElementById('field-1').value === 'One new three'", what="selected word replaced")
    for event in ("rawKeyDown", "keyUp"):
        page.call("Input.dispatchKeyEvent", type=event, key="Escape", windowsVirtualKeyCode=27)
    page.wait("!document.querySelector('.hit.selected, .hit:focus, textarea:focus, .text-layer.typing')",
              what="Escape returns to rendered text without a selection")
    check(page.eval(f"{box}.getBoundingClientRect().toJSON()") == original, "typing moved the caption")
    page.click("#undo")
    page.wait("document.getElementById('field-1').value === 'One two three'", what="undo inline typing")
    page.click("#redo")
    page.wait("document.getElementById('inline-1').value === 'One new three'", what="redo inline typing")
    wait_stored(page, "One new three")
    page.reload()
    page.wait("document.getElementById('inline-1')?.value === 'One new three'", what="inline draft restored")
    page.wait(FIELD_PAINTED.format(n=1), what="restored caption painted")
    page.type("#field-0", "First line\nSecond line")
    page.eval("document.getElementById('inline-0').focus()")
    page.wait("""document.activeElement.id === 'inline-0' &&
        document.activeElement.scrollHeight <= document.activeElement.clientHeight""",
        what="both lines fit while editing")
    # A border drag moves the layer rather than selecting text.
    page.call("Input.dispatchMouseEvent", type="mousePressed", x=x, y=original["y"] + 1,
              button="left", buttons=1, clickCount=1)
    page.call("Input.dispatchMouseEvent", type="mouseMoved", x=x, y=original["y"] - 30, buttons=1)
    page.call("Input.dispatchMouseEvent", type="mouseReleased", x=x, y=original["y"] - 30, button="left")
    page.wait(f"{box}.getBoundingClientRect().top < {original['y'] - 25} && !document.querySelector('.drag-capture')",
              what="caption moved by its border")
    return "selection, two-way editing, undo/redo, draft restoration, multiline fit and border drag"


@scenario
def sheets(run):
    """Keyboard-only navigation, return focus and edit a flagged caption."""
    page = run.page()
    page.goto(f"{run.app}/")
    page.wait("!!document.querySelector('.info')", what="template info")

    def key(name, code, shift=False):
        for event in ("rawKeyDown", "keyUp"):
            page.call("Input.dispatchKeyEvent", type=event, key=name, code=name,
                      windowsVirtualKeyCode=code, modifiers=8 if shift else 0)

    def exercise(trigger):
        page.click(trigger)
        inside = "document.querySelector('dialog:modal')?.contains(document.activeElement)"
        page.wait(inside, what="focus in the dialog")
        page.eval("document.querySelector('header a').focus()")
        check(page.eval(inside), "background accepted focus")
        for shift in (True, False, False, False, False, False):
            key("Tab", 9, shift)
            check(page.eval(inside), "Tab left the modal")
        key("Escape", 27)
        page.wait(f"!document.querySelector('dialog') && document.activeElement === document.querySelector('{trigger}')",
                  what="Escape returning focus to the opener")

    exercise(".info")
    open_editor(page, run.app)
    page.type("#field-1", "漢字")
    page.wait("!!document.querySelector('.field .warning')", what="unsupported characters")
    exercise("#export")
    open_export(page)
    check("漢" in page.text(".export-warning"), "missing character not shown at export")
    page.click(".export-warning button")
    page.wait("document.activeElement.id === 'field-1' && !document.querySelector('dialog')",
              what="return to flagged caption")
    return "both sheets retain focus; export points back to the affected field"


@scenario
def modal_undo(run):
    """Only time with accessible Undo controls counts toward deleting a draft."""
    page = run.page()
    open_editor(page, run.app)
    page.type("#field-0", "Keep this draft")
    wait_stored(page, "Keep this draft")
    page.goto(f"{run.app}/drafts")
    page.wait("!!document.querySelector('.draft .delete')", what="saved draft")
    page.click(".draft .delete")
    page.wait("document.querySelector('.delete-pending')?.innerText.includes('9 s')", what="running countdown")

    def past_deadline():
        page.wait("!!document.querySelector('dialog:modal')", what="modal sheet")
        # Move the wall clock past the original deadline and allow a timer tick.
        page.eval("""new Promise(resolve => {
            const now = Date.now;
            Date.now = () => now() + 15000;
            setTimeout(resolve, 1100);
        })""")
        check(len(stored_drafts(page)) == 1, "deleted draft behind a modal")

    page.click("#home")
    page.wait(f"!!document.querySelector('#about-{TEMPLATE}')", what="template info on Home")
    page.click(f"#about-{TEMPLATE}")
    past_deadline()
    page.click(".sheet a.primary")  # Navigation unmounts the sheet without clicking Close.
    seconds = "document.querySelector('.deletion-notices [aria-hidden]')?.textContent"
    page.wait(f"{seconds} === '8 s'", what="countdown resumed in editor")
    page.click("#export")
    past_deadline()
    check(page.eval(seconds) == "8 s", "countdown changed behind Export")
    page.click(".sheet .ghost")
    page.wait(f"{seconds} === '7 s'", what="countdown resumed after Export")
    page.click("#export")
    page.wait("!!document.querySelector('dialog:modal')", what="reopened Export")
    page.eval("window.beforeReload = true")
    page.reload()
    restored = page.wait(f"!window.beforeReload && {seconds}", what="Undo after reloading the modal")
    check(restored in ("6 s", "7 s"), f"reload changed remaining Undo time to {restored}")
    page.click(".deletion-notices button")
    page.wait("!document.querySelector('.deletion-notices button')", what="undo after both sheets")
    check("Keep this draft" in stored_drafts(page)[0], "lost draft after Undo")
    return "template info and export preserve remaining Undo time"


@scenario
def clipping(run):
    """Rotated text can fit its box but extend outside the exported image."""
    page = run.page()
    open_editor(page, run.app)
    page.eval("[...document.querySelectorAll('.tools button')].find(b => b.textContent === 'Use example').click()")
    page.wait(FIELD_PAINTED.format(n=1), what="painted example")
    open_export(page)
    check(not page.eval("!!document.querySelector('.export-warning')"), "supplied example flagged")
    page.click(".sheet .ghost")
    page.eval("document.getElementById('field-0').focus()")
    page.blur()
    page.click("#text-settings-0")
    page.wait("!!document.querySelector('.transform-grid')", what="selected caption controls")
    rotation = ".transform-grid label:last-child input"
    page.eval(f"document.querySelector('{rotation}').select()")
    page.type(rotation, "45")
    page.blur()
    page.wait("document.querySelector('#hit-0').style.transform.includes('45deg')", what="45 degree caption")
    open_export(page)
    check("outside the image" in page.text(".export-warning"), "missing clipped caption warning")
    page.click(".export-warning button")
    page.wait("document.activeElement.id === 'hit-0' && !document.querySelector('dialog')", what="reposition caption")
    page.tap("#delete-text-0")
    page.wait("!document.querySelector('#field-0')", what="original layer deleted")
    check("example" not in page.text(".tools"), "offered incomplete template example")
    return "clipping warning, reposition and example availability"


@scenario
def concurrent(run):
    """Two tabs start on one revision. Further edits and reloads stay on the right branch."""
    first = run.page()
    open_editor(first, run.app)
    first.type("#field-0", "Original")
    wait_stored(first, "Original")
    url = first.eval("location.href")
    other = run.browser.new_page(run.contexts[0])
    run.pages.append(other)
    other.goto(url)
    other.wait("document.querySelector('#field-0')?.value === 'Original'", what="same draft in second tab")
    first.call("Page.bringToFront")
    first.type("#field-1", "First tab")
    wait_stored(first, "First tab")
    other.call("Page.bringToFront")
    other.type("#field-1", "Second tab")
    other.wait("document.querySelector('#conflict-notice')?.checkVisibility()", what="conflict notice")
    copy = other.eval("location.href")
    check(copy != url, "the second editor still points at the original")
    other.type("#field-1", "!")
    wait_stored(other, "Second tab!")
    other.reload()
    other.wait("document.querySelector('#field-1')?.value === 'Second tab!'", what="copy after reload")
    first.call("Page.bringToFront")
    first.reload()
    first.wait("document.querySelector('#field-1')?.value === 'First tab'", what="original after reload")
    check(len(stored_drafts(first)) == 2, "wrong number of drafts after conflict")
    return "both versions preserved, subsequent saves update the copy"


@scenario
def autosave(run):
    """Leave before the debounce expires; retry a failed write without typing again."""
    page = run.page()
    open_editor(page, run.app)
    page.type("#field-0", "Quick exit")
    page.wait("document.querySelector('.save-status')?.textContent === 'Saving…'", what="save pending")
    page.click("header a")
    page.wait("!!document.getElementById('drafts-link')", what="Drafts link on Home")
    page.click("#drafts-link")
    page.wait("document.querySelector('.draft .summary')?.textContent === 'Quick exit'", what="save on Back")
    page.click(".draft a")
    page.wait("document.getElementById('field-0')?.value === 'Quick exit'", what="saved caption")
    page.eval("""(() => {
        const put = IDBObjectStore.prototype.put;
        IDBObjectStore.prototype.put = function (...args) {
            IDBObjectStore.prototype.put = put;
            throw new Error('test save failure');
        };
    })()""")
    page.type("#field-1", "Retry me")
    page.wait("document.querySelector('.banner.error')?.textContent.includes('Couldn’t save')", what="save error")
    check(page.eval("""(() => {
        const r = document.querySelector('.banner.error button').getBoundingClientRect();
        return document.activeElement.id === 'field-1' && r.width >= 44 && r.top >= 0 &&
            r.bottom < document.querySelector('.fields').getBoundingClientRect().top &&
            document.querySelector('.field.active label').innerText.includes('preferred thing');
    })()"""), "save retry or caption role hidden while editing")
    page.tap(".banner.error button")
    wait_stored(page, "Retry me")
    stale = stored_drafts(page)[0]
    page.wait("!document.querySelector('.banner.error') && document.querySelector('.save-status')?.textContent === 'Saved on this device'",
              what="retry success")
    page.type("#field-1", "!")
    page.reload()
    page.wait("document.getElementById('field-1')?.value === 'Retry me!'", what="save on page hide")
    page.eval(f"sessionStorage.setItem('meme-studio-pending', {json.dumps(stale)})")
    page.reload()
    page.wait("document.getElementById('field-1')?.value === 'Retry me!' && !sessionStorage.getItem('meme-studio-pending')",
              what="discard stale recovery without overwriting newer edits")
    check(len(stored_drafts(page)) == 1, "autosave created duplicate drafts")
    return "immediate Back, retry and reload preserved the same draft"


@scenario
def backup(run):
    """Paste a photo, back it up and restore it in a fresh browser context."""
    page = run.page(downloads=True)
    page.goto(f"{run.app}/")
    page.wait("!!document.getElementById('upload')", timeout=30, what="the picker")
    page.eval("""(async () => {
        const c = document.createElement('canvas');
        c.width = 480; c.height = 360;
        const blob = await new Promise(resolve => c.toBlob(resolve));
        const clipboardData = new DataTransfer();
        clipboardData.items.add(new File([blob], 'photo.png', {type: 'image/png'}));
        document.dispatchEvent(new ClipboardEvent('paste', {clipboardData, cancelable: true}));
    })()""")
    page.wait("!!document.getElementById('field-0')", what="pasted image")
    page.type("#field-0", "Backup caption")
    wait_stored(page, "Backup caption")
    page.goto(f"{run.app}/settings")
    page.wait("!!document.getElementById('import-drafts')", what="draft settings")
    page.click("section .actions button")
    path = wait_download(page.downloads)
    with open(path) as f:
        data = json.load(f)
    check(set(data) == {"format", "version", "exported", "drafts", "blobs"}, "unexpected backup fields")
    check(data["format"] == "meme-studio-drafts", "unexpected backup format")
    check(Path(path).match("meme-studio-drafts-????-??-??.json"), f"unexpected backup filename: {path}")
    check(len(data["drafts"]) == len(data["blobs"]) == 1, "missing draft or upload")
    check(next(iter(data["blobs"].values())).startswith("data:image/png;"), "lost transparency")
    # Import over the original: copies must keep their own IDs but preserve
    # shared image references within the incoming set.
    shared = Path(run.tmp) / "shared.json"
    shared.write_text(json.dumps({**data, "drafts": [data["drafts"][0], {**data["drafts"][0], "id": "second"}]}))
    result = "document.getElementById('import-drafts').closest('section').querySelector('[role=status]')?.textContent"
    page.set_files("#import-drafts", [str(shared)])
    page.wait(f"{result} === 'Imported 2 drafts.'", what="restore as copies")
    rows = [json.loads(d) for d in stored_drafts(page)]
    check(len(rows) == 3 and image_count(page) == 2, "restore overwrote work or duplicated an image")
    original = data["drafts"][0]["id"]
    copies = [d for d in rows if d["id"] != original]
    check(len(copies) == 2, "lost original draft")
    page.click("section > button.primary")
    page.wait("document.querySelectorAll('.draft-grid .draft').length === 2", what="only imported copies")
    check(page.text(".draft-heading p") == "2 imported drafts", "wrong imported count")
    check(not page.eval(f"!!document.getElementById('draft-{original}')"), "included original in imported copies")
    page.click("#clear-draft-filters")
    page.wait("document.querySelectorAll('.draft-grid .draft').length === 3", what="full collection")
    page.click(".draft .delete")
    page.wait("!!document.querySelector('.delete-pending')", what="undo window")
    check("Backup caption" in page.text(".delete-pending .summary"), "lost caption during countdown")
    check(page.eval("document.querySelector('.draft .primary').ariaLabel.includes('Backup caption')"), "unnamed undo")
    page.click(".draft .delete")
    page.wait("new Set([...document.querySelectorAll('.draft .primary')].map(b => b.ariaLabel)).size === 2",
              what="distinct undo names for copies with the same caption")
    page.click(".draft:nth-child(2) .primary")
    check(len(stored_drafts(page)) == 3 and image_count(page) == 2, "deleted data before undo expired")
    page.click("header a[href^='/settings']")
    page.wait("!!document.querySelector('.deletion-notices button')", what="undo after navigation")
    page.click(".deletion-notices button")
    page.click("header a")
    page.wait("document.querySelectorAll('.draft a').length === 3", what="undo restored the draft")
    for remaining, draft in zip((2, 1), copies):
        page.click(f""".draft:has(a[href*="{draft['id']}"]) .delete""")
        if remaining == 2:
            page.click("#home")
            page.wait("!!document.querySelector('#drafts-link')", what="Home with pending deletion")
            page.click("#drafts-link")
            page.wait("!!document.querySelector('.draft-grid .delete-pending')", what="countdown survives route change")
            page.wait("document.querySelector('.delete-pending').innerText.includes('8 s')", what="elapsed undo time")
            page.eval("window.beforeReload = true")
            page.reload()
            page.wait("!window.beforeReload && !!document.querySelector('.delete-pending')", what="countdown after reload")
            check("10 s" not in page.text(".delete-pending"), "reload restarted countdown")
        page.wait(f"document.querySelectorAll('.draft').length === {remaining}", what="deleted copy")
        check(image_count(page) == remaining, "incorrect shared image cleanup")

    # Force a write failure after the image has been queued. Neither store
    # should change, even if the second draft is the one that fails.
    page.goto(f"{run.app}/settings")
    page.wait("!!document.getElementById('import-drafts')", what="draft settings")
    page.eval("""(() => {
        const add = IDBObjectStore.prototype.add;
        let writes = 0;
        IDBObjectStore.prototype.add = function (...args) {
            if (this.name === 'drafts' && ++writes === 2) throw new Error('test write failure');
            return add.apply(this, args);
        };
    })()""")
    page.set_files("#import-drafts", [str(shared)])
    page.wait(f"{result}?.includes('Couldn’t save the imported drafts')", what="reported write failure")
    check(len(stored_drafts(page)) == image_count(page) == 1, "partial import after write failure")
    broken = Path(run.tmp) / "broken.json"
    broken.write_text(json.dumps({**data, "blobs": {}}))
    page.set_files("#import-drafts", [str(broken)])
    page.wait(f"{result}?.includes('Meme Studio backup')", what="rejected missing image")
    check(len(stored_drafts(page)) == 1, "accepted a draft with a missing image")

    page = run.page()
    page.goto(f"{run.app}/settings")
    page.wait("!!document.getElementById('import-drafts')", what="fresh draft settings")
    page.set_files("#import-drafts", [path])
    # Opening IndexedDB before the app does would create an empty database.
    status = page.wait(f"!document.getElementById('import-drafts').disabled && {result}", what="import result")
    check(status == "Imported one draft.", f"backup import failed: {status}")
    wait_stored(page, "Backup caption")
    page.goto(f"{run.app}/drafts")
    page.wait("!!document.querySelector('.draft a')", what="restored draft")
    page.click(".draft a")
    page.wait("document.getElementById('field-0')?.value === 'Backup caption'", what="restored caption")
    check(base_image(page) == [480, 360], "restored image has the wrong size")
    return "pasted PNG and caption restored"


@scenario
def offline(run):
    """Keep a working offline catalog through broken releases and app upgrades."""
    proxy = CuttableProxy(run.app_port)
    run.cleanup.append(proxy.close)
    base = f"http://127.0.0.1:{proxy.port}"
    run.expected_errors.append(rf"net::ERR_\w+ {base}/")
    page = run.page()
    page.goto(f"{base}/")
    tiles = page.wait("document.querySelectorAll('.tile').length", timeout=30, what="the picker")
    page.wait("navigator.serviceWorker.ready.then(r => !!r.active)", timeout=60, what="the service worker")
    page.wait("!!navigator.serviceWorker.controller", what="the worker to control the page")

    # Publish a new version in the preview copy, without rebuilding the app.
    root = Path("target/preview/catalog")
    pointer = root / "latest.json"
    original = pointer.read_bytes()
    run.cleanup.append(lambda: pointer.write_bytes(original))
    manifest = json.loads(original)
    catalog = json.loads((root / manifest["catalog"]).read_text())

    def wait_live(file, version):
        # Wrangler indexes new assets asynchronously. Probe a separate URL
        # so the SPA fallback can't be cached under the immutable release URL.
        page.wait(
            f"fetch('/catalog/{file}?probe', {{cache:'no-store'}})"
            f".then(r => r.json()).then(m => m.version === '{version}')",
            what=f"{file} serving {version}",
        )

    def publish(version, release):
        name = f"catalog.{version}.json"
        (root / name).write_text(json.dumps({**release, "version": version}))
        run.cleanup.append(lambda: (root / name).unlink(missing_ok=True))
        wait_live(name, version)
        pointer.write_text(json.dumps({**manifest, "version": version, "catalog": name}))
        wait_live("latest.json", version)
        # Wrangler can still return 304 for the old ETag after a local edit.
        # Exercise the worker's fallback, not the browser HTTP cache.
        page.call("Network.clearBrowserCache")

    version = "fetch('/catalog/latest.json', {cache:'no-cache'}).then(r => r.json()).then(m => m.version)"
    broken = json.loads(json.dumps(catalog))
    broken["templates"][0]["images"]["thumb"] = "templates/missing.jpg"
    publish("broken", broken)
    check(page.eval(version) == manifest["version"], "accepted a missing thumbnail")
    publish("unsupported", {**catalog, "schema_version": 999})
    check(page.eval(version) == manifest["version"], "accepted an incompatible catalog")
    invalid = json.loads(json.dumps(catalog))
    invalid["styles"]["classic"]["fonts"] = ["missing-font"]
    publish("invalid", invalid)
    check(page.eval(version) == manifest["version"], "accepted a broken style")
    check(page.eval(f"caches.match('/catalog/{manifest['catalog']}').then(Boolean)"), "lost working catalog")

    # Occupy more than the on-demand image budget.
    page.eval("""(async () => {
        const {catalog} = await (await fetch('/catalog/latest.json')).json();
        const {templates} = await (await fetch('/catalog/' + catalog)).json();
        for (let i = 0; i < 34; ++i) {
            const image = templates[i % templates.length].images.editor;
            await (await fetch('/catalog/' + image + '?test=' + i)).blob();
        }
    })()""")
    media_count = "caches.open('meme-studio-images').then(c => c.keys()).then(keys => keys.length)"
    check(page.eval(media_count) == 32, "image cache exceeded budget or wasn't populated")
    next(t for t in catalog["templates"] if t["id"] == TEMPLATE)["name"] = "Updated template"
    publish("e2e", catalog)
    page.wait(
        version + ".then(v => v === 'e2e')",
        what="the published catalog",
    )
    check(page.eval(media_count) == 0, "stale images survived a release")
    check(not page.eval(f"caches.match('/catalog/{manifest['catalog']}').then(Boolean)"), "old catalog retained")
    updated = f"""document.querySelector('#template-{TEMPLATE} .name')?.textContent === 'Updated template'"""
    page.goto(f"{base}/")
    page.wait(updated, what="the new template name online")

    # Upgrade both deployments. A new shell must take over, discard the
    # previous shell and still resolve the new catalog after the network cut.
    worker = root.parent / "sw.js"
    shell = root.parent / "index.html"
    old_worker, old_shell = worker.read_bytes(), shell.read_bytes()
    run.cleanup.append(lambda: worker.write_bytes(old_worker))
    run.cleanup.append(lambda: shell.write_bytes(old_shell))
    shell.write_bytes(old_shell.replace(b"</head>", b'<meta name="test-upgrade" content="yes"></head>'))
    publish("upgrade", catalog)
    page.eval("caches.open('meme-studio-catalog-v0').then(Boolean)")
    worker.write_bytes(old_worker.replace(b'const SHELL_VERSION = "', b'const SHELL_VERSION = "upgrade-'))
    page.eval("navigator.serviceWorker.ready.then(r => r.update()).then(() => true)")
    page.wait("""caches.keys().then(keys => {
        const shells = keys.filter(k => k.startsWith('meme-studio-precache-'));
        return shells.length === 1 && shells[0].includes('upgrade-') && !keys.includes('meme-studio-catalog-v0');
    })""", what="new shell and removal of old shell")

    # Load the editor under the worker, so its images are cached on first use.
    open_editor(page, base)
    base_image(page)
    caches = page.eval("caches.keys()")
    check(any(k.startswith("meme-studio-precache-") for k in caches), f"no precache: {caches}")

    # Only the service worker's Cache Storage should survive the cut.
    page.call("Network.clearBrowserCache")
    proxy.cut()
    gone = page.eval("fetch('/api/ping', { cache: 'no-store' }).then(() => 'online', () => 'offline')")
    check(gone == "offline", "the network still answers after the cut")

    page.goto(f"{base}/")
    offline_tiles = page.wait("document.querySelectorAll('.tile').length", timeout=20, what="the picker offline")
    check(offline_tiles == tiles, f"{offline_tiles} templates offline, {tiles} online")
    check(page.eval(updated), "offline reload reverted to the original catalog")
    check(page.eval("!!document.querySelector('meta[name=test-upgrade]')"), "old app shell offline")
    check(page.eval(version) == "upgrade", "upgraded catalog unavailable offline")
    page.goto(f"{base}/t/{TEMPLATE}")
    page.wait("!!document.getElementById('field-0')", timeout=20, what="the editor offline")
    page.type("#field-0", "Offline")
    page.wait(FIELD_PAINTED.format(n=0), what="text drawn offline")
    base_image(page)
    page.goto(f"{base}/settings")
    page.wait("!!document.getElementById('import-drafts')", timeout=20, what="settings offline (SPA fallback)")
    return f"updated catalog ({tiles} templates), editor and settings offline; caches {sorted(caches)}"
