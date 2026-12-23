import { describe, expect, it } from "vitest";
import { merge3 } from "./merge";

const S = (...symbols: string[]) =>
  symbols.map((s) =>
    s.startsWith("#")
      ? { type: "section", title: s.slice(1) }
      : { type: "symbol", symbol: s },
  );
const base = S("#A", "a1", "a2", "#B", "b1");

describe("three-way merge", () => {
  it("takes what only one side changed", () => {
    expect(merge3({ x: 1, y: 1 }, { x: 2, y: 1 }, { x: 1, y: 3 })).toEqual({
      x: 2,
      y: 3,
    });
    expect(merge3({ x: 1, y: 1 }, { x: 1 }, { x: 1, y: 1, z: 1 })).toEqual({
      x: 1,
      z: 1,
    });
  });

  it("lets this side win when both changed the same value", () => {
    expect(merge3({ x: 1 }, { x: 2 }, { x: 3 })).toEqual({ x: 2 });
    expect(merge3(["a"], ["a", "b"], ["c"])).toEqual(["a", "b"]);
  });

  it("does not mix objects of another kind", () => {
    const atr = { kind: "atr", length: 14 };
    const fixed = { kind: "fixed", value: 2 };
    expect(merge3(atr, fixed, { kind: "atr", length: 9 })).toEqual(fixed);
    expect(merge3(atr, atr, fixed)).toEqual(fixed);
    expect(merge3(atr, { ...atr, length: 9 }, { ...atr, more: 1 })).toEqual({
      ...atr,
      length: 9,
      more: 1,
    });
  });

  it("keeps additions of both sides where they were made", () => {
    const local = S("#A", "a1", "mine", "a2", "#B", "b1");
    const remote = S("#A", "a1", "a2", "#B", "b1", "theirs", "#C", "c1");
    const both = S("#A", "a1", "mine", "a2", "#B", "b1", "theirs", "#C", "c1");
    expect(merge3(base, local, remote)).toEqual(both);
    expect(merge3(base, remote, local)).toEqual(both);
    expect(merge3(base, S("top", "#A", "a1", "a2", "#B", "b1"), remote)).toEqual(
      S("top", "#A", "a1", "a2", "#B", "b1", "theirs", "#C", "c1"),
    );
  });

  it("removes what one side removed, unless the other changed it", () => {
    expect(merge3(base, S("#A", "a2", "#B", "b1"), S("#A", "a1", "a2", "#B"))).toEqual(
      S("#A", "a2", "#B"),
    );
    const ind = (uid: string, length: number) => ({ uid, inputs: { "0": length } });
    const was = [ind("x", 1), ind("y", 1)];
    expect(merge3(was, [ind("y", 1)], [ind("x", 5), ind("y", 1)])).toEqual([
      ind("x", 5),
      ind("y", 1),
    ]);
    expect(merge3(was, [ind("x", 5), ind("y", 1)], [])).toEqual([ind("x", 5)]);
  });

  it("follows the side that moved something", () => {
    const moved = S("#B", "b1", "#A", "a1", "a2");
    const added = S("#A", "a1", "a2", "new", "#B", "b1");
    const both = S("#B", "b1", "#A", "a1", "a2", "new");
    expect(merge3(base, moved, added)).toEqual(both);
    expect(merge3(base, added, moved)).toEqual(both);
  });

  it("joins two lists that began separately", () => {
    expect(merge3(undefined, S("a", "mine"), S("a", "theirs"))).toEqual(
      S("a", "mine", "theirs"),
    );
  });

  it("tells sections with one name apart", () => {
    const twice = S("#A", "a1", "#A", "a2");
    expect(merge3(twice, S("#A", "a1", "#A", "a2", "x"), S("#A", "a1", "#A"))).toEqual(
      S("#A", "a1", "#A", "x"),
    );
  });
});
