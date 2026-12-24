import { describe, expect, it } from "vitest";
import {
  MAX_SUGGESTED,
  emptyLists,
  highlight,
  isExact,
  restOf,
  suggest,
  withCodes,
  type Popular,
  type Row,
} from "./suggest";

const popular = (
  symbol: string,
  code: string,
  name: string,
  keywords: string[] = [],
): Popular => ({ symbol, code, name, keywords, kind: "stock", exchange: "" });
const row = (symbol: string, name = ""): Row => ({
  symbol,
  name,
  kind: "stock",
  exchange: "",
});
const symbols = (rows: readonly Row[]) => rows.map((r) => r.symbol);

const LIST = [
  popular("CME:NQ1!", "NQ", "E-mini Nasdaq-100 Futures", ["US100"]),
  popular("CME:ES1!", "ES", "E-mini S&P 500 Futures", ["SP500"]),
  popular("BINANCE:BTCUSDT", "BTC", "Bitcoin / USDT"),
  popular("NASDAQ:NVDA", "NVDA", "NVIDIA Corporation"),
  popular("COMEX:GC1!", "GC", "Gold Futures"),
  popular("NYMEX:CL1!", "CL", "Crude Oil (WTI) Futures"),
  popular("YAHOO:EURUSD=X", "EURUSD", "EUR/USD", ["EURO"]),
  popular("NASDAQ:QQQ", "QQQ", "Invesco QQQ Trust", ["NASDAQ 100"]),
  popular("NASDAQ:META", "META", "Meta Platforms, Inc."),
  popular("NYSE:MCD", "MCD", "McDonald's Corporation"),
  popular("NASDAQ:NFLX", "NFLX", "Netflix, Inc."),
  popular("NYSE:F", "F", "Ford Motor Company"),
];
const find = (q: string, recents: Row[] = []) =>
  symbols(suggest(q, withCodes(recents, LIST), LIST));

describe("suggest", () => {
  it("finds popular symbols by the start of the ticker, then of a word of the name", () => {
    expect(find("n")).toEqual(["CME:NQ1!", "NASDAQ:NVDA", "NASDAQ:NFLX", "NASDAQ:QQQ"]);
    expect(find("NAS")).toEqual(["CME:NQ1!", "NASDAQ:QQQ"]);
    expect(find("GOLD")).toEqual(["COMEX:GC1!"]);
    expect(find("BIT")).toEqual(["BINANCE:BTCUSDT"]);
    expect(find("OIL")).toEqual(["NYMEX:CL1!"]);
    // Not in the middle of a word.
    expect(find("IDIA")).toEqual([]);
  });

  it("puts what is typed in full first", () => {
    expect(find("F")).toEqual(["NYSE:F"]);
    expect(find("NQ1!")).toEqual(["CME:NQ1!"]);
    expect(find("cme:nq1!")).toEqual(["CME:NQ1!"]);
    expect(find("BTC")[0]).toBe("BINANCE:BTCUSDT");
    expect(find("F", [row("NASDAQ:FOO", "Foo")])).toEqual(["NYSE:F", "NASDAQ:FOO"]);
  });

  it("does not match the words that every name has", () => {
    expect(find("FUT")).toEqual([]);
    expect(find("CORP")).toEqual([]);
    expect(find("E")).toEqual(["CME:ES1!", "YAHOO:EURUSD=X"]);
    // Several words may contain them.
    expect(find("nasdaq-100 fut")).toEqual(["CME:NQ1!"]);
  });

  it("does not care about punctuation", () => {
    expect(find("MCDONALDS")).toEqual(["NYSE:MCD"]);
    expect(find("S&P")).toEqual(["CME:ES1!"]);
    expect(find("EUR/USD")).toEqual(["YAHOO:EURUSD=X"]);
    expect(find("&")).toEqual([]);
    expect(find("  ")).toEqual([]);
  });

  it("ranks recent symbols above popular ones, newest first, each once", () => {
    const recents = [row("NASDAQ:NVDA", "NVIDIA"), row("NYSE:NU", "Nu Holdings")];
    expect(find("N", recents)).toEqual([
      "NASDAQ:NVDA",
      "NYSE:NU",
      "CME:NQ1!",
      "NASDAQ:NFLX",
      "NASDAQ:QQQ",
    ]);
    // By the popular list's words too, though only the name is stored.
    expect(find("BTC", [row("BINANCE:BTCUSDT", "BTC / USDT")])).toEqual([
      "BINANCE:BTCUSDT",
    ]);
  });

  it("stays short and works without a popular list", () => {
    const many = Array.from({ length: 20 }, (_, i) => popular(`NYSE:A${i}`, `A${i}`, ""));
    expect(suggest("A", [], many)).toHaveLength(MAX_SUGGESTED);
    expect(symbols(suggest("X", [row("NYSE:XOM")], []))).toEqual(["NYSE:XOM"]);
  });
});

