// Two charts and one set of drawings per symbol: what one chart changes shows on the other
// and is saved once. Signed out, so nothing goes over the network.
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  DrawingChanges,
  DrawingJson,
  DrawingTool,
  SetDrawingsResult,
} from "./types";

vi.hoisted(() => {
  const query = { matches: false, addEventListener: () => undefined };
  vi.stubGlobal("window", { matchMedia: () => query });
});
const active = vi.hoisted(() => ({ chart: undefined as unknown }));
vi.mock("../state/workspace", async () => {
  const { createSignal } = await import("solid-js");
  const [chart, setChart] = createSignal<unknown>();
  Object.defineProperty(active, "chart", { get: chart, set: (c) => setChart(() => c) });
  return { activeChart: chart };
});

import { redo, undo, undoLabel } from "../history/store";
import { DEFAULT_CHART, createChartState } from "../state/chartState";
import * as store from "./store";

const none = (): DrawingChanges => ({
  created: [],
  updated: [],
  removed: [],
  tool: false,
  selection: false,
  hidden: false,
  progress: false,
});

/** The engine's side: a list, a change log and a tool. */
class FakeEngine {
  list: DrawingJson[] = [];
  log: DrawingChanges | undefined;
  tool: DrawingTool | null = null;
  selected: string | undefined;
  prefix = "";
  sets = 0;
  private made = 0;

  /** The user finishes a drawing. */
  draw(price: number, tool = false): string {
    const id = `${this.prefix}${++this.made}`;
    this.list.push({ id, kind: "horizontal_line", points: [{ price }] } as never);
    this.note().created.push(id);
    if (tool) {
      this.tool = null;
      this.note().tool = true;
    }
    return id;
  }
  move(id: string, price: number) {
    this.list = this.list.map((d) =>
      d.id === id ? ({ ...d, points: [{ price }] } as never) : d,
    );
    this.note().updated.push(id);
  }
  /** The user finishes a drawing of `kind` with `style` and selects it. */
  add(kind: string, style: object, locked = false): string {
    const id = `${this.prefix}${++this.made}`;
    const points = [{ time: 1, price: 1 }];
    this.list.push({ id, kind, points, style, locked, visible: true } as never);
    this.note().created.push(id);
    this.selected = id;
    return id;
  }
  /** A shortcut such as `Alt+T`. */
  shortcut(tool: DrawingTool) {
    this.tool = tool;
    this.note().tool = true;
  }
  prices = () => this.list.map((d) => d.points[0]!.price);
  private note = () => (this.log ??= none());

  // DrawingApi
  setDrawings(json: string): SetDrawingsResult {
    this.sets++;
    this.list = JSON.parse(json) as DrawingJson[];
    this.log = undefined;
    this.selected = undefined;
    return { loaded: this.list.length, skipped: [] };
  }
  drawings = () => this.list;
  takeDrawingChanges() {
    const log = this.log;
    this.log = undefined;
    return log;
  }
  setDrawingIdPrefix = (prefix: string) => void (this.prefix = prefix);
  setDrawingTool(tool: DrawingTool | null) {
    this.half = undefined;
    this.tool = tool;
  }
  drawingTool = () => this.tool ?? undefined;
  selectedDrawing = () => this.selected;
  selectDrawing = (id: string | null) => void (this.selected = id ?? undefined);
  updateDrawing(id: string, patch: string) {
    this.list = this.list.map((d) => {
      if (d.id !== id) return d;
      const { style, ...rest } = JSON.parse(patch) as Partial<DrawingJson>;
      const merged = Object.entries({ ...d.style, ...style }).filter(
        ([, v]) => v !== null,
      );
      return { ...d, ...rest, style: Object.fromEntries(merged) };
    });
    return true;
  }
  drawingKinds = () => [
    {
      kind: "trend_line",
      options: ["color", "line"],
      style: { width: 1, lineStyle: "solid" },
    },
    { kind: "text", options: ["color", "text"], style: { fontSize: 14 } },
  ];
  defaults: Record<string, unknown> = {};
  setDrawingDefaults = (json: string) =>
    void (this.defaults = JSON.parse(json) as Record<string, unknown>);
  /** A drawing that has its first point but not the last one. */
  half: { kind: string } | undefined;
  drawingProgress = () => this.half;
  /** The user puts the first point of a trend line. */
  begin() {
    this.half = { kind: "trend_line" };
    this.note().progress = true;
  }
  canZoomBack = () => false;
  drawingsHidden = () => false;
  setMagnet = () => undefined;
  setStayInDrawingMode = () => undefined;
  setDrawingsLocked = () => undefined;
  setDrawingsHidden = () => undefined;
}

let n = 0;
/** A symbol no other test used: signed out, its drawings stay in memory. */
let symbol = "";
beforeEach(() => {
  symbol = `X:T${++n}`;
});

