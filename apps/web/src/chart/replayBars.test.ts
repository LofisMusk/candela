import { describe, expect, it } from "vitest";
import { setBarsAt } from "./replayBars";

/** Like the engine: bars of one time unit, known once they have closed. */
class FakeChart {
  time: number | undefined;
  bars: Float64Array = new Float64Array();
  /** The latest bar that was ever on screen. */
  seen = -Infinity;
  replay = () => (this.time === undefined ? undefined : { time: this.time });
  startReplay(time: number) {
    this.time = time;
    this.look();
  }
  setBars(flat: Float64Array) {
    this.bars = flat;
    this.look();
  }
  sourceBars() {
    const { time } = this;
    if (time === undefined) return this.bars;
    const known = [];
    for (let i = 0; i < this.bars.length; i += 6)
      if (this.bars[i]! + 1 <= time) known.push(...this.bars.subarray(i, i + 6));
    return Float64Array.from(known);
  }
  private look() {
    const known = this.sourceBars();
    this.seen = Math.max(this.seen, known[known.length - 6] ?? -Infinity);
  }
}

const flat = (n: number) =>
  Float64Array.from({ length: n * 6 }, (_, i) => (i % 6 ? 1 : i / 6));
const last = (bars: Float64Array) => bars[bars.length - 6];

describe("bars that load during a replay", () => {
  it("shows a chart that was just added nothing after the replay time", () => {
    const chart = new FakeChart();
    const known = setBarsAt(chart as never, flat(100), 40);
    expect(last(known)).toBe(39);
    expect(chart.seen).toBe(39);
    // The later ones are there for the steps.
    expect(chart.bars).toHaveLength(600);
  });

  it("keeps to it after a switch to another symbol, also when the replay went on", () => {
    const chart = new FakeChart();
    setBarsAt(chart as never, flat(100), 40);
    const known = setBarsAt(chart as never, flat(200), 42);
    expect([last(known), chart.seen]).toEqual([41, 41]);
  });

  it("gives back every bar without a replay", () => {
    const bars = flat(10);
    expect(setBarsAt(new FakeChart() as never, bars, undefined)).toBe(bars);
  });
});