describe("emptyLists", () => {
  const recents = (n: number) => Array.from({ length: n }, (_, i) => row(`NYSE:A${i}`));

  it("fills up with popular symbols when few are recent", () => {
    expect(emptyLists([], LIST).popular).toHaveLength(12);
    const few = emptyLists([row("CME:NQ1!")], LIST);
    expect(symbols(few.recents)).toEqual(["CME:NQ1!"]);
    expect(symbols(few.popular)).not.toContain("CME:NQ1!");
    expect(emptyLists(recents(6), LIST).popular).toHaveLength(6);
  });

  it("shows only recent ones when there are many", () => {
    expect(emptyLists(recents(7), LIST).popular).toEqual([]);
  });
});

describe("restOf", () => {
  it("drops what is shown already and keeps the server's order", () => {
    const results = ["CME:NQ1!", "NYSE:NU", "NYSE:NU", "YAHOO:NQ=F", "DATABENTO:NQ.c.0"];
    const rest = restOf(
      suggest("N", [], LIST),
      results.map((s) => row(s)),
    );
    expect(symbols(rest.merged)).toEqual(["NYSE:NU"]);
    expect(symbols(rest.bySource)).toEqual(["YAHOO:NQ=F", "DATABENTO:NQ.c.0"]);
    expect(restOf([], [])).toEqual({ merged: [], bySource: [] });
  });
});

describe("highlight", () => {
  /** Types `q`, then the server answers: the highlight before and after. */
  const typed = (q: string, results: string[], move?: string) => {
    const suggested = suggest(q, [], LIST);
    const before = move ?? highlight(undefined, q, suggested, false);
    const { merged, bySource } = restOf(
      suggested,
      results.map((s) => row(s)),
    );
    const rows = [...suggested, ...merged, ...bySource];
    // Rows already shown keep their place.
    expect(rows.slice(0, suggested.length)).toEqual(suggested);
    return [before, highlight(before, q, rows, true)];
  };

  it("is at once on a symbol typed in full and stays there", () => {
    expect(typed("F", ["NYSE:F", "NASDAQ:FFAI"])).toEqual(["NYSE:F", "NYSE:F"]);
    expect(typed("NQ1!", ["CME:NQ1!"])).toEqual(["CME:NQ1!", "CME:NQ1!"]);
    // The server puts CME's future first; the coin is what "BTC" means here.
    const btc = "BINANCE:BTCUSDT";
    expect(typed("BTC", ["CME:BTC1!", "ARCA:BTC"])).toEqual([btc, btc]);
  });

  it("waits for the server when it may know the exact ticker", () => {
    expect(typed("MET", ["NYSE:MET", "NASDAQ:META"])).toEqual([undefined, "NYSE:MET"]);
    expect(typed("GOLD", ["NYSE:GOLD", "COMEX:GC1!"])).toEqual([undefined, "NYSE:GOLD"]);
  });

  it("then takes the first row", () => {
    expect(typed("NAS", ["NYSE:NU"])).toEqual([undefined, "CME:NQ1!"]);
    expect(typed("NAS", [])).toEqual([undefined, "CME:NQ1!"]);
    expect(typed("SOFI", ["NASDAQ:SOFI"])).toEqual([undefined, "NASDAQ:SOFI"]);
    expect(typed("ZZZZ", [])).toEqual([undefined, undefined]);
  });

  it("stays where the user moved it, even when the exact ticker arrives", () => {
    expect(typed("MET", ["NYSE:MET"], "NASDAQ:META")).toEqual([
      "NASDAQ:META",
      "NASDAQ:META",
    ]);
  });

  it("does not stay on a row that is gone", () => {
    const rows = suggest("N", [], LIST);
    expect(highlight("NYSE:F", "N", rows, true)).toBe("CME:NQ1!");
  });
});

describe("isExact", () => {
  it("reads tickers like the server", () => {
    expect(isExact(row("CME:NQ1!"), "nq")).toBe(true);
    expect(isExact(row("CME:NQ2!"), "NQ")).toBe(false);
    expect(isExact(row("CME:NQ2!"), "NQ2!")).toBe(true);
    expect(isExact(row("NYSE:BRK.B"), " brk.b ")).toBe(true);
    expect(isExact(row("NYSE:F"), "")).toBe(false);
  });
});
