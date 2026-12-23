import { describe, expect, it } from "vitest";
import {
  DEFAULT_WATCHLIST,
  joinWatchlists,
  readWatchlist,
  watchlistEntries,
  writeWatchlist,
} from "./watchlistDoc";

describe("the stored watchlist", () => {
  it("reads back what it wrote", () => {
    for (const list of [
      [...DEFAULT_WATCHLIST],
      [],
      ["X:TOP", "###", "###A", "X:A", "###A"],
    ])
      expect(readWatchlist(writeWatchlist(list, undefined))).toEqual(list);
  });

  it("loses what the user removed, whatever a newer app added to it", () => {
    const stored = [
      { type: "section", title: "S", color: "red" },
      { type: "symbol", symbol: "X:A", flag: 1 },
      { type: "note", text: "hello" },
      { type: "symbol", symbol: "X:B", flag: 2 },
    ];
    expect(writeWatchlist(["###S", "X:B"], stored)).toEqual([
      stored[0],
      stored[2],
      stored[3],
    ]);
    expect(writeWatchlist([], stored)).toEqual([stored[2]]);
  });

  it("holds nothing the server would refuse", () => {
    const long = `###${"é".repeat(150)}`;
    expect(
      watchlistEntries(["X:A", "X:A", "", "Y".repeat(101), "###a\tb", long]),
    ).toEqual([
      { type: "symbol", symbol: "X:A" },
      { type: "section", title: "a b" },
      { type: "section", title: "é".repeat(100) },
    ]);
  });

  it("skips what it cannot read", () => {
    expect(readWatchlist([null, 1, { type: "note" }, { type: "symbol" }])).toEqual([]);
    expect(readWatchlist({})).toEqual([]);
  });

  it("joins lists into the sections of the account", () => {
    const account = ["X:0", "###Crypto", "X:1", "###Stocks", "X:2"];
    expect(
      joinWatchlists(account, ["###Stocks", "X:3", "X:1", "###Mine", "X:4"]),
    ).toEqual([...account, "X:3", "###Mine", "X:4"]);
    expect(joinWatchlists(account, account)).toEqual(account);
  });
});
