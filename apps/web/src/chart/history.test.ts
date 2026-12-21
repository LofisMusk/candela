import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { HistoryPager, onlyBefore, type HistoryTarget } from "./history";

/** A chart stand-in: asks once per request, like `take_history_request`. */
class FakeChart implements HistoryTarget {
  first: number;
  pending = false;
  atStart = false;
  prepended: Float64Array[] = [];
  failed = 0;
  constructor(first: number) {
    this.first = first;
  }
  /** The user scrolls near the first bar. */
  wantMore() {
    if (!this.atStart) this.pending = true;
  }
  wantsHistoryBefore() {
    if (!this.pending) return undefined;
    this.pending = false;
    return this.first;
  }
  prependBars(flat: Float64Array) {
    this.prepended.push(flat);
    const n = flat.length / 6;
    if (n === 0) this.atStart = true;
    else this.first = flat[0]!;
    return n;
  }
  historyRequestFailed() {
    this.failed++;
  }
}

const bars = (...times: number[]) =>
  new Float64Array(times.flatMap((t) => [t, 1, 2, 0.5, 1.5, 10]));

/** Lets settled promises run their callbacks (timers stay frozen). */
const flush = async () => {
  for (let i = 0; i < 5; i++) await Promise.resolve();
};

interface Call {
  to: number;
  limit: number;
  signal: AbortSignal;
  resolve: (v: Float64Array) => void;
  reject: (e: unknown) => void;
}

function setup(first = 1000) {
  const calls: Call[] = [];
  const fetchOlder = vi.fn(
    (to: number, limit: number, signal: AbortSignal) =>
      new Promise<Float64Array>((resolve, reject) => {
        calls.push({ to, limit, signal, resolve, reject });
      }),
  );
  const onChange = vi.fn();
  const pager = new HistoryPager({ fetchOlder, limit: 500, onChange, retryMs: 100 });
  const chart = new FakeChart(first);
  pager.reset(chart);
  return { calls, fetchOlder, onChange, pager, chart };
}

describe("HistoryPager", () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("does nothing until the chart asks", () => {
    const { pager, fetchOlder } = setup();
    pager.poll();
    expect(fetchOlder).not.toHaveBeenCalled();
  });

  it("fetches bars before the first bar and prepends them", async () => {
    const { pager, chart, calls, onChange } = setup(1000);
    chart.wantMore();
    pager.poll();
    expect(calls).toHaveLength(1);
    expect(calls[0]!.to).toBe(999);
    expect(calls[0]!.limit).toBe(500);
    expect(pager.busy).toBe(true);
    calls[0]!.resolve(bars(800, 900));
    await vi.runAllTimersAsync();
    expect(chart.prepended).toHaveLength(1);
    expect(chart.first).toBe(800);
    expect(pager.busy).toBe(false);
    expect(onChange).toHaveBeenCalledTimes(1);
  });

  it("keeps one request at a time", () => {
    const { pager, chart, calls } = setup();
    chart.wantMore();
    pager.poll();
    chart.wantMore(); // a misbehaving chart asking again while in flight
    pager.poll();
    pager.poll();
    expect(calls).toHaveLength(1);
  });

  it("stops at the start of history", async () => {
    const { pager, chart, calls } = setup();
    chart.wantMore();
    pager.poll();
    calls[0]!.resolve(new Float64Array());
    await vi.runAllTimersAsync();
    expect(pager.done).toBe(true);
    expect(chart.atStart).toBe(true);
    chart.wantMore();
    pager.poll();
    expect(calls).toHaveLength(1);
  });

  it("drops bars at or after the requested time", async () => {
    const { pager, chart, calls } = setup(1000);
    chart.wantMore();
    pager.poll();
    calls[0]!.resolve(bars(900, 1000));
    await vi.runAllTimersAsync();
    expect(Array.from(chart.prepended[0]!.filter((_, i) => i % 6 === 0))).toEqual([900]);
  });

  it("treats a page of duplicates as the start of history", async () => {
    const { pager, chart, calls } = setup(1000);
    chart.wantMore();
    pager.poll();
    calls[0]!.resolve(bars(1000));
    await vi.runAllTimersAsync();
    expect(pager.done).toBe(true);
  });

  it("reports failures after a growing delay", async () => {
    const { pager, chart, calls } = setup();
    chart.wantMore();
    pager.poll();
    calls[0]!.reject(new Error("502"));
    await flush();
    expect(chart.failed).toBe(0);
    vi.advanceTimersByTime(99);
    expect(chart.failed).toBe(0);
    vi.advanceTimersByTime(1);
    expect(chart.failed).toBe(1);

    chart.wantMore(); // the chart asks again
    pager.poll();
    calls[1]!.reject(new Error("502"));
    await flush();
    vi.advanceTimersByTime(199);
    expect(chart.failed).toBe(1);
    vi.advanceTimersByTime(1);
    expect(chart.failed).toBe(2);
  });

  it("aborts on reset and ignores the late answer", async () => {
    const { pager, chart, calls } = setup(1000);
    chart.wantMore();
    pager.poll();
    const signal = calls[0]!.signal;
    const next = new FakeChart(5000);
    pager.reset(next); // symbol or timeframe changed
    expect(signal.aborted).toBe(true);
    calls[0]!.resolve(bars(900));
    await vi.runAllTimersAsync();
    expect(chart.prepended).toHaveLength(0);
    expect(next.prepended).toHaveLength(0);

    next.wantMore();
    pager.poll();
    expect(calls).toHaveLength(2);
    expect(calls[1]!.to).toBe(4999);
  });

  it("drops a pending retry on reset", async () => {
    const { pager, chart, calls } = setup();
    chart.wantMore();
    pager.poll();
    calls[0]!.reject(new Error("offline"));
    await flush();
    pager.reset();
    vi.advanceTimersByTime(60_000);
    expect(chart.failed).toBe(0);
  });
});

