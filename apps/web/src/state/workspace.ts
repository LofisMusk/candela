// What the user is looking at: active symbol and timeframe, the watchlist and the
// theme. Persisted in localStorage for now; moves to the server once it has a
// layouts/watchlists API.
import { createEffect, createRoot, createSignal } from "solid-js";
import { findRange } from "../market/ranges";

const KEY = "candela.workspace.v1";

/** Watchlist entries: symbols, or section headers starting with `###`. */
export type WatchItem = string;
export const isSection = (item: WatchItem) => item.startsWith("###");
export const sectionTitle = (item: WatchItem) => item.slice(3);

/** The volume columns on the price pane: shown, hidden (still listed) or removed. */
export type VolumePref = "shown" | "hidden" | "removed";

export type ThemePref = "system" | "dark" | "light";

interface Saved {
  symbol: string;
  timeframe: string;
  watchlist: WatchItem[];
  theme: ThemePref;
  volume: VolumePref;
}

const DEFAULTS: Saved = {
  symbol: "BINANCE:BTCUSDT",
  timeframe: "1D",
  watchlist: [
    "###Crypto",
    "BINANCE:BTCUSDT",
    "BINANCE:ETHUSDT",
    "BINANCE:SOLUSDT",
    "BINANCE:XRPUSDT",
    "###US stocks",
    "ALPACA:AAPL",
    "ALPACA:NVDA",
    "ALPACA:MSFT",
    "ALPACA:TSLA",
    "ALPACA:SPY",
  ],
  theme: "system",
  volume: "shown",
};

function load(): Saved {
  try {
    const raw = localStorage.getItem(KEY);
    if (!raw) return DEFAULTS;
    const v = JSON.parse(raw) as Partial<Saved>;
    return {
      symbol: typeof v.symbol === "string" ? v.symbol : DEFAULTS.symbol,
      timeframe: typeof v.timeframe === "string" ? v.timeframe : DEFAULTS.timeframe,
      watchlist: Array.isArray(v.watchlist)
        ? v.watchlist.filter((s): s is string => typeof s === "string")
        : DEFAULTS.watchlist,
      theme: v.theme === "dark" || v.theme === "light" ? v.theme : "system",
      volume: v.volume === "hidden" || v.volume === "removed" ? v.volume : "shown",
    };
  } catch {
    return DEFAULTS;
  }
}

const initial = load();

export const [symbol, setSymbol] = createSignal(initial.symbol);
export const [timeframe, setTimeframe] = createSignal(initial.timeframe);
export const [watchlist, setWatchlist] = createSignal<WatchItem[]>(initial.watchlist);
export const [themePref, setThemePref] = createSignal<ThemePref>(initial.theme);

export const [volumePref, setVolumePref] = createSignal<VolumePref>(initial.volume);

/** "Go to date": the chart centres the bar at `time` (UTC ms), loading it if needed. */
const [dateRequest, setDateRequest] = createSignal<{ time: number }>();
export { dateRequest };
export const goToDate = (time: number) => setDateRequest({ time });

/**
 * A range button the chart still has to apply ("1M", "All", …): set together with the
 * timeframe, applied by the chart once bars of that timeframe are loaded. Not saved.
 */
export const [pendingRange, setPendingRange] = createSignal<string | null>(null);

/** Range button: switch to the range's timeframe and show that period. */
export function selectRange(label: string) {
  const range = findRange(label);
  if (!range) return;
  setPendingRange(label);
  setTimeframe(range.timeframe);
}

const darkQuery = window.matchMedia("(prefers-color-scheme: dark)");
const [systemDark, setSystemDark] = createSignal(darkQuery.matches);
darkQuery.addEventListener("change", (e) => setSystemDark(e.matches));

/** The theme in effect. */
export const theme = () =>
  themePref() === "system" ? (systemDark() ? "dark" : "light") : themePref();

export function addToWatchlist(sym: string) {
  if (!watchlist().includes(sym)) setWatchlist([...watchlist(), sym]);
}

export function removeFromWatchlist(sym: string) {
  setWatchlist(watchlist().filter((s) => s !== sym));
}

createRoot(() => {
  createEffect(() => {
    const pref = themePref();
    if (pref === "system") delete document.documentElement.dataset.theme;
    else document.documentElement.dataset.theme = pref;
  });
  createEffect(() => {
    const saved: Saved = {
      symbol: symbol(),
      timeframe: timeframe(),
      watchlist: watchlist(),
      theme: themePref(),
      volume: volumePref(),
    };
    try {
      localStorage.setItem(KEY, JSON.stringify(saved));
    } catch {
      // Private mode or full storage: keep working in memory.
    }
  });
});
