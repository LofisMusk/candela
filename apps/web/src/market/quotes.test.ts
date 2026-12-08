import { describe, expect, it, vi } from "vitest";

// quotes.ts pulls in the API client and the stream; only the pure helpers are tested.
vi.mock("./api", () => ({}));
vi.mock("./stream", () => ({ marketStream: {} }));

const { applyDailyBar, change, seedFromBars } = await import("./quotes");
import type { Quote } from "./quotes";

const bar = (time: number, open: number, close: number) => ({
  time,
  open,
  high: Math.max(open, close) + 1,
  low: Math.min(open, close) - 1,
  close,
  volume: 10,
});

const DAY = 86_400_000;

describe("quotes", () => {
  it("seeds last and previous close from the last two daily bars", () => {
    const q: Quote = { symbol: "X", decimals: 2 };
    seedFromBars(q, [bar(0, 90, 100), bar(DAY, 100, 104)]);
    expect(q.prevClose).toBe(100);
    expect(q.last).toBe(104);
    expect(q.dayTime).toBe(DAY);
    expect(change(q)).toEqual({ abs: 4, pct: 4 });
  });

  it("updates the forming bar and rolls the close when a new day starts", () => {
    const q: Quote = { symbol: "X", decimals: 2 };
    seedFromBars(q, [bar(0, 90, 100), bar(DAY, 100, 104)]);
    applyDailyBar(q, bar(DAY, 100, 106));
    expect(q.prevClose).toBe(100);
    expect(q.last).toBe(106);
    applyDailyBar(q, bar(2 * DAY, 106, 105));
    expect(q.prevClose).toBe(106);
    expect(q.last).toBe(105);
  });

  it("ignores late updates of older bars", () => {
    const q: Quote = { symbol: "X", decimals: 2 };
    seedFromBars(q, [bar(0, 90, 100), bar(DAY, 100, 104)]);
    applyDailyBar(q, bar(0, 90, 99));
    expect(q.last).toBe(104);
    expect(q.prevClose).toBe(100);
  });

  it("has no change without a previous close", () => {
    expect(change({ symbol: "X", decimals: 2, last: 5 })).toBeUndefined();
    expect(change(undefined)).toBeUndefined();
  });
});
