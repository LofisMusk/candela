// Live quotes for the watchlist and the details panel, in a fine-grained Solid
// store so only the cells whose values change re-render.
//
// The daily change is measured against the previous daily bar's close. Each
// watched symbol loads its last two daily bars once, then follows the `1D` bar
// stream (which also carries trades).
import { createStore, produce } from "solid-js/store";
import type { Bar } from "../api/types";
import { getBars, resolveSymbol } from "./api";
import { decimalsForTick } from "./format";
import { marketStream, type StreamEvent } from "./stream";

export interface Quote {
  symbol: string;
  name?: string;
  exchange?: string;
  kind?: string;
  currency?: string;
  baseCurrency?: string;
  /** IANA timezone and Pine-style session of the exchange. */
  timezone?: string;
  session?: string;
  tickSize?: number;
  /** Where the data comes from, e.g. `YAHOO:AAPL` for a fallback. */
  source?: string;
  delayedMinutes?: number;
  decimals: number;
  last?: number;
  prevClose?: number;
  /** Open time of the current daily bar. */
  dayTime?: number;
  dayOpen?: number;
  dayHigh?: number;
  dayLow?: number;
  dayVolume?: number;
  error?: string;
}

/** Change against the previous close, or undefined while unknown. */
export function change(q: Quote | undefined): { abs: number; pct: number } | undefined {
  if (q?.last === undefined || q.prevClose === undefined || q.prevClose === 0)
    return undefined;
  const abs = q.last - q.prevClose;
  return { abs, pct: (abs / q.prevClose) * 100 };
}

/** Applies a daily bar update; a newer bar rolls the previous close forward. */
export function applyDailyBar(q: Quote, bar: Bar): void {
  if (q.dayTime !== undefined && bar.time < q.dayTime) return; // late update of an older bar
  if (q.dayTime !== undefined && bar.time > q.dayTime && q.last !== undefined) {
    q.prevClose = q.last;
  }
  q.dayTime = bar.time;
  q.dayOpen = bar.open;
  q.dayHigh = bar.high;
  q.dayLow = bar.low;
  q.dayVolume = bar.volume;
  q.last = bar.close;
}

/** Seeds a quote from the last daily bars (oldest first). */
export function seedFromBars(q: Quote, bars: Bar[]): void {
  const prev = bars.at(-2);
  const cur = bars.at(-1);
  if (prev) q.prevClose = prev.close;
  if (cur) {
    q.dayTime = undefined;
    applyDailyBar(q, cur);
    if (prev) q.prevClose = prev.close;
  }
}

const [quotes, setQuotes] = createStore<Record<string, Quote>>({});
export { quotes };

const watchers = new Map<string, { count: number; stop: () => void }>();

/** Keeps `symbol`'s quote live while at least one caller watches it. */
export function watchQuote(symbol: string): () => void {
  const w = watchers.get(symbol);
  if (w) {
    w.count++;
    return () => release(symbol);
  }
  if (!quotes[symbol]) setQuotes(symbol, { symbol, decimals: 2 });
  const update = (fn: (q: Quote) => void) =>
    setQuotes(produce((all) => fn(all[symbol]!)));

  const abort = new AbortController();
  resolveSymbol(symbol, abort.signal)
    .then((info) =>
      update((q) => {
        q.name = info.instrument.name;
        q.exchange = info.instrument.exchange;
        q.kind = info.instrument.kind;
        q.currency = info.instrument.currency;
        q.baseCurrency = info.instrument.base_currency ?? undefined;
        q.timezone = info.instrument.timezone;
        q.session = info.instrument.session;
        q.tickSize = info.instrument.tick_size;
        q.source = info.source;
        q.delayedMinutes =
          info.realtime.type === "delayed"
            ? (info.realtime.minutes ?? undefined)
            : undefined;
        q.decimals = decimalsForTick(info.instrument.tick_size);
      }),
    )
    .catch(() => undefined);
  getBars({ symbol, timeframe: "1D", limit: 2, signal: abort.signal })
    .then((res) => update((q) => seedFromBars(q, res.bars)))
    .catch((err: unknown) => {
      if (!abort.signal.aborted) update((q) => (q.error = errorText(err)));
    });

  const onEvent = (e: StreamEvent) => {
    if (e.type === "bar" && e.timeframe === "1D") update((q) => applyDailyBar(q, e.bar));
    else if (e.type === "trade") update((q) => (q.last = e.price));
    else if (e.type === "error") update((q) => (q.error = e.message));
  };
  const unsubscribe = marketStream.subscribe(symbol, "1D", onEvent);
  watchers.set(symbol, {
    count: 1,
    stop: () => {
      abort.abort();
      unsubscribe();
    },
  });
  return () => release(symbol);
}

function release(symbol: string) {
  const w = watchers.get(symbol);
  if (!w) return;
  if (--w.count > 0) return;
  w.stop();
  watchers.delete(symbol);
}

function errorText(err: unknown): string {
  return err instanceof Error ? err.message : "Unavailable";
}
