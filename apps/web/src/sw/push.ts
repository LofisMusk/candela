// Pure helpers for the service worker's push handling (tested in push.test.ts).
// Payload: `{ title, body, url?, tag? }` (docs/api-notifications.md).

export interface PushPayload {
  title: string;
  body: string;
  url?: string;
  tag?: string;
}

/** Message types between the service worker and the page. */
export const OPEN_URL = "OPEN_URL";
export const PUSH_SUBSCRIPTION_CHANGED = "PUSH_SUBSCRIPTION_CHANGED";

const str = (v: unknown) => (typeof v === "string" && v.trim() ? v : undefined);

/**
 * The notification to show for a push message's data (parsed JSON or text).
 * Never throws: with `userVisibleOnly` every push must show something.
 */
export function parsePushPayload(data: unknown): PushPayload {
  if (data && typeof data === "object") {
    const d = data as Record<string, unknown>;
    const out: PushPayload = {
      title: str(d.title) ?? "Candela",
      body: str(d.body) ?? "",
    };
    const url = str(d.url);
    const tag = str(d.tag);
    if (url) out.url = url;
    if (tag) out.tag = tag;
    return out;
  }
  return { title: "Candela", body: typeof data === "string" ? data : "" };
}

/** Origin and base path ("/" or "/candela/") of the worker's scope URL. */
function scopeParts(scope: string): { origin: string; base: string } {
  const s = new URL(scope);
  return {
    origin: s.origin,
    base: s.pathname.endsWith("/") ? s.pathname : `${s.pathname}/`,
  };
}

/**
 * The absolute URL to open on click: `url` resolved against the app's origin.
 * Only http(s); anything else (or nothing) opens the app's start page.
 * `scope` is the worker's scope (`https://host/` or `https://host/candela/`).
 * A same-origin path outside the scope gets the app's base in front, so a
 * server link like `/?symbol=…` opens the app on GitHub Pages too.
 */
export function notificationTarget(url: unknown, scope: string): string {
  const { origin, base } = scopeParts(scope);
  const home = new URL(base, origin).href;
  if (typeof url !== "string" || !url) return home;
  try {
    const target = new URL(url, origin);
    if (target.protocol !== "https:" && target.protocol !== "http:") return home;
    if (
      target.origin === origin &&
      !target.pathname.startsWith(base) &&
      `${target.pathname}/` !== base
    )
      target.pathname = base + target.pathname.replace(/^\/+/, "");
    return target.href;
  } catch {
    return home;
  }
}

/**
 * For a target inside the app (same origin, under the scope), the path the
 * router expects (without the base; + query + hash); else null.
 */
export function inAppPath(target: string, scope: string): string | null {
  const { origin, base } = scopeParts(scope);
  const u = new URL(target);
  if (u.origin !== origin) return null;
  const rest = `${u.search}${u.hash}`;
  if (`${u.pathname}/` === base) return `/${rest}`;
  if (!u.pathname.startsWith(base)) return null;
  return `/${u.pathname.slice(base.length)}${rest}`;
}