describe("HistoryPager permanent failures", () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("stops paging and reports the error until the next reset", async () => {
    const calls: Call[] = [];
    const fetchOlder = vi.fn(
      (to: number, limit: number, signal: AbortSignal) =>
        new Promise<Float64Array>((resolve, reject) => {
          calls.push({ to, limit, signal, resolve, reject });
        }),
    );
    const errors: unknown[] = [];
    const budget = new Error("budget");
    const pager = new HistoryPager({
      fetchOlder,
      retryMs: 100,
      isPermanent: (e) => e === budget,
      onError: (e) => errors.push(e),
    });
    const chart = new FakeChart(1000);
    pager.reset(chart);
    chart.wantMore();
    pager.poll();
    calls[0]!.reject(budget);
    await flush();
    expect(pager.blocked).toBe(true);
    expect(errors).toEqual([budget]);
    vi.advanceTimersByTime(60_000);
    expect(chart.failed).toBe(0); // no retry

    chart.wantMore();
    pager.poll();
    expect(calls).toHaveLength(1);

    pager.reset(chart); // symbol, timeframe or reload
    expect(pager.blocked).toBe(false);
    expect(errors).toEqual([budget, undefined]);
    chart.wantMore();
    pager.poll();
    expect(calls).toHaveLength(2);
  });

  it("retries failures that are not permanent", async () => {
    const calls: Call[] = [];
    const fetchOlder = vi.fn(
      (to: number, limit: number, signal: AbortSignal) =>
        new Promise<Float64Array>((resolve, reject) => {
          calls.push({ to, limit, signal, resolve, reject });
        }),
    );
    const onError = vi.fn();
    const pager = new HistoryPager({
      fetchOlder,
      retryMs: 100,
      isPermanent: () => false,
      onError,
    });
    const chart = new FakeChart(1000);
    pager.reset(chart);
    chart.wantMore();
    pager.poll();
    calls[0]!.reject(new Error("502"));
    await flush();
    vi.advanceTimersByTime(100);
    expect(chart.failed).toBe(1);
    expect(onError).not.toHaveBeenCalled();
  });
});

describe("onlyBefore", () => {
  it("keeps the array when every bar is older", () => {
    const b = bars(1, 2);
    expect(onlyBefore(b, 3)).toBe(b);
  });
  it("cuts at the first bar that is not older", () => {
    expect(onlyBefore(bars(1, 2, 3), 2).length).toBe(6);
  });
});
