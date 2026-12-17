// cargo xtask prepare-app supplies SHELL_VERSION and PRECACHE.
const SHELL_PREFIX = "meme-studio-precache-";
const SHELL = SHELL_PREFIX + SHELL_VERSION;
const CATALOG = new URL("/catalog/", self.location.origin);
const LATEST = new URL("latest.json", CATALOG).href;
const SCHEMA = 1;
const CATALOG_PREFIX = "meme-studio-catalog-v";
const RUNTIME = CATALOG_PREFIX + SCHEMA;
const MEDIA = "meme-studio-images";
const IMAGE_LIMIT = 32;

function assetUrl(path) {
  const url = new URL(path, CATALOG);
  if (typeof path !== "string" || !path || !url.href.startsWith(CATALOG.href) || url.href === LATEST) {
    throw new Error("Invalid catalog asset");
  }
  return url.href;
}

// Keep on-demand images separate: opening many templates must never evict
// the picker, its fonts or the current catalog. Cache.keys is insertion ordered.
async function catalogAsset(request) {
  const required = await caches.open(RUNTIME);
  const hit = await required.match(request);
  if (hit) return hit;
  const images = await caches.open(MEDIA);
  const image = await images.match(request);
  if (image) return image;
  const response = await fetch(request);
  if (response.ok && response.headers.get("content-type")?.startsWith("image/")) {
    try {
      await images.put(request, response.clone());
      const keys = await images.keys();
      await Promise.all(keys.slice(0, -IMAGE_LIMIT).map(key => images.delete(key)));
    } catch { /* Quota exhaustion shouldn't prevent an online export. */ }
  }
  return response;
}

async function prune(cache, keep) {
  const stale = (await cache.keys()).filter(key => !keep.has(key.url));
  await Promise.all(stale.map(key => cache.delete(key)));
}

// Check the references needed to render captions before dropping a working
// release. The full wire format is checked by meme-engine at build and load.
function releaseFiles({ fonts, templates, styles }) {
  if (!fonts?.length || !templates?.length || !styles?.classic || !styles?.modern) {
    throw new Error("Incomplete catalog");
  }
  const ids = new Set(fonts.map(f => f.id));
  if (ids.size !== fonts.length) throw new Error("Duplicate font");
  const required = new Set(fonts.map(f => assetUrl(f.file)));
  const media = new Set();
  function checkFonts(names) {
    if (!names?.length || names.some(name => !ids.has(name))) throw new Error("Unknown font");
  }
  for (const name of Object.keys(styles)) {
    const seen = new Set();
    let names;
    for (let key = name; key != null; key = styles[key].inherit) {
      if (seen.has(key) || !Object.hasOwn(styles, key)) throw new Error("Invalid style");
      seen.add(key);
      names ??= styles[key].fonts;
    }
    checkFonts(names);
  }
  const slugs = new Set();
  for (const { id, images, boxes } of templates) {
    if (!id || slugs.has(id)) throw new Error("Invalid template");
    slugs.add(id);
    for (const box of boxes) {
      if (!Object.hasOwn(styles, box.style)) throw new Error("Unknown style");
      if (box.overrides?.fonts) checkFonts(box.overrides.fonts);
    }
    required.add(assetUrl(images.thumb));
    media.add(assetUrl(images.editor));
    media.add(assetUrl(images.master));
    media.add(assetUrl(images.card));
  }
  return { required, media };
}

// Immutable URLs let two releases share files. Stage only missing assets and
// publish the pointer last. Never replace a working offline release on failure.
async function refresh() {
  const cache = await caches.open(RUNTIME);
  const previous = await cache.match(LATEST);
  const staged = [];
  try {
    const response = await fetch(LATEST, { cache: "no-cache" });
    if (!response.ok) throw new Error("Missing catalog pointer");
    const { schema_version, version, catalog } = await response.clone().json();
    if (schema_version !== SCHEMA || typeof version !== "string" ||
        !/^[a-z0-9-]+$/i.test(version) || catalog !== `catalog.${version}.json`) {
      throw new Error("Unsupported catalog release");
    }
    const url = assetUrl(catalog);
    if (previous && (await previous.clone().json()).catalog === catalog && await cache.match(url)) {
      return response;
    }
    const data = await fetch(url);
    if (!data.ok) throw new Error("Missing catalog");
    const release = await data.clone().json();
    if (release.schema_version !== SCHEMA || release.version !== version) {
      throw new Error("Catalog version mismatch");
    }
    const { required, media } = releaseFiles(release);
    const existing = new Set((await cache.keys()).map(key => key.url));
    for (const file of required) if (!existing.has(file)) staged.push(file);
    // addAll is atomic on HTTP failures. Also reject an SPA fallback served
    // with status 200 instead of a missing font or thumbnail.
    await cache.addAll(staged);
    for (const file of staged) {
      const asset = await cache.match(file);
      if (!asset || asset.headers.get("content-type")?.includes("text/html") || !(await asset.blob()).size) {
        throw new Error("Missing catalog asset");
      }
    }
    if (!existing.has(url)) staged.push(url);
    await cache.put(url, data);
    await cache.put(LATEST, response.clone());
    required.add(url);
    required.add(LATEST);
    await Promise.allSettled([
      prune(cache, required),
      caches.open(MEDIA).then(images => prune(images, media)),
    ]);
    return response;
  } catch (error) {
    await Promise.allSettled(staged.map(file => cache.delete(file)));
    if (previous) return previous;
    throw error;
  }
}

// Concurrent tabs and the startup preload share one update, not a response body.
let updating;
async function latest() {
  // An installing shell can overlap the active worker's refresh.
  updating ??= (navigator.locks ? navigator.locks.request(RUNTIME, refresh) : refresh())
    .finally(() => { updating = null; });
  return (await updating).clone();
}

self.addEventListener("install", (event) => {
  event.waitUntil((async () => {
    const shell = await caches.open(SHELL);
    await shell.addAll(PRECACHE.map((url) => new Request(url, {
      cache: url.startsWith("/assets/") ? "default" : "reload",
    })));
    await latest();
    await self.skipWaiting();
  })());
});

self.addEventListener("activate", (event) => {
  event.waitUntil((async () => {
    for (const key of await caches.keys()) {
      if ((key.startsWith(SHELL_PREFIX) && key !== SHELL) ||
          (key.startsWith(CATALOG_PREFIX) && key !== RUNTIME)) {
        await caches.delete(key);
      }
    }
    await self.clients.claim();
  })());
});

self.addEventListener("fetch", (event) => {
  const { request } = event;
  const url = new URL(request.url);
  if (request.method !== "GET" || url.origin !== self.location.origin) return;
  if (request.url === LATEST) {
    event.respondWith(latest());
  } else if (request.url.startsWith(CATALOG.href)) {
    event.respondWith(catalogAsset(request));
  } else if (request.mode === "navigate") {
    // All client-side routes use the same HTML shell.
    event.respondWith(fetch(request).catch(() => caches.match("/", { cacheName: SHELL })));
  } else if (PRECACHE.includes(url.pathname)) {
    event.respondWith(caches.match(request, { cacheName: SHELL }).then((hit) => hit || fetch(request)));
  }
});
