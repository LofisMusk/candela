// Live bars from the WebSocket into the chart engine (and the series copy the
// strategy tester reads).
//
// Indicators follow Pine's execution model through the engine: each forming
// update runs the last bar unconfirmed (rolled back on the next tick, no
// recompute), a `closed` update runs its confirmed close, and a newer bar
// confirms the previous one if its close never came. Bars that arrive while
// history is (re)loading are buffered and applied after it. A `lagged` event
// (server lag, or the socket dropped while the tab slept) means updates were
// lost: the host reloads history, which recomputes every indicator.

import type { StreamEvent } from "../market/stream";

/** OHLCV of one bar: time (UTC ms), open, high, low, close, volume. */
export type LiveBar = [t: number, o: number, h: number, l: number, c: number, v: number];

export interface FeedChart {
  updateLastBar(...args: [...LiveBar, closed?: boolean]): boolean;
}

export interface FeedSeries {
  update(...bar: LiveBar): "update" | "append" | "ignored";
}

export interface FeedHooks {
  /** Updates were lost: load history again (then call `loaded`). */
  reload(): void;
  /** A new bar opened (the strategy tester re-runs on bars, not ticks). */
  barOpened(): void;
  /** Something changed on the chart: draw a frame. */
  invalidate(): void;
}

export class LiveFeed {
  private ready = false;
  private detached = false;
  private pending: { bar: LiveBar; closed: boolean }[] = [];

  constructor(
    private readonly chart: FeedChart,
    private readonly series: FeedSeries,
    private readonly timeframe: string,
    private readonly hooks: FeedHooks,
  ) {}

  /** History is being (re)loaded: buffer live bars until `loaded`. */
  loading(): void {
    this.ready = false;
    this.detached = false;
  }

  /** The chart shows a window of the past: live bars do not follow on, so drop them. */
  detach(): void {
    this.ready = false;
    this.detached = true;
    this.pending = [];
  }

  /** History was set on the chart: apply what arrived meanwhile. */
  loaded(): void {
    this.ready = true;
    for (const p of this.pending.splice(0)) this.apply(p.bar, p.closed);
  }

  /** Feeds one stream event of the chart's symbol. */
  onEvent(e: StreamEvent): void {
    if (this.detached) return;
    if (e.type === "bar" && e.timeframe === this.timeframe) {
      const b = e.bar;
      const bar: LiveBar = [b.time, b.open, b.high, b.low, b.close, b.volume];
      if (!this.ready) this.buffer(bar, e.closed);
      else {
        this.apply(bar, e.closed);
        this.hooks.invalidate();
      }
    } else if (e.type === "lagged") {
      this.ready = false;
      this.pending = [];
      this.hooks.reload();
    }
  }

  /** Loading can take long when the provider is down: one entry per forming bar. */
  private buffer(bar: LiveBar, closed: boolean): void {
    const last = this.pending.at(-1);
    if (last && !last.closed && last.bar[0] === bar[0]) this.pending.pop();
    this.pending.push({ bar, closed });
  }

  private apply(bar: LiveBar, closed: boolean): void {
    this.chart.updateLastBar(...bar, closed);
    if (this.series.update(...bar) === "append") this.hooks.barOpened();
  }
}
