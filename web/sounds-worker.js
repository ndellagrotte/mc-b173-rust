// The service worker that plays the sounds kept in this browser. The page may
// keep Mojang's files and play them, but not read them; only a service worker
// can hand such a file to a media element. The page downloads them into the
// cache (crates/mc-client/src/sound/web_output.js, which has the same name for
// it) and plays `sounds/<SHA-1>`. All other requests are left alone.

const CACHE = "mojang-sounds";

self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));
// A page that was reloaded past the service worker asks to have it back.
self.addEventListener("message", (e) => {
  if (e.data === "claim") e.waitUntil(self.clients.claim());
});

self.addEventListener("fetch", (e) => {
  if (!e.request.url.startsWith(`${self.registration.scope}sounds/`)) return;
  const hash = /\/([0-9a-f]{40})$/.exec(e.request.url)?.[1];
  if (!hash) return;
  const url = `https://resources.download.minecraft.net/${hash.slice(0, 2)}/${hash}`;
  e.respondWith(
    caches
      .open(CACHE)
      .then((cache) => cache.match(url))
      .then((file) => file ?? Response.error()),
  );
});
