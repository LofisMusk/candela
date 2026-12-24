import { describe, expect, it } from "vitest";
import {
  MAX_RECENTS,
  popularKey,
  popularText,
  readPopular,
  readRecents,
  recentsKey,
  withRecent,
  withoutRecent,
  withoutRecents,
} from "./recents";

const row = (symbol: string) => ({ symbol, name: "Name", kind: "stock", exchange: "X" });
const symbols = (text: string | null) => readRecents(text).map((r) => r.symbol);
const store = (...list: string[]) =>
  list.reduceRight<string | null>((text, s) => withRecent(text, row(s)), null);

describe("recent symbols", () => {
  it("keeps the newest first, each once", () => {
    const text = store("NYSE:F", "CME:NQ1!");
    expect(symbols(text)).toEqual(["NYSE:F", "CME:NQ1!"]);
    expect(symbols(withRecent(text, row("CME:NQ1!")))).toEqual(["CME:NQ1!", "NYSE:F"]);
  });

  it("forgets the oldest", () => {
    const text = store(...Array.from({ length: 20 }, (_, i) => `NYSE:A${i}`));
    expect(symbols(text)).toHaveLength(MAX_RECENTS);
    expect(symbols(text)[0]).toBe("NYSE:A0");
  });

  it("removes one and all", () => {
    const text = store("NYSE:F", "CME:NQ1!");
    expect(symbols(withoutRecent(text, "NYSE:F"))).toEqual(["CME:NQ1!"]);
    expect(symbols(withoutRecents(text))).toEqual([]);
  });

  it("stores only what a row needs", () => {
    const more = { ...row("NYSE:F"), tick_size: 0.01, code: "F", keywords: [] };
    expect(JSON.parse(withRecent(null, more)!).symbols).toEqual([row("NYSE:F")]);
  });

  it("belongs to one user of one server", () => {
    expect(recentsKey("u1", "")).toBe("candela.recent-symbols.v1.u1");
    expect(recentsKey("u2", "")).not.toBe(recentsKey("u1", ""));
    expect(recentsKey("u1", "https://a.example")).toBe(
      "candela.recent-symbols.v1.u1@https://a.example",
    );
    expect(popularKey("https://a.example")).toBe(
      "candela.popular-symbols.v1@https://a.example",
    );
  });

  it("survives broken data", () => {
    for (const text of [null, "", "{", "null", "[]", '"x"', '{"version":1,"symbols":3}'])
      expect(readRecents(text)).toEqual([]);
    expect(symbols(withRecent("{", row("NYSE:F")))).toEqual(["NYSE:F"]);
    const mixed = [null, 5, {}, { symbol: 1 }, { symbol: "F" }, { symbol: ":F" }];
    const good = [{ symbol: "NYSE:F", name: 7 }, row("NYSE:F"), row("CME:NQ1!")];
    const text = JSON.stringify({ version: 1, symbols: [...mixed, ...good] });
    expect(readRecents(text)).toEqual([
      { symbol: "NYSE:F", name: "", kind: "", exchange: "" },
      row("CME:NQ1!"),
    ]);
  });

  it("leaves the value of a newer version alone", () => {
    const newer = JSON.stringify({ version: 2, symbols: [row("NYSE:F")] });
    expect(readRecents(newer)).toEqual([]);
    expect(withRecent(newer, row("CME:NQ1!"))).toBe(newer);
    expect(withoutRecents(newer)).toBe(newer);
  });
});

describe("popular symbols", () => {
  it("are read back as they were stored, broken entries dropped", () => {
    const nq = { ...row("CME:NQ1!"), code: "NQ", keywords: ["US100"] };
    expect(readPopular(popularText([nq]))).toEqual([nq]);
    const text = JSON.stringify({
      version: 1,
      symbols: [row("NYSE:F"), { ...nq, keywords: [1, "A"] }],
    });
    expect(readPopular(text)).toEqual([{ ...nq, keywords: ["A"] }]);
    expect(readPopular("{")).toEqual([]);
  });
});
