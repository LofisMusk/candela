// Bars of the compared symbols: loads what the chart's time range needs and keeps the
// latest bar live. Each symbol asks only for the part it does not have yet, one request at
// a time, so scrolling back or a new chart symbol never loads anything twice.
import { errorText, isApiError } from "../api/errors";
import type { StreamListener } from "../market/stream";
import type { LiveBar } from "./liveFeed";
import { sameTimeframe, timeframeMs } from "./requests";

/** The part of CandelaChart the feed drives. */
export interface CompareTarget {
  addCompared(styleJson: string, contextJson: string): number;
  removeCompared(id: number): boolean;
  setComparedStyle(id: number, json: string): boolean;
  setComparedInfo(id: number, json: string): boolean;
  mergeComparedBars(id: number, flat: Float64Array): boolean;
  clearComparedBars(id: number): boolean;
  updateComparedBar(id: number, ...bar: LiveBar): boolean;
  setComparedError(id: number, message: string): boolean;
}

/** One compared symbol as the chart needs it (JSON contracts in crates/AGENTS.md). */
export interface CompareLine {
  symbol: string;
  styleJson: string;
  /** Session and time zone, `""` while they are not known. */
  infoJson: string;
}

/** A `GET /bars` query: a range, or the last `limit` bars before `to`. */
export interface BarsQuery {
  symbol: string;
  timeframe: string;
  from?: number;
  to: number;
  limit?: number;
}

export interface CompareFeedOptions {
  fetchBars(q: BarsQuery & { signal: AbortSignal }): Promise<Float64Array>;
  subscribe(symbol: string, timeframe: string, listener: StreamListener): () => void;
  /** Something changed on the chart: ask for a frame. */
  onChange?: () => void;
  now?: () => number;
  /** Delay after the first failure; doubles up to `maxRetryMs`. */
  retryMs?: number;
  maxRetryMs?: number;
}

/** Bars per request; the server accepts a span of 50 000 (docs/api-market.md). */
export const MAX_SPAN = 45_000;

interface Entry {
  line: CompareLine;
  id: number;
  /** What was asked for so far; `to` is Infinity once the live bars continue it. */
  loaded?: { from: number; to: number };
  /** Open times of the first and last bar, if there are any. */
  first?: number;
  last?: number;
  /** There is nothing older. */
  exhausted: boolean;
  /** Retrying cannot help (unknown symbol, unsupported timeframe). */
  failed: boolean;
  failures: number;
  abort?: AbortController;
  timer?: ReturnType<typeof setTimeout>;
  /** Live bars that arrived while a request was running, by open time. */
  pending: Map<number, LiveBar>;
  stop?: () => void;
}

interface Piece {
  q: { from?: number; to: number; limit?: number };
  /** The live bars continue it. */
  live?: boolean;
}

const permanent = (err: unknown) =>
  isApiError(err) && err.status >= 400 && err.status < 500 && err.status !== 429;

export class CompareFeed {
  private target: CompareTarget | undefined;
  private timeframe = "";
  private range: { from: number; to: number } | undefined;
  private readonly entries = new Map<string, Entry>();

  constructor(private readonly opts: CompareFeedOptions) {}

  /** The chart to draw on. */
  bind(target: CompareTarget): void {
    this.target = target;
  }

  /** Forgets everything, the lines on the chart included. */
  dispose(): void {
    for (const e of this.entries.values()) this.remove(e);
    this.entries.clear();
    this.target = undefined;
    this.range = undefined;
  }

  /** Which symbol a status line belongs to. */
  symbolOf(id: number): string | undefined {
    for (const e of this.entries.values()) if (e.id === id) return e.line.symbol;
    return undefined;
  }

  /** The compared symbols, in order. */
  setLines(lines: readonly CompareLine[]): void {
    const target = this.target;
    if (!target) return;
    for (const [symbol, e] of this.entries) {
      if (lines.some((l) => l.symbol === symbol)) continue;
      this.remove(e);
      this.entries.delete(symbol);
    }
    for (const line of lines) {
      const e = this.entries.get(line.symbol);
      if (!e) {
        const added: Entry = {
          line,
          id: target.addCompared(line.styleJson, line.infoJson),
          exhausted: false,
          failed: false,
          failures: 0,
          pending: new Map(),
        };
        this.entries.set(line.symbol, added);
        this.listen(added);
        this.pump(added);
        continue;
      }
      if (e.line.styleJson !== line.styleJson)
        target.setComparedStyle(e.id, line.styleJson);
      if (e.line.infoJson !== line.infoJson) target.setComparedInfo(e.id, line.infoJson);
      e.line = line;
    }
    this.opts.onChange?.();
  }

  /** The chart changes to another timeframe: every line starts over. */
  setTimeframe(timeframe: string): void {
    if (timeframe === this.timeframe) return;
    this.timeframe = timeframe;
    this.range = undefined;
    for (const e of this.entries.values()) {
      this.restart(e);
      this.listen(e);
    }
  }

  /**
   * The bars on the chart: open time of the first, and the end of the last (undefined: they
   * reach the present). Loads what is missing.
   */
  cover(from: number, to?: number): void {
    this.range = { from, to: to ?? Infinity };
    for (const e of this.entries.values()) this.pump(e);
  }

