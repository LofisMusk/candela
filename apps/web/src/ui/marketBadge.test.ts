import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { GLYPHS, MARKETS, badgeMarkup, marketBadge } from "./marketBadge";

const text = (symbol: string) => marketBadge(symbol)?.text;

describe("marketBadge", () => {
  it.each([
    ["500", "CME:ES1! CME:ES2! CME:MES1! YAHOO:^GSPC YAHOO:^SPX"],
    ["500", "DATABENTO:ES.c.0 DATABENTO:MES.v.1 DATABENTO:ES.n.0 DATABENTO:ESZ6"],
    ["500", "YAHOO:ES=F YAHOO:MES=F YAHOO:ESZ26.CME YAHOO:MESH27.CME"],
    ["100", "CME:NQ1! CME:MNQ1! DATABENTO:NQ.c.0 DATABENTO:MNQH7 YAHOO:NQ=F YAHOO:^NDX"],
    ["30", "CBOT:YM1! CBOT:MYM1! DATABENTO:YM.c.0 YAHOO:YM=F YAHOO:YMH27.CBT YAHOO:^DJI"],
    [
      "2K",
      "CME:RTY1! CME:M2K1! DATABENTO:M2K.c.0 DATABENTO:M2KZ6 YAHOO:M2K=F YAHOO:^RUT",
    ],
    ["225", "YAHOO:NKD=F YAHOO:^N225"],
    ["40", "YAHOO:^GDAXI"],
    ["50", "YAHOO:^STOXX50E"],
    ["200", "YAHOO:^AXJO"],
    ["2Y", "CBOT:ZT1! DATABENTO:ZTZ6 YAHOO:ZT=F"],
    ["5Y", "CBOT:ZF1! DATABENTO:ZF.c.0 YAHOO:ZF=F YAHOO:^FVX"],
    ["10Y", "CBOT:ZN1! CBOT:TN1! YAHOO:ZNH27.CBT YAHOO:TN=F YAHOO:^TNX"],
    ["30Y", "CBOT:ZB1! CBOT:UB1! DATABENTO:UB.c.0 YAHOO:ZB=F YAHOO:^TYX"],
  ])("%s: %s", (badge, symbols) => {
    for (const symbol of symbols.split(" ")) expect(text(symbol), symbol).toBe(badge);
  });

  it.each([
    [
      "stocks and funds",
      "NASDAQ:ESTC NYSE:ES YAHOO:ESTC YAHOO:ES YAHOO:NQ YAHOO:NQ.L ALPACA:NQ DATABENTO:NQ " +
        "ARCA:YMAB NASDAQ:YMAB YAHOO:YMAB DATABENTO:YMAB YAHOO:YMZ26 YAHOO:TN YAHOO:ZB.TO",
    ],
    ["a pair", "BINANCE:ES1USDT COINBASE:ES-USD BINANCE:NQ1! ALPACA:ES/USD"],
    [
      "indices without a number of their own",
      "YAHOO:^IXIC YAHOO:^VIX YAHOO:^SOX YAHOO:^NYA YAHOO:^FTSE YAHOO:^FCHI YAHOO:^NSEI " +
        "YAHOO:^BSESN YAHOO:^HSI YAHOO:^STOXX YAHOO:^IRX YAHOO:DX-Y.NYB YAHOO:^OEX",
    ],
    [
      "grains",
      "CBOT:ZC1! CBOT:ZS1! CBOT:ZW1! CBOT:ZL1! CBOT:ZM1! YAHOO:ZC=F DATABENTO:ZS.c.0",
    ],
    [
      "futures with a logo of their own",
      "COMEX:GC1! NYMEX:CL1! CME:6E1! CME:BTC1! YAHOO:MET=F DATABENTO:ETHZ6",
    ],
    [
      "what is no contract",
      "CBOT:ES1! CME:YM1! CME:ES CME:ES0! CME:ES10! CME:es1! DATABENTO:ES.x.0 DATABENTO:ESA6 " +
        "DATABENTO:ES YAHOO:ESZ6.CME YAHOO:ESZ26.CBT YAHOO:ESZ26.NYM YAHOO:GSPC YAHOO:^ES " +
        "YAHOO:=F CME: :ES1! ES1! ^GSPC",
    ],
    ["an empty symbol", ""],
  ])("keeps the letter for %s", (_, symbols) => {
    for (const symbol of symbols.split(" ")) expect(text(symbol), symbol).toBeUndefined();
  });

  it("knows the futures as the server's catalog does", () => {
    const catalog = readFileSync(
      new URL("../../../../crates/market/src/databento/catalog.rs", import.meta.url),
      "utf8",
    );
    const listed = [
      ...catalog.matchAll(/product!\(\s*"(\w+)",\s*"[^"]+",\s*"(\w+)",\s*"(\w+)"/g),
    ].map(([, root, exchange, yahoo]) => `${exchange} ${root} ${yahoo}`);
    expect(listed.length).toBeGreaterThan(30);
    for (const { futures } of MARKETS) {
      for (const root of futures?.roots ?? []) {
        if (root === "NKD") continue; // only at Yahoo
        const yahoo = futures!.exchange === "CBOT" ? "CBT" : "CME";
        expect(listed).toContain(`${futures!.exchange} ${root} ${yahoo}`);
      }
    }
  });
});

describe("the drawings", () => {
  it("means one market by one text", () => {
    const texts = MARKETS.map((m) => m.text);
    expect(new Set(texts).size).toBe(texts.length);
    const symbols = MARKETS.flatMap((m) => [
      ...(m.indices ?? []),
      ...(m.futures?.roots ?? []),
    ]);
    expect(new Set(symbols).size).toBe(symbols.length);
  });

  it.each(MARKETS.map((m) => [m.text, m.color]))("%s reads on %s (WCAG AA)", (_, hex) => {
    const [r, g, b] = [1, 3, 5].map((i) => {
      const v = parseInt(hex.slice(i, i + 2), 16) / 255;
      return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
    });
    const luminance = 0.2126 * r! + 0.7152 * g! + 0.0722 * b!;
    expect(1.05 / (luminance + 0.05)).toBeGreaterThanOrEqual(4.5);
  });

  it.each(MARKETS.map((m) => m.text))("%s has all its characters", (badge) => {
    for (const char of badge) expect(GLYPHS).toHaveProperty(char);
    expect(badgeMarkup(badge)).not.toMatch(/NaN|undefined/);
  });
});
