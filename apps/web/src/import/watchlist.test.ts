import { describe, expect, it } from "vitest";
import type { WatchlistImport } from "./api";
import { addEntries, newSymbols, toItems } from "./watchlist";

const entries = (...items: string[]): WatchlistImport["entries"] =>
  items.map((s, i) =>
    s.startsWith("###")
      ? { type: "section", title: s.slice(3) }
      : { type: "symbol", line: i + 1, source: s, symbol: s, substitute: false },
  );

describe("watchlist import", () => {
  const file = entries("A:1", "###Tech", "A:2", "A:3", "###Coins", "A:4");

  it("keeps sections when it replaces the list", () => {
    expect(toItems(file)).toEqual(["A:1", "###Tech", "A:2", "A:3", "###Coins", "A:4"]);
  });

  it("adds only new symbols, into sections of the same name", () => {
    const now = ["A:9", "A:3", "###Tech", "A:8", "###Old", "A:7"];
    const next = addEntries(now, file);
    expect(next).toEqual([
      "A:9",
      "A:3",
      "A:1",
      "###Tech",
      "A:8",
      "A:2",
      "###Old",
      "A:7",
      "###Coins",
      "A:4",
    ]);
    expect(newSymbols(now, file)).toEqual(["A:1", "A:2", "A:4"]);
  });

  it("changes nothing the second time", () => {
    const once = addEntries(["A:9"], file);
    expect(addEntries(once, file)).toEqual(once);
    expect(newSymbols(once, file)).toEqual([]);
  });

  it("leaves out sections without a new symbol", () => {
    expect(addEntries(["A:2"], entries("###Tech", "A:2", "###Empty"))).toEqual(["A:2"]);
  });
});
