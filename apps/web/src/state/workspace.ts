// What the user is looking at: the charts, the watchlist and the theme. Persisted in
// localStorage for now; moves to the server once it has a layouts/watchlists API.
//
// The names for one chart (`symbol`, `setTimeframe`, …) mean the active chart: what the
// toolbar, the panels and the dialogs work on. Code that belongs to a certain chart, such
// as ChartView, takes its `ChartState` instead.
import { createEffect, createRoot, createSignal } from "solid-js";
import type { ChartLook, ChartTypeId } from "../chart/look";
import { createChartList } from "./chartList";
import { DEFAULT_CHART, parseChart, type SavedChart } from "./chartState";
import { LAYOUTS_KEY, parseLayout, serializeLayout } from "./layout";
import type { WatchItem } from "./watchlist";

const KEY = "candela.workspace.v1";

export type ThemePref = "system" | "dark" | "light";

/** The chart in it is the first one; the others are in layout.ts. */
interface Saved extends SavedChart {
  watchlist: WatchItem[];
  theme: ThemePref;
}

const DEFAULTS: Saved = {
  ...DEFAULT_CHART,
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
};

const storage = (() => {
  try {
    return globalThis.localStorage;
  } catch {
    return undefined;
  }
})();

function load(): Saved {
  try {
    const raw = storage?.getItem(KEY);
    if (!raw) return DEFAULTS;
    const v = JSON.parse(raw) as Partial<Saved>;
    return {
      ...parseChart(v),
      watchlist: Array.isArray(v.watchlist)
        ? v.watchlist.filter((s): s is string => typeof s === "string")
        : DEFAULTS.watchlist,
      theme: v.theme === "dark" || v.theme === "light" ? v.theme : "system",
    };
  } catch {
    return DEFAULTS;
  }
}

const initial = load();

const { layout, writable } = parseLayout(storage?.getItem(LAYOUTS_KEY));

/** The charts of the page. */
export const chartList = createChartList(initial, layout, storage);
/** The chart that the toolbar, the panels and the shortcuts work on. */
export const activeChart = chartList.active;

export const symbol = () => activeChart().symbol();
export const setSymbol = (sym: string): void => chartList.setSymbol(sym);
export const timeframe = () => activeChart().timeframe();
export const setTimeframe = (tf: string): void => chartList.setTimeframe(tf);
export const volumePref = () => activeChart().volumePref();
export const comparison = () => activeChart().comparison();
export const chartLook = () => activeChart().chartLook();
export const setChartLook = (look: ChartLook): void =>
  void activeChart().setChartLook(look);
export const setChartType = (type: ChartTypeId): void =>
  void activeChart().setChartType(type);
export const chartBackgroundVar = () => activeChart().chartBackgroundVar();
export const goToDate = (time: number): void => void activeChart().goToDate(time);
export const selectRange = (label: string): void => chartList.selectRange(label);
export const priceScale = () => activeChart().priceScale;

export const [watchlist, setWatchlist] = createSignal<WatchItem[]>(initial.watchlist);
export const [themePref, setThemePref] = createSignal<ThemePref>(initial.theme);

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
      ...chartList.charts()[0]!.saved(),
      watchlist: watchlist(),
      theme: themePref(),
    };
    try {
      storage?.setItem(KEY, JSON.stringify(saved));
    } catch {
      // Private mode or full storage: keep working in memory.
    }
  });
  createEffect(() => {
    const saved = serializeLayout(chartList.saved());
    if (!writable) return;
    try {
      storage?.setItem(LAYOUTS_KEY, saved);
    } catch {
      // As above.
    }
  });
});
