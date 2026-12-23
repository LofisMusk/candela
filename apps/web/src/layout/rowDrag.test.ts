import { describe, expect, it } from "vitest";
import { nearestGap, scrollSpeed } from "./rowDrag";

describe("the gap under the pointer", () => {
  // Rows of 30 px, the second is a section header of 26 px.
  const edges = [100, 130, 156, 186];

  it("changes in the middle of a row", () => {
    expect(nearestGap(edges, [0, 1, 2, 3], 114)).toBe(0);
    expect(nearestGap(edges, [0, 1, 2, 3], 116)).toBe(1);
    expect(nearestGap(edges, [0, 1, 2, 3], 142)).toBe(1);
    expect(nearestGap(edges, [0, 1, 2, 3], 144)).toBe(2);
  });

  it("is the first or last one outside the list", () => {
    expect(nearestGap(edges, [0, 1, 2, 3], -500)).toBe(0);
    expect(nearestGap(edges, [0, 1, 2, 3], 5000)).toBe(3);
  });

  it("is one of those the entry fits in", () => {
    expect(nearestGap(edges, [1, 3], 100)).toBe(1);
    expect(nearestGap(edges, [1, 3], 157)).toBe(1);
    expect(nearestGap(edges, [1, 3], 159)).toBe(3);
  });
});

describe("scrolling near the edges", () => {
  it("rests in the middle and gets faster towards an edge", () => {
    expect(scrollSpeed(300, 100, 500)).toBe(0);
    expect(scrollSpeed(136, 100, 500)).toBe(0);
    expect(scrollSpeed(118, 100, 500)).toBe(-450);
    expect(scrollSpeed(482, 100, 500)).toBe(450);
  });

  it("has a top speed, also outside the list", () => {
    expect(scrollSpeed(100, 100, 500)).toBe(-900);
    expect(scrollSpeed(-50, 100, 500)).toBe(-900);
    expect(scrollSpeed(900, 100, 500)).toBe(900);
  });

  it("leaves a place to rest in a very low list", () => {
    expect(scrollSpeed(130, 100, 160)).toBe(0);
  });
});