const opened: store.DrawingBinding[] = [];
beforeEach(() => {
  for (const b of opened.splice(0)) b.unbind();
});

function open(sym = symbol) {
  const chart = createChartState(`c${opened.length}`, DEFAULT_CHART, undefined);
  const engine = new FakeEngine();
  const binding = store.bindDrawings(chart, engine as never, () => undefined);
  opened.push(binding);
  binding.load(sym);
  return { chart, engine, ...binding };
}

describe("drawings on two charts", () => {
  it("shows a change on every chart of the symbol, and only there", () => {
    const [a, b, other] = [open(), open(), open(`${symbol}B`)];
    active.chart = a.chart;
    const id = a.engine.draw(1);
    a.poll();
    expect(b.engine.prices()).toEqual([1]);
    expect(other.engine.prices()).toEqual([]);
    // Moving it on the second chart comes back to the first.
    b.engine.move(id, 5);
    b.poll();
    expect(a.engine.prices()).toEqual([5]);
    // A chart opened later has it too.
    expect(open().engine.prices()).toEqual([5]);
  });

  it("does not echo: a chart that is told does not tell", () => {
    const [a, b] = [open(), open()];
    const sets = () => [a.engine.sets, b.engine.sets];
    const [a0, b0] = sets();
    a.engine.draw(1);
    a.poll();
    b.poll();
    a.poll();
    expect(sets()).toEqual([a0, b0! + 1]);
  });

  it("keeps both when two charts changed before either was read", () => {
    const [a, b] = [open(), open()];
    a.engine.draw(1);
    b.engine.draw(2);
    a.poll();
    b.poll();
    expect(a.engine.prices().sort()).toEqual([1, 2]);
    expect(b.engine.prices().sort()).toEqual([1, 2]);
  });

  it("gives each chart ids of its own", () => {
    const [a, b] = [open(), open()];
    expect(a.engine.draw(1)).not.toBe(b.engine.draw(1));
  });

  it("keeps the selection of a chart when another one changes something", () => {
    const [a, b] = [open(), open()];
    active.chart = a.chart;
    const id = a.engine.draw(1);
    a.poll();
    store.selectDrawing(id);
    b.engine.draw(2);
    b.poll();
    expect(a.engine.selected).toBe(id);
    expect(store.selectedDrawing()?.id).toBe(id);
    // The toolbar follows the active chart, which has nothing selected.
    active.chart = b.chart;
    expect(store.selectedDrawing()).toBeUndefined();
    expect(store.drawingCount()).toBe(2);
  });

  it("undoes on both, and leaves the drawings of another symbol alone", () => {
    const [a, b, other] = [open(), open(), open(`${symbol}B`)];
    active.chart = a.chart;
    a.engine.draw(1);
    a.poll();
    other.engine.draw(9);
    other.poll();
    undo();
    expect([a, b, other].map((c) => c.engine.prices())).toEqual([[], [], [9]]);
    redo();
    expect(b.engine.prices()).toEqual([1]);
    active.chart = other.chart;
    undo();
    expect([a, b, other].map((c) => c.engine.prices())).toEqual([[1], [1], []]);
  });

  it("removes all drawings of the symbol from both as one step", () => {
    const [a, b] = [open(), open()];
    active.chart = b.chart;
    a.engine.draw(1);
    a.poll();
    // Not read yet when the user presses "Remove all".
    a.engine.draw(2);
    store.removeAllDrawings();
    expect([a.engine.prices(), b.engine.prices()]).toEqual([[], []]);
    expect(undoLabel()).toBeDefined();
    undo();
    expect([a.engine.prices(), b.engine.prices()]).toEqual([
      [1, 2],
      [1, 2],
    ]);
  });

  it("has one tool for all charts, put away by the chart that used it", () => {
    const [a, b] = [open(), open()];
    store.pickTool("trend_line");
    expect([a.engine.tool, b.engine.tool]).toEqual(["trend_line", "trend_line"]);
    b.engine.draw(1, true);
    b.poll();
    expect(a.engine.tool).toBeNull();
    expect(store.activeTool()).toBeNull();
  });

  it("drops what is half drawn when another chart becomes active, not the tool", () => {
    const [a, b] = [open(), open()];
    active.chart = a.chart;
    store.pickTool("trend_line");
    a.engine.begin();
    a.poll();
    expect([store.drawingProgress(), undoLabel()]).toEqual([
      { kind: "trend_line" },
      "unfinished drawing",
    ]);
    active.chart = b.chart;
    expect(a.engine.half).toBeUndefined();
    expect(store.drawingProgress()).toBeUndefined();
    expect(undoLabel()).not.toBe("unfinished drawing");
    expect([store.activeTool(), a.engine.tool, b.engine.tool]).toEqual(
      Array(3).fill("trend_line"),
    );
    // Back on the first chart there is nothing half drawn either.
    active.chart = a.chart;
    expect(store.drawingProgress()).toBeUndefined();
    store.pickTool(null);
    expect(b.engine.tool).toBeNull();
  });

  it("saves what was just finished on the chart that is left, and its selection goes", () => {
    const [a, b] = [open(), open()];
    active.chart = a.chart;
    const id = a.engine.draw(1);
    a.engine.selectDrawing(id);
    // No frame in between.
    active.chart = b.chart;
    expect(b.engine.prices()).toEqual([1]);
    expect(a.engine.selected).toBeUndefined();
    expect(store.selectedDrawing()).toBeUndefined();
    undo();
    expect([a.engine.prices(), b.engine.prices()]).toEqual([[], []]);
  });
});

