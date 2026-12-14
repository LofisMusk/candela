// Candela service worker (hand-written; bundled by scripts/pwa-plugin.ts).
//
// - Precaches the app shell and every hashed asset of this build, including the
//   WASM chart engine when it was built. One cache per version; older ones are
//   deleted on activation.
// - Navigations get the cached index.html, so the installed app opens offline
//   (the app then shows its own offline state: auth and data need the network).
// - /api/* and /healthz are never touched (network only); the WebSocket does
//   not go through service workers.
// - A new version waits until the page asks it to take over (the "New version
//   available" prompt), so a running session is never swapped underneath.
// - Web Push: `push` shows the notification; a click focuses an open window
//   and routes it to the notification's `url` (or opens a new one).
import {
  OPEN_URL,
  PUSH_SUBSCRIPTION_CHANGED,
  inAppPath,
  notificationTarget,
  parsePushPayload,
} from "./push";
import { cacheName, routeRequest, shellUrl, staleCaches } from "./routing";

declare const self: ServiceWorkerGlobalScope;
declare const __PRECACHE__: string[];
declare const __VERSION__: string;
/** Where the app is served: "/" or e.g. "/candela/" (GitHub Pages). */
declare const __BASE__: string;

const CACHE = cacheName(__VERSION__);
const PRECACHE = new Set(__PRECACHE__);
const SHELL_URL = shellUrl(__BASE__);
/** The worker's scope URL (`https://host/candela/`): push targets resolve against it. */
const scope = () => self.registration.scope;

self.addEventListener("install", (event) => {
  event.waitUntil(
    caches.open(CACHE).then((cache) =>
      // Bypass the HTTP cache: index.html and public files are not hashed.
      cache.addAll(__PRECACHE__.map((url) => new Request(url, { cache: "reload" }))),
    ),
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    (async () => {
      const stale = staleCaches(await caches.keys(), CACHE);
      await Promise.all(stale.map((key) => caches.delete(key)));
      // Take over pages opened before the first install; the page only reloads
      // when the user asked for an update.
      await self.clients.claim();
    })(),
  );
});

self.addEventListener("message", (event) => {
  const data: unknown = event.data;
  if (
    data &&
    typeof data === "object" &&
    "type" in data &&
    data.type === "SKIP_WAITING"
  ) {
    void self.skipWaiting();
  }
});

self.addEventListener("fetch", (event) => {
  const req = event.request;
  const route = routeRequest(req, self.location.origin, PRECACHE, __BASE__);
  if (route === "network") return;
  event.respondWith(respond(req, route));
});

async function respond(req: Request, route: "precache" | "shell" | "asset") {
  const cache = await caches.open(CACHE);
  if (route === "shell") {
    const shell = await cache.match(SHELL_URL);
    if (shell) return shell;
    return fetch(req).catch(() => offlinePage());
  }
  const hit =
    route === "precache"
      ? await cache.match(new URL(req.url).pathname)
      : await caches.match(req);
  return hit ?? fetch(req);
}

/** Only reachable if the shell is missing from the cache (should not happen). */
function offlinePage() {
  return new Response(
    '<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width">' +
      '<title>Candela</title><p style="font:15px system-ui;padding:24px">' +
      "You are offline. Candela needs a connection to start.</p>",
    { status: 503, headers: { "Content-Type": "text/html; charset=utf-8" } },
  );
}

// ---------- Web Push ----------

self.addEventListener("push", (event) => {
  let data: unknown = null;
  try {
    data = event.data?.json();
  } catch {
    data = event.data?.text() ?? null;
  }
  const p = parsePushPayload(data);
  const options: NotificationOptions = {
    body: p.body,
    icon: `${__BASE__}icons/icon-192.png`,
    data: { url: notificationTarget(p.url, scope()) },
  };
  if (p.tag) options.tag = p.tag;
  event.waitUntil(self.registration.showNotification(p.title, options));
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const data = event.notification.data as { url?: unknown } | null;
  const target = notificationTarget(data?.url, scope());
  event.waitUntil(
    (async () => {
      const path = inAppPath(target, scope());
      if (path !== null) {
        const windows = await self.clients.matchAll({
          type: "window",
          includeUncontrolled: true,
        });
        // A window of this app (the same origin may host other things).
        const win = windows.find((c) => inAppPath(c.url, scope()) !== null);
        if (win) {
          // The page routes in place, keeping its state (chart, session).
          await win.focus();
          win.postMessage({ type: OPEN_URL, url: path });
          return;
        }
      }
      await self.clients.openWindow(target);
    })(),
  );
});

// The push service replaced the subscription. Subscribe again with the same
// key and tell open pages to register it; the worker has no session token, so
// otherwise the page does it on its next start.
self.addEventListener("pushsubscriptionchange", (event: Event) => {
  const e = event as ExtendableEvent & { oldSubscription?: PushSubscription | null };
  e.waitUntil(
    (async () => {
      const key = e.oldSubscription?.options.applicationServerKey;
      if (key) {
        try {
          await self.registration.pushManager.subscribe({
            userVisibleOnly: true,
            applicationServerKey: key,
          });
        } catch {
          // The page subscribes again on its next start.
        }
      }
      for (const c of await self.clients.matchAll({ type: "window" }))
        c.postMessage({ type: PUSH_SUBSCRIPTION_CHANGED });
    })(),
  );
});
