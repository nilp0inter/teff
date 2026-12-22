// Teff hosted offline shell service worker.
// Caches ONLY the public shell, hashed assets, WASM engine, and public bootstrap.
// NEVER caches /api/session, /api/auth/*, /api/github, /auth/*, cookies, or private responses.
// Does NOT forcibly skipWaiting or reload dirty pages on update.

const SHELL_CACHE = "teff-shell-v1";
const ENGINE_CACHE = "teff-engine-v1";
const BOOTSTRAP_PATH = "/api/bootstrap";
const ENGINE_MANIFEST = "/engine-manifest.json";

self.addEventListener("install", (event) => {
  event.waitUntil(
    caches
      .open(SHELL_CACHE)
      .then((cache) => cache.addAll(["/", "/index.html", ENGINE_MANIFEST]))
      .catch(() => undefined),
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) =>
        Promise.all(
          keys
            .filter((key) => key !== SHELL_CACHE && key !== ENGINE_CACHE)
            .map((key) => caches.delete(key)),
        ),
      ),
  );
});

self.addEventListener("message", (event) => {
  if (event.data && event.data.type === "ACTIVATE_UPDATE") {
    self.skipWaiting();
  }
});

function isNeverCached(url) {
  if (url.pathname === BOOTSTRAP_PATH) return false;
  return (
    url.pathname.startsWith("/api/") ||
    url.pathname.startsWith("/auth/") ||
    url.pathname === "/api" ||
    url.pathname === "/auth"
  );
}

function isEngineAsset(url) {
  return url.pathname.startsWith("/engine/");
}

function isHashedAsset(url) {
  return url.pathname.startsWith("/assets/");
}

self.addEventListener("fetch", (event) => {
  const request = event.request;
  if (request.method !== "GET") return;
  const url = new URL(request.url);
  if (url.origin !== self.location.origin) return;
  if (isNeverCached(url)) return;

  // Public bootstrap: network-first, cache fallback for explicit offline mode.
  if (url.pathname === BOOTSTRAP_PATH) {
    event.respondWith(
      fetch(request)
        .then((response) => {
          if (response.ok) {
            const copy = response.clone();
            void caches.open(SHELL_CACHE).then((cache) => cache.put(request, copy));
          }
          return response;
        })
        .catch(async () => {
          const cache = await caches.open(SHELL_CACHE);
          return (await cache.match(request)) ?? Response.error();
        }),
    );
    return;
  }

  // Content-addressed engine files: immutable cache-first.
  if (isEngineAsset(url) || isHashedAsset(url)) {
    event.respondWith(
      caches.open(isEngineAsset(url) ? ENGINE_CACHE : SHELL_CACHE).then(async (cache) => {
        const hit = await cache.match(request);
        if (hit) return hit;
        const response = await fetch(request);
        if (response.ok) {
          void cache.put(request, response.clone());
        }
        return response;
      }),
    );
    return;
  }

  // Engine manifest & navigations: network-first so updates are discovered cleanly.
  if (url.pathname === ENGINE_MANIFEST || request.mode === "navigate") {
    event.respondWith(
      fetch(request)
        .then((response) => {
          if (response.ok) {
            const key = request.mode === "navigate" ? "/index.html" : request;
            const copy = response.clone();
            void caches.open(SHELL_CACHE).then((cache) => cache.put(key, copy));
          }
          return response;
        })
        .catch(async () => {
          const cache = await caches.open(SHELL_CACHE);
          if (request.mode === "navigate") {
            return (await cache.match("/index.html")) ?? Response.error();
          }
          return (await cache.match(request)) ?? Response.error();
        }),
    );
  }
});
