// Data for Pine `request.security` / `request.security_lower_tf` (contract in
// crates/AGENTS.md, "TypeScript contract: requested data"). The engine lists the
// series its indicators request; this feed loads the missing ones from GET /bars,
// keeps every requested series live over the WebSocket and reloads them when the
// chart pages in older history. Indicators show "Loading …" in their status line
// until their data is in; series that cannot be loaded become script errors.
import { isApiError, errorText } from "../api/errors";
import type { DataRequest } from "../pine/types";
import type { StreamListener } from "../market/stream";

/** The part of CandelaChart the feed drives. */
export interface RequestTarget {
  pendingRequests(): DataRequest[];
  requestedSeries(): DataRequest[];
  setRequestBars(
    symbol: string,
    timeframe: string,
    flat: Float64Array,
    lastForming: boolean,
  ): boolean;
  updateRequestBar(
    symbol: string,
    timeframe: string,
    t: number,
    o: number,
    h: number,
    l: number,
    c: number,
    v: number,
    confirmed: boolean,
  ): boolean;
  setRequestError(symbol: string, timeframe: string, message: string): boolean;
}

export interface RequestFeedOptions {
  /** The latest `limit` bars of a series, oldest first, flat (GET /bars without `to`). */
  fetchBars(q: {
    symbol: string;
    timeframe: string;
    limit: number;
    signal: AbortSignal;
  }): Promise<Float64Array>;
  /** Live bars of a series; returns the unsubscribe function. */
  subscribe(symbol: string, timeframe: string, listener: StreamListener): () => void;
  /** Time (UTC ms) of the chart's first bar, undefined without bars. */
  chartStart(): number | undefined;
  /** Called after data was pushed (ask for a frame, refresh the status lines). */
  onChange?: () => void;
  now?: () => number;
  /** Delay after the first failed load; doubles up to `maxRetryMs`. */
  retryMs?: number;
  maxRetryMs?: number;
}

/** Bars loaded before the chart's first bar so requested `ta.*` values are warmed up. */
export const WARMUP_BARS = 500;
/** Most bars per request (the server's `limit` maximum). */
export const MAX_BARS = 5000;

const MINUTE = 60_000;

/** Nominal length of a Pine timeframe in ms (`60` → 1 h, `1D`, `1W`, `1M` ≈ 30 days). */
export function timeframeMs(tf: string): number | undefined {
  const m = /^(\d*)([SDWM]?)$/.exec(tf);
  if (!m) return undefined;
  const n = m[1] === "" ? 1 : Number(m[1]);
  if (!Number.isFinite(n) || n <= 0) return undefined;
  switch (m[2]) {
    case "S":
      return n * 1000;
    case "D":
      return n * 1440 * MINUTE;
    case "W":
      return n * 7 * 1440 * MINUTE;
    case "M":
      return n * 30 * 1440 * MINUTE;
    default:
      return n * MINUTE;
  }
}

/** `D` and `1D` are the same timeframe. */
export const sameTimeframe = (a: string, b: string) =>
  a === b || (/^\d/.test(a) ? a : `1${a}`) === (/^\d/.test(b) ? b : `1${b}`);

/**
 * How many of the latest bars to load for `r`: the chart's span plus warm-up for
 * higher timeframes, only the chart's span for intrabars, at most `calcBarsCount`
 * when the request limits it.
 */
export function barsToLoad(r: DataRequest, chartStart: number | undefined, now: number) {
  const tf = timeframeMs(r.timeframe) ?? 1440 * MINUTE;
  const span = chartStart === undefined ? 0 : Math.max(0, now - chartStart);
  let n = Math.ceil(span / tf) + (r.lower ? 1 : WARMUP_BARS);
  if (r.calcBarsCount != null) n = Math.min(n, r.calcBarsCount + 1);
  return Math.max(1, Math.min(MAX_BARS, n));
}

/** Whether the last bar of a freshly loaded series is still forming. */
export function lastIsForming(
  flat: Float64Array,
  timeframe: string,
  now: number,
): boolean {
  if (flat.length < 6) return false;
  const tf = timeframeMs(timeframe);
  return tf !== undefined && flat[flat.length - 6]! + tf > now;
}

const keyOf = (r: { symbol: string; timeframe: string }) => `${r.symbol}|${r.timeframe}`;

interface Loaded {
  /** First bar time of what was pushed (to know whether older bars are needed). */
  start: number | undefined;
  /** Bars asked for; fewer back means the provider has no more. */
  limit: number;
  got: number;
}

/** Errors that will not go away by retrying: the series becomes a script error. */
const permanent = (err: unknown) =>
  isApiError(err) && err.status >= 400 && err.status < 500 && err.status !== 429;

export class RequestFeed {
  private target: RequestTarget | undefined;
  private generation = 0;
  private inFlight = new Map<string, AbortController>();
  private retry = new Map<string, ReturnType<typeof setTimeout>>();
  private failures = new Map<string, number>();
  private loaded = new Map<string, Loaded>();
  private subs = new Map<string, () => void>();

