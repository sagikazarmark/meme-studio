// ---- Drafts in IndexedDB ---------------------------------------------------

let dbPromise = null;

function db() {
  if (!dbPromise) {
    dbPromise = new Promise((resolve, reject) => {
      const req = indexedDB.open("meme-studio", 1);
      req.onupgradeneeded = () => {
        const d = req.result;
        if (!d.objectStoreNames.contains("drafts")) d.createObjectStore("drafts", { keyPath: "id" });
        if (!d.objectStoreNames.contains("blobs")) d.createObjectStore("blobs", { keyPath: "id" });
      };
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error);
      req.onblocked = () => reject(new Error("database blocked by another tab"));
    });
    dbPromise.catch(() => { dbPromise = null; });
  }
  return dbPromise;
}

// A write involving images and drafts must commit both stores or neither.
// Queue all requests synchronously (or from an IDB request callback).
function tx(mode, run, stores = "drafts") {
  return db().then((d) => new Promise((resolve, reject) => {
    const t = d.transaction(stores, mode);
    let result;
    t.oncomplete = () => resolve(result?.result);
    t.onabort = () => reject(t.error || new Error("transaction aborted"));
    try {
      result = run(t.objectStore(typeof stores === "string" ? stores : stores[0]), t);
    } catch (e) {
      t.abort();
      reject(e);
    }
  }));
}

// Asks the browser not to evict our storage (Safari deletes it after 7 days
// without a visit unless the app is on the Home Screen). Once per session.
let persistAsked = false;
function askPersist() {
  if (persistAsked) return;
  persistAsked = true;
  try {
    if (navigator.storage && navigator.storage.persist) navigator.storage.persist().catch(() => {});
  } catch {
    // Not available: nothing to do.
  }
}

export async function storagePersisted() {
  try {
    return !!(navigator.storage && navigator.storage.persisted && (await navigator.storage.persisted()));
  } catch {
    return false;
  }
}

const BOTH = ["drafts", "blobs"];

function row(json) {
  const { id, updated, doc } = JSON.parse(json);
  return { id, updated, json, upload: doc.base.blob };
}

// New drafts (including a whole restore) never overwrite an existing key.
export function draftInsert(documents, images) {
  askPersist();
  const rows = documents.map(row);
  return tx("readwrite", (drafts, t) => {
    const blobs = t.objectStore("blobs");
    for (const [id, blob] of images) blobs.add({ id, blob });
    for (const draft of rows) drafts.add(draft);
  }, BOTH);
}

// Compare and save in one transaction. The timestamp is a per-draft revision:
// even two edits in one clock tick (or a clock change) must advance it.
function draftPut({ json, expected, copy }, replay = false) {
  askPersist();
  const draft = row(json);
  const { upload } = draft;
  let missingUpload = false;
  return tx("readwrite", (drafts, t) => {
    const current = drafts.get(draft.id);
    current.onsuccess = () => {
      const saved = current.result;
      if (saved?.json === json) return; // pagehide committed before replay
      // Older journals had no base revision. Never replace a newer save.
      if (!copy && saved && saved.updated >= draft.updated) return;
      const conflict = copy && (saved?.updated ?? null) !== expected;
      if (conflict) {
        draft.id = copy;
        draft.json = JSON.stringify({ ...JSON.parse(json), id: copy });
      }
      const write = () => {
        try {
          if (conflict) drafts.add(draft);
          else drafts.put(draft);
        } catch { t.abort(); }
      };
      const checkImage = () => {
        if (!upload) return write();
        const get = t.objectStore("blobs").getKey(upload);
        get.onsuccess = () => {
          if (get.result !== undefined) write();
          else if (replay) missingUpload = true;
          else t.abort();
        };
      };
      if (!conflict || !replay) return checkImage();
      // A conflict copy may itself have committed just before reload.
      const existing = drafts.get(copy);
      existing.onsuccess = () => { if (!existing.result) checkImage(); };
    };
  }, upload ? BOTH : "drafts").then(() => missingUpload ? null : draft);
}

// A browser can abort an IndexedDB transaction during reload. Keep the last
// in-flight snapshot in this tab until the write commits or the next page
// replays it, before reading any drafts.
const RECOVERY = "meme-studio-pending";
function journal(snapshot) {
  try {
    sessionStorage.setItem(RECOVERY, JSON.stringify(snapshot));
    recovery = null;
  } catch { /* Storage may be disabled or full. */ }
}

