import { describe, expect, it } from "vitest";
import { BarSeries } from "./series";

const bars = (...times: number[]) =>
  new Float64Array(times.flatMap((t) => [t, 1, 2, 0.5, 1.5, 10]));
const times = (s: BarSeries) => Array.from(s.bars().filter((_, i) => i % 6 === 0));

describe("BarSeries", () => {
  it("replaces, prepends older bars only, and follows the live bar", () => {
    const s = new BarSeries();
    s.set("X:A", "60", bars(300, 400));
    expect(s.length).toBe(2);
    // overlapping page: only bars before the first one are added
    expect(s.prepend(bars(100, 200, 300))).toBe(2);
    expect(times(s)).toEqual([100, 200, 300, 400]);
    expect(s.prepend(bars(300))).toBe(0);

    expect(s.update(400, 1, 3, 0.5, 2.5, 20)).toBe("update");
    expect(Array.from(s.bars().slice(18))).toEqual([400, 1, 3, 0.5, 2.5, 20]);
    expect(s.update(500, 2.5, 2.5, 2.5, 2.5, 1)).toBe("append");
    expect(s.update(450, 1, 1, 1, 1, 1)).toBe("ignored");
    expect(times(s)).toEqual([100, 200, 300, 400, 500]);
  });

  it("appends newer pages without repeating the last bar", () => {
    const s = new BarSeries();
    s.set("X:A", "60", bars(100, 200));
    expect(s.append(bars(100, 200, 300, 400))).toBe(2);
    expect(times(s)).toEqual([100, 200, 300, 400]);
    expect(s.append(bars(400))).toBe(0);
  });

  it("drops a trailing partial bar and clears", () => {
    const s = new BarSeries();
    s.set("X:A", "1D", new Float64Array([1, 2, 3, 4, 5, 6, 7]));
    expect(s.length).toBe(1);
    s.clear();
    expect([s.length, s.symbol]).toEqual([0, ""]);
    expect(s.update(1, 1, 1, 1, 1, 1)).toBe("append");
  });
});