  constructor(private readonly opts: RequestFeedOptions) {}

  private now() {
    return (this.opts.now ?? Date.now)();
  }

  /** Starts over for a new chart series (symbol or timeframe change): drops everything. */
  reset(target?: RequestTarget): void {
    this.generation++;
    for (const a of this.inFlight.values()) a.abort();
    this.inFlight.clear();
    for (const timer of this.retry.values()) clearTimeout(timer);
    this.retry.clear();
    this.failures.clear();
    this.loaded.clear();
    for (const off of this.subs.values()) off();
    this.subs.clear();
    if (target) this.target = target;
  }

  dispose(): void {
    this.reset();
    this.target = undefined;
  }

  /** Whether a load is running. */
  get busy(): boolean {
    return this.inFlight.size > 0;
  }

  /**
   * Loads what the chart is waiting for and keeps the live subscriptions in line
   * with the requested series. Cheap enough to call after every render and after
   * indicator changes.
   */
  poll(): void {
    const t = this.target;
    if (!t) return;
    for (const r of t.pendingRequests()) {
      const k = keyOf(r);
      if (this.inFlight.has(k) || this.retry.has(k)) continue;
      this.load(t, r);
    }
    const wanted = new Map(t.requestedSeries().map((r) => [keyOf(r), r]));
    for (const [k, off] of this.subs) {
      if (!wanted.has(k)) {
        off();
        this.subs.delete(k);
      }
    }
    for (const [k, r] of wanted) {
      if (!this.subs.has(k)) this.subs.set(k, this.listen(t, r));
    }
  }

  /**
   * The chart got older bars (or new ones): reloads every requested series that
   * does not reach back far enough, so requested contexts start early enough.
   */
  extendHistory(): void {
    const t = this.target;
    if (!t) return;
    const start = this.opts.chartStart();
    if (start === undefined) return;
    for (const r of t.requestedSeries()) {
      const k = keyOf(r);
      const l = this.loaded.get(k);
      if (!l || this.inFlight.has(k) || this.retry.has(k)) continue;
      const exhausted = l.got < l.limit;
      const reachesBack = l.start !== undefined && l.start <= start;
      if (exhausted || reachesBack || l.limit >= MAX_BARS) continue;
      this.load(t, r);
    }
  }

  private listen(t: RequestTarget, r: DataRequest): () => void {
    const k = keyOf(r);
    return this.opts.subscribe(r.symbol, r.timeframe, (e) => {
      if (this.target !== t) return;
      if (e.type === "bar" && sameTimeframe(e.timeframe, r.timeframe)) {
        const b = e.bar;
        const ok = t.updateRequestBar(
          r.symbol,
          r.timeframe,
          b.time,
          b.open,
          b.high,
          b.low,
          b.close,
          b.volume,
          e.closed,
        );
        if (ok) this.opts.onChange?.();
      } else if (e.type === "lagged" && this.loaded.has(k) && !this.inFlight.has(k)) {
        // Updates were dropped: load the latest bars again.
        this.load(t, r);
      }
    });
  }

  private load(t: RequestTarget, r: DataRequest): void {
    const k = keyOf(r);
    const gen = this.generation;
    const abort = new AbortController();
    this.inFlight.set(k, abort);
    const now = this.now();
    const limit = barsToLoad(r, this.opts.chartStart(), now);
    this.opts
      .fetchBars({
        symbol: r.symbol,
        timeframe: r.timeframe,
        limit,
        signal: abort.signal,
      })
      .then((flat) => {
        if (gen !== this.generation) return;
        this.inFlight.delete(k);
        this.failures.delete(k);
        const forming = lastIsForming(flat, r.timeframe, this.now());
        t.setRequestBars(r.symbol, r.timeframe, flat, forming);
        this.loaded.set(k, {
          start: flat.length ? flat[0] : undefined,
          limit,
          got: flat.length / 6,
        });
        this.opts.onChange?.();
      })
      .catch((err: unknown) => {
        if (gen !== this.generation || abort.signal.aborted) return;
        this.inFlight.delete(k);
        if (permanent(err)) {
          t.setRequestError(
            r.symbol,
            r.timeframe,
            `cannot load ${r.symbol} (${r.timeframe}): ${errorText(err)}`,
          );
          this.opts.onChange?.();
          return;
        }
        const failures = this.failures.get(k) ?? 0;
        this.failures.set(k, failures + 1);
        const delay = Math.min(
          (this.opts.retryMs ?? 1000) * 2 ** failures,
          this.opts.maxRetryMs ?? 30_000,
        );
        // The indicator keeps showing "Loading …"; the next poll after the delay retries.
        const timer = setTimeout(() => {
          if (gen !== this.generation) return;
          this.retry.delete(k);
          this.poll();
        }, delay);
        this.retry.set(k, timer);
      });
  }
}
