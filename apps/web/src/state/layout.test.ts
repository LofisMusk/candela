import { describe, expect, it } from "vitest";
import { DEFAULT_CHART } from "./chartState";
import {
  DEFAULT_LAYOUT,
  parseLayout,
  pickShown,
  serializeLayout,
  type SavedLayout,
} from "./layout";

const chart = (id: string, symbol = "X:A") => ({ ...DEFAULT_CHART, id, symbol });
const LAYOUT: SavedLayout = {
  kind: "columns",
  active: "chart-3",
  shown: ["default", "chart-3"],
  sync: { symbol: true, interval: false, crosshair: false, time: true },
  charts: [chart("chart-2"), chart("chart-3", "X:B")],
};
const parse = (v: unknown) => parseLayout(JSON.stringify(v));

describe("the saved layout", () => {
  it("reads back what was saved", () => {
    expect(parseLayout(serializeLayout(LAYOUT))).toEqual({
      layout: LAYOUT,
      writable: true,
    });
  });

  it("is one chart when nothing usable is saved", () => {
    const one = { layout: DEFAULT_LAYOUT, writable: true };
    for (const raw of [null, undefined, "", "{", "[]", "3", '{"version":0}'])
      expect(parseLayout(raw)).toEqual(one);
    expect(parse({ version: 1 })).toEqual(one);
  });

  it("has no time sync in a layout from before there was one", () => {
    const sync = { symbol: true, interval: true, crosshair: true };
    const { layout, writable } = parse({ ...LAYOUT, version: 1, sync });
    expect(layout.sync).toEqual({ ...sync, time: false });
    expect(writable).toBe(true);
  });

  it("does not write over what a newer version saved", () => {
    expect(parse({ ...LAYOUT, version: 2 })).toEqual({
      layout: DEFAULT_LAYOUT,
      writable: false,
    });
  });

  it("drops broken charts and never leaves a place empty", () => {
    const { layout } = parse({
      ...LAYOUT,
      version: 1,
      kind: "four",
      active: "gone",
      charts: [chart("default"), chart("a"), chart("a"), null, { id: "" }],
    });
    expect(layout.charts.map((c) => c.id)).toEqual(["a"]);
    expect([layout.kind, layout.active, layout.shown]).toEqual([
      "single",
      "default",
      ["default"],
    ]);
  });

  it("always shows the active chart, in as many places as the split has", () => {
    const { layout } = parse({ ...LAYOUT, version: 1, shown: ["default", "chart-2"] });
    expect(layout.shown).toEqual(["default", "chart-3"]);
    expect(parse({ ...LAYOUT, version: 1, shown: 7 }).layout.shown).toHaveLength(2);
  });

  it("keeps at most four charts", () => {
    const charts = ["a", "b", "c", "d"].map((id) => chart(id));
    expect(parse({ version: 1, kind: "four", charts }).layout.charts).toHaveLength(3);
  });
});

describe("pickShown", () => {
  const all = ["1", "2", "3", "4"];
  it("prefers what must stay, then what was on screen", () => {
    expect(pickShown(all, 2, ["4"], ["2", "3", "4"])).toEqual(["2", "4"]);
    expect(pickShown(all, 1, ["3", "1"], ["1", "3"])).toEqual(["3"]);
    expect(pickShown(all, 3, ["4"], ["4"])).toEqual(["1", "2", "4"]);
    expect(pickShown(all, 2, ["9"], [])).toEqual(["1", "2"]);
  });
});
