// Which bars to load for a place in time, paging forward through a window of history that
// ends before the present, and recently shown series for instant switching.
//
// Near the present the chart loads the latest bars, as always. Further back it loads a
// window around the target (go to a date, or a timeframe change while looking at the
// past); older bars then page in as usual (history.ts) and newer ones through NewerPager
// until the window reaches the live bars.
import { timeframeMs } from "./requests";

/** Bars per series request. */
export const HISTORY_BARS = 2000;
/** Bars loaded after the target of a window. */
const BARS_AFTER = 500;
/** Targets at most this many bars back come from the latest bars. */
const NEAR_BARS = 1200;
/** Largest `from`..`to` span the server accepts, in bars (docs/api-market.md). */
const MAX_SPAN_BARS = 50_000;
export const NEWER_PAGE = 1000;

export interface LoadPlan {
  /** Passed to GET /bars; undefined = up to now. */
  to?: number;
  /** The bars end before the present. */
  window: boolean;
}

/** What to request so that `target` (UTC ms) is on the chart. */
export function planLoad(
  target: number | undefined,
  timeframe: string,
  now: number,
): LoadPlan {
  const bar = timeframeMs(timeframe);
  if (target === undefined || bar === undefined || now - target <= NEAR_BARS * bar)
    return { window: false };
  return { to: Math.round(target + BARS_AFTER * bar), window: true };
}

/** Whether `flat` bars can show `target` with enough bars before it to fill a screen. */
export function covers(flat: Float64Array, target: number | undefined): boolean {
  const n = flat.length / 6;
  if (n < 2) return false;
  if (target === undefined) return true;
  const at = Math.min(n - 1, 150);
  return flat[at * 6]! <= target;
}

/** The part of CandelaChart the pager drives. */
export interface NewerTarget {
  wantsHistoryAfter(): number | undefined;
  appendBars(flat: Float64Array, reachedLatest: boolean): number;
  newerRequestFailed(): void;
}

export interface NewerPagerOptions {
  /** Every bar opening in `[from, to)`, oldest first, flat. */
  fetchRange: (from: number, to: number, signal: AbortSignal) => Promise<Float64Array>;
  now?: () => number;
  /** The next page reaches the present: start buffering live bars. */
  onReaching: () => void;
  /** A page was added; `reached` = the live bars continue from here. */
  onPage: (flat: Float64Array, reached: boolean) => void;
  retryMs?: number;
}

/** Loads newer pages when the chart asks, one request at a time. */
export class NewerPager {
  private target: NewerTarget | undefined;
  private barMs = 0;
  private abort: AbortController | undefined;
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor(private readonly opts: NewerPagerOptions) {}

  /** Starts a window of `timeframe` bars. */
  start(target: NewerTarget, timeframe: string): void {
    this.stop();
    this.target = target;
    this.barMs = timeframeMs(timeframe) ?? 0;
  }

  /** The chart shows the latest bars (or another series): no more paging. */
  stop(): void {
    this.abort?.abort();
    this.abort = undefined;
    clearTimeout(this.timer);
    this.timer = undefined;
    this.target = undefined;
  }

  /** Call after every render. */
  poll(): void {
    const target = this.target;
    if (!target || !this.barMs || this.abort || this.timer !== undefined) return;
    const last = target.wantsHistoryAfter();
    if (last !== undefined) void this.request(target, last);
  }

  private async request(target: NewerTarget, last: number): Promise<void> {
    const abort = new AbortController();
    this.abort = abort;
    const now = this.opts.now ?? Date.now;
    try {
      // Nights, weekends and holidays leave empty spans: widen until bars turn up.
      for (
        let from = last, span = NEWER_PAGE;
        ;
        span = Math.min(span * 4, MAX_SPAN_BARS)
      ) {
        // The forming bar opened before now, so `to` = now + 1 includes it.
        const end = now() + 1;
        const to = Math.min(from + span * this.barMs, end);
        const reached = to === end;
        if (reached) this.opts.onReaching();
        const flat = await this.opts.fetchRange(from, to, abort.signal);
        if (abort.signal.aborted) return;
        const newer = flat.length >= 6 && flat[flat.length - 6]! > last;
        if (!newer && !reached) {
          from = to;
          continue;
        }
        this.abort = undefined;
        target.appendBars(flat, reached);
        if (reached) this.target = undefined;
        this.opts.onPage(flat, reached);
        return;
      }
    } catch {
      if (abort.signal.aborted) return;
      this.abort = undefined;
      this.timer = setTimeout(() => {
        this.timer = undefined;
        target.newerRequestFailed();
        this.poll();
      }, this.opts.retryMs ?? 2000);
    }
  }
}

/** The last series shown, by symbol and timeframe (least recently used dropped). */
export class SeriesCache {
  private readonly map = new Map<string, Float64Array>();

  constructor(private readonly max = 12) {}

  private key = (symbol: string, timeframe: string) => `${symbol} ${timeframe}`;

  get(symbol: string, timeframe: string): Float64Array | undefined {
    return this.map.get(this.key(symbol, timeframe));
  }

  set(symbol: string, timeframe: string, flat: Float64Array): void {
    const k = this.key(symbol, timeframe);
    this.map.delete(k);
    if (flat.length) this.map.set(k, flat);
    if (this.map.size > this.max) this.map.delete(this.map.keys().next().value!);
  }
}
