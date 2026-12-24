// The live lists behind the symbol search: the signed-in user's recent symbols and the
// server's popular ones. Both come from `localStorage` at once, so the first keystroke
// finds something without a request; the popular list is read again once per visit.
import { createEffect, createMemo, createRoot, createSignal, on } from "solid-js";
import { api } from "../api";
import { apiBase } from "../api/server";
import { currentUser } from "../auth/session";
import {
  popularKey,
  popularText,
  readPopular,
  readRecents,
  recentsKey,
  withRecent,
  withoutRecent,
  withoutRecents,
} from "./recents";
import { withCodes, type Row } from "./suggest";

/** Undefined while nobody is signed in: then nothing is shown or kept. */
const key = (): string | undefined => {
  const user = currentUser();
  return user ? recentsKey(user.id, apiBase()) : undefined;
};

function read(k: string | undefined, fallback: string | null = null): string | null {
  if (k === undefined) return null;
  try {
    return localStorage.getItem(k);
  } catch {
    return fallback;
  }
}

function write(k: string, text: string) {
  try {
    localStorage.setItem(k, text);
  } catch {
    // Full or blocked: remembered until the tab is closed.
  }
}

const state = createRoot(() => {
  const [recentText, setRecentText] = createSignal<string | null>(null);
  const [popularText, setPopularText] = createSignal<string | null>(null);
  const popular = createMemo(() => readPopular(popularText()));
  const recents = createMemo(() => withCodes(readRecents(recentText()), popular()));
  createEffect(on(key, (k) => setRecentText(read(k))));
  createEffect(
    on([() => currentUser()?.id, apiBase], ([user, server]) => {
      setPopularText(read(popularKey(server)));
      if (user) void refreshPopular();
    }),
  );
  return { recentText, setRecentText, setPopularText, recents, popular };
});

globalThis.addEventListener?.("storage", (e: StorageEvent) => {
  if (e.key === null || e.key === key()) state.setRecentText(read(key()));
});

/** The server whose list was read in this visit, or is being read. */
let readFrom: string | undefined;

/** Reads the popular symbols unless that is done. Without them the search still works. */
export async function refreshPopular(): Promise<void> {
  const server = apiBase();
  if (readFrom === server) return;
  readFrom = server;
  try {
    const text = popularText(await api.get("/api/v1/symbols/popular"));
    write(popularKey(server), text);
    if (apiBase() === server) state.setPopularText(text);
  } catch {
    // Offline, or an older server: asked again when the search opens.
    if (readFrom === server) readFrom = undefined;
  }
}

function change(edit: (text: string | null) => string | null) {
  const k = key();
  if (k === undefined) return;
  // Another tab may have changed it meanwhile.
  const next = edit(read(k, state.recentText()));
  state.setRecentText(next);
  if (next !== null) write(k, next);
}

/** Newest first. */
export const recentSymbols = state.recents;
/** Best known first. */
export const popularSymbols = state.popular;
export const addRecent = (row: Row): void => change((t) => withRecent(t, row));
export const removeRecent = (symbol: string): void =>
  change((t) => withoutRecent(t, symbol));
export const clearRecents = (): void => change(withoutRecents);
