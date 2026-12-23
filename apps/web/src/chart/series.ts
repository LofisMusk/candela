// A copy of the bars the chart shows, for consumers that need the whole series
// outside the engine (the strategy tester runs `runStrategy` on it). ChartView
// feeds it alongside `setBars`, `prependBars` and `updateLastBar`. Bars are flat
// `[time, open, high, low, close, volume]` groups, oldest first, like the engine.
import { createSignal } from "solid-js";

const STRIDE = 6;

/** The bar buffer; plain logic so it can be tested without a chart. */
export class BarSeries {
  symbol = "";
  timeframe = "";
  /**
   * End of the last loaded bar when newer ones exist but are not loaded (a window of the
   * past). In a replay the bars here end earlier, at the replay time.
   */
  loadedTo: number | undefined;
  private data = new Float64Array();

  get length(): number {
    return this.data.length / STRIDE;
  }

  /** The bars (a view; copy it before keeping it across changes). */
  bars(): Float64Array {
    return this.data;
  }

  /** Replaces the series (a new symbol/timeframe or a reload). */
  set(symbol: string, timeframe: string, flat: Float64Array): void {
    this.symbol = symbol;
    this.timeframe = timeframe;
    this.loadedTo = undefined;
    this.data = flat.slice(0, flat.length - (flat.length % STRIDE));
  }

  clear(): void {
    this.set("", "", new Float64Array());
  }

  /** Adds older bars; only those before the first bar count. Returns how many. */
  prepend(flat: Float64Array): number {
    const first = this.length ? this.data[0]! : Infinity;
    let n = 0;
    while (n * STRIDE < flat.length - (flat.length % STRIDE) && flat[n * STRIDE]! < first)
      n++;
    if (!n) return 0;
    const next = new Float64Array(n * STRIDE + this.data.length);
    next.set(flat.subarray(0, n * STRIDE));
    next.set(this.data, n * STRIDE);
    this.data = next;
    return n;
  }

  /** Adds newer bars (paging forward); only those after the last bar count. */
  append(flat: Float64Array): number {
    const last = this.length ? this.data[(this.length - 1) * STRIDE]! : -Infinity;
    const end = flat.length - (flat.length % STRIDE);
    let i = 0;
    while (i < end && flat[i]! <= last) i += STRIDE;
    if (i >= end) return 0;
    const next = new Float64Array(this.data.length + end - i);
    next.set(this.data);
    next.set(flat.subarray(i, end), this.data.length);
    this.data = next;
    return (end - i) / STRIDE;
  }

  /**
   * The live bar: replaces the last bar with the same time or appends a newer
   * one. Returns "update", "append", or "ignored" (older than the last bar).
   */
  update(
    t: number,
    o: number,
    h: number,
    l: number,
    c: number,
    v: number,
  ): "update" | "append" | "ignored" {
    const n = this.length;
    const lastT = n ? this.data[(n - 1) * STRIDE]! : -Infinity;
    if (t < lastT) return "ignored";
    if (t === lastT) {
      this.data.set([t, o, h, l, c, v], (n - 1) * STRIDE);
      return "update";
    }
    const next = new Float64Array(this.data.length + STRIDE);
    next.set(this.data);
    next.set([t, o, h, l, c, v], this.data.length);
    this.data = next;
    return "append";
  }
}

/** The chart's series (one chart per page). */
export const chartSeries = new BarSeries();

// Bumped when bars are replaced, prepended or a new bar opens. Ticks inside the
// last bar do not count: consumers that re-run on every change (the strategy
// tester) would otherwise recompute several times a second.
const [seriesVersion, setSeriesVersion] = createSignal(0);
export { seriesVersion };

export function seriesChanged(): void {
  setSeriesVersion((v) => v + 1);
}
