import { beforeEach, describe, expect, it, vi } from "vitest";
import { SCALE_PREFS_KEY } from "../chart/priceScale";
import { DEFAULT_CHART, createChartState, parseChart } from "./chartState";

const memory = () => {
  const data = new Map<string, string>();
  return {
    data,
    getItem: (key: string) => data.get(key) ?? null,
    setItem: (key: string, value: string) => void data.set(key, value),
  };
};

describe("a chart's state", () => {
  it("is its own", () => {
    const [a, b] = ["a", "b"].map((id) => createChartState(id, DEFAULT_CHART, undefined));
    a!.setSymbol("X:ONE");
    a!.selectRange("1D");
    a!.setChartType("renko");
    a!.setVolumePref("hidden");
    a!.goToDate(5);
    a!.series.set("X:ONE", "1", new Float64Array([1, 2, 3, 4, 5, 6]));
    a!.seriesChanged();
    expect(b!.saved()).toEqual(DEFAULT_CHART);
    expect([b!.pendingRange(), b!.dateRequest(), b!.seriesVersion()]).toEqual([
      null,
      undefined,
      0,
    ]);
    expect(b!.series.length).toBe(0);
    expect(a!.saved()).toMatchObject({
      symbol: "X:ONE",
      timeframe: "1",
      volume: "hidden",
      look: { type: "renko" },
    });
  });

  it("reads back what it saved", () => {
    const a = createChartState("a", DEFAULT_CHART, undefined);
    a.setSymbol("X:ONE");
    a.setChartType("area");
    a.setComparison({
      items: [{ symbol: "X:TWO", color: "#AB47BC", scale: "percent", visible: false }],
      scaleBefore: "log",
    });
    expect(parseChart(JSON.parse(JSON.stringify(a.saved())))).toEqual(a.saved());
  });

  it("takes the default for what it cannot read", () => {
    expect(parseChart({ symbol: 1, timeframe: null, volume: "loud", look: [] })).toEqual(
      DEFAULT_CHART,
    );
  });

  it("keeps the price scale under its id", () => {
    const storage = memory();
    storage.setItem(
      SCALE_PREFS_KEY,
      JSON.stringify({
        version: 1,
        layouts: { default: { mode: "log", inverted: true } },
      }),
    );
    const of = (id: string) =>
      createChartState(id, DEFAULT_CHART, storage).priceScale.state();
    expect(of("default")).toMatchObject({ mode: "log", inverted: true });
    expect(of("other")).toMatchObject({ mode: "normal", inverted: false });
  });
});

describe("the workspace", () => {
  const SAVED = {
    ...DEFAULT_CHART,
    symbol: "BINANCE:ETHUSDT",
    timeframe: "60",
    volume: "hidden",
    watchlist: ["###A", "X:ONE"],
    theme: "light",
  };
  beforeEach(() => {
    vi.resetModules();
    vi.stubGlobal("window", {
      matchMedia: () => ({ matches: false, addEventListener: () => undefined }),
    });
    vi.stubGlobal("document", { documentElement: { dataset: {} } });
  });

  it("opens the chart a user had before and saves it the same way", async () => {
    const storage = memory();
    storage.setItem("candela.workspace.v1", JSON.stringify(SAVED));
    vi.stubGlobal("localStorage", storage);
    const ws = await import("./workspace");
    expect([ws.symbol(), ws.timeframe(), ws.volumePref(), ws.watchlist()]).toEqual([
      "BINANCE:ETHUSDT",
      "60",
      "hidden",
      ["###A", "X:ONE"],
    ]);
    // The id its indicators and price scale are stored under.
    expect(ws.activeChart().id).toBe("default");
    expect(JSON.parse(storage.data.get("candela.workspace.v1")!)).toEqual(SAVED);
    ws.setSymbol("X:ONE");
    expect(JSON.parse(storage.data.get("candela.workspace.v1")!)).toEqual({
      ...SAVED,
      symbol: "X:ONE",
    });
  });

  it("keeps the old chart as the first of several, saved as before", async () => {
    const storage = memory();
    storage.setItem("candela.workspace.v1", JSON.stringify(SAVED));
    vi.stubGlobal("localStorage", storage);
    let ws = await import("./workspace");
    expect(ws.chartList.shown()).toEqual([ws.activeChart()]);
    ws.chartList.setKind("columns");
    ws.chartList.activate(ws.chartList.shown()[1]!);
    ws.setSymbol("X:TWO");
    // What an older version of the app would open.
    expect(JSON.parse(storage.data.get("candela.workspace.v1")!)).toEqual(SAVED);
    vi.resetModules();
    ws = await import("./workspace");
    expect(ws.chartList.shown().map((c) => c.symbol())).toEqual([
      "BINANCE:ETHUSDT",
      "X:TWO",
    ]);
    expect(ws.symbol()).toBe("X:TWO");
  });

  it("leaves a layout of a newer version alone", async () => {
    const storage = memory();
    const newer = JSON.stringify({ version: 9, kind: "eight" });
    storage.setItem("candela.workspace.v1", JSON.stringify(SAVED));
    storage.setItem("candela.layouts.v1", newer);
    vi.stubGlobal("localStorage", storage);
    const ws = await import("./workspace");
    ws.chartList.setKind("columns");
    expect(ws.symbol()).toBe("BINANCE:ETHUSDT");
    expect(storage.data.get("candela.layouts.v1")).toBe(newer);
  });
});