  private now(): number {
    return (this.opts.now ?? Date.now)();
  }

  private halt(e: Entry): void {
    e.abort?.abort();
    e.abort = undefined;
    clearTimeout(e.timer);
    e.timer = undefined;
    e.pending.clear();
  }

  private remove(e: Entry): void {
    this.halt(e);
    e.stop?.();
    this.target?.removeCompared(e.id);
  }

  /** Drops the bars; the next `cover` or `pump` loads them again. */
  private restart(e: Entry): void {
    this.halt(e);
    e.loaded = e.first = e.last = undefined;
    e.exhausted = e.failed = false;
    e.failures = 0;
    this.target?.clearComparedBars(e.id);
  }

  private listen(e: Entry): void {
    e.stop?.();
    e.stop = undefined;
    if (!this.timeframe) return;
    e.stop = this.opts.subscribe(e.line.symbol, this.timeframe, (ev) => {
      if (ev.type === "bar" && sameTimeframe(ev.timeframe, this.timeframe)) {
        const b = ev.bar;
        const bar: LiveBar = [b.time, b.open, b.high, b.low, b.close, b.volume];
        if (e.abort) e.pending.set(b.time, bar);
        else if (e.loaded?.to === Infinity) this.update(e, bar);
      } else if (ev.type === "lagged") {
        // Updates were lost: load again from the last bar that is known.
        this.halt(e);
        if (e.loaded?.to === Infinity)
          e.loaded.to = Math.max(e.loaded.from, e.last ?? e.loaded.from);
        this.pump(e);
      }
    });
  }

  private update(e: Entry, bar: LiveBar): void {
    if (!this.target?.updateComparedBar(e.id, ...bar)) return;
    e.last = Math.max(e.last ?? bar[0], bar[0]);
    e.first ??= bar[0];
    this.opts.onChange?.();
  }

  /** The next piece `e` needs, if any. */
  private next(e: Entry): Piece | undefined {
    const range = this.range;
    if (!range) return undefined;
    // The forming bar opened before now, so `to` = now + 1 includes it.
    const end = Math.min(range.to, this.now() + 1);
    const span = MAX_SPAN * (timeframeMs(this.timeframe) ?? 60_000);
    // Another part of history: what lies between is not needed.
    if (e.loaded && (e.loaded.to < range.from || e.loaded.from > end)) this.restart(e);
    const got = e.loaded;
    const live = range.to === Infinity;
    if (!got) return { q: { from: Math.max(range.from, end - span), to: end }, live };
    if (range.from < got.from && !e.exhausted)
      return { q: { from: Math.max(range.from, got.from - span), to: got.from } };
    if (got.to < (live ? Infinity : end)) {
      // The last bar can be ahead of this computer's clock.
      const newest = Math.max(end, got.to + 1);
      const to = Math.min(newest, got.to + span);
      return { q: { from: got.to, to }, live: live && to === newest };
    }
    // The first bars on the chart show the price from before them.
    if (!e.exhausted && !(e.first !== undefined && e.first <= range.from))
      return { q: { to: range.from, limit: 1 } };
    return undefined;
  }

  private pump(e: Entry): void {
    const target = this.target;
    if (!target || !this.timeframe || e.abort || e.timer !== undefined || e.failed)
      return;
    const piece = this.next(e);
    if (!piece) return;
    const { q, live } = piece;
    const abort = new AbortController();
    e.abort = abort;
    this.opts
      .fetchBars({
        symbol: e.line.symbol,
        timeframe: this.timeframe,
        ...q,
        signal: abort.signal,
      })
      .then((flat) => {
        if (abort.signal.aborted) return;
        e.abort = undefined;
        e.failures = 0;
        if (q.from === undefined) {
          if (!flat.length) e.exhausted = true;
        } else {
          e.loaded = {
            from: Math.min(e.loaded?.from ?? q.from, q.from),
            to: Math.max(e.loaded?.to ?? 0, live ? Infinity : q.to),
          };
        }
        if (flat.length) {
          e.first = Math.min(e.first ?? Infinity, flat[0]!);
          e.last = Math.max(e.last ?? -Infinity, flat[flat.length - 6]!);
        }
        target.mergeComparedBars(e.id, flat);
        const updates = [...e.pending.values()].sort((a, b) => a[0] - b[0]);
        e.pending.clear();
        if (e.loaded?.to === Infinity) for (const bar of updates) this.update(e, bar);
        this.opts.onChange?.();
        this.pump(e);
      })
      .catch((err: unknown) => {
        if (abort.signal.aborted) return;
        e.abort = undefined;
        if (permanent(err)) {
          e.failed = true;
          // What is on the chart stays; without older bars the line just starts later.
          if (!e.loaded) target.setComparedError(e.id, errorText(err));
          this.opts.onChange?.();
          return;
        }
        const delay = Math.min(
          (this.opts.retryMs ?? 1000) * 2 ** e.failures++,
          this.opts.maxRetryMs ?? 30_000,
        );
        e.timer = setTimeout(() => {
          e.timer = undefined;
          this.pump(e);
        }, delay);
      });
  }
}
