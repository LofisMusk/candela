import { describe, expect, it } from "vitest";
import {
  addSection,
  blockSize,
  canMoveItem,
  canMoveSection,
  dropGaps,
  findAgain,
  moveEntry,
  moveItem,
  moveSection,
  moveToGap,
  moveToSection,
  removeAt,
  renameSection,
  sectionOf,
  sections,
  sharedTickers,
  staysPut,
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

describe("dropping an entry into a gap", () => {
  it("puts a symbol above the entry it is dropped on, or at the end", () => {
    expect(moveToGap(["a", "b", "c"], 0, 2)).toEqual(["b", "a", "c"]);
    expect(moveToGap(["a", "b", "c"], 0, 3)).toEqual(["b", "c", "a"]);
    expect(moveToGap(["a", "b", "c"], 2, 0)).toEqual(["c", "a", "b"]);
    expect(dropGaps(LIST, 2)).toEqual([0, 1, 2, 3, 4, 5, 6, 7, 8]);
  });

  it("tells the end of a section from the start of the next", () => {
    const end = ["X", "###A", "a", "b", "d", "###B", "c", "###C"];
    const start = ["X", "###A", "a", "b", "###B", "d", "c", "###C"];
    expect(moveToGap(LIST, 7, 4)).toEqual(end);
    expect(moveToGap(LIST, 7, 5)).toEqual(start);
    // Above the first header a symbol belongs to no section.
    expect(sectionOf(moveToGap(LIST, 7, 1), 1)).toBe(-1);
  });

  it("moves a section with its symbols, only between sections", () => {
    expect([blockSize(LIST, 1), blockSize(LIST, 6), blockSize(LIST, 2)]).toEqual([
      3, 2, 1,
    ]);
    expect(dropGaps(LIST, 4)).toEqual([1, 4, 6, 8]);
    const last = ["X", "###B", "c", "###C", "d", "###A", "a", "b"];
    expect(moveToGap(LIST, 1, 8)).toEqual(last);
    const first = ["X", "###C", "d", "###A", "a", "b", "###B", "c"];
    expect(moveToGap(LIST, 6, 1)).toEqual(first);
  });

  it("changes nothing at the entry's own place", () => {
    for (const [i, gaps] of [
      [2, [2, 3]],
      [1, [1, 4]],
      [7, [7, 8]],
    ] as const)
      for (const gap of gaps) {
        expect(staysPut(LIST, i, gap)).toBe(true);
        expect(moveToGap(LIST, i, gap)).toEqual(LIST);
      }
    expect(staysPut(LIST, 2, 4)).toBe(false);
  });

  it("neither loses nor repeats an entry", () => {
    const sorted = [...LIST].sort();
    LIST.forEach((_, i) => {
      for (const gap of dropGaps(LIST, i))
        expect(moveToGap(LIST, i, gap).sort()).toEqual(sorted);
    });
  });
});

describe("an entry in a changed list", () => {
  it("is found again after additions, removals and moves", () => {
    expect(findAgain(LIST, 3, ["new", ...LIST])).toBe(4);
    expect(findAgain(LIST, 3, moveToGap(LIST, 3, 8))).toBe(7);
    expect(findAgain(LIST, 3, removeAt(LIST, 3))).toBe(-1);
  });

  it("is told from others with the same name by their order", () => {
    const list = ["###A", "a", "###A", "b"];
    expect(findAgain(list, 2, ["x", ...list])).toBe(3);
    expect(findAgain(list, 0, ["x", ...list])).toBe(1);
    expect(findAgain(list, 2, ["###A", "a", "b"])).toBe(-1);
  });
});
