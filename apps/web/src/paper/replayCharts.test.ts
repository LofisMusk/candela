// A replay with several charts on screen: whose symbol the practice account trades, which
// live prices are hidden and which bars are forgotten.
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.hoisted(() => {
  const query = { matches: false, addEventListener: () => undefined };
  vi.stubGlobal("window", { matchMedia: () => query });
  vi.stubGlobal("document", {
    documentElement: { dataset: {} },
    addEventListener: () => undefined,
  });
});

import { hiddenByReplay, replay, replayChart } from "../chart/replay";
import type { ReplayHost } from "../chart/replayControl";
import { activeChart, chartList, setSymbol, symbol } from "../state/workspace";
import { currentDesk } from "./desk";
import type { PracticeEngine } from "./practice";
import { practice } from "./practiceStore";

const bar = (time: number) => new Float64Array([time, 1, 1, 1, 1, 1]);

/** A chart with bars from 1 to 100, one per unit of time. */
function mount(id: string) {
  const host: ReplayHost & { time: number | undefined } = {
    time: undefined,
    jump: (time: number) => void (host.time = time),
    follow: (time: number) => void (host.time = time),
    leave: () => void (host.time = undefined),
    covers: () => true,
    step: () => {
      host.time!++;
      return "stepped";
    },
    state: () => (host.time === undefined ? undefined : { time: host.time, end: false }),
  };
  replay.bind(id, host);
  return host;
}

const placed: string[] = [];
let last: { symbol: string; price: string; time: number } | null = null;
const engine = {
  setConfig: () => undefined,
  advance: (sym: string, _: string, __: Float64Array, time: number) =>
    void (last = { symbol: sym, price: "1", time }),
  state: () => ({
    config: { currency: "USD", starting_balance: "10000" },
    summary: { stats: { fills: 0 } },
    positions: [],
    orders: [],
    last,
    used: false,
  }),
  placeOrder: (json: string) => {
    placed.push((JSON.parse(json) as { symbol: string }).symbol);
    return {};
  },
  takeEvents: () => [],
  fills: () => [],
  free: () => undefined,
} as unknown as PracticeEngine;
const order = (sym: string) =>
  currentDesk()!.placeOrder(practice.account()!.id, { symbol: sym } as never);

describe("a replay with several charts", () => {
  beforeEach(() => {
    replay.leave();
    placed.length = 0;
    practice.bind(() => engine);
    chartList.setKind("three");
    ["X:A", "X:B", "X:C"].forEach((s, i) => chartList.setSymbol(s, chartList.shown()[i]));
    chartList.activate(chartList.shown()[0]!);
  });

  it("trades the symbol of the chart it started on, whichever is active", async () => {
    chartList.shown().forEach((c) => mount(c.id));
    chartList.activate(chartList.shown()[1]!);
    replay.jump(10);
    expect(replayChart().symbol()).toBe("X:B");
    practice.sync({ symbol: "X:B", context: "{}", flat: bar(9), time: 10 });
    chartList.activate(chartList.shown()[2]!);
    expect([symbol(), replayChart().symbol()]).toEqual(["X:C", "X:B"]);
    // Another chart's symbol: not a conflict, and nothing to trade here.
    expect(practice.conflict()).toBeUndefined();
    await expect(order("X:C")).rejects.toThrow("trades B");
    await order("X:B");
    expect(placed).toEqual(["X:B"]);
    // A symbol switch on a chart that follows leaves the account ready.
    setSymbol("X:D");
    expect(practice.ready()).toBe(true);
  });

  it("hides the live prices of every chart on screen", () => {
    const shown = () => ["X:A", "X:B", "X:C", "X:Z"].filter(hiddenByReplay);
    const mounted = chartList.shown().map((c) => {
      c.setMounted({} as never);
      return () => c.setMounted(undefined);
    });
    expect(shown()).toEqual([]);
    replay.jump(10);
    expect(shown()).toEqual(["X:A", "X:B", "X:C"]);
    chartList.shown()[2]!.setComparison({
      items: [{ symbol: "X:Z", color: "#fff", scale: "percent", visible: true }],
    });
    expect(shown()).toHaveLength(4);
    // On a phone only the active chart is there.
    mounted.forEach((unmount) => unmount());
    expect(shown()).toEqual(["X:A"]);
    replay.leave();
    expect(shown()).toEqual([]);
  });

  it("forgets the later bars of charts that are not on screen", () => {
    const [first, , hidden] = chartList.shown();
    for (const c of [first!, hidden!]) c.series.set("X:A", "1", bar(50));
    chartList.setKind("single");
    replay.jump(10);
    expect([first!.series.length, hidden!.series.length]).toEqual([1, 0]);
    expect(replayChart()).toBe(activeChart());
  });
});
