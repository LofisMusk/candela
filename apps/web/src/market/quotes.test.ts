import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "../api/errors";

const getBars = vi.fn();
const resolveSymbol = vi.fn();
vi.mock("./api", () => ({ getBars, resolveSymbol }));
vi.mock("./stream", () => ({ marketStream: { subscribe: () => () => undefined } }));

const { applyDailyBar, change, quotes, seedFromBars, watchQuote } =
  await import("./quotes");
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

describe("watchQuote", () => {
  const busy = (after?: number) =>
    new ApiError(503, "provider_rate_limited", "Rate limit reached", [], after);
  const bars = { bars: [bar(0, 90, 100), bar(DAY, 100, 104)] };

  beforeEach(() => {
    vi.useFakeTimers();
    getBars.mockReset();
    resolveSymbol.mockReset().mockReturnValue(new Promise(() => undefined));
  });
  afterEach(() => vi.useRealTimers());

  it("asks again when the provider was busy, not before it wants to be asked", async () => {
    getBars.mockRejectedValueOnce(busy(5)).mockResolvedValueOnce(bars);
    const stop = watchQuote("BUSY");
    await vi.advanceTimersByTimeAsync(4900);
    expect(getBars).toHaveBeenCalledTimes(1);
    expect(quotes["BUSY"]!.error).toBe("Rate limit reached");
    await vi.advanceTimersByTimeAsync(200);
    expect(quotes["BUSY"]!.error).toBeUndefined();
    expect(change(quotes["BUSY"])).toEqual({ abs: 4, pct: 4 });
    stop();
  });

  it("asks again for the name as well", async () => {
    getBars.mockResolvedValue(bars);
    resolveSymbol
      .mockReset()
      .mockRejectedValueOnce(busy())
      .mockResolvedValueOnce({
        source: "YAHOO:N",
        realtime: { type: "none" },
        instrument: { name: "Name", tick_size: 0.01 },
      });
    const stop = watchQuote("NAMED");
    await vi.advanceTimersByTimeAsync(2100);
    expect(quotes["NAMED"]!.name).toBe("Name");
    stop();
  });

  it("does not repeat what cannot work", async () => {
    getBars.mockRejectedValue(new ApiError(404, "unknown_symbol", "Unknown symbol"));
    const stop = watchQuote("NONE");
    await vi.advanceTimersByTimeAsync(300_000);
    expect(getBars).toHaveBeenCalledTimes(1);
    expect(quotes["NONE"]!.error).toBe("Unknown symbol");
    stop();
  });

  it("stops asking when nobody watches", async () => {
    getBars.mockRejectedValue(busy());
    const stop = watchQuote("GONE");
    await vi.advanceTimersByTimeAsync(2100);
    expect(getBars).toHaveBeenCalledTimes(2);
    stop();
    await vi.advanceTimersByTimeAsync(300_000);
    expect(getBars).toHaveBeenCalledTimes(2);
  });
});
