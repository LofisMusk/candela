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
  /** The last `limit` bars of a series before `to` (default: now), oldest first, flat. */
  fetchBars(q: {
    symbol: string;
    timeframe: string;
    to?: number;
    limit: number;
    signal: AbortSignal;
  }): Promise<Float64Array>;
  /** Live bars of a series; returns the unsubscribe function. */
  subscribe(symbol: string, timeframe: string, listener: StreamListener): () => void;
  /** The stretch of time the chart's bars cover. */
  chartSpan(): ChartSpan;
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

/** Which stretch of time the chart shows; requested series have to cover it. */
export interface ChartSpan {
  /** Time (UTC ms) of the first bar, undefined without bars. */
  start?: number;
  /** End of the last loaded bar of a window of the past; undefined = up to the present. */
  end?: number;
  /** The time of a bar replay: later bars are loaded ahead, but only that far. */
  replay?: number;
  /** Length of a chart bar. */
  barMs?: number;
}

/** What to load for a request, and what an earlier load got. */
export interface RequestLoad {
  /** Bars opening before this; undefined = the latest ones. */
  to?: number;
  limit: number;
  /** The chart's first bar and the replay time it was planned for. */
  from?: number;
  replay?: number;
}
export interface LoadedRequest extends RequestLoad {
  /** First bar's time (to know whether older bars are needed). */
  start: number | undefined;
  /** Fewer than `limit`: the provider has no more. */
  got: number;
}

/**
 * The bars to load for `r`: the chart's span plus warm-up for higher timeframes, only the
 * span for intrabars, at most `calcBarsCount` when the request limits it. In a replay the
 * series runs ahead of the replay time by a part of what one request can hold, so that
 * intrabars still reach back.
 */
export function planRequest(r: DataRequest, span: ChartSpan, now: number): RequestLoad {
  const tf = timeframeMs(r.timeframe) ?? 1440 * MINUTE;
  let to = span.end;
  if (span.replay !== undefined) {
    const ahead = Math.min(
      Math.max((MAX_BARS / 5) * tf, 50 * (span.barMs ?? 0)),
      (MAX_BARS / 2) * tf,
    );
    to = Math.min(to ?? Infinity, span.replay + ahead);
  }
  if (to !== undefined && to > now) to = undefined;
  const until = to ?? now;
  const length = span.start === undefined ? 0 : Math.max(0, until - span.start);
  let n = Math.ceil(length / tf) + (r.lower ? 1 : WARMUP_BARS);
  if (r.calcBarsCount != null) {
    const hidden = Math.max(0, until - (span.replay ?? until));
    n = Math.min(n, r.calcBarsCount + 1 + Math.ceil(hidden / tf));
  }
  const limit = Math.max(1, Math.min(MAX_BARS, n));
  return { to, limit, from: span.start, replay: span.replay };
}

/** Whether `loaded` no longer covers what the chart shows, and loading again helps. */
export function requestOutdated(
  r: DataRequest,
  loaded: LoadedRequest,
  span: ChartSpan,
  now: number,
): boolean {
  const plan = planRequest(r, span, now);
  if (loaded.to !== undefined) {
    // Bars after the loaded ones: the window grew, ended, or the replay got there.
    if (span.replay === undefined) {
      if (plan.to === undefined || plan.to > loaded.to) return true;
    } else if (
      (plan.to === undefined || plan.to > loaded.to) &&
      span.replay + 2 * (span.barMs ?? 0) >= loaded.to
    )
      return true;
  }
  if (span.start === undefined || loaded.got < loaded.limit) return false;
  if (loaded.start !== undefined && loaded.start <= span.start) return false;
  if (loaded.limit < MAX_BARS && span.start < (loaded.from ?? Infinity)) return true;
  // The same request again would get the same bars, unless the chart's end moved back.
  return span.replay !== undefined
    ? loaded.replay === undefined || span.replay < loaded.replay
    : plan.to !== loaded.to;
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

/** Errors that will not go away by retrying: the series becomes a script error. */
const permanent = (err: unknown) =>
  isApiError(err) && err.status >= 400 && err.status < 500 && err.status !== 429;

export class RequestFeed {
  private target: RequestTarget | undefined;
  private generation = 0;
  private inFlight = new Map<string, AbortController>();
  private retry = new Map<string, ReturnType<typeof setTimeout>>();
  private failures = new Map<string, number>();
  private loaded = new Map<string, LoadedRequest>();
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
   * The chart got older or newer bars, or a replay moved on: reloads every requested
   * series that does not cover them.
   */
  extendHistory(): void {
    const t = this.target;
    if (!t) return;
    const span = this.opts.chartSpan();
    for (const r of t.requestedSeries()) {
      const k = keyOf(r);
      const l = this.loaded.get(k);
      if (!l || this.inFlight.has(k) || this.retry.has(k)) continue;
      if (requestOutdated(r, l, span, this.now())) this.load(t, r);
    }
  }

  private listen(t: RequestTarget, r: DataRequest): () => void {
    const k = keyOf(r);
    return this.opts.subscribe(r.symbol, r.timeframe, (e) => {
      if (this.target !== t) return;
      if (e.type === "bar" && sameTimeframe(e.timeframe, r.timeframe)) {
        // Live bars do not continue a series that ends in the past.
        if (this.loaded.get(k)?.to !== undefined) return;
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
      } else if (
        e.type === "lagged" &&
        this.loaded.has(k) &&
        this.loaded.get(k)!.to === undefined &&
        !this.inFlight.has(k)
      ) {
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
    const plan = planRequest(r, this.opts.chartSpan(), now);
    this.opts
      .fetchBars({
        symbol: r.symbol,
        timeframe: r.timeframe,
        to: plan.to,
        limit: plan.limit,
        signal: abort.signal,
      })
      .then((flat) => {
        if (gen !== this.generation) return;
        this.inFlight.delete(k);
        this.failures.delete(k);
        const forming = lastIsForming(flat, r.timeframe, this.now());
        t.setRequestBars(r.symbol, r.timeframe, flat, forming);
        const loaded: LoadedRequest = {
          ...plan,
          start: flat.length ? flat[0] : undefined,
          got: flat.length / 6,
        };
        this.loaded.set(k, loaded);
        this.opts.onChange?.();
        // The chart may have moved on meanwhile.
        if (requestOutdated(r, loaded, this.opts.chartSpan(), this.now()))
          this.load(t, r);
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
