import { describe, expect, it } from "vitest";
import { clampWidth, parseRightPanel } from "./rightPanel";

const DEFAULT = { panel: "watchlist", open: true, width: 330 };

describe("saved right panel", () => {
  it("is the open watchlist until something is saved", () => {
    expect(parseRightPanel(null)).toEqual(DEFAULT);
    expect(parseRightPanel(undefined)).toEqual(DEFAULT);
  });

  it("reads back what was saved", () => {
    const saved = { panel: "alerts", open: false, width: 410 };
    expect(parseRightPanel(JSON.stringify(saved))).toEqual(saved);
  });

  it("replaces only what is missing or invalid", () => {
    expect(parseRightPanel('{"open":false}')).toEqual({ ...DEFAULT, open: false });
    expect(parseRightPanel('{"panel":"gone","open":0,"width":"9"}')).toEqual(DEFAULT);
    for (const raw of ["", "{", "3", "[]", '"x"'])
      expect(parseRightPanel(raw)).toEqual(DEFAULT);
  });

  it("keeps the width within its limits", () => {
    expect([10, 333.4, 5000].map(clampWidth)).toEqual([320, 333, 600]);
    expect(parseRightPanel('{"width":5000}').width).toBe(600);
  });
});
