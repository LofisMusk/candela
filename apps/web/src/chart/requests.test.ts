import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "../api/errors";
import type { StreamListener } from "../market/stream";
import type { DataRequest } from "../pine/types";
import {
  MAX_BARS,
  RequestFeed,
  WARMUP_BARS,
  lastIsForming,
  planRequest,
  requestOutdated,
  sameTimeframe,
  timeframeMs,
  type RequestTarget,
} from "./requests";

const HOUR = 3_600_000;
const DAY = 24 * HOUR;
const NOW = 100 * DAY + 5 * HOUR;

const req = (symbol: string, timeframe: string, lower = false): DataRequest => ({
  symbol,
  timeframe,
  lower,
  calcBarsCount: null,
});

/** An engine stand-in with the chart's rules: pending until set, updates only after. */
class FakeChart implements RequestTarget {
  wanted: DataRequest[] = [];
  data = new Map<string, { flat: Float64Array; forming: boolean }>();
  errors = new Map<string, string>();
  updates: { key: string; t: number; c: number; confirmed: boolean }[] = [];
  pendingRequests() {
    return this.wanted.filter((r) => !this.data.has(k(r)) && !this.errors.has(k(r)));
  }
  requestedSeries() {
    return this.wanted;
  }
  setRequestBars(
    symbol: string,
    timeframe: string,
    flat: Float64Array,
    forming: boolean,
  ) {
    this.data.set(`${symbol}|${timeframe}`, { flat, forming });
    return true;
  }
  updateRequestBar(
    symbol: string,
    timeframe: string,
    t: number,
    _o: number,
    _h: number,
    _l: number,
    c: number,
    _v: number,
    confirmed: boolean,
  ) {
    const key = `${symbol}|${timeframe}`;
    if (!this.data.has(key)) return false;
    this.updates.push({ key, t, c, confirmed });
    return true;
  }
  setRequestError(symbol: string, timeframe: string, message: string) {
    this.errors.set(`${symbol}|${timeframe}`, message);
    return true;
  }
}
const k = (r: DataRequest) => `${r.symbol}|${r.timeframe}`;

const days = (n: number, last = 99) =>
  new Float64Array(
    Array.from({ length: n }, (_, i) => {
      const t = (last - n + 1 + i) * DAY;
      return [t, 1, 1, 1, 1, 1];
    }).flat(),
  );

const flush = async () => {
  for (let i = 0; i < 5; i++) await Promise.resolve();
};

interface Fetch {
  q: Parameters<ConstructorParameters<typeof RequestFeed>[0]["fetchBars"]>[0];
  resolve: (v: Float64Array) => void;
  reject: (e: unknown) => void;
}

