// REST calls for market data (docs/api-market.md). Query strings are built here
// because the typed `api.get` only takes literal paths.
import { api } from "../api";
import type { BarsResponse, Instrument, SymbolInfo } from "../api/types";

export interface BarsQuery {
  symbol: string;
  timeframe: string;
  /** Last `limit` bars opening before `to` (default now). */
  to?: number;
  /** With `to`: every bar opening in `[from, to)` instead of the last `limit`. */
  from?: number;
  limit?: number;
  signal?: AbortSignal;
}

export function getBars(q: BarsQuery): Promise<BarsResponse> {
  const params = new URLSearchParams({ symbol: q.symbol, timeframe: q.timeframe });
  if (q.from !== undefined) params.set("from", String(q.from));
  if (q.to !== undefined) params.set("to", String(q.to));
  if (q.limit !== undefined) params.set("limit", String(q.limit));
  return api.request("get", `/api/v1/bars?${params}`, undefined, { signal: q.signal });
}

export function searchSymbols(
  query: string,
  signal?: AbortSignal,
): Promise<Instrument[]> {
  const params = new URLSearchParams({ q: query });
  return api.request("get", `/api/v1/symbols?${params}`, undefined, { signal });
}

export function resolveSymbol(symbol: string, signal?: AbortSignal): Promise<SymbolInfo> {
  const params = new URLSearchParams({ symbol });
  return api.request("get", `/api/v1/symbols/resolve?${params}`, undefined, { signal });
}

/** Bars as the flat array `candela-wasm` takes: `[time, o, h, l, c, v, ...]`. */
export function flattenBars(bars: BarsResponse["bars"]): Float64Array {
  const out = new Float64Array(bars.length * 6);
  bars.forEach((b, i) => {
    out.set([b.time, b.open, b.high, b.low, b.close, b.volume], i * 6);
  });
  return out;
}
