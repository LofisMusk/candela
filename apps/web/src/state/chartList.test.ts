import { describe, expect, it } from "vitest";
import { SCALE_PREFS_KEY, serializeScalePrefs } from "../chart/priceScale";
import { createChartList } from "./chartList";
import { DEFAULT_CHART } from "./chartState";
import { DEFAULT_LAYOUT, parseLayout, serializeLayout } from "./layout";

const memory = () => {
  const data = new Map<string, string>();
  return {
    data,
    getItem: (key: string) => data.get(key) ?? null,
    setItem: (key: string, value: string) => void data.set(key, value),
  };
};
const FIRST = { ...DEFAULT_CHART, symbol: "X:A", timeframe: "60" };
const open = (saved = DEFAULT_LAYOUT, storage = memory()) =>
  createChartList(FIRST, saved, storage);
const ids = (l: ReturnType<typeof open>) => l.shown().map((c) => c.id);
const symbols = (l: ReturnType<typeof open>) => l.charts().map((c) => c.symbol());

describe("the charts of the page", () => {
  it("starts with the one chart a user had", () => {
    const l = open();
    expect([l.kind(), ids(l), l.active().id]).toEqual(["single", ["default"], "default"]);
    expect(l.active().saved()).toEqual(FIRST);
  });

  it("fills new places with copies of the active chart, each on its own", () => {
    const storage = memory();
    storage.setItem(
      SCALE_PREFS_KEY,
      serializeScalePrefs(null, { mode: "log", inverted: true }),
    );
    const l = open(DEFAULT_LAYOUT, storage);
    const copied: string[] = [];
    l.setKind("three", { copy: (from, to) => copied.push(`${from.id} ${to.id}`) });
    expect(copied).toEqual(["default chart-2", "default chart-3"]);
    const [a, b, c] = l.shown();
    expect(b!.saved()).toEqual(FIRST);
    expect(b!.priceScale.state()).toMatchObject({ mode: "log", inverted: true });
    b!.setTimeframe("D");
    c!.setChartType("area");
    expect([a!.timeframe(), b!.timeframe(), c!.timeframe()]).toEqual(["60", "D", "60"]);
    expect(a!.chartLook().type).toBe("candles");
  });

  it("hides charts without a place and brings them back as they were", () => {
    const l = open();
    l.setKind("four");
    l.shown().forEach((c, i) => l.setSymbol(`X:${i}`, c));
    const [, , third] = l.shown();
    l.activate(third!);
    l.setKind("columns");
    expect([ids(l), l.active().id]).toEqual([["default", "chart-3"], "chart-3"]);
    l.setKind("single");
    expect(ids(l)).toEqual(["chart-3"]);
    l.setKind("four");
    expect(symbols(l)).toEqual(["X:0", "X:1", "X:2", "X:3"]);
    expect(ids(l)).toEqual(["default", "chart-2", "chart-3", "chart-4"]);
  });

  it("keeps the chart that leads a replay, which becomes active if it must", () => {
    const l = open();
    l.setKind("four");
    const [, leader, , last] = l.shown();
    l.activate(last!);
    l.setKind("columns", { keep: [leader!] });
    expect([ids(l), l.active()]).toEqual([["chart-2", "chart-4"], last]);
    l.setKind("single", { keep: [leader!] });
    expect([ids(l), l.active()]).toEqual([["chart-2"], leader]);
  });

  it("only makes charts on screen active", () => {
    const l = open();
    l.setKind("columns");
    const second = l.shown()[1]!;
    l.activate(second);
    l.setSymbol("X:B");
    expect(symbols(l)).toEqual(["X:A", "X:B"]);
    l.setKind("single");
    l.activate(l.charts()[0]!);
    expect(l.active()).toBe(second);
  });

  it("survives a reload", () => {
    const l = open();
    l.setKind("three");
    l.activate(l.shown()[1]!);
    l.setSymbol("X:B");
    l.setKind("rows");
    l.setSync("interval", true);
    const { layout } = parseLayout(serializeLayout(l.saved()));
    expect(layout).toEqual(l.saved());
    const again = open(layout);
    expect(again.saved()).toEqual(l.saved());
    expect([again.kind(), again.active().symbol()]).toEqual(["rows", "X:B"]);
    // The first chart is in the workspace, not in here a second time.
    expect(layout.charts.map((c) => c.id)).toEqual(["chart-2", "chart-3"]);
  });
});

describe("what charts share", () => {
  const two = () => {
    const l = open();
    l.setKind("columns");
    return l;
  };
  const frames = (l: ReturnType<typeof open>) => l.charts().map((c) => c.timeframe());

  it("is nothing but the crosshair until the user says so", () => {
    const l = two();
    expect(l.sync()).toEqual({
      symbol: false,
      interval: false,
      crosshair: true,
      time: false,
    });
    l.setSymbol("X:B");
    l.setTimeframe("D");
    expect([symbols(l), frames(l)]).toEqual([
      ["X:B", "X:A"],
      ["D", "60"],
    ]);
  });

  it("follows the active chart from the moment a switch is on", () => {
    const l = two();
    l.activate(l.shown()[1]!);
    l.setSymbol("X:B");
    l.setTimeframe("D");
    l.setSync("symbol", true);
    expect([symbols(l), frames(l)]).toEqual([
      ["X:B", "X:B"],
      ["60", "D"],
    ]);
    l.setSymbol("X:C");
    expect(symbols(l)).toEqual(["X:C", "X:C"]);
    l.setSync("interval", true);
    l.setTimeframe("5");
    expect(frames(l)).toEqual(["5", "5"]);
    // A range button brings its interval along; the view is the chart's own.
    l.selectRange("1M");
    expect(frames(l)[0]).toBe(l.active().timeframe());
    expect(l.shown().map((c) => c.pendingRange())).toEqual([null, "1M"]);
    l.setSync("symbol", false);
    l.setSymbol("X:D");
    expect(symbols(l)).toEqual(["X:C", "X:D"]);
  });

  it("leaves hidden charts alone until they are shown again", () => {
    const l = two();
    l.setSync("symbol", true);
    l.setKind("single");
    l.setSymbol("X:B");
    expect(symbols(l)).toEqual(["X:B", "X:A"]);
    l.setKind("columns");
    expect(symbols(l)).toEqual(["X:B", "X:B"]);
  });
});