function committed(json) {
  try {
    if (sessionStorage.getItem(RECOVERY) === json) sessionStorage.removeItem(RECOVERY);
  } catch { /* IndexedDB is still usable without session storage. */ }
}

// A suspended tab can outlive a newer edit or the deletion of its image.
// Check under the write lock so replay never rolls back another tab's work.
async function replay() {
  let json;
  try { json = sessionStorage.getItem(RECOVERY); } catch { return; }
  if (!json) return;
  let save;
  try {
    const parsed = JSON.parse(json);
    save = parsed.doc ? { json } : parsed;
    row(save.json);
  } catch {
    committed(json);
    return;
  }
  const saved = await draftPut(save, true);
  committed(json);
  if (saved && saved.id === save.copy) {
    const original = JSON.parse(save.json).id;
    announceCopy(original, saved.id);
    return { original, copy: saved.id };
  }
}

function announceCopy(original, copy) {
  const url = new URL(location.href);
  if (url.searchParams.get("draft") === original) {
    url.searchParams.set("draft", copy);
    history.replaceState(history.state, "", url);
  }
  document.getElementById("conflict-notice")?.removeAttribute("hidden");
}

let recovery;
function recover() {
  return recovery ??= replay().catch(error => {
    recovery = null;
    throw error;
  });
}

// One pending snapshot per editor. Start the IndexedDB write here so it can
// finish even if navigation has already cancelled the editor's Rust tasks.
export class Autosave {
  constructor(report, updated) {
    this.report = report;
    this.expected = updated ?? null;
    this.events = new AbortController();
    const options = { signal: this.events.signal };
    document.addEventListener("visibilitychange", () => {
      if (document.hidden) this.flush();
    }, options);
    window.addEventListener("pagehide", () => {
      if (this.pending) journal(this.snapshot());
      this.flush();
    }, options);
    // Open the database before the first pagehide, even on a template URL.
    db().catch(() => {});
  }

  schedule(json) {
    const copy = Array.from(crypto.getRandomValues(new Uint32Array(3)), n => n.toString(36)).join("");
    this.pending = { json, copy };
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.flush(), 500);
  }

  snapshot() {
    const doc = JSON.parse(this.pending.json);
    if (this.id) doc.id = this.id;
    if (this.expected !== null) doc.updated = Math.max(doc.updated, this.expected + 1);
    return { json: JSON.stringify(doc), copy: this.pending.copy, expected: this.expected };
  }

  async flush() {
    clearTimeout(this.timer);
    const pending = this.pending;
    if (!pending || this.saving) return;
    this.saving = true;
    const save = this.snapshot();
    try {
      const saved = await draftPut(save);
      this.expected = saved.updated;
      this.id = saved.id;
      if (saved.id === save.copy) announceCopy(JSON.parse(save.json).id, saved.id);
      committed(JSON.stringify(save));
      if (this.pending === pending) {
        this.pending = null;
        this.report?.(undefined);
      }
    } catch (error) {
      if (this.pending === pending) this.report?.(error);
    } finally {
      this.saving = false;
      if (this.pending && this.pending !== pending) {
        if (!this.report || document.hidden) journal(this.snapshot());
        await this.flush();
      }
    }
  }

  dispose() {
    this.events.abort();
    this.report = null;
    if (this.pending) journal(this.snapshot());
    this.flush();
  }
}

export async function draftGet(id) {
  const recovered = await recover();
  if (recovered?.original === id && new URL(location.href).searchParams.get("draft") === recovered.copy) {
    id = recovered.copy;
  }
  // Only an absent record is missing. A row without JSON is damaged.
  return tx("readonly", (s) => s.get(id)).then((r) => (r ? [id, r.json] : undefined));
}

export async function draftList() {
  await recover();
  const rows = await tx("readonly", (s) => s.getAll());
  return rows.map(({ id, json }) => [id, json]);
}

const dateFormat = new Intl.DateTimeFormat();
export function editedDate(updated) {
  const date = new Date(updated);
  return Number.isNaN(date.valueOf()) ? "date unknown" : dateFormat.format(date);
}

// Keep each browser tab's two lists independent, even when the editor or
// the list is reloaded. In-memory state also works with storage disabled.
const tab = new Map();
export function tabGet(key) {
  if (tab.has(key)) return tab.get(key);
  try { return sessionStorage.getItem(key); } catch { return null; }
}

export function tabSet(key, value) {
  tab.set(key, value);
  try { sessionStorage.setItem(key, value); } catch { /* Tab memory only. */ }
}