describe("the style of new drawings", () => {
  const RED = "#F23645FF";
  const start = (kind: string, style: object, locked = false) => {
    const [a, b] = [open(), open()];
    active.chart = a.chart;
    a.engine.add(kind, style, locked);
    a.poll();
    return { a, b, drawing: () => a.engine.list[0]! };
  };

  it("is the one last used for the kind, on every chart", () => {
    const { a, b } = start("trend_line", { width: 1, lineStyle: "solid" });
    store.patchSelected({ style: { color: RED } });
    const want = { style: { color: RED, width: 1, lineStyle: "solid" } };
    expect([a.engine.defaults.trend_line, b.engine.defaults.trend_line]).toEqual([
      want,
      want,
    ]);
    // Also on a chart opened later.
    expect(open().engine.defaults.trend_line).toEqual(want);
    // Undo takes back the change of this drawing, not what was learned from it.
    undo();
    expect(store.selectedDrawing()?.style.color).toBeUndefined();
    expect(a.engine.defaults.trend_line).toEqual(want);
    store.patchSelected({ style: { color: null } });
    expect(a.engine.defaults.trend_line).toEqual({
      style: { width: 1, lineStyle: "solid" },
    });
  });

  it("does not learn text or lock", () => {
    const { a } = start("text", { text: "Text", fontSize: 14 });
    const before = a.engine.defaults.text;
    store.patchDrawing(a.engine.list[0]!.id, { style: { text: "secret" } });
    store.patchSelected({ locked: true });
    expect(a.engine.defaults.text).toEqual(before);
    store.patchSelected({ style: { fontSize: 20 } });
    expect(a.engine.defaults.text).toEqual({ style: { fontSize: 20 } });
  });

  it("applies a template as one step and remembers it", () => {
    const { a, b, drawing } = start("trend_line", { color: RED, width: 3 });
    const template = { style: { width: 4, lineStyle: "dashed", glow: 2 }, extra: 1 };
    expect(store.applyDrawingSettings("trend_line", template)).toBe(true);
    expect(drawing()).toMatchObject({ points: [{ price: 1 }], locked: false });
    // No colour in the template: the theme's.
    expect(drawing().style).toEqual({ width: 4, lineStyle: "dashed" });
    expect(b.engine.list[0]!.style).toEqual({ width: 4, lineStyle: "dashed" });
    expect(a.engine.defaults.trend_line).toEqual({
      style: { width: 4, lineStyle: "dashed" },
    });
    undo();
    expect(drawing().style).toEqual({ color: RED, width: 3 });
  });

  it("goes back to the kind's default", () => {
    const { a, drawing } = start("trend_line", { color: RED, width: 3 });
    store.patchSelected({ style: { width: 5 } });
    expect(store.applyDrawingSettings("trend_line", undefined)).toBe(true);
    expect(drawing().style).toEqual({ width: 1, lineStyle: "solid" });
    expect(a.engine.defaults.trend_line).toBeUndefined();
  });

  it("leaves locked drawings and other kinds alone", () => {
    const { a, drawing } = start("trend_line", { width: 3 }, true);
    const template = { style: { width: 9 } };
    expect(store.applyDrawingSettings("trend_line", template)).toBe(false);
    store.patchSelected({ locked: false });
    expect(store.applyDrawingSettings("text", template)).toBe(false);
    store.toggleLockAll();
    expect(store.applyDrawingSettings("trend_line", template)).toBe(false);
    store.toggleLockAll();
    expect(drawing().style).toEqual({ width: 3 });
    expect(a.engine.defaults.trend_line).toBeUndefined();
  });
});

it("remembers the tool of a group that a shortcut picked", () => {
  const a = open();
  a.engine.shortcut("ray");
  a.poll();
  expect(store.drawingPrefs().last.lines).toBe("ray");
  // Putting the tool away does not change that.
  store.pickTool(null);
  expect(store.drawingPrefs().last.lines).toBe("ray");
});
