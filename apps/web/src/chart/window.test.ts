import { describe, expect, it, vi } from "vitest";
import { NewerPager, SeriesCache, covers, planLoad } from "./window";

const MIN = 60_000;
const DAY = 1440 * MIN;
const flat = (...times: number[]) =>
  new Float64Array(times.flatMap((t) => [t, 1, 2, 0.5, 1.5, 10]));
const settle = () => new Promise((r) => setTimeout(r, 0));

describe("planLoad", () => {
  const now = Date.UTC(2026, 11, 22);

  it("loads the latest bars near the present and a window further back", () => {
    expect(planLoad(undefined, "5", now)).toEqual({ window: false });
    expect(planLoad(now - 100 * 5 * MIN, "5", now)).toEqual({ window: false });
    const t = Date.UTC(2020, 8, 5);
    expect(planLoad(t, "5", now)).toEqual({ to: t + 500 * 5 * MIN, window: true });
    // The same date is close on a weekly chart.
    expect(planLoad(t, "1W", now)).toEqual({ window: false });
  });
});

describe("covers", () => {
  it("needs bars before the target", () => {
    const bars = flat(...Array.from({ length: 400 }, (_, i) => i * DAY));
    expect(covers(bars, undefined)).toBe(true);
    expect(covers(bars, 300 * DAY)).toBe(true);
    expect(covers(bars, 10 * DAY)).toBe(false);
    expect(covers(flat(1), undefined)).toBe(false);
  });
});

describe("NewerPager", () => {
  function setup(pages: Float64Array[], now: number, last: number) {
    let wants: number | undefined = last;
    const chart = {
      wantsHistoryAfter: vi.fn(() => {
        const w = wants;
        wants = undefined;
        return w;
      }),
      appendBars: vi.fn((f: Float64Array) => f.length / 6),
      newerRequestFailed: vi.fn(() => {
        wants = last;
      }),
    };
    const ranges: [number, number][] = [];
    const fetchRange = vi.fn((from: number, to: number) => {
      ranges.push([from, to]);
      const p = pages.shift();
      return p ? Promise.resolve(p) : Promise.reject(new Error("offline"));
    });
    const onReaching = vi.fn();
    const onPage = vi.fn();
    const pager = new NewerPager({
      fetchRange,
      now: () => now,
      onReaching,
      onPage,
      retryMs: 0,
    });
    pager.start(chart, "1");
    return { pager, chart, ranges, onReaching, onPage };
  }

  it("adds a page and stays in the window", async () => {
    const s = setup([flat(0, MIN, 2 * MIN)], 100 * DAY, 0);
    s.pager.poll();
    s.pager.poll(); // one request at a time
    await settle();
    expect(s.ranges).toEqual([[0, 1000 * MIN]]);
    expect(s.chart.appendBars).toHaveBeenCalledWith(expect.anything(), false);
    expect(s.onReaching).not.toHaveBeenCalled();
  });

  it("skips spans without trading", async () => {
    const s = setup([flat(0), flat(4000 * MIN)], 100 * DAY, 0);
    s.pager.poll();
    await settle();
    expect(s.ranges).toEqual([
      [0, 1000 * MIN],
      [1000 * MIN, 5000 * MIN],
    ]);
    expect(s.chart.appendBars).toHaveBeenCalledTimes(1);
  });

  it("reaches the present, then stops asking", async () => {
    const now = 10 * MIN + 5;
    const s = setup([flat(0, 10 * MIN)], now, 0);
    s.pager.poll();
    expect(s.onReaching).toHaveBeenCalledTimes(1);
    await settle();
    expect(s.ranges).toEqual([[0, now + 1]]);
    expect(s.chart.appendBars).toHaveBeenCalledWith(expect.anything(), true);
    expect(s.onPage).toHaveBeenCalledWith(expect.anything(), true);
    s.chart.wantsHistoryAfter.mockClear();
    s.pager.poll();
    expect(s.chart.wantsHistoryAfter).not.toHaveBeenCalled();
  });

  it("asks again after a failure, and drops answers after stop", async () => {
    const s = setup([], 100 * DAY, 0);
    s.pager.poll();
    await settle();
    await settle();
    expect(s.chart.newerRequestFailed).toHaveBeenCalled();
    const t = setup([flat(0, MIN)], 100 * DAY, 0);
    t.pager.poll();
    t.pager.stop();
    await settle();
    expect(t.chart.appendBars).not.toHaveBeenCalled();
    s.pager.stop();
  });
});

describe("SeriesCache", () => {
  it("keeps the most recently stored series", () => {
    const c = new SeriesCache(2);
    c.set("A", "1", flat(1));
    c.set("B", "1", flat(2));
    c.set("A", "1", flat(3));
    c.set("C", "1", flat(4));
    expect(c.get("B", "1")).toBeUndefined();
    expect(c.get("A", "1")?.[0]).toBe(3);
  });
});
