import { describe, expect, it } from "vitest";
import { MARGIN, anchorAt, barGrid, place } from "./barPlacement";

const AREA = 1000;

describe("place", () => {
  it("keeps the bar inside the area", () => {
    expect(place({ side: "start", offset: 300 }, AREA, 200)).toBe(300);
    expect(place({ side: "end", offset: 300 }, AREA, 200)).toBe(500);
    for (const side of ["start", "end"] as const)
      for (const offset of [0, 5000]) {
        const at = place({ side, offset }, AREA, 200);
        expect(at).toBeGreaterThanOrEqual(MARGIN);
        expect(at + 200).toBeLessThanOrEqual(AREA - MARGIN);
      }
  });

  it("shows the start of a bar that is larger than the area", () => {
    expect(place({ side: "start", offset: 50 }, 100, 200)).toBe(MARGIN);
    expect(place({ side: "end", offset: 0 }, 100, 200)).toBe(MARGIN);
  });

  it("comes back when a small area grows again", () => {
    const anchor = anchorAt(600, AREA, 200);
    expect(place(anchor, 400, 200)).toBe(196);
    expect(place(anchor, AREA, 200)).toBe(600);
  });
});

describe("anchorAt", () => {
  it("puts the bar back where it was dropped", () => {
    for (const at of [4, 100, 400, 640, 760, 796])
      expect(place(anchorAt(at, AREA, 200), AREA, 200)).toBe(at);
  });

  it("does not remember a place outside the area", () => {
    expect(anchorAt(-80, AREA, 200)).toEqual({ side: "start", offset: MARGIN });
    expect(anchorAt(2000, AREA, 200)).toEqual({ side: "end", offset: MARGIN });
  });

  it("unfolds to the inside near an edge", () => {
    // A stub of 50 px at the right edge becomes a bar of 300 px: the right end stays.
    const right = anchorAt(940, AREA, 50);
    expect(place(right, AREA, 300) + 300).toBe(990);
    // At the left edge, and away from the edges, the left end stays.
    expect(place(anchorAt(20, AREA, 50), AREA, 300)).toBe(20);
    expect(place(anchorAt(600, AREA, 50), AREA, 300)).toBe(600);
    // Folding it up again brings the stub back.
    expect(place(right, AREA, 50)).toBe(940);
  });

  it("belongs to the start when the bar fills the area", () => {
    expect(anchorAt(MARGIN, AREA, AREA - 2 * MARGIN).side).toBe("start");
  });

  it("follows the edge it is near when the area changes", () => {
    expect(place(anchorAt(780, AREA, 200), 1400, 200)).toBe(1180);
    expect(place(anchorAt(20, AREA, 200), 1400, 200)).toBe(20);
  });
});

describe("barGrid", () => {
  it("is one row while the tools fit", () => {
    expect(barGrid(5, 30, 600, 300)).toEqual({ perLine: 5, scroll: false });
    expect(barGrid(20, 30, 600, 300)).toEqual({ perLine: 20, scroll: false });
  });

  it("wraps, then scrolls", () => {
    expect(barGrid(21, 30, 600, 300)).toEqual({ perLine: 20, scroll: false });
    expect(barGrid(21, 30, 600, 59)).toEqual({ perLine: 20, scroll: true });
  });

  it("has at least one tool in a row, however small the area", () => {
    expect(barGrid(3, 30, -10, 100)).toEqual({ perLine: 1, scroll: false });
    expect(barGrid(0, 30, 600, 300).perLine).toBe(1);
  });
});
