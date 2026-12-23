// Pure helpers for the server a user signs in to (tested in serverUrl.test.ts).
//
// A server is stored as its normalised base URL: scheme, host, port and an
// optional path prefix, no trailing slash (`https://candela.duckdns.org`,
// `http://localhost:8080`, `https://example.com/candela-api`). The empty string
// means "the origin this page was loaded from" (the same-origin deployment,
// where candela-server serves the web app itself).

import { parseCommit } from "../version/commit";

export type ServerUrlResult = { ok: true; url: string } | { ok: false; error: string };

const SCHEME = /^[a-z][a-z0-9+.-]*:\/\//i;

/** Hosts where plain http is allowed (browsers treat them as secure contexts). */
export function isLocalHost(hostname: string): boolean {
  const h = hostname.toLowerCase();
  return (
    h === "localhost" ||
    h.endsWith(".localhost") ||
    h === "[::1]" ||
    /^127(?:\.\d{1,3}){3}$/.test(h)
  );
}

/**
 * Validates what the user typed and returns the base URL to store.
 * - empty → "" (same origin);
 * - no scheme → https://, or http:// for localhost;
 * - https required, http only for localhost;
 * - query, fragment, trailing slashes and a pasted `/healthz` or `/api/v1` suffix
 *   are dropped; credentials in the URL are refused.
 */
export function normalizeServerUrl(input: string): ServerUrlResult {
  const raw = input.trim();
  if (!raw) return { ok: true, url: "" };
  let text = raw;
  if (!SCHEME.test(text)) {
    let host = "";
    try {
      host = new URL(`http://${text}`).hostname;
    } catch {
      return {
        ok: false,
        error: "Enter a server address like https://candela.example.org",
      };
    }
    text = `${isLocalHost(host) ? "http" : "https"}://${text}`;
  }
  let u: URL;
  try {
    u = new URL(text);
  } catch {
    return {
      ok: false,
      error: "Enter a server address like https://candela.example.org",
    };
  }
  if (u.protocol !== "https:" && u.protocol !== "http:")
    return { ok: false, error: "The address must start with https://" };
  if (!u.hostname) return { ok: false, error: "The address has no host name" };
  if (u.username || u.password)
    return { ok: false, error: "Leave the user name and password out of the address" };
  if (u.protocol === "http:" && !isLocalHost(u.hostname))
    return {
      ok: false,
      error: "Use https:// (plain http:// only works for localhost)",
    };
  let path = u.pathname.replace(/\/+$/, "");
  path = path.replace(/\/(healthz|api\/v1)$/, "").replace(/\/+$/, "");
  return { ok: true, url: `${u.protocol}//${u.host}${path}` };
}

/** Absolute URL of an API path on `base` ("" = same origin: the path itself). */
export function serverPath(base: string, path: string): string {
  return base + path;
}

/** The WebSocket URL for `base`, resolved against the page for the same-origin case. */
export function wsUrl(base: string, pageHref: string): string {
  const u = new URL(base || "/", pageHref);
  const scheme = u.protocol === "https:" ? "wss:" : "ws:";
  const prefix = base ? u.pathname.replace(/\/+$/, "") : "";
  return `${scheme}//${u.host}${prefix}/api/v1/ws`;
}

/** What to show for a server: its host (and path), or "this site" for same origin. */
export function serverLabel(base: string, pageOrigin: string): string {
  const u = new URL(base || pageOrigin);
  const path = base ? u.pathname.replace(/\/+$/, "") : "";
  return `${u.host}${path}`;
}

/**
 * A localStorage key for data that belongs to one server. The same-origin
 * server keeps the plain key, so existing data stays where it was.
 */
export function scopedKey(key: string, base: string): string {
  return base ? `${key}@${base}` : key;
}

export type ProbeResult =
  | {
      ok: true;
      version: string;
      /** The commit the server was built from; null when it does not say. */
      commit: string | null;
    }
  | { ok: false; error: string };

/**
 * Checks that `base` answers `GET /healthz` like a Candela server. Errors say
 * what to fix: a network/CORS failure looks the same to the page, so the
 * message covers both.
 */
export async function probeServer(
  base: string,
  pageOrigin: string,
  fetchImpl: typeof fetch = (i, init) => globalThis.fetch(i, init),
  timeoutMs = 8000,
): Promise<ProbeResult> {
  const label = serverLabel(base, pageOrigin);
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), timeoutMs);
  let res: Response;
  try {
    res = await fetchImpl(serverPath(base, "/healthz"), {
      headers: { Accept: "application/json" },
      cache: "no-store",
      signal: ctrl.signal,
    });
  } catch {
    return {
      ok: false,
      error: ctrl.signal.aborted
        ? `${label} did not answer in time.`
        : base
          ? `Cannot reach ${label}. Check the address, that the server is running, and that it allows this site (${new URL(pageOrigin).host}) in CANDELA_CORS_ORIGINS.`
          : `Cannot reach the server at ${label}.`,
    };
  } finally {
    clearTimeout(timer);
  }
  let body: unknown = null;
  try {
    body = await res.json();
  } catch {
    // Not JSON: not a Candela server.
  }
  const b = body as { status?: unknown; version?: unknown; commit?: unknown } | null;
  if (!res.ok || b?.status !== "ok")
    return { ok: false, error: `${label} does not look like a Candela server.` };
  return {
    ok: true,
    version: typeof b.version === "string" ? b.version : "",
    commit: parseCommit(b.commit),
  };
}
