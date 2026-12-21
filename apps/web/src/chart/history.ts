// Scrolling back into older history. The chart asks for bars before its first
// bar through `wantsHistoryBefore()` (once per request); this controller fetches
// one page at a time, hands it to `prependBars`, and stops at the start of the
// history (an empty page). Failures go back to the chart through
// `historyRequestFailed()` after a growing delay, so a server that keeps failing
// is not hammered on every frame. A failure that `isPermanent` accepts (e.g. the
// server's Databento budget is used up) stops paging until the next `reset` and
// goes to `onError`, so the host can say why no older bars come.

/** The part of CandelaChart the pager drives. */
export interface HistoryTarget {
  wantsHistoryBefore(): number | undefined;
  prependBars(flat: Float64Array): number;
  historyRequestFailed(): void;
}

/** Fetches up to `limit` bars opening before `to` (UTC ms), oldest first, flat. */
export type FetchOlder = (
  to: number,
  limit: number,
  signal: AbortSignal,
) => Promise<Float64Array>;

export interface HistoryPagerOptions {
  fetchOlder: FetchOlder;
  /** Bars per request. */
  limit?: number;
  /** Called after bars were prepended or a failure was reported (ask for a frame). */
  onChange?: () => void;
  /** Called with true while a request is in flight. */
  onBusy?: (busy: boolean) => void;
  /** A failure that retrying cannot fix: stop paging until the next reset. */
  isPermanent?: (err: unknown) => boolean;
  /** Called with a permanent failure, and with `undefined` when a reset clears it. */
  onError?: (err: unknown) => void;
  /** Delay before reporting the first failure; doubles up to `maxRetryMs`. */
  retryMs?: number;
  maxRetryMs?: number;
}

export const HISTORY_PAGE = 1000;

export class HistoryPager {
  private target: HistoryTarget | undefined;
  private abort: AbortController | undefined;
  private retryTimer: ReturnType<typeof setTimeout> | undefined;
  private failures = 0;
  private generation = 0;
  /** The start of the history was reached for the current series. */
  done = false;
  /** A permanent failure stopped paging for the current series. */
  blocked = false;

  constructor(private readonly opts: HistoryPagerOptions) {}

  /** Starts a new series (symbol or timeframe change, reload): drops any request. */
  reset(target?: HistoryTarget): void {
    this.cancel();
    if (target) this.target = target;
    this.done = false;
    this.failures = 0;
    if (this.blocked) {
      this.blocked = false;
      this.opts.onError?.(undefined);
    }
  }

  /** Stops the in-flight request and any pending retry. */
  cancel(): void {
    this.generation++;
    this.abort?.abort();
    this.abort = undefined;
    clearTimeout(this.retryTimer);
    this.retryTimer = undefined;
    this.opts.onBusy?.(false);
  }

  get busy(): boolean {
    return this.abort !== undefined;
  }

  /** Call after every render. */
  poll(): void {
    const target = this.target;
    if (!target) return;
    const before = target.wantsHistoryBefore();
    if (before === undefined || this.blocked) return;
    if (this.done || this.busy || this.retryTimer !== undefined) {
      // Already at the start, or one request at a time: tell the chart it can ask
      // again later rather than leaving it waiting forever.
      if (this.done) target.prependBars(new Float64Array());
      return;
    }
    this.request(target, before);
  }

  private request(target: HistoryTarget, before: number): void {
    const gen = this.generation;
    const abort = new AbortController();
    this.abort = abort;
    this.opts.onBusy?.(true);
    const limit = this.opts.limit ?? HISTORY_PAGE;
    this.opts
      .fetchOlder(before - 1, limit, abort.signal)
      .then((flat) => {
        if (gen !== this.generation) return;
        this.finish();
        const older = onlyBefore(flat, before);
        const added = target.prependBars(older);
        this.failures = 0;
        if (added === 0) this.done = true;
        this.opts.onChange?.();
      })
      .catch((err: unknown) => {
        if (gen !== this.generation) return;
        this.finish();
        if (this.opts.isPermanent?.(err)) {
          this.blocked = true;
          this.opts.onError?.(err);
          this.opts.onChange?.();
          return;
        }
        const delay = Math.min(
          (this.opts.retryMs ?? 1000) * 2 ** this.failures,
          this.opts.maxRetryMs ?? 30_000,
        );
        this.failures++;
        this.retryTimer = setTimeout(() => {
          this.retryTimer = undefined;
          if (gen !== this.generation) return;
          target.historyRequestFailed();
          this.opts.onChange?.();
        }, delay);
      });
  }

  private finish(): void {
    this.abort = undefined;
    this.opts.onBusy?.(false);
  }

  dispose(): void {
    this.cancel();
    this.target = undefined;
  }
}

/** Drops bars at or after `before` (a server that treats `to` inclusively). */
export function onlyBefore(flat: Float64Array, before: number): Float64Array {
  let n = 0;
  while (n * 6 < flat.length && flat[n * 6]! < before) n++;
  return n * 6 === flat.length ? flat : flat.slice(0, n * 6);
}
