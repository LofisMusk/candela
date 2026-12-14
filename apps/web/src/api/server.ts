// The Candela server this device talks to (chosen on the sign-in screens).
//
// Every request goes through `apiBase()`: the ApiClient, the WebSocket URL,
// attachment downloads and the passkey calls. "" means the page's own origin
// (candela-server serving the web app itself, or the dev/preview proxy).
//
// - Stored per device in `candela.server.v1` as `{ version: 1, url }`.
// - Default (nothing stored): `VITE_DEFAULT_SERVER_URL` from the build, else "".
// - Data that belongs to one server is kept under `scopedKey(key, apiBase())`.
// - Switching is done by `auth/server.ts` (`switchServer`), which signs out first.
import { createSignal } from "solid-js";
import { normalizeServerUrl, scopedKey, serverLabel } from "./serverUrl";

export const SERVER_KEY = "candela.server.v1";

/** The build's default server ("" = same origin); an invalid value is ignored. */
export function defaultServer(): string {
  const raw = (import.meta.env.VITE_DEFAULT_SERVER_URL as string | undefined) ?? "";
  const n = normalizeServerUrl(raw);
  if (!n.ok) console.warn(`VITE_DEFAULT_SERVER_URL ignored: ${n.error}`);
  return n.ok ? n.url : "";
}

function storage(): Storage | null {
  try {
    return globalThis.localStorage ?? null;
  } catch {
    return null;
  }
}

/** The stored choice, `null` when there is none (or it is unreadable). */
export function parseStoredServer(text: string | null): string | null {
  if (text === null) return null;
  try {
    const v = JSON.parse(text) as { url?: unknown } | null;
    if (typeof v?.url !== "string") return null;
    const n = normalizeServerUrl(v.url);
    return n.ok ? n.url : null;
  } catch {
    return null;
  }
}

function readStored(): string | null {
  try {
    return parseStoredServer(storage()?.getItem(SERVER_KEY) ?? null);
  } catch {
    return null;
  }
}

const [base, setBase] = createSignal(readStored() ?? defaultServer());

/** The current server's base URL ("" = same origin). Reactive. */
export const apiBase = base;

/** Stores the server for this device. Use `switchServer` (auth/server.ts) from the UI. */
export function setApiBase(url: string): void {
  setBase(url);
  try {
    storage()?.setItem(SERVER_KEY, JSON.stringify({ version: 1, url }));
  } catch {
    // Blocked storage: the choice lasts as long as the tab.
  }
}

/** Another tab switched servers: follow it (that tab also signed out). */
if (typeof window !== "undefined") {
  window.addEventListener("storage", (e) => {
    if (e.key === SERVER_KEY || e.key === null) setBase(readStored() ?? defaultServer());
  });
}

/** `key` for data of the current server (same origin keeps the plain key). */
export const serverKey = (key: string): string => scopedKey(key, apiBase());

/** The current server for display (host and path). */
export const currentServerLabel = (): string =>
  serverLabel(apiBase(), globalThis.location?.origin ?? "http://localhost");
