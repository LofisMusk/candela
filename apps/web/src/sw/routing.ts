// Request routing for the service worker, kept free of worker types so it can be
// unit-tested in Node and typechecked with the app.

/**
 * - `network`: not handled by the service worker at all (API, health check,
 *   other origins, non-GET). The WebSocket never reaches a service worker.
 * - `precache`: a file of this version, served from the cache.
 * - `shell`: a page navigation, answered with the cached index.html.
 * - `asset`: a hashed file of another version (an older tab loading a lazy
 *   chunk): cache if we happen to have it, else the network.
 */
export type Route = "network" | "precache" | "shell" | "asset";

export interface RouteInput {
  method: string;
  url: string;
  mode: string;
}

/** Same-origin paths that must always go to the server. */
const NETWORK_ONLY = [/^\/api(\/|$)/, /^\/healthz$/];

export function routeRequest(
  req: RouteInput,
  origin: string,
  precache: ReadonlySet<string>,
): Route {
  if (req.method !== "GET") return "network";
  const url = new URL(req.url);
  if (url.origin !== origin) return "network";
  if (NETWORK_ONLY.some((re) => re.test(url.pathname))) return "network";
  if (precache.has(url.pathname)) return "precache";
  if (req.mode === "navigate") return "shell";
  if (url.pathname.startsWith("/assets/")) return "asset";
  return "network";
}

export const CACHE_PREFIX = "candela-";
export const SHELL_URL = "/index.html";

export const cacheName = (version: string) => `${CACHE_PREFIX}shell-${version}`;

/** Caches of other versions, to delete once this version is active. */
export function staleCaches(keys: readonly string[], current: string): string[] {
  return keys.filter((k) => k.startsWith(CACHE_PREFIX) && k !== current);
}