export function trackBrowsing() {
  const path = location.pathname;
  const key = `meme-studio-position:${path}`;
  const events = new AbortController();
  const options = { signal: events.signal, capture: true };
  const row = () => document.querySelector(".draft-row");
  let saved;
  try { saved = JSON.parse(tabGet(key)); } catch { /* Ignore stale data. */ }
  let focus = saved?.focus;
  if (saved) {
    window.scrollTo(0, saved.top);
    if (row()) row().scrollLeft = saved.left;
    const target = document.getElementById(focus) ||
      (focus && document.querySelector("input[type=search]"));
    if (target && document.activeElement === document.body) {
      target.focus({ preventScroll: true });
      // Editing changes recency. Keep the saved position only if the
      // focused item is still visible below the sticky header.
      const rect = target.getBoundingClientRect();
      const header = document.querySelector(".bar")?.getBoundingClientRect().bottom || 0;
      if (rect.top < header || rect.bottom > innerHeight || rect.left < 0 || rect.right > innerWidth) {
        target.scrollIntoView({ block: "center", inline: "nearest" });
      }
    }
  }
  function remember(event) {
    // Capture link activation before the router resets the viewport, including
    // taps on browsers that don't move focus to links.
    if (location.pathname !== path) return;
    if (event.type === "click" || event.type === "focusin") {
      const id = event.target.closest("a, button, input")?.id;
      if (id) focus = id;
    }
    tabSet(key, JSON.stringify({ focus, top: window.scrollY, left: row()?.scrollLeft || 0 }));
  }
  for (const type of ["focusin", "click", "scroll", "pagehide"]) {
    window.addEventListener(type, remember, options);
  }
  return events;
}

export async function draftDelete(id, updated) {
  let removed;
  await tx("readwrite", (drafts, t) => {
    const get = drafts.get(id);
    get.onsuccess = () => {
      if (!get.result) return;
      // Another tab may have edited the draft during the undo period.
      if (get.result.updated !== updated) { t.abort(); return; }
      drafts.delete(id);
      const { upload } = get.result;
      if (!upload) return;
      // Check references after deletion, under the same write lock.
      const remaining = drafts.getAll();
      remaining.onsuccess = () => {
        if (remaining.result.some(r => r.upload === upload)) return;
        t.objectStore("blobs").delete(upload);
        removed = upload;
      };
    };
  }, BOTH);
  if (removed) revoke(removed);
}

// ---- Uploaded images -----------------------------------------------------------

const blobUrls = new Map();

// The image's displayed size (EXIF orientation applied), without decoding
// every pixel at full size.
export function imageSize(file) {
  return new Promise((resolve, reject) => {
    const url = URL.createObjectURL(file);
    const img = new Image();
    img.onload = () => { URL.revokeObjectURL(url); resolve([img.naturalWidth, img.naturalHeight]); };
    img.onerror = () => { URL.revokeObjectURL(url); reject(new Error("broken")); };
    img.src = url;
  });
}

// Decode with EXIF orientation and re-encode without metadata.
export async function encodeImage(file, w, h, checkAlpha) {
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext("2d");
  let bitmap;
  try {
    bitmap = await createImageBitmap(file, { resizeWidth: w, resizeHeight: h, resizeQuality: "high", imageOrientation: "from-image" });
  } catch {
    bitmap = await createImageBitmap(file);
    ctx.imageSmoothingQuality = "high";
  }
  ctx.drawImage(bitmap, 0, 0, w, h);
  bitmap.close();
  const png = checkAlpha && hasAlpha(ctx, w, h);
  return new Promise((resolve) => canvas.toBlob(resolve, png ? "image/png" : "image/jpeg", 0.92));
}

function hasAlpha(ctx, w, h) {
  const d = ctx.getImageData(0, 0, w, h).data;
  for (let i = 3; i < d.length; i += 4) if (d[i] < 255) return true;
  return false;
}

// An object URL for a stored upload (cached), or undefined when it's gone.
export async function blobUrl(id) {
  if (blobUrls.has(id)) return blobUrls.get(id);
  const row = await tx("readonly", (s) => s.get(id), "blobs");
  if (!row) return undefined;
  const url = URL.createObjectURL(row.blob);
  blobUrls.set(id, url);
  return url;
}

function revoke(id) {
  const url = blobUrls.get(id);
  if (url) { URL.revokeObjectURL(url); blobUrls.delete(id); }
}

