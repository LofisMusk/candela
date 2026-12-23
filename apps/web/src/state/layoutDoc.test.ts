import { describe, expect, it, vi } from "vitest";
import { DEFAULT_CHART } from "./chartState";
import {
  DEFAULT_CONTENT,
  isBareLayout,
  layoutReadable,
  readLayout,
  writeLayout,
  type LayoutContent,
} from "./layoutDoc";

const FIRST = DEFAULT_CONTENT.charts[0]!;
const LAYOUT: LayoutContent = {
  kind: "columns",
  shown: ["default", "chart-3"],
  sync: { symbol: false, interval: true, crosshair: false, time: true },
  charts: [
    {
      ...FIRST,
      volume: "hidden",
      scale: { mode: "log", inverted: true },
      indicators: [
        {
          uid: "u1",
          ref: { kind: "script", scriptId: "s", source: "indicator('x')" },
          inputs: { "0": 9 },
          visible: true,
        },
      ],
    },
    { ...FIRST, id: "chart-2", symbol: "X:HIDDEN", volume: "removed" },
    {
      ...FIRST,
      id: "chart-3",
      timeframe: "60",
      compare: {
        items: [{ symbol: "X:TWO", color: "#AB47BC", scale: "percent", visible: true }],
        scaleBefore: "log",
      },
      look: { ...DEFAULT_CHART.look, type: "renko" },
    },
  ],
};

describe("the stored layout", () => {
  it("is what docs/api-workspace.md describes", () => {
    expect(writeLayout(LAYOUT, undefined)).toMatchObject({
      version: 1,
      grid: { kind: "columns", charts: ["default", "chart-3"] },
      sync: { interval: true },
      charts: [
        {
          id: "default",
          symbol: "BINANCE:BTCUSDT",
          timeframe: "1D",
          look: { type: "candles", appearance: { grid: true } },
          compare: { items: [] },
          scale: { mode: "log", inverted: true },
          indicators: [
            { uid: "$volume", ref: { kind: "volume" }, visible: false },
            { uid: "u1", ref: { kind: "script" }, inputs: { "0": 9 }, visible: true },
          ],
        },
        { id: "chart-2", indicators: [] },
        { id: "chart-3", look: { type: "renko" }, compare: { scaleBefore: "log" } },
      ],
    });
  });

  it("reads back what it wrote", () => {
    for (const l of [LAYOUT, DEFAULT_CONTENT]) {
      const doc = writeLayout(l, undefined);
      expect(readLayout(doc)).toEqual(l);
      expect(writeLayout(l, doc)).toEqual(doc);
    }
  });

  it("keeps what this app does not know through a change", () => {
    const doc = writeLayout(LAYOUT, undefined) as Record<string, any>;
    doc.tabs = ["x"];
    doc.grid.ratio = [0.3, 0.7];
    doc.charts[0].look.type = "volumeCandles";
    doc.charts[0].indicators.push({
      uid: "u2",
      ref: { kind: "footprint" },
      visible: true,
    });
    doc.charts[0].indicators[1].pane = 2;
    doc.charts.push(
      { ...doc.charts[1], id: "chart-4" },
      { ...doc.charts[1], id: "chart-5" },
    );
    const read = readLayout(doc);
    expect(read.charts.map((c) => c.id)).toEqual([
      "default",
      "chart-2",
      "chart-3",
      "chart-4",
    ]);
    expect(writeLayout(read, doc)).toEqual(doc);

    read.charts[0]!.symbol = "X:NEW";
    read.shown = ["default", "chart-2"];
    const expected = structuredClone(doc);
    expected.charts[0].symbol = "X:NEW";
    expected.grid.charts = ["default", "chart-2"];
    expect(writeLayout(read, doc)).toEqual(expected);
  });

  it("loses what the user removed, however it was stored", () => {
    // As short as the contract allows, and with fields of a newer app.
    const stored = {
      version: 1,
      grid: { kind: "single", charts: ["default"] },
      charts: [
        {
          id: "default",
          symbol: "X:A",
          timeframe: "1D",
          compare: { items: [{ symbol: "X:B" }, { symbol: "X:C", width: 2 }] },
          indicators: [
            { uid: "$volume", ref: { kind: "volume" } },
            { uid: "u1", ref: { kind: "builtin", id: "rsi" } },
            { uid: "u2", ref: { kind: "builtin", id: "ema" }, pane: 2 },
            { uid: "u3", ref: { kind: "footprint" } },
          ],
        },
        { id: "b", symbol: "X:B", timeframe: "5", note: "n" },
      ],
    };
    const read = readLayout(stored);
    const chart = read.charts[0]!;
    expect([chart.indicators.length, chart.compare.items.length]).toEqual([2, 2]);
    expect(writeLayout(read, stored)).toEqual(stored);

    chart.volume = "removed";
    chart.indicators = [];
    chart.compare = { ...chart.compare, items: [] };
    read.charts.pop();
    const expected = structuredClone(stored) as Record<string, any>;
    expected.charts.pop();
    expected.charts[0].compare.items = [];
    expected.charts[0].indicators = [stored.charts[0]!.indicators![3]];
    const written = writeLayout(read, stored);
    expect(written).toEqual(expected);
    expect(readLayout(written)).toEqual(read);
  });

  it("makes the best of a document with holes", () => {
    expect(readLayout({ version: 1 })).toEqual(DEFAULT_CONTENT);
    const read = readLayout({
      version: 1,
      grid: { kind: "four", charts: ["gone", "b"] },
      charts: [{ id: "b", symbol: "X:B", timeframe: "5" }, { id: "b" }, { id: 3 }],
    });
    expect([read.kind, read.shown]).toEqual(["single", ["b"]]);
    expect(read.charts.map((c) => [c.id, c.symbol])).toEqual([
      ["default", "BINANCE:BTCUSDT"],
      ["b", "X:B"],
    ]);
    expect([layoutReadable({ version: 1 }), layoutReadable({ version: 2 })]).toEqual([
      true,
      false,
    ]);
  });

  it("knows a chart nobody worked on", () => {
    const with_ = (c: object): LayoutContent => ({
      ...DEFAULT_CONTENT,
      charts: [{ ...FIRST, ...c }],
    });
    expect(isBareLayout(with_({ symbol: "X:B", timeframe: "5" }))).toBe(true);
    expect(isBareLayout(with_({ volume: "hidden" }))).toBe(false);
    expect(isBareLayout(LAYOUT)).toBe(false);
  });
});

