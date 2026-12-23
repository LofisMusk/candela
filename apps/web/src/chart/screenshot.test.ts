import { describe, expect, it, vi } from "vitest";

vi.mock("../state/workspace", () => ({ symbol: () => "", timeframe: () => "" }));
vi.mock("./title", () => ({ chartTitle: () => "" }));

import { ellipsize, screenshotName, screenshotTime } from "./screenshot";

const NOW = Date.UTC(2026, 11, 22, 18, 44, 59);

describe("screenshots", () => {
  it("names files after the symbol, timeframe and time", () => {
    expect(screenshotName("BTCUSDT", "60", NOW)).toBe("BTCUSDT_1h_2026-12-22_18-44.png");
    expect(screenshotName("NQ=F", "1D", NOW)).toBe("NQ-F_D_2026-12-22_18-44.png");
    expect(screenshotName("BTC/USD", "1D", NOW)).not.toContain("/");
  });

  it("writes the time in UTC", () => {
    expect(screenshotTime(NOW)).toBe("22.12.2026 18:44 UTC");
  });

  it("shortens long titles only", () => {
    expect(ellipsize("BTCUSDT · 1h", () => true)).toBe("BTCUSDT · 1h");
    expect(ellipsize("BTCUSDT · 1h", (t) => t.length <= 8)).toBe("BTCUSDT…");
    expect(ellipsize("BTC", () => false)).toBe("");
  });
});