export async function blobDataUrl(id, width, height) {
  const row = await tx("readonly", (s) => s.get(id), "blobs");
  if (!row || !["image/jpeg", "image/png"].includes(row.blob?.type)) return undefined;
  const [w, h] = await imageSize(row.blob);
  if (width !== w || height !== h) return undefined;
  return new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(r.result);
    r.onerror = () => reject(r.error);
    r.readAsDataURL(row.blob);
  });
}

export function listenForImages(take) {
  const controller = new AbortController();
  const options = { signal: controller.signal };
  document.addEventListener("paste", (e) => {
    if (document.querySelector("dialog[open]") || e.target.matches?.("input, textarea")) return;
    const file = [...(e.clipboardData?.files ?? [])].find((f) => f.type.startsWith("image/"));
    if (file) { e.preventDefault(); take(file); }
  }, options);
  document.addEventListener("dragover", (e) => {
    if (e.dataTransfer?.types.includes("Files")) e.preventDefault();
  }, options);
  document.addEventListener("drop", (e) => {
    const file = e.dataTransfer?.files[0];
    if (file) {
      e.preventDefault();
      if (!document.querySelector("dialog[open]")) take(file);
    }
  }, options);
  return controller;
}

// Native modality makes the rest of the document inert, including for
// assistive technology. Keep Tab inside the sheet even at the browser chrome.
export function showSheet(triggerId) {
  const dialog = document.querySelector("dialog.sheet-backdrop");
  if (!dialog || dialog.open) return;
  document.getElementById(triggerId)?.focus({ preventScroll: true });
  dialog.addEventListener("cancel", (event) => {
    event.preventDefault();
    dialog.click(); // Same dismissal path as the backdrop.
  });
  dialog.addEventListener("keydown", (event) => {
    if (event.key !== "Tab") return;
    const stops = dialog.querySelectorAll("a[href], button:enabled, select:enabled, input:enabled:not([type=radio]), input:enabled:checked");
    const first = stops[0], last = stops[stops.length - 1];
    const active = document.activeElement;
    if (event.shiftKey ? active === first || active.tabIndex < 0 : active === last) {
      event.preventDefault();
      (event.shiftKey ? last : first)?.focus();
    }
  });
  dialog.showModal();
}

export function closeSheet() {
  document.querySelector("dialog.sheet-backdrop[open]")?.close();
}

export function render(worker, request) {
  return new Promise((resolve, reject) => {
    worker.onmessage = ({ data }) => Array.isArray(data) ? resolve(data) : reject(data);
    worker.onerror = () => reject("startup");
    worker.postMessage(request);
  });
}

export function canCopy() {
  return !!(navigator.clipboard?.write && window.ClipboardItem);
}

export function copyImage(png) {
  // A denied write may reject before the browser consumes the promised PNG.
  if (png instanceof Promise) png.catch(() => {});
  return navigator.clipboard.write([new ClipboardItem({ "image/png": png })]);
}

export function download(name, blob) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 30_000);
}

export function isIosBrowser() {
  const ios = /iP(hone|ad|od)/.test(navigator.userAgent) || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
  return ios && !navigator.standalone && !window.matchMedia("(display-mode: standalone)").matches;
}

// Registers the service worker (offline catalog), where there is one.
// Wait for the first screen's thumbnails (at most 10 s) and idle time
// before the precache download competes for bandwidth.
let swRequested = false;
export function registerServiceWorker() {
  if (swRequested || !("serviceWorker" in navigator)) return;
  swRequested = true;
  const register = () => fetch("/sw.js", { method: "HEAD" }).then((r) => {
    if (r.ok && (r.headers.get("content-type") || "").includes("javascript")) {
      navigator.serviceWorker.register("/sw.js").catch(() => {});
    }
  }, () => {});
  const onScreenLoading = () => [...document.images].some(
    (i) => !i.complete && i.getBoundingClientRect().top < window.innerHeight,
  );
  const deadline = Date.now() + 10000;
  const check = () => {
    if (document.readyState === "complete" && (!onScreenLoading() || Date.now() > deadline)) {
      if ("requestIdleCallback" in window) requestIdleCallback(register, { timeout: 2000 });
      else register();
    } else {
      setTimeout(check, 250);
    }
  };
  setTimeout(check, 250);
}

// Reuse the catalog download for native caret positioning and selection.
// The wasm renderer remains authoritative for previews and exports.
export function registerCaptionFont(id, bytes) {
  try {
    const face = new FontFace(`caption-${id}`, bytes.slice());
    document.fonts.add(face);
    face.loaded.catch(() => document.fonts.delete(face));
  } catch {
    // The browser can still edit with the fallback font.
  }
}

