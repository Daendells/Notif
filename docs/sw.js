importScripts('db.js', 'copy.js');

const CACHE = 'kabar-v3';
const SHELL = [
  './',
  'index.html',
  'app.js',
  'db.js',
  'copy.js',
  'config.js',
  'manifest.webmanifest',
  'icons/icon-192.png',
  'icons/icon-512.png',
  'icons/maskable-512.png',
  'icons/badge-96.png',
];
const KINDS = ['done', 'wait', 'error', 'test'];

self.addEventListener('install', (event) => {
  // 'reload' skips the browser's HTTP cache, so the shell is never stored from a stale copy.
  const shell = SHELL.map((url) => new Request(url, { cache: 'reload' }));
  event.waitUntil(caches.open(CACHE).then((cache) => cache.addAll(shell)).then(() => self.skipWaiting()));
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((names) => Promise.all(names.filter((n) => n !== CACHE).map((n) => caches.delete(n))))
      .then(() => self.clients.claim()),
  );
});

self.addEventListener('fetch', (event) => {
  const { request } = event;
  if (request.method !== 'GET' || new URL(request.url).origin !== self.location.origin) return;
  event.respondWith(
    // GitHub Pages lets browsers reuse a file for 10 minutes: always revalidate, so files stay in step.
    fetch(request, { cache: 'no-cache' })
      .then((response) => {
        if (response.ok) {
          const copy = response.clone();
          caches.open(CACHE).then((cache) => cache.put(request, copy));
        }
        return response;
      })
      .catch(() => caches.match(request, { ignoreSearch: true }).then((hit) => hit ?? Response.error())),
  );
});

function parse(push) {
  try {
    const data = push.data.json();
    if (data && typeof data === 'object' && data.v === 1 && KINDS.includes(data.kind)) {
      return {
        kind: data.kind,
        reason: typeof data.reason === 'string' ? data.reason : undefined,
        project: typeof data.project === 'string' ? data.project : '',
        at: Number.isFinite(data.at) ? data.at : Date.now(),
      };
    }
  } catch {
    // Unreadable payload: fall through to the fallback notification.
  }
  return null;
}

async function onPush(push) {
  const message = parse(push);
  if (message) await KabarDB.add(message).catch(() => {});
  const { title, body } = KabarCopy.notification(message);
  const tag = message ? (message.kind === 'test' ? 'kabar:test' : 'kabar:' + message.project) : 'kabar:unknown';
  await self.registration.showNotification(title, {
    body,
    icon: 'icons/icon-192.png',
    badge: 'icons/badge-96.png',
    tag,
    renotify: true,
    // kabar.exe plays its own chime on the laptop, so only the phone uses the system sound.
    silent: !KabarCopy.isMobile,
    timestamp: message ? message.at : Date.now(),
    data: { url: './' },
  });
  const windows = await self.clients.matchAll({ type: 'window', includeUncontrolled: true });
  windows.forEach((client) => client.postMessage({ type: 'kabar:event' }));
}

self.addEventListener('push', (event) => event.waitUntil(onPush(event)));

self.addEventListener('notificationclick', (event) => {
  event.notification.close();
  event.waitUntil(
    self.clients.matchAll({ type: 'window', includeUncontrolled: true }).then((windows) => {
      const open = windows.find((w) => w.url.startsWith(self.registration.scope));
      return open ? open.focus() : self.clients.openWindow('./');
    }),
  );
});
