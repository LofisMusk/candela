import { describe, expect, it } from "vitest";
import { ApiError } from "../api/errors";
import type { DataRequest } from "../pine/types";
import { CACHE_MS, RequestDataCache } from "./requestData";

const DAY = 86_400_000;
const req = (symbol: string): DataRequest => ({
  symbol,
  timeframe: "1D",
  lower: false,
  calcBarsCount: null,
});

describe("RequestDataCache", () => {
  it("loads, caches and reports client errors as series errors", async () => {
    let now = 10 * DAY + 1;
    const calls: string[] = [];
    const cache = new RequestDataCache(
      async (q) => {
        calls.push(`${q.symbol}:${q.limit}`);
        if (q.symbol === "X:NOPE")
          throw new ApiError(404, "unknown_symbol", "Unknown symbol");
        if (q.symbol === "X:DOWN") throw new TypeError("network");
        return new Float64Array([9 * DAY, 1, 1, 1, 2, 1, 10 * DAY, 1, 1, 1, 3, 1]);
      },
      () => now,
    );
    const out = await cache.load([req("X:A"), req("X:NOPE")], 8 * DAY);
    expect(out[0]).toEqual({
      symbol: "X:A",
      timeframe: "1D",
      bars: [9 * DAY, 1, 1, 1, 2, 1, 10 * DAY, 1, 1, 1, 3, 1],
      lastForming: true,
    });
    expect(out[1]!.error).toMatch(/^cannot load X:NOPE \(1D\)/);
    expect(calls).toEqual(["X:A:503", "X:NOPE:503"]);
    await cache.load([req("X:A")], 8 * DAY);
    expect(calls).toHaveLength(2);
    // a longer chart needs more bars
    await cache.load([req("X:A")], 2 * DAY);
    expect(calls.at(-1)).toBe("X:A:509");
    now += CACHE_MS + 1;
    await cache.load([req("X:A")], 2 * DAY);
    expect(calls).toHaveLength(4);
    await expect(cache.load([req("X:DOWN")], 2 * DAY)).rejects.toThrow("network");
  });
});
