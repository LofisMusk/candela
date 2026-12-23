// The watchlist as it is stored on the server (docs/api-workspace.md "Watchlist"), and
// what happens to the list a browser had before there was one there. Pure.
import { addEntries } from "../import/watchlist";
import { rewrite } from "../sync/merge";
import { isSection, sectionTitle, type WatchItem } from "./watchlist";

/** The list of somebody who never changed it. Not stored, so it can still improve. */
export const DEFAULT_WATCHLIST: readonly WatchItem[] = [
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
];

type Entry = { type: "section"; title: string } | { type: "symbol"; symbol: string };

/** The server's limits, in characters. */
const MAX_TITLE = 100;
const MAX_SYMBOL = 100;

const cleanTitle = (title: string) =>
  [...title.replace(/\p{Cc}/gu, " ")].slice(0, MAX_TITLE).join("");

/** The entries of a list: each symbol once, nothing the server would refuse. */
export function watchlistEntries(list: readonly WatchItem[]): Entry[] {
  const seen = new Set<string>();
  return list.flatMap((item): Entry[] => {
    if (isSection(item))
      return [{ type: "section", title: cleanTitle(sectionTitle(item)) }];
    if (!item || item.length > MAX_SYMBOL || seen.has(item)) return [];
    seen.add(item);
    return [{ type: "symbol", symbol: item }];
  });
}

/** Reads the stored entries; those of a newer app are left out. */
export function readWatchlist(items: unknown): WatchItem[] {
  return (Array.isArray(items) ? (items as unknown[]) : []).flatMap((v): WatchItem[] => {
    const e = (v ?? {}) as Partial<Record<"type" | "title" | "symbol", unknown>>;
    if (e.type === "section" && typeof e.title === "string") return [`###${e.title}`];
    return e.type === "symbol" && typeof e.symbol === "string" ? [e.symbol] : [];
  });
}

/** `list` as stored entries. What `stored` has besides, this app does not know: it stays. */
export const writeWatchlist = (list: readonly WatchItem[], stored: unknown): unknown =>
  rewrite(
    stored && watchlistEntries(readWatchlist(stored)),
    watchlistEntries(list),
    stored ?? watchlistEntries(list),
  );

/**
 * A browser's list joins the one of the account: that one stays as it is, and symbols only
 * the browser has go to the end of the section with the same name, or of a new section at
 * the end. No symbol is ever dropped.
 */
export const joinWatchlists = (
  account: readonly WatchItem[],
  browser: readonly WatchItem[],
): WatchItem[] =>
  addEntries(
    account,
    watchlistEntries(browser).map((e) =>
      e.type === "section" ? { ...e, title: e.title.trim() } : e,
    ),
  );