describe("the layouts of a browser and an account that meet", async () => {
  vi.stubGlobal("window", {
    matchMedia: () => ({ matches: false, addEventListener: () => undefined }),
    addEventListener: () => undefined,
  });
  vi.stubGlobal("document", {
    documentElement: { dataset: {} },
    addEventListener: () => undefined,
  });
  const { meetLayouts } = await import("./workspaceSync");
  const bare: LayoutContent = {
    ...DEFAULT_CONTENT,
    charts: [{ ...FIRST, symbol: "X:OTHER" }],
  };

  it("asks nothing when one of them has no work in it", async () => {
    const [choose, keep] = [vi.fn(), vi.fn()];
    const meet = meetLayouts(choose, keep);
    expect(await meet(bare, LAYOUT)).toBe(LAYOUT);
    expect(await meet(LAYOUT, bare)).toBe(LAYOUT);
    expect(await meet(LAYOUT, structuredClone(LAYOUT))).toEqual(LAYOUT);
    expect(choose).not.toHaveBeenCalled();
    expect(keep).not.toHaveBeenCalled();
  });

  it("stores nothing when the session ends while it asks", async () => {
    const { askLayout, layoutChoice, dropLayoutChoice } = await import("./workspaceSync");
    const keep = vi.fn(async () => undefined as void);
    const done = vi.fn();
    void Promise.resolve(
      meetLayouts(askLayout, keep)(LAYOUT, { ...LAYOUT, kind: "rows" }),
    ).then(done);
    const question = layoutChoice()!;
    dropLayoutChoice();
    expect(layoutChoice()).toBeUndefined();
    question.choose("browser");
    await new Promise((r) => setTimeout(r));
    expect(done).not.toHaveBeenCalled();
    expect(keep).not.toHaveBeenCalled();
  });

  it("asks once and stores the other one", async () => {
    const other: LayoutContent = { ...LAYOUT, kind: "single", shown: ["default"] };
    const choose = vi.fn(async () => "browser" as const);
    const keep = vi.fn(async () => undefined as void);
    keep.mockRejectedValueOnce(new Error("offline"));
    const meet = meetLayouts(choose, keep);
    await expect(meet(LAYOUT, other)).rejects.toThrow("offline");
    expect(await meet(LAYOUT, other)).toBe(LAYOUT);
    expect(choose).toHaveBeenCalledTimes(1);
    expect(keep).toHaveBeenLastCalledWith(other, expect.stringMatching(/^Before, /));
  });
});
