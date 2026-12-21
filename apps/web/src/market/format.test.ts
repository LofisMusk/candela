import { describe, expect, it } from "vitest";
import {
  decimalsForTick,
  formatChange,
  formatPercent,
  formatPrice,
  formatVolume,
  parseTimeframe,
  providerSectionStart,
  splitSymbol,
  symbolExchange,
  symbolSource,
  symbolVenue,
  timeframeLabel,
} from "./format";

describe("timeframeLabel", () => {
  it.each([
    ["1", "1m"],
    ["15", "15m"],
    ["60", "1h"],
    ["240", "4h"],
    ["1D", "D"],
    ["3D", "3D"],
    ["1W", "W"],
    ["1M", "M"],
    ["30S", "30s"],
  ])("%s → %s", (tf, label) => expect(timeframeLabel(tf)).toBe(label));
});

describe("parseTimeframe", () => {
  it.each([
    ["5", "5"],
    ["1h", "60"],
    ["4H", "240"],
    ["d", "1D"],
    ["2w", "2W"],
    ["30s", "30S"],
    ["1M", "1M"],
    [" 15 ", "15"],
  ])("%s → %s", (input, tf) => expect(parseTimeframe(input)).toBe(tf));

  it.each(["", "x", "0", "25h", "90s", "1.5h", "h1"])("rejects %j", (input) =>
    expect(parseTimeframe(input)).toBeNull(),
  );
});

describe("splitSymbol", () => {
  it("splits provider and ticker", () => {
    expect(splitSymbol("BINANCE:BTCUSDT.P")).toEqual({
      provider: "BINANCE",
      ticker: "BTCUSDT.P",
    });
    expect(splitSymbol("AAPL")).toEqual({ provider: "", ticker: "AAPL" });
  });
});

describe("symbol display", () => {
  it("names the provider of provider symbols only", () => {
    expect(symbolSource("YAHOO:NQ=F")).toBe("Yahoo");
    expect(symbolSource("DATABENTO:NQ.c.0")).toBe("Databento");
    expect(symbolSource("CME:NQ1!")).toBeUndefined();
    expect(symbolSource("NASDAQ:AAPL")).toBeUndefined();
  });

  it("shows the exchange", () => {
    expect(symbolExchange("CME:NQ1!", "ignored")).toBe("CME");
    expect(symbolExchange("NYSE:BRK.B")).toBe("NYSE");
    expect(symbolExchange("YAHOO:AAPL", "NASDAQ")).toBe("NASDAQ");
    expect(symbolExchange("BINANCE:BTCUSDT")).toBe("Binance");
  });

  it("names the exchange and the provider once each", () => {
    expect(symbolVenue("YAHOO:AAPL", "NASDAQ")).toEqual(["NASDAQ", "Yahoo"]);
    expect(symbolVenue("BINANCE:BTCUSDT", "BINANCE")).toEqual(["BINANCE"]);
    expect(symbolVenue("BINANCE:BTCUSDT")).toEqual(["Binance"]);
    expect(symbolVenue("CME:NQ1!", "CME")).toEqual(["CME"]);
  });

  it("finds where provider symbols start in search results", () => {
    expect(
      providerSectionStart(["CME:NQ1!", "NASDAQ:AAPL", "YAHOO:NQ=F", "DATABENTO:NQ.c.0"]),
    ).toBe(2);
    expect(providerSectionStart(["YAHOO:NQ=F", "BINANCE:BTC"])).toBe(-1);
    expect(providerSectionStart(["CME:NQ1!"])).toBe(-1);
    expect(providerSectionStart([])).toBe(-1);
  });
});

describe("decimalsForTick", () => {
  it.each([
    [0.01, 2],
    [0.00001, 5],
    [0.25, 2],
    [1, 0],
    [0.1, 1],
  ])("%s → %s", (tick, d) => expect(decimalsForTick(tick)).toBe(d));

  it("falls back to 2", () => {
    expect(decimalsForTick(undefined)).toBe(2);
    expect(decimalsForTick(0)).toBe(2);
  });
});

describe("number formatting", () => {
  it("groups with thin spaces and uses a real minus", () => {
    expect(formatPrice(97412.3, 2)).toBe("97 412.30");
    expect(formatPrice(-1234.5, 1)).toBe("−1 234.5");
  });

  it("signs changes and percents", () => {
    expect(formatChange(1.5, 2)).toBe("+1.50");
    expect(formatChange(-0.5, 2)).toBe("−0.50");
    expect(formatChange(0, 2)).toBe("0.00");
    expect(formatPercent(1.294)).toBe("+1.29%");
    expect(formatPercent(-0.5)).toBe("−0.50%");
  });

  it("compacts volume", () => {
    expect(formatVolume(950)).toBe("950");
    expect(formatVolume(17_260)).toBe("17.26K");
    expect(formatVolume(5_600_000)).toBe("5.6M");
    expect(formatVolume(2_000_000_000)).toBe("2B");
  });
});
