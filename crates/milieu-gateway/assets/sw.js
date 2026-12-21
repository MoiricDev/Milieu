const CACHE = 'milieu-pocket-v1';
const SHELL = ['/tokens.css', '/app.css', '/pocket.js', '/app.js', '/manifest.webmanifest', '/icon.svg'];
self.addEventListener('install', (e) => {
  e.waitUntil(caches.open(CACHE).then((c) => c.addAll(SHELL)).then(() => self.skipWaiting()));
});
self.addEventListener('activate', (e) => {
  e.waitUntil(self.clients.claim());
});
self.addEventListener('fetch', (e) => {
  const u = new URL(e.request.url);
  if (u.pathname.startsWith('/api/') || u.pathname.startsWith('/pair')) return;
  if (u.pathname === '/' || u.pathname === '/index.html' || u.pathname === '/pocket') return;
  e.respondWith(fetch(e.request).catch(() => caches.match(e.request)));
});
