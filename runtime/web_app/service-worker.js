// CACHE_VERSION and ASSETS are generated from the files in this build.
const prefix = 'saanru-app:' + self.registration.scope + ':';
const previousPrefix = 'krait-app:' + self.registration.scope + ':';
const cacheName = prefix + CACHE_VERSION;
const scopePath = new URL(self.registration.scope).pathname;
const local = name => new URL(name, self.registration.scope).href;
const files = new Map(ASSETS.map(name => [new URL(local(name)).pathname, local(name)]));
self.addEventListener('install', event => {
  event.waitUntil(caches.open(cacheName).then(cache =>
    cache.addAll(ASSETS.map(name => new Request(local(name), {cache: 'reload'})))));
});
self.addEventListener('activate', event => {
  event.waitUntil((async () => {
    for (const key of await caches.keys()) {
      const versionAt = key.lastIndexOf(':') + 1;
      const owner = key.slice(0, versionAt);
      if ((owner === prefix || owner === previousPrefix) && key !== cacheName &&
          /^[0-9a-f]{16}$/.test(key.slice(versionAt))) await caches.delete(key);
    }
    await self.clients.claim();
  })());
});
self.addEventListener('fetch', event => {
  const url = new URL(event.request.url);
  if (event.request.method !== 'GET' || url.origin !== self.location.origin) return;
  const start = url.pathname === scopePath;
  const file = start ? local('index.html') : files.get(url.pathname);
  if (file) event.respondWith(caches.open(cacheName).then(cache => cache.match(file)).then(hit => hit || fetch(event.request)));
});
