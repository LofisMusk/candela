// The Candela server this device talks to.
//
// Every request goes through `apiBase()`: the ApiClient, the WebSocket URL,
// attachment downloads and the passkey calls. "" means the page's own origin
// (candela-server serving the web app itself, or the dev/preview proxy).
//
// - `SERVER_PICKER` (build flag `VITE_SERVER_PICKER`, off by default): only a
//   multi-server build (the GitHub Pages copy) lets the user choose a server.
//   Without it `apiBase()` is always "" and a stored choice is ignored (but
//   kept, as is data stored per server), since the server that serves the app
//   only allows its own origin (CSP `connect-src 'self'`).
// - With it: stored per device in `candela.server.v1` as `{ version: 1, url }`;
//   default (nothing stored) `VITE_DEFAULT_SERVER_URL` from the build, else "".
// - Data that belongs to one server is kept under `scopedKey(key, apiBase())`.
// - Switching is done by `auth/server.ts` (`switchServer`), which signs out first.
import { createSignal } from "solid-js";
import { normalizeServerUrl, scopedKey, serverLabel } from "./serverUrl";

export const SERVER_KEY = "candela.server.v1";

/** A build flag is on for "1", "true", "yes" or "on" (any case). */
export function flagOn(raw: unknown): boolean {
  return (
    typeof raw === "string" &&
    ["1", "true", "yes", "on"].includes(raw.trim().toLowerCase())
  );
}

/**
 * Whether this build lets the user pick a server (`VITE_SERVER_PICKER`, set by
 * the GitHub Pages workflow). Off: the app talks to its own origin only.
 */
export const SERVER_PICKER: boolean = flagOn(import.meta.env.VITE_SERVER_PICKER);

/** The sign-in screens' "Server" row: asked for by the screen and offered by this build. */
export const showServerField = (
  requested: boolean | undefined,
  picker = SERVER_PICKER,
): boolean => picker && requested === true;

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

/** The server to use now: always the page's origin unless this build has the picker. */
const initialBase = (): string =>
  SERVER_PICKER ? (readStored() ?? defaultServer()) : "";

const [base, setBase] = createSignal(initialBase());

/** The current server's base URL ("" = same origin). Reactive. */
export const apiBase = base;

/** Stores the server for this device. Use `switchServer` (auth/server.ts) from the UI. */
export function setApiBase(url: string): void {
  if (!SERVER_PICKER) return;
  setBase(url);
  try {
    storage()?.setItem(SERVER_KEY, JSON.stringify({ version: 1, url }));
  } catch {
    // Blocked storage: the choice lasts as long as the tab.
  }
}

/** Another tab switched servers: follow it (that tab also signed out). */
if (SERVER_PICKER && typeof window !== "undefined") {
  window.addEventListener("storage", (e) => {
    if (e.key === SERVER_KEY || e.key === null) setBase(initialBase());
  });
}

/** `key` for data of the current server (same origin keeps the plain key). */
export const serverKey = (key: string): string => scopedKey(key, apiBase());

/** The current server for display (host and path). */
export const currentServerLabel = (): string =>
  serverLabel(apiBase(), globalThis.location?.origin ?? "http://localhost");
