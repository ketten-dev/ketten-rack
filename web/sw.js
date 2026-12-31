const CACHE = "ketten-rack-web-v3";
const SHELL = [
  "/",
  "/index.html",
  "/style.css",
  "/app.js",
  "/worklet.js",
  "/midi.js",
  "/visualizer.js",
  "/ketten_wasm.wasm",
  "/assets/manifest.json",
  "/manifest.json",
];

self.addEventListener("install", (ev) => {
  ev.waitUntil(
    caches
      .open(CACHE)
      .then((c) =>
        Promise.all(SHELL.map((u) => c.add(new Request(u, { cache: "reload" })).catch(() => {}))),
      ),
  );
  self.skipWaiting();
});

self.addEventListener("activate", (ev) => {
  ev.waitUntil(
    caches.keys().then((keys) =>
      Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))),
    ),
  );
  self.clients.claim();
});

self.addEventListener("fetch", (ev) => {
  const url = new URL(ev.request.url);
  if (url.origin !== location.origin) return;
  const isCode = /\.(html|js|mjs|css|json|wasm)$/.test(url.pathname) || url.pathname === "/";
  if (isCode) {
    // Network-first for app shell so updates apply immediately; fallback to cache offline
    ev.respondWith(
      fetch(ev.request)
        .then((res) => {
          if (res.ok) {
            const copy = res.clone();
            caches.open(CACHE).then((c) => c.put(ev.request, copy));
          }
          return res;
        })
        .catch(() => caches.match(ev.request)),
    );
    return;
  }
  ev.respondWith(
    caches.match(ev.request).then(
      (hit) =>
        hit ||
        fetch(ev.request).then((res) => {
          if (res.ok) {
            const copy = res.clone();
            caches.open(CACHE).then((c) => c.put(ev.request, copy));
          }
          return res;
        }),
    ),
  );
});
