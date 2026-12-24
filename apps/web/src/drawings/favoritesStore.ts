// The live favorite tools of the signed-in user (`favorites.ts` says how they are stored).
// The drawing toolbar's stars change them, `FavoritesBar` shows them.
import { createEffect, createMemo, createRoot, createSignal, on } from "solid-js";
import { apiBase } from "../api/server";
import { currentUser } from "../auth/session";
import {
  DEFAULT_BAR,
  favoritesKey,
  knownTools,
  readFavorites,
  withBar,
  withFavorite,
  type BarState,
} from "./favorites";
import type { DrawingTool } from "./types";

const key = () => favoritesKey(currentUser()?.id, apiBase());

/** What is stored now; `fallback` when the browser does not let us read it. */
function stored(fallback: string | null): string | null {
  try {
    return localStorage.getItem(key());
  } catch {
    return fallback;
  }
}

const state = createRoot(() => {
  const [text, setText] = createSignal<string | null>(null);
  const favorites = createMemo(() => readFavorites(text()));
  const tools = createMemo(() => knownTools(favorites()?.tools ?? []));
  createEffect(on(key, () => setText(stored(null))));
  return { text, setText, favorites, tools };
});

globalThis.addEventListener?.("storage", (e: StorageEvent) => {
  if (e.key === null || e.key === key()) state.setText(stored(null));
});

function change(edit: (text: string | null) => string | null) {
  // Another tab may have changed it meanwhile.
  const next = edit(stored(state.text()));
  state.setText(next);
  try {
    if (next !== null) localStorage.setItem(key(), next);
  } catch {
    // Full or blocked: remembered until the tab is closed.
  }
}

/** The favorites this version has, in the order they were added. */
export const favoriteTools = state.tools;
export const isFavorite = (tool: DrawingTool): boolean =>
  !!state.favorites()?.tools.includes(tool);
/** A newer version of Candela wrote them, so this one leaves them alone. */
export const favoritesFixed = (): boolean => !state.favorites();
export const toggleFavorite = (tool: DrawingTool): void => {
  const on = !isFavorite(tool);
  change((text) => withFavorite(text, tool, on));
};

export const favoritesBar = (): BarState => state.favorites()?.bar ?? DEFAULT_BAR;
export const setFavoritesBar = (bar: Partial<BarState>): void =>
  change((text) => withBar(text, bar));
