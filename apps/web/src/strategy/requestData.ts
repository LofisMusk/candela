// Requested series (request.security) for one-shot runs such as the strategy
// tester: load what `pineRequests` / `missingRequests` name and build the
// `requestDataJson` argument of `runStrategy` (crates/AGENTS.md, "TypeScript
// contract: requested data"). Loads are cached briefly so a re-run on every new
// bar does not refetch everything.
import { errorText, isApiError } from "../api/errors";
import { barsToLoad, lastIsForming } from "../chart/requests";
import type { DataRequest } from "../pine/types";

export type FetchBars = (q: {
  symbol: string;
  timeframe: string;
  limit: number;
}) => Promise<Float64Array>;

/** How long a loaded series is reused (ms). */
export const CACHE_MS = 60_000;

interface Entry {
  at: number;
  limit: number;
  flat?: Float64Array;
  error?: string;
}

/** One entry of `requestDataJson.series`. */
export interface RequestSeriesJson {
  symbol: string;
  timeframe: string;
  bars?: number[];
  lastForming?: boolean;
  error?: string;
}

export class RequestDataCache {
  private entries = new Map<string, Entry>();

  constructor(
    private readonly fetchBars: FetchBars,
    private readonly now: () => number = Date.now,
  ) {}

  /**
   * Loads every request (from the cache when fresh and long enough) and returns
   * the series for `requestDataJson`. Client errors (unknown symbol, no provider)
   * become `error` entries, so the script reports them; other failures reject.
   */
  async load(
    requests: DataRequest[],
    chartStart: number | undefined,
  ): Promise<RequestSeriesJson[]> {
    const now = this.now();
    return Promise.all(
      requests.map(async (r): Promise<RequestSeriesJson> => {
        const key = `${r.symbol}|${r.timeframe}`;
        const limit = barsToLoad(r, chartStart, now);
        let e = this.entries.get(key);
        if (!e || now - e.at > CACHE_MS || (e.flat && e.limit < limit)) {
          try {
            const flat = await this.fetchBars({
              symbol: r.symbol,
              timeframe: r.timeframe,
              limit,
            });
            e = { at: now, limit, flat };
          } catch (err) {
            if (!(
              isApiError(err) &&
              err.status >= 400 &&
              err.status < 500 &&
              err.status !== 429
            ))
              throw err;
            e = {
              at: now,
              limit,
              error: `cannot load ${r.symbol} (${r.timeframe}): ${errorText(err)}`,
            };
          }
          this.entries.set(key, e);
        }
        if (e.error !== undefined)
          return { symbol: r.symbol, timeframe: r.timeframe, error: e.error };
        const flat = e.flat ?? new Float64Array();
        return {
          symbol: r.symbol,
          timeframe: r.timeframe,
          bars: Array.from(flat),
          lastForming: lastIsForming(flat, r.timeframe, now),
        };
      }),
    );
  }

  clear(): void {
    this.entries.clear();
  }
}
