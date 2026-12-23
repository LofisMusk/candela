import { describe, expect, it } from "vitest";
import {
  addSection,
  canMoveItem,
  canMoveSection,
  moveEntry,
  moveItem,
  moveSection,
  moveToSection,
  removeAt,
  renameSection,
  sectionOf,
  sections,
  sharedTickers,
} from "./watchlist";

//            0    1       2    3    4       5    6       7
const LIST = ["X", "###A", "a", "b", "###B", "c", "###C", "d"];

describe("moving symbols", () => {
  it("swaps with the neighbour, also across a section header", () => {
    expect(moveItem(["a", "b", "c"], 1, -1)).toEqual(["b", "a", "c"]);
    expect(moveItem(LIST, 3, 1)).toEqual([
      "X",
      "###A",
      "a",
      "###B",
      "b",
      ...LIST.slice(5),
    ]);
    expect(moveItem(LIST, 2, -1).slice(0, 3)).toEqual(["X", "a", "###A"]);
  });

  it("stops at both ends", () => {
    expect(canMoveItem(LIST, 0, -1)).toBe(false);
    expect(canMoveItem(LIST, 7, 1)).toBe(false);
    expect(canMoveItem(LIST, 0, 1)).toBe(true);
    expect(moveItem(LIST, 7, 1)).toEqual(LIST);
  });
});

describe("moving sections", () => {
  it("takes the section's symbols along", () => {
    expect(moveSection(LIST, 1, 1)).toEqual([
      ...["X", "###B", "c"],
      ...["###A", "a", "b"],
      ...["###C", "d"],
    ]);
    expect(moveSection(LIST, 6, -1)).toEqual([
      ...["X", "###A", "a", "b"],
      ...["###C", "d"],
      ...["###B", "c"],
    ]);
  });

  it("undoes itself", () => {
    expect(moveSection(moveSection(LIST, 1, 1), 3, -1)).toEqual(LIST);
  });

  it("stays below symbols without a section and stops at the end", () => {
    expect(canMoveSection(LIST, 1, -1)).toBe(false);
    expect(canMoveSection(LIST, 6, 1)).toBe(false);
    expect(moveSection(LIST, 1, -1)).toEqual(LIST);
  });

  it("moves an empty section and sections that share a name", () => {
    expect(moveSection(["###S", "###S", "a"], 0, 1)).toEqual(["###S", "a", "###S"]);
  });
});

describe("moving with the index", () => {
  it("follows a symbol and a section", () => {
    for (let i = 0; i < LIST.length; i++)
      for (const by of [-1, 1] as const) {
        const moved = moveEntry(LIST, i, by);
        expect(moved.list[moved.index]).toBe(LIST[i]);
      }
    expect(moveEntry(LIST, 1, 1).index).toBe(3);
    expect(moveEntry(LIST, 1, -1)).toEqual({ list: LIST, index: 1 });
    expect(moveEntry(LIST, 7, 1)).toEqual({ list: LIST, index: 7 });
  });

  it("tells sections with the same name apart", () => {
    expect(moveEntry(["###S", "a", "###S"], 2, -1)).toEqual({
      list: ["###S", "###S", "a"],
      index: 0,
    });
  });
});

describe("moving a symbol to a section", () => {
  it("lists the sections and finds a symbol's own", () => {
    expect(sections(LIST)).toEqual([
      { index: 1, title: "A" },
      { index: 4, title: "B" },
      { index: 6, title: "C" },
    ]);
    expect([0, 2, 5].map((i) => sectionOf(LIST, i))).toEqual([-1, 1, 4]);
  });

  it("puts it last in the section, up or down the list", () => {
    expect(moveToSection(LIST, 2, 4)).toEqual([
      ...["X", "###A", "b"],
      ...["###B", "c", "a"],
      ...["###C", "d"],
    ]);
    expect(moveToSection(LIST, 7, 1)).toEqual([
      ...["X", "###A", "a", "b", "d"],
      ...["###B", "c", "###C"],
    ]);
    expect(moveToSection(["a", "###S"], 0, 1)).toEqual(["###S", "a"]);
  });

  it("moves above the first section", () => {
    expect(moveToSection(LIST, 5, -1).slice(0, 3)).toEqual(["X", "c", "###A"]);
    expect(moveToSection(["###S", "a"], 1, -1)).toEqual(["a", "###S"]);
  });

  it("changes nothing within its own section or for a header", () => {
    expect(moveToSection(LIST, 2, 1)).toEqual(LIST);
    expect(moveToSection(LIST, 4, 1)).toEqual(LIST);
  });
});

describe("editing sections", () => {
  it("adds a header above a symbol", () => {
    expect(addSection(["a", "b"], 1, "New")).toEqual(["a", "###New", "b"]);
    expect(addSection(["a"], 0, "New")).toEqual(["###New", "a"]);
  });

  it("renames, but not to an empty name", () => {
    expect(renameSection(LIST, 4, "  Metals ")[4]).toBe("###Metals");
    expect(renameSection(LIST, 4, "   ")).toEqual(LIST);
    expect(renameSection(LIST, 5, "Metals")).toEqual(LIST);
  });

  it("renames only the one at the index when names repeat", () => {
    expect(renameSection(["###S", "a", "###S"], 2, "T")).toEqual(["###S", "a", "###T"]);
  });

  it("removes a header and keeps its symbols", () => {
    expect(removeAt(LIST, 4)).toEqual(["X", "###A", "a", "b", "c", "###C", "d"]);
  });
});

it("finds tickers listed from two sources", () => {
  const list = ["###AAPL", "ALPACA:AAPL", "YAHOO:AAPL", "ALPACA:MSFT", "BINANCE:BTCUSDT"];
  expect([...sharedTickers(list)]).toEqual(["AAPL"]);
  expect(sharedTickers(["###A", "###A", "ALPACA:A"]).size).toBe(0);
});