describe("helpers", () => {
  it("timeframe lengths and equality", () => {
    expect(timeframeMs("60")).toBe(HOUR);
    expect(timeframeMs("1D")).toBe(DAY);
    expect(timeframeMs("D")).toBe(DAY);
    expect(timeframeMs("2W")).toBe(14 * DAY);
    expect(timeframeMs("30S")).toBe(30_000);
    expect(timeframeMs("x")).toBeUndefined();
    expect(sameTimeframe("D", "1D")).toBe(true);
    expect(sameTimeframe("1W", "W")).toBe(true);
    expect(sameTimeframe("60", "1D")).toBe(false);
  });

  it("loads the chart span plus warm-up, intrabars only for the span", () => {
    const span = { start: NOW - 10 * DAY };
    const limit = (r: DataRequest) => planRequest(r, span, NOW).limit;
    expect(limit(req("X:A", "1D"))).toBe(10 + WARMUP_BARS);
    expect(limit(req("X:A", "60", true))).toBe(241);
    expect(limit(req("X:A", "1", true))).toBe(MAX_BARS);
    expect(limit({ ...req("X:A", "1D"), calcBarsCount: 50 })).toBe(51);
    expect(planRequest(req("X:A", "1D"), {}, NOW)).toMatchObject({
      to: undefined,
      limit: WARMUP_BARS,
    });
  });

  it("a window of the past asks for bars up to its end", () => {
    const span = { start: NOW - 30 * DAY, end: NOW - 20 * DAY };
    expect(planRequest(req("X:A", "1D"), span, NOW)).toMatchObject({
      to: NOW - 20 * DAY,
      limit: 10 + WARMUP_BARS,
    });
  });

  it("a replay loads ahead, but keeps room for intrabars before it", () => {
    const span = { start: NOW - 90 * DAY, replay: NOW - 60 * DAY, barMs: HOUR };
    const intrabars = planRequest(req("X:A", "1", true), span, NOW);
    // 50 chart bars = 3000 minutes, but at most half a request.
    expect(intrabars).toMatchObject({ to: NOW - 60 * DAY + 2500 * 60_000, limit: 5000 });
    // Days: to the present.
    expect(planRequest(req("X:A", "1D"), span, NOW).to).toBeUndefined();
    // The bars that are still hidden do not use up `calc_bars_count`.
    const few = { ...req("X:A", "60"), calcBarsCount: 10 };
    expect(planRequest(few, span, NOW).limit).toBe(11 + 1000);
  });

  it("loads again only when that helps", () => {
    const r = req("X:A", "1", true);
    const at = (replay: number, start = NOW - 90 * DAY) => ({
      start,
      replay,
      barMs: HOUR,
    });
    const t = NOW - 60 * DAY;
    const plan = planRequest(r, at(t), NOW);
    const loaded = { ...plan, start: plan.to! - 5000 * 60_000, got: 5000 };
    expect(requestOutdated(r, loaded, at(t), NOW)).toBe(false);
    expect(requestOutdated(r, loaded, at(t + 5 * HOUR), NOW)).toBe(false);
    // The replay reaches the loaded end, or jumped back.
    expect(requestOutdated(r, loaded, at(t + 40 * HOUR), NOW)).toBe(true);
    expect(requestOutdated(r, loaded, at(t - HOUR), NOW)).toBe(true);
    // The replay is over: up to the present again.
    expect(requestOutdated(r, loaded, { start: NOW - 90 * DAY }, NOW)).toBe(true);
    // The provider has nothing older.
    const short = { ...loaded, got: 10, start: t - DAY };
    expect(requestOutdated(r, short, at(t - HOUR), NOW)).toBe(false);
  });

  it("the last bar forms until its timeframe has passed", () => {
    expect(lastIsForming(days(3, 100), "1D", NOW)).toBe(true);
    expect(lastIsForming(days(3, 99), "1D", NOW)).toBe(false);
    expect(lastIsForming(new Float64Array(), "1D", NOW)).toBe(false);
  });
});

