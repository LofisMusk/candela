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

/**
 * The absolute URL to open on click: `url` resolved against the app's origin.
 * Only http(s); anything else (or nothing) opens the app's start page.
 */
export function notificationTarget(url: unknown, origin: string): string {
  const home = new URL("/", origin).href;
  if (typeof url !== "string" || !url) return home;
  try {
    const target = new URL(url, origin);
    return target.protocol === "https:" || target.protocol === "http:"
      ? target.href
      : home;
  } catch {
    return home;
  }
}

/** For a same-origin target, the in-app path (path + query + hash); else null. */
export function inAppPath(target: string, origin: string): string | null {
  const u = new URL(target);
  return u.origin === new URL(origin).origin ? u.pathname + u.search + u.hash : null;
}
