import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "../api/errors";
import type { StreamListener } from "../market/stream";
import {
  CompareFeed,
  MAX_SPAN,
  type BarsQuery,
  type CompareLine,
  type CompareTarget,
} from "./compareFeed";

const HOUR = 3_600_000;
const NOW = 1000 * HOUR + 5;

const bars = (...hours: number[]) =>
  new Float64Array(hours.flatMap((h) => [h * HOUR, 1, 1, 1, h, 1]));
const line = (symbol: string, styleJson = "{}", infoJson = ""): CompareLine => ({
  symbol,
  styleJson,
  infoJson,
});

/** An engine stand-in that keeps the bars like the chart does. */
class FakeChart implements CompareTarget {
  lines = new Map<number, { style: string; info: string; bars?: Map<number, number> }>();
  errors: string[] = [];
  private id = 0;
  addCompared(style: string, info: string) {
    this.lines.set(++this.id, { style, info });
    return this.id;
  }
  removeCompared = (id: number) => this.lines.delete(id);
  setComparedStyle = (id: number, json: string) => !!(this.lines.get(id)!.style = json);
  setComparedInfo = (id: number, json: string) => !!(this.lines.get(id)!.info = json);
  mergeComparedBars(id: number, flat: Float64Array) {
    const l = this.lines.get(id)!;
    l.bars ??= new Map();
    for (let i = 0; i < flat.length; i += 6) l.bars.set(flat[i]!, flat[i + 4]!);
    return true;
  }
  clearComparedBars = (id: number) => !(this.lines.get(id)!.bars = undefined);
  updateComparedBar(
    id: number,
    t: number,
    _o: number,
    _h: number,
    _l: number,
    c: number,
  ) {
    const b = this.lines.get(id)!.bars;
    if (!b || t < Math.max(...b.keys())) return false;
    b.set(t, c);
    return true;
  }
  setComparedError = (_id: number, message: string) => !!this.errors.push(message);
  hours = (id = 1) =>
    [...(this.lines.get(id)?.bars?.keys() ?? [])]
      .map((t) => t / HOUR)
      .sort((a, b) => a - b);
}

const flush = async () => {
  for (let i = 0; i < 5; i++) await Promise.resolve();
};

