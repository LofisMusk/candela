import { describe, expect, it } from "vitest";
import {
  COMPARE_COLORS,
  MAX_COMPARED,
  changeComparison,
  nextColor,
  parseComparison,
  withSymbol,
  type CompareItem,
} from "./compare";

const item = (symbol: string, over: Partial<CompareItem> = {}): CompareItem => ({
  symbol,
  color: COMPARE_COLORS[0],
  scale: "percent",
  visible: true,
  ...over,
});

describe("compared symbols", () => {
  it("adds each symbol once, with a colour of its own, up to the limit", () => {
    let items: readonly CompareItem[] = [];
    for (let i = 0; i < MAX_COMPARED + 2; i++)
      items = withSymbol(items, `X:${i}`, "pane");
    expect(items).toHaveLength(MAX_COMPARED);
    expect(new Set(items.map((i) => i.color)).size).toBe(MAX_COMPARED);
    const two = items.slice(0, 2);
    expect(withSymbol(two, "X:1", "price")).toBe(two);
  });

  it("gives a freed colour away again", () => {
    expect(nextColor([item("A", { color: COMPARE_COLORS[1].toLowerCase() })])).toBe(
      COMPARE_COLORS[0],
    );
    expect(nextColor([item("A"), item("B", { color: COMPARE_COLORS[2] })])).toBe(
      COMPARE_COLORS[1],
    );
  });

  it("turns the percent scale on with the first percent line and back with the last", () => {
    const one = changeComparison({ items: [] }, [item("A")], "log");
    expect(one).toEqual({
      next: { items: [item("A")], scaleBefore: "log" },
      mode: "percent",
    });
    const two = changeComparison(one.next, [item("A"), item("B")], "percent");
    expect(two.mode).toBeUndefined();
    expect(two.next.scaleBefore).toBe("log");
    // Another scale for the last percent line counts like removing it.
    const none = changeComparison(two.next, [item("A", { scale: "pane" })], "percent");
    expect(none).toEqual({
      next: { items: [item("A", { scale: "pane" })] },
      mode: "log",
    });
  });

  it("leaves a scale alone that the user picked", () => {
    expect(changeComparison({ items: [] }, [item("A")], "percent")).toEqual({
      next: { items: [item("A")] },
    });
    const later = changeComparison(
      { items: [item("A")], scaleBefore: "normal" },
      [],
      "log",
    );
    expect(later).toEqual({ next: { items: [] }, mode: undefined });
    expect(
      changeComparison({ items: [] }, [item("A", { scale: "price" })], "normal").mode,
    ).toBeUndefined();
  });

  it("reads saved lists and drops what is invalid", () => {
    expect(parseComparison(undefined)).toEqual({ items: [] });
    expect(parseComparison({ items: "x", scaleBefore: "percent" })).toEqual({
      items: [],
    });
    const saved = parseComparison({
      items: [
        { symbol: "A", color: "#123abc", scale: "pane", visible: false },
        { symbol: "A" },
        { symbol: 5 },
        null,
        { symbol: "B", color: "red", scale: "?" },
      ],
      scaleBefore: "log",
    });
    expect(saved).toEqual({
      items: [
        { symbol: "A", color: "#123abc", scale: "pane", visible: false },
        { symbol: "B", color: COMPARE_COLORS[0], scale: "percent", visible: true },
      ],
      scaleBefore: "log",
    });
  });
});
