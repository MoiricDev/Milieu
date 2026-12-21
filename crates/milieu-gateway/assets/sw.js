const CACHE = 'milieu-workbench-v7';
const SHELL = ['/tokens.css', '/app.css', '/pocket.js', '/ui_machine.js', '/app.js', '/manifest.webmanifest', '/icon.svg'];
self.addEventListener('install', (e) => {
  e.waitUntil(caches.open(CACHE).then((c) => c.addAll(SHELL)).then(() => self.skipWaiting()));
});
self.addEventListener('activate', (e) => {
  e.waitUntil(
    caches.keys()
      .then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim())
  );
});
self.addEventListener('fetch', (e) => {
  const u = new URL(e.request.url);
  if (u.pathname.startsWith('/api/') || u.pathname.startsWith('/pair')) return;
  if (u.pathname === '/' || u.pathname === '/index.html' || u.pathname === '/pocket') return;
  e.respondWith(fetch(e.request).catch(() => caches.match(e.request)));
});
