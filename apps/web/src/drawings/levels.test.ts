import { describe, expect, it } from "vitest";
import {
  MAX_LEVELS,
  addLevel,
  formatLevel,
  levelsOf,
  opacityOf,
  parseNumber,
  removeLevel,
  setLevel,
  withOpacity,
} from "./levels";
import { ALL_TOOLS, TOOL_GROUPS, drawingTitle, progressHint } from "./tools";
import type { DrawingKind, FibLevel } from "./types";

const defaults: FibLevel[] = [
  { value: 0, visible: true },
  { value: 0.618, visible: true },
];

describe("levels", () => {
  it("starts from the defaults and never changes them", () => {
    const list = setLevel(levelsOf(undefined, defaults), 1, { visible: false });
    expect(list[1]).toEqual({ value: 0.618, visible: false });
    expect(defaults[1]!.visible).toBe(true);
    expect(levelsOf([{ value: 2 }], defaults)).toEqual([{ value: 2 }]);
  });

  it("sets and clears a colour", () => {
    const red = setLevel(defaults, 0, { color: "#FF0000FF" });
    expect(red[0]!.color).toBe("#FF0000FF");
    expect("color" in setLevel(red, 0, { color: undefined })[0]!).toBe(false);
  });

  it("adds above the largest, removes, and stops at the cap", () => {
    expect(addLevel(defaults).at(-1)).toEqual({ value: 1, visible: true });
    expect(addLevel([]).at(-1)!.value).toBe(0);
    expect(removeLevel(defaults, 0)).toEqual([defaults[1]]);
    const full = Array.from({ length: MAX_LEVELS }, (_, value) => ({ value }));
    expect(addLevel(full)).toHaveLength(MAX_LEVELS);
  });

  it("reads and shows numbers", () => {
    expect(parseNumber(" 0,618 ")).toBe(0.618);
    expect(parseNumber("-1.5")).toBe(-1.5);
    expect(parseNumber("10 000")).toBe(10000);
    for (const bad of ["", "a", "1e999", "1.2.3", "-"])
      expect(parseNumber(bad)).toBeUndefined();
    expect(formatLevel(1 / 3)).toBe("0.333");
  });

  it("changes the opacity of a colour", () => {
    expect(withOpacity("#F23645FF", 0.2)).toBe("#F2364533");
    expect(withOpacity("#F23645", 0)).toBe("#F2364500");
    expect(opacityOf("#F2364533")).toBeCloseTo(0.2, 5);
    expect(opacityOf("#F23645")).toBe(1);
  });
});

describe("tool groups", () => {
  it("lists every tool once", () => {
    const names = ALL_TOOLS.map((t) => t.tool);
    expect(new Set(names).size).toBe(names.length);
    expect(new Set(TOOL_GROUPS.map((g) => g.id)).size).toBe(TOOL_GROUPS.length);
  });

  it("names a drawing by its own text, if it can have one", () => {
    const title = (kind: DrawingKind, text?: string) =>
      drawingTitle({ kind, style: { text } });
    expect(title("callout", "Retest")).toBe("Retest");
    expect(title("price_label", "TP")).toBe("TP");
    expect(title("arrow_up", " ")).toBe("Arrow mark up");
    expect(title("note", "Text")).toBe("Note");
    expect(title("ray", "ignored")).toBe("Ray");
  });

  it("explains drawings with more than two points", () => {
    const p = { placed: 1, min: 3, max: 3, canFinish: false };
    expect(progressHint({ ...p, tool: "pitchfork" })).toBe("Pitchfork: point 2 of 3");
    expect(progressHint({ ...p, tool: "ray", min: 2, max: 2 })).toBeUndefined();
    const path = { tool: "path", min: 2, max: 64 } as const;
    expect(progressHint({ ...path, placed: 1, canFinish: false })).toContain("next");
    expect(progressHint({ ...path, placed: 2, canFinish: true })).toContain(
      "click the last",
    );
    expect(progressHint({ ...path, placed: 2, canFinish: true }, true)).toContain("tap");
  });
});
