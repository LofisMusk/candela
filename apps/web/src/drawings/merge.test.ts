import { describe, expect, it } from "vitest";
import { drawingsEqual, mergeDrawings, mergeMigration, refusedIndexes } from "./merge";
import { jsonEqual } from "../state/json";
import type { StoredDrawing } from "./storage";

const d = (
  id: string,
  price = 10,
  extra: Record<string, unknown> = {},
): StoredDrawing => ({
  version: 1,
  id,
  kind: "horizontal_line",
  points: [{ time: 1, price }],
  style: {},
  locked: false,
  visible: true,
  ...extra,
});

/** The same drawing with its keys in reverse order (as JSONB may return it). */
const reordered = (x: StoredDrawing): StoredDrawing =>
  Object.fromEntries(Object.entries(x).reverse()) as StoredDrawing;

const ids = (list: StoredDrawing[]) => list.map((x) => x.id);

describe("jsonEqual", () => {
  it("ignores key order but not array order", () => {
    expect(jsonEqual(d("a"), reordered(d("a")))).toBe(true);
    expect(jsonEqual({ a: { x: 1, y: [1, 2] } }, { a: { y: [1, 2], x: 1 } })).toBe(true);
    expect(jsonEqual([1, 2], [2, 1])).toBe(false);
  });

  it("treats 100.0 and 100 alike and undefined as absent", () => {
    expect(jsonEqual(JSON.parse('{"p":100.0}'), { p: 100 })).toBe(true);
    expect(jsonEqual({ a: 1, b: undefined }, { a: 1 })).toBe(true);
    expect(jsonEqual({ a: null }, { a: undefined })).toBe(false);
  });

  it("tells objects, arrays and scalars apart", () => {
    expect(jsonEqual({}, [])).toBe(false);
    expect(jsonEqual(null, {})).toBe(false);
    expect(jsonEqual("1", 1)).toBe(false);
    expect(drawingsEqual([d("a")], [reordered(d("a"))])).toBe(true);
  });
});

describe("mergeDrawings (three-way, docs/api-drawings.md)", () => {
  it("in L and R: L if only we changed it, R if only they did, L if both did", () => {
    const B = [d("ours"), d("theirs"), d("both"), d("none")];
    const L = [d("ours", 11), d("theirs"), d("both", 12), d("none")];
    const R = [d("ours"), d("theirs", 21), d("both", 22), reordered(d("none"))];
    const m = mergeDrawings(B, L, R);
    expect(m).toEqual([
      d("ours", 11),
      d("theirs", 21),
      d("both", 12),
      reordered(d("none")),
    ]);
  });

  it("in L only: deleted elsewhere (kept only if we changed it), or created here", () => {
    const B = [d("del-untouched"), d("del-edited")];
    const L = [d("del-untouched"), d("del-edited", 99), d("new")];
    const m = mergeDrawings(B, L, []);
    expect(ids(m)).toEqual(["del-edited", "new"]);
    expect(m[0]).toEqual(d("del-edited", 99));
  });

  it("in R only: we deleted it (back if edited elsewhere), or created elsewhere", () => {
    const B = [d("we-deleted"), d("we-deleted-they-edited")];
    const R = [d("we-deleted"), d("we-deleted-they-edited", 5), d("theirs-new")];
    const m = mergeDrawings(B, [], R);
    expect(ids(m)).toEqual(["we-deleted-they-edited", "theirs-new"]);
  });

  it("orders R first, then drawings only in L in L's order", () => {
    const m = mergeDrawings([], [d("l2"), d("x"), d("l1")], [d("r1"), d("x"), d("r2")]);
    expect(ids(m)).toEqual(["r1", "x", "r2", "l2", "l1"]);
  });

  it("compares deeply, so a reordered server copy is not a change", () => {
    const B = [d("a")];
    const L = [d("a", 50)];
    const R = [reordered(d("a"))];
    expect(mergeDrawings(B, L, R)).toEqual([d("a", 50)]);
  });
});

describe("mergeDrawings after an undo", () => {
  const undone = new Set(["a"]);
  const red = { style: { color: "red" } };

  it("keeps both when the other device changed something else", () => {
    const m = mergeDrawings([d("a", 1, red)], [d("a", 1)], [d("a", 5, red)], undone);
    expect(m).toEqual([d("a", 5)]);
  });

  it("gives way when both changed the same", () => {
    expect(mergeDrawings([d("a", 2)], [d("a", 1)], [d("a", 5)], undone)).toEqual([
      d("a", 5),
    ]);
  });

  it("does not bring back what was deleted elsewhere", () => {
    expect(mergeDrawings([d("a", 2)], [d("a", 1)], [], undone)).toEqual([]);
  });

  it("still restores what this device had deleted", () => {
    expect(mergeDrawings([], [d("a")], [d("b")], undone)).toEqual([d("b"), d("a")]);
  });

  it("wins like any change when nobody else touched the drawing", () => {
    expect(mergeDrawings([d("a", 2)], [d("a", 1)], [d("a", 2), d("b")], undone)).toEqual([
      d("a", 1),
      d("b"),
    ]);
  });
});

describe("mergeMigration", () => {
  it("unions by id and keeps both copies when the same id differs", () => {
    let n = 0;
    const m = mergeMigration(
      [d("same"), d("clash", 1), d("local-only")],
      [reordered(d("same")), d("clash", 2), d("server-only")],
      () => `new-${++n}`,
    );
    expect(ids(m)).toEqual(["same", "clash", "server-only", "new-1", "local-only"]);
    expect(m[1]).toEqual(d("clash", 2));
    expect(m[3]).toEqual({ ...d("clash", 1), id: "new-1" });
  });

  it("never hands out an id that is already taken", () => {
    const fresh = ["server-only", "x", "y"];
    const m = mergeMigration([d("a", 1)], [d("a", 2), d("server-only")], () =>
      fresh.shift()!,
    );
    expect(ids(m)).toEqual(["a", "server-only", "x"]);
  });
});

describe("refusedIndexes", () => {
  it("reads `drawing <index>: ` messages on the drawings field", () => {
    expect(
      refusedIndexes([
        { field: "drawings", message: "drawing 3: points must have 2 entries" },
        { field: "drawings", message: "drawing 0: id is missing" },
        { field: "drawings", message: "drawing 3: style must be an object" },
        { field: "symbol", message: "drawing 7: nope" },
        { field: "drawings", message: "too many" },
      ]),
    ).toEqual([0, 3]);
  });
});
