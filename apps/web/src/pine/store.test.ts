// The indicators of two charts: separate lists, separate undo steps.
import { describe, expect, it, vi } from "vitest";

vi.hoisted(() => {
  const query = { matches: false, addEventListener: () => undefined };
  vi.stubGlobal("window", { matchMedia: () => query });
});
const active = vi.hoisted(() => ({ chart: undefined as unknown }));
vi.mock("../state/workspace", () => ({ activeChart: () => active.chart }));

import { undo, redo, undoLabel } from "../history/store";
import { DEFAULT_CHART, createChartState } from "../state/chartState";
import {
  VOLUME_UID,
  addChartIndicator,
  chartIndicators,
  removeAllIndicators,
  removeChartIndicator,
} from "./store";

const chart = (id: string) => createChartState(id, DEFAULT_CHART, undefined);
const ids = (c: ReturnType<typeof chart>) =>
  chartIndicators(c).map((i) => i.ref.kind === "builtin" && i.ref.id);

describe("indicators of two charts", () => {
  it("adds to the active chart and undoes only its steps", () => {
    const [a, b] = [chart("a"), chart("b")];
    active.chart = a;
    addChartIndicator({ kind: "builtin", id: "sma" });
    active.chart = b;
    addChartIndicator({ kind: "builtin", id: "rsi" });
    removeChartIndicator(VOLUME_UID);
    expect([ids(a), ids(b)]).toEqual([["sma"], ["rsi"]]);
    expect([a.volumePref(), b.volumePref()]).toEqual(["shown", "removed"]);

    active.chart = a;
    undo();
    expect([ids(a), ids(b), b.volumePref()]).toEqual([[], ["rsi"], "removed"]);
    expect(undoLabel()).toBeUndefined();

    active.chart = b;
    undo();
    undo();
    expect([ids(b), b.volumePref()]).toEqual([[], "shown"]);
    // The redo of the first chart is still there.
    active.chart = a;
    redo();
    expect([ids(a), ids(b)]).toEqual([["sma"], []]);
  });

  it("clears one chart only", () => {
    const [a, b] = [chart("c"), chart("d")];
    for (const c of [a, b]) {
      active.chart = c;
      addChartIndicator({ kind: "builtin", id: "sma" });
    }
    removeAllIndicators();
    expect([ids(a), ids(b)]).toEqual([["sma"], []]);
  });

  it("removes from the chart it is told, active or not", () => {
    const [a, b] = [chart("e"), chart("f")];
    active.chart = a;
    const uid = addChartIndicator({ kind: "builtin", id: "sma" });
    active.chart = b;
    removeChartIndicator(uid, a);
    expect(ids(a)).toEqual([]);
  });
});