describe("CompareFeed", () => {
  let chart: FakeChart;
  let asked: (BarsQuery & {
    signal: AbortSignal;
    resolve: (v: Float64Array) => void;
    reject: (e: unknown) => void;
  })[];
  let listeners: Map<string, StreamListener>;
  let feed: CompareFeed;
  /** The open query, in hours; "to now" is `null`. */
  const last = () => {
    const q = asked.at(-1)!;
    const h = (t?: number) => (t === undefined ? undefined : t > NOW ? null : t / HOUR);
    return { from: h(q.from), to: h(q.to), limit: q.limit };
  };
  const answer = async (...hours: number[]) => {
    asked.at(-1)!.resolve(bars(...hours));
    await flush();
  };
  const live = (symbol: string, hour: number, close: number, timeframe = "60") =>
    listeners.get(`${symbol}|${timeframe}`)!({
      type: "bar",
      symbol,
      timeframe,
      closed: false,
      bar: { time: hour * HOUR, open: 1, high: 1, low: 1, close, volume: 1 },
    } as Parameters<StreamListener>[0]);

  beforeEach(() => {
    vi.useFakeTimers();
    chart = new FakeChart();
    asked = [];
    listeners = new Map();
    feed = new CompareFeed({
      now: () => NOW,
      fetchBars: (q) =>
        new Promise((resolve, reject) => asked.push({ ...q, resolve, reject })),
      subscribe: (sym, tf, l) => {
        listeners.set(`${sym}|${tf}`, l);
        return () => listeners.delete(`${sym}|${tf}`);
      },
    });
    feed.bind(chart);
    feed.setTimeframe("60");
  });
  afterEach(() => vi.useRealTimers());

  it("asks once per symbol for the chart's range", async () => {
    feed.setLines([line("X:A"), line("X:B")]);
    expect(asked).toHaveLength(0); // nothing on the chart yet
    feed.cover(900 * HOUR);
    feed.cover(900 * HOUR);
    expect(asked.map((q) => q.symbol)).toEqual(["X:A", "X:B"]);
    expect(last()).toEqual({ from: 900, to: null, limit: undefined });
    await answer(900, 1000);
    expect(asked).toHaveLength(2);
    expect(chart.hours(2)).toEqual([900, 1000]);
    // Another chart symbol with the same range, a new style: nothing to load.
    feed.cover(900 * HOUR);
    feed.setLines([line("X:A"), line("X:B", '{"a":1}', "{}")]);
    expect(asked).toHaveLength(2);
    expect(chart.lines.get(2)).toMatchObject({ style: '{"a":1}', info: "{}" });
  });

  it("looks up the bar before the chart's first one when none opened with it", async () => {
    feed.setLines([line("X:A")]);
    feed.cover(900 * HOUR);
    await answer(903, 1000);
    expect(last()).toEqual({ from: undefined, to: 900, limit: 1 });
    await answer(870);
    expect(chart.hours()).toEqual([870, 903, 1000]);
    expect(asked).toHaveLength(2);
  });

  it("pages back only for what is missing and stops where history starts", async () => {
    feed.setLines([line("X:A")]);
    feed.cover(900 * HOUR);
    await answer(900, 1000);
    feed.cover(800 * HOUR);
    expect(last()).toEqual({ from: 800, to: 900, limit: undefined });
    await answer(850);
    expect(last()).toEqual({ from: undefined, to: 800, limit: 1 });
    await answer();
    feed.cover(700 * HOUR);
    expect(asked).toHaveLength(3);
  });

  it("follows a window of the past to the present", async () => {
    feed.setLines([line("X:A")]);
    feed.cover(100 * HOUR, 200 * HOUR);
    expect(last()).toEqual({ from: 100, to: 200, limit: undefined });
    await answer(100, 199);
    live("X:A", 1000, 7); // does not follow on
    expect(chart.hours()).toEqual([100, 199]);
    feed.cover(100 * HOUR, 300 * HOUR);
    expect(last()).toEqual({ from: 200, to: 300, limit: undefined });
    await answer(200, 299);
    feed.cover(100 * HOUR);
    expect(last()).toEqual({ from: 300, to: null, limit: undefined });
    live("X:A", 1000, 9);
    await answer(300, 1000);
    expect(chart.lines.get(1)!.bars!.get(1000 * HOUR)).toBe(9);
  });

  it("starts over for a distant part of history instead of loading the gap", async () => {
    feed.setLines([line("X:A")]);
    feed.cover(900 * HOUR);
    await answer(900, 1000);
    feed.cover(100 * HOUR, 200 * HOUR);
    expect(last()).toEqual({ from: 100, to: 200, limit: undefined });
    await answer(100);
    expect(chart.hours()).toEqual([100]);
    feed.cover(900 * HOUR);
    expect(last()).toEqual({ from: 900, to: null, limit: undefined });
  });

  it("splits spans the server refuses", async () => {
    feed.setTimeframe("1");
    feed.setLines([line("X:A")]);
    const start = NOW - 1.5 * MAX_SPAN * 60_000;
    feed.cover(start);
    expect(asked.at(-1)!.to - asked.at(-1)!.from!).toBe(MAX_SPAN * 60_000);
    await answer(1000);
    expect(asked.at(-1)!.from).toBe(start);
    expect(asked.at(-1)!.to).toBe(asked[0]!.from);
  });

  it("applies live bars and loads the gap after lost updates", async () => {
    feed.setLines([line("X:A")]);
    feed.cover(900 * HOUR);
    live("X:A", 1000, 5); // buffered
    await answer(900, 999);
    expect(chart.hours()).toEqual([900, 999, 1000]);
    live("X:A", 1001, 6);
    listeners.get("X:A|60")!({ type: "lagged" });
    expect(asked.at(-1)!.from).toBe(1001 * HOUR);
    await answer(1002);
    live("X:A", 1003, 8);
    expect(chart.hours()).toEqual([900, 999, 1000, 1001, 1002, 1003]);
  });

  it("another timeframe drops the bars and follows its live updates", async () => {
    feed.setLines([line("X:A")]);
    feed.cover(900 * HOUR);
    await answer(900, 1000);
    feed.cover(800 * HOUR);
    const running = asked.at(-1)!;
    feed.setTimeframe("240");
    expect(running.signal.aborted).toBe(true);
    expect(chart.hours()).toEqual([]);
    expect([...listeners.keys()]).toEqual(["X:A|240"]);
    expect(asked).toHaveLength(2);
    feed.cover(600 * HOUR);
    expect(asked.at(-1)!.timeframe).toBe("240");
  });

  it("shows permanent errors and retries the others", async () => {
    feed.setLines([line("X:A"), line("X:B")]);
    feed.cover(900 * HOUR);
    asked[0]!.reject(new ApiError(404, "unknown_symbol", "Unknown symbol", undefined));
    asked[1]!.reject(new Error("offline"));
    await flush();
    expect(chart.errors).toHaveLength(1);
    feed.cover(850 * HOUR);
    expect(asked).toHaveLength(2);
    vi.advanceTimersByTime(1000);
    expect(asked).toHaveLength(3);
    expect(asked[2]).toMatchObject({ symbol: "X:B", from: 850 * HOUR });
  });

  it("removes lines, their requests and subscriptions", () => {
    feed.setLines([line("X:A"), line("X:B")]);
    feed.cover(900 * HOUR);
    expect(feed.symbolOf(2)).toBe("X:B");
    feed.setLines([line("X:B")]);
    expect(asked[0]!.signal.aborted).toBe(true);
    expect([...chart.lines.keys()]).toEqual([2]);
    expect([...listeners.keys()]).toEqual(["X:B|60"]);
    feed.dispose();
    expect(chart.lines.size + listeners.size).toBe(0);
  });
});
