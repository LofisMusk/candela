import { describe, expect, it } from "vitest";
import { dayStart, journalQuery, splitLabels, validateEntry } from "./api";

describe("journalQuery", () => {
  it("maps filters to the server's query", () => {
    const q = new URLSearchParams(
      journalQuery({ accountId: "a1", symbol: " binance:btcusdt ", tag: "Breakout" }, 50),
    );
    expect(q.get("account_id")).toBe("a1");
    expect(q.get("symbol")).toBe("BINANCE:BTCUSDT");
    expect(q.get("tag")).toBe("breakout");
    expect(q.get("limit")).toBe("50");
    expect(q.get("offset")).toBe("50");
    expect(q.has("from")).toBe(false);
  });

  it("makes the `to` date inclusive (next local midnight)", () => {
    const q = new URLSearchParams(journalQuery({ from: "2026-12-01", to: "2026-12-10" }));
    expect(Number(q.get("from"))).toBe(new Date(2026, 11, 1).getTime());
    expect(Number(q.get("to"))).toBe(new Date(2026, 11, 11).getTime());
    expect(dayStart("12/01/2026")).toBeUndefined();
  });
});

describe("labels", () => {
  it("splits, trims and de-duplicates", () => {
    expect(splitLabels("Breakout, btc,,BTC ,  ")).toEqual(["Breakout", "btc"]);
    expect(splitLabels("Breakout, BTC", true)).toEqual(["breakout", "btc"]);
  });
});

describe("validateEntry", () => {
  it("checks the server's limits", () => {
    expect(validateEntry({ title: "  " })).toEqual({ title: "1–200 characters" });
    expect(validateEntry({ title: "ok", tags: ["a".repeat(41)] }).tags).toBe(
      "Each at most 40 characters",
    );
    expect(
      validateEntry({
        title: "ok",
        mistakes: Array.from({ length: 21 }, (_, i) => `m${i}`),
      }).mistakes,
    ).toBe("At most 20");
    expect(validateEntry({ title: "ok", notes: "x".repeat(50_001) }).notes).toBeDefined();
    expect(validateEntry({ title: "ok", setup: "Bull flag", rating: 4 })).toEqual({});
  });
});