export function finishCaption() {
  const active = document.activeElement;
  if (active?.closest(".editor [data-caption]")) active.blur();
}

export function listenForEditorKeys() {
  const events = new AbortController();
  const { signal } = events;
  window.addEventListener("blur", () => {
    // The native color picker can take focus from the browser window.
    if (!document.activeElement?.matches('.style-controls input[type="color"]')) finishCaption();
  }, { signal });
  document.addEventListener("focusout", ({ target }) => {
    if (target.matches(".editor [data-caption] textarea") && target.selectionStart !== target.selectionEnd) {
      target.setSelectionRange(target.selectionEnd, target.selectionEnd);
    }
  }, { signal });
  // Collapsing the old panel during mousedown can move the tapped control
  // before click fires, especially when the page is scrolled on a phone.
  document.addEventListener("mousedown", (e) => {
    if (e.button !== 0 || !document.querySelector(".layer-tools")) return;
    if (e.target.closest(".text-settings, .delete-text, .editor-controls .tools button, #add-text, #select-layers")) {
      e.preventDefault();
    }
  }, { signal });
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && !e.isComposing && e.target.closest(".editor [data-caption]")) {
      e.preventDefault();
      finishCaption();
    }
  }, { signal, capture: true });
  document.addEventListener("keydown", (e) => {
    if (e.defaultPrevented || e.isComposing || e.altKey || !(e.ctrlKey || e.metaKey) ||
        e.target.isContentEditable || e.target.closest("textarea, input:not([type=range])") ||
        document.querySelector("dialog[open], .drag-capture, .live-guide")) return;
    const key = e.key.toLowerCase();
    if (key !== "z" && !(key === "y" && e.ctrlKey && !e.shiftKey)) return;
    e.preventDefault();
    document.getElementById(key === "y" || e.shiftKey ? "redo" : "undo")?.click();
  }, { signal });
  return events;
}

export function scrollToTools(id) {
  const field = document.getElementById(`layer-tools-${id}`)?.closest(".field");
  if (!field) return;
  if (field.contains(document.activeElement) && document.activeElement.closest(".layer-tools")) {
    document.activeElement.scrollIntoView({ block: "nearest" });
    return;
  }
  const panel = field.closest(".editor-controls");
  // Keep the caption and toggle in view when the inspector needs to scroll.
  field.scrollIntoView({ block: field.offsetHeight > panel.clientHeight ? "start" : "nearest" });
}

export function scrollToField(id) {
  const input = document.getElementById(`field-${id}`);
  if (!input) return;
  const panel = input.closest(".editor-controls");
  if (document.activeElement.closest(".layer-tools")) return;
  // In the stacked layout, keep the canvas still during a drag or keyboard
  // nudge. A tap or Enter focuses the textarea and reveals it after render.
  if (getComputedStyle(panel).overflowY !== "auto" &&
      (document.querySelector(".drag-capture") || document.activeElement.matches("body, .hit, .inline-caption"))) return;

  const field = input.closest(".field");
  const style = getComputedStyle(field);
  const margin = parseFloat(style.scrollMarginTop) + parseFloat(style.scrollMarginBottom);
  const available = Math.min(panel.clientHeight, window.innerHeight);
  // Typing should reveal just the caption, even if its settings are open.
  const target = document.activeElement !== input && field.offsetHeight + margin <= available ? field : input;
  target.scrollIntoView({ block: "nearest", inline: "nearest" });
}

export function viewportScale() {
  return window.visualViewport?.scale || 1;
}

// Keep the editor and docked fields above the on-screen keyboard.
let viewportInstalled = false;
export function installViewport() {
  if (viewportInstalled) return;
  viewportInstalled = true;
  const root = document.documentElement;
  const vv = window.visualViewport;
  if (!vv) return;
  const update = () => {
    // Pinch zoom shrinks the visual viewport without changing the layout.
    // Undo that scale; while zoomed, offsetTop is also affected by panning.
    const zoomed = vv.scale !== 1;
    const height = Math.round(vv.height * vv.scale);
    const kb = Math.max(0, window.innerHeight - height - (zoomed ? 0 : vv.offsetTop));
    root.style.setProperty("--kb", `${kb}px`);
    root.style.setProperty("--vvh", `${height}px`);
    if (!zoomed && document.activeElement?.matches(".transform-grid input")) {
      document.activeElement.scrollIntoView({ block: "nearest" });
    }
  };
  vv.addEventListener("resize", update);
  vv.addEventListener("scroll", update);
  update();
}