describe("RequestFeed", () => {
  let chart: FakeChart;
  let fetches: Fetch[];
  let listeners: Map<string, StreamListener>;
  let unsubscribed: string[];
  let start: number | undefined;
  let end: number | undefined;
  let changes: number;
  let feed: RequestFeed;

  beforeEach(() => {
    vi.useFakeTimers();
    chart = new FakeChart();
    fetches = [];
    listeners = new Map();
    unsubscribed = [];
    start = NOW - 10 * DAY;
    end = undefined;
    changes = 0;
    feed = new RequestFeed({
      fetchBars: (q) =>
        new Promise((resolve, reject) => fetches.push({ q, resolve, reject })),
      subscribe: (s, tf, l) => {
        listeners.set(`${s}|${tf}`, l);
        return () => unsubscribed.push(`${s}|${tf}`);
      },
      chartSpan: () => ({ start, end }),
      onChange: () => changes++,
      now: () => NOW,
    });
    feed.reset(chart);
  });
  afterEach(() => {
    feed.dispose();
    vi.useRealTimers();
  });

  it("loads pending series once and pushes them with the forming flag", async () => {
    chart.wanted = [req("X:A", "1D")];
    feed.poll();
    feed.poll();
    expect(fetches).toHaveLength(1);
    expect(fetches[0]!.q).toMatchObject({ symbol: "X:A", timeframe: "1D", limit: 510 });
    expect(feed.busy).toBe(true);
    fetches[0]!.resolve(days(510, 100));
    await flush();
    expect(chart.data.get("X:A|1D")?.forming).toBe(true);
    expect(chart.pendingRequests()).toEqual([]);
    expect(changes).toBe(1);
    feed.poll();
    expect(fetches).toHaveLength(1);
  });

  it("keeps requested series live and unsubscribes gone ones", async () => {
    chart.wanted = [req("X:A", "1D")];
    feed.poll();
    const l = listeners.get("X:A|1D")!;
    const bar = { time: 100 * DAY, open: 1, high: 2, low: 1, close: 2, volume: 1 };
    // before the history is in, the chart drops updates
    l({ type: "bar", symbol: "X:A", timeframe: "1D", bar, closed: false });
    expect(chart.updates).toHaveLength(0);
    fetches[0]!.resolve(days(3, 100));
    await flush();
    l({ type: "bar", symbol: "X:A", timeframe: "D", bar, closed: false });
    l({ type: "bar", symbol: "X:A", timeframe: "60", bar, closed: false });
    expect(chart.updates).toEqual([
      { key: "X:A|1D", t: 100 * DAY, c: 2, confirmed: false },
    ]);
    // lagged: load again
    l({ type: "lagged" });
    expect(fetches).toHaveLength(2);
    chart.wanted = [];
    feed.poll();
    expect(unsubscribed).toEqual(["X:A|1D"]);
  });

  it("client errors become script errors, other failures retry with backoff", async () => {
    chart.wanted = [req("X:NOPE", "1D"), req("X:FLAKY", "60", true)];
    feed.poll();
    expect(fetches).toHaveLength(2);
    fetches[0]!.reject(new ApiError(404, "unknown_symbol", "Unknown symbol"));
    fetches[1]!.reject(new TypeError("network"));
    await flush();
    expect(chart.errors.get("X:NOPE|1D")).toMatch(/^cannot load X:NOPE \(1D\): /);
    feed.poll();
    expect(fetches).toHaveLength(2); // waiting for the retry
    vi.advanceTimersByTime(1000);
    expect(fetches).toHaveLength(3);
    expect(fetches[2]!.q.symbol).toBe("X:FLAKY");
  });

  it("reloads series that do not reach back after older chart bars", async () => {
    chart.wanted = [req("X:A", "1D"), req("X:SHORT", "1D")];
    feed.poll();
    fetches[0]!.resolve(days(510, 100));
    fetches[1]!.resolve(days(20, 100)); // fewer than asked: no more history
    await flush();
    start = NOW - 50 * DAY; // still covered by the warm-up
    feed.extendHistory();
    expect(fetches).toHaveLength(2);
    start = NOW - 2000 * DAY;
    feed.extendHistory();
    expect(fetches).toHaveLength(3);
    expect(fetches[2]!.q).toMatchObject({ symbol: "X:A", limit: 2500 });
  });

  it("a window's series ends with it and takes live bars only at the present", async () => {
    chart.wanted = [req("X:A", "1D")];
    end = NOW - 40 * DAY;
    start = NOW - 50 * DAY;
    feed.poll();
    expect(fetches[0]!.q.to).toBe(end);
    fetches[0]!.resolve(days(510, 60));
    await flush();
    const bar = { time: 100 * DAY, open: 1, high: 2, low: 1, close: 2, volume: 1 };
    const live = () =>
      listeners.get("X:A|1D")!({
        type: "bar",
        symbol: "X:A",
        timeframe: "1D",
        bar,
        closed: false,
      });
    live();
    expect(chart.updates).toHaveLength(0);
    end = undefined; // paged forward to the present
    feed.extendHistory();
    expect(fetches).toHaveLength(2);
    expect(fetches[1]!.q.to).toBeUndefined();
    fetches[1]!.resolve(days(550, 100));
    await flush();
    live();
    expect(chart.updates).toHaveLength(1);
  });

  it("loads again when the chart moved on during a load", async () => {
    chart.wanted = [req("X:A", "1D")];
    end = NOW - 40 * DAY;
    feed.poll();
    end = undefined;
    feed.extendHistory();
    expect(fetches).toHaveLength(1);
    fetches[0]!.resolve(days(510, 60));
    await flush();
    expect(fetches).toHaveLength(2);
    expect(fetches[1]!.q.to).toBeUndefined();
    fetches[1]!.resolve(days(510, 100));
    await flush();
    expect(fetches).toHaveLength(2);
  });

  it("reset drops loads in flight and subscriptions", async () => {
    chart.wanted = [req("X:A", "1D")];
    feed.poll();
    const f = fetches[0]!;
    feed.reset(chart);
    expect(f.q.signal.aborted).toBe(true);
    expect(unsubscribed).toEqual(["X:A|1D"]);
    f.resolve(days(3));
    await flush();
    expect(chart.data.size).toBe(0);
  });
});
