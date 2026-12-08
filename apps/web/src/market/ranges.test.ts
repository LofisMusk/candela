import { describe, expect, it } from "vitest";
import { TIMEFRAMES } from "./format";
import { RANGES, findRange } from "./ranges";

const NOW = Date.UTC(2026, 11, 8, 15, 30); // 2026-12-08 15:30 UTC
const MINUTES: Record<string, number> = {
  "1": 1,
  "5": 5,
  "60": 60,
  "240": 240,
  "1D": 1440,
  "1W": 10_080,
};

describe("chart ranges", () => {
  it("uses timeframes the toolbar offers", () => {
    for (const r of RANGES) expect(TIMEFRAMES).toContain(r.timeframe);
  });

  it("starts each range where expected", () => {
    expect(findRange("1D")!.since(NOW)).toBe(NOW - 86_400_000);
    expect(findRange("1M")!.since(NOW)).toBe(Date.UTC(2026, 10, 8, 15, 30));
    expect(findRange("YTD")!.since(NOW)).toBe(Date.UTC(2026, 0, 1));
    expect(findRange("1Y")!.since(NOW)).toBe(Date.UTC(2025, 11, 8, 15, 30));
    expect(findRange("5Y")!.since(NOW)).toBe(Date.UTC(2021, 11, 8, 15, 30));
    expect(findRange("All")!.since(NOW)).toBeNull();
  });

  it("fits every range into one history request", () => {
    for (const r of RANGES) {
      const since = r.since(NOW);
      if (since === null) continue;
      const bars = (NOW - since) / 60_000 / MINUTES[r.timeframe]!;
      expect(bars, r.label).toBeLessThanOrEqual(2000);
    }
  });
});
