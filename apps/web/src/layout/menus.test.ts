import { describe, expect, it, vi } from "vitest";
import { isMenuItem, type MenuEntry, type MenuItem } from "../ui/menu";
import {
  chartMenu,
  compareMenu,
  drawingMenu,
  watchMenu,
  watchSheet,
  type ChartMenuActions,
  type ChartMenuState,
  type DrawingMenuActions,
  type WatchMenuActions,
} from "./menus";

const labels = (list: MenuEntry[]) => list.map((e) => (isMenuItem(e) ? e.label : "-"));
const find = (list: MenuEntry[], label: string | RegExp) =>
  list.find(
    (e): e is MenuItem =>
      isMenuItem(e) &&
      (typeof label === "string" ? e.label === label : label.test(e.label)),
  )!;

describe("chart", () => {
  const actions = (): ChartMenuActions => ({
    addAlert: vi.fn(),
    trade: vi.fn(),
    copyPrice: vi.fn(),
    addToWatchlist: vi.fn(),
    goToDate: vi.fn(),
    resetView: vi.fn(),
    openIndicators: vi.fn(),
    openObjects: vi.fn(),
    removeIndicators: vi.fn(),
    removeDrawings: vi.fn(),
  });
  const state: ChartMenuState = {
    ticker: "AAPL",
    price: "201.50",
    alertPrice: "201.50",
    inWatchlist: false,
    indicators: 3,
    drawings: 2,
  };

  it("lists everything over the price pane", () => {
    expect(labels(chartMenu(state, actions()))).toEqual([
      "Add alert on AAPL at 201.50…",
      "Buy AAPL…",
      "Sell AAPL…",
      "-",
      "Copy price 201.50",
      "Add AAPL to watchlist",
      "-",
      "Go to date…",
      "Reset chart view",
      "Indicators…",
      "Objects on the chart",
      "-",
      "Remove all indicators (3)…",
      "Remove all drawings (2)…",
    ]);
  });

  it("leaves out what does not apply", () => {
    const list = labels(
      chartMenu(
        {
          ticker: "AAPL",
          alertPrice: "200.00",
          inWatchlist: true,
          indicators: 0,
          drawings: 0,
        },
        actions(),
      ),
    );
    expect(list).toEqual([
      "Add alert on AAPL at 200.00…",
      "Buy AAPL…",
      "Sell AAPL…",
      "-",
      "Go to date…",
      "Reset chart view",
      "Indicators…",
      "Objects on the chart",
    ]);
  });

  it("has no price before anything loaded", () => {
    const list = chartMenu(
      { ...state, price: undefined, alertPrice: undefined },
      actions(),
    );
    expect(labels(list)[0]).toBe("Add alert on AAPL…");
  });

  it("opens the ticket on the chosen side", () => {
    const a = actions();
    const list = chartMenu(state, a);
    find(list, "Sell AAPL…").run();
    expect(a.trade).toHaveBeenCalledExactlyOnceWith("sell");
    find(list, "Buy AAPL…").run();
    expect(a.trade).toHaveBeenLastCalledWith("buy");
  });
});

describe("drawing", () => {
  const actions = (): DrawingMenuActions => ({
    editText: vi.fn(),
    patch: vi.fn(),
    openObjects: vi.fn(),
    remove: vi.fn(),
  });

  it("offers text editing for text drawings only", () => {
    expect(
      labels(drawingMenu({ kind: "text", locked: false }, false, actions())),
    ).toEqual(["Edit text…", "Lock", "Hide", "-", "Objects on the chart", "-", "Remove"]);
    for (const kind of ["callout", "note", "price_label", "arrow_up"] as const)
      expect(labels(drawingMenu({ kind, locked: false }, false, actions()))[0]).toBe(
        "Edit text…",
      );
    expect(
      labels(drawingMenu({ kind: "trend_line", locked: false }, false, actions())),
    ).toEqual(["Lock", "Hide", "-", "Objects on the chart", "-", "Remove"]);
  });

  it("locks, unlocks and hides", () => {
    const a = actions();
    find(drawingMenu({ kind: "ray", locked: false }, false, a), "Lock").run();
    expect(a.patch).toHaveBeenLastCalledWith({ locked: true });
    find(drawingMenu({ kind: "ray", locked: true }, false, a), "Unlock").run();
    expect(a.patch).toHaveBeenLastCalledWith({ locked: false });
    find(drawingMenu({ kind: "ray", locked: false }, false, a), "Hide").run();
    expect(a.patch).toHaveBeenLastCalledWith({ visible: false });
  });

  it("does not edit or remove a locked drawing", () => {
    for (const [locked, all] of [
      [true, false],
      [false, true],
    ] as const) {
      const list = drawingMenu({ kind: "text", locked }, all, actions());
      expect(find(list, "Remove").disabled).toBe(true);
      expect(find(list, "Edit text…").disabled).toBe(true);
    }
    const free = drawingMenu({ kind: "text", locked: false }, false, actions());
    expect(find(free, "Remove").disabled).toBe(false);
  });
});

describe("watchlist", () => {
  const LIST = ["###Crypto", "BINANCE:BTCUSDT", "###Stocks", "ALPACA:AAPL"];
  const actions = (): WatchMenuActions => ({
    open: vi.fn(),
    addAlert: vi.fn(),
    trade: vi.fn(),
    copySymbol: vi.fn(),
    move: vi.fn(),
    addSection: vi.fn(),
    rename: vi.fn(),
    remove: vi.fn(),
  });

  it("lists the actions of a symbol", () => {
    const a = actions();
    const list = watchMenu(LIST, 1, a);
    expect(labels(list)).toEqual([
      "Open chart",
      "Add alert…",
      "Buy…",
      "Sell…",
      "Copy symbol",
      "-",
      "Move up",
      "Move down",
      "Add section above",
      "-",
      "Remove from watchlist",
    ]);
    find(list, "Move up").run();
    expect(a.move).toHaveBeenLastCalledWith(-1);
    find(list, "Remove from watchlist").run();
    expect(a.remove).toHaveBeenCalledOnce();
  });

  it("lists the actions of a section", () => {
    const a = actions();
    const list = watchMenu(LIST, 0, a);
    expect(labels(list)).toEqual([
      "Rename section…",
      "Move section up",
      "Move section down",
      "-",
      "Remove section, keep symbols",
    ]);
    find(list, "Move section down").run();
    expect(a.move).toHaveBeenLastCalledWith(1);
  });

  it("disables moves that lead nowhere", () => {
    const off = (i: number, label: RegExp) =>
      find(watchMenu(LIST, i, actions()), label).disabled;
    expect(off(3, /down/)).toBe(true);
    expect(off(3, /up/)).toBe(false);
    expect(off(0, /up/)).toBe(true);
    expect(off(2, /down/)).toBe(true);
    expect(off(2, /up/)).toBe(false);
  });
});

describe("watchlist sheet on phones", () => {
  const LIST = ["X", "###A", "a", "###B", "b"];
  const actions = () => ({
    move: vi.fn(),
    moveTo: vi.fn(),
    addSection: vi.fn(),
    rename: vi.fn(),
    remove: vi.fn(),
  });

  it("offers a symbol the other sections", () => {
    const a = actions();
    const sheet = watchSheet(LIST, 2, a);
    expect(labels(sheet.to)).toEqual(["No section", "B"]);
    sheet.to[1]!.run();
    expect(a.moveTo).toHaveBeenLastCalledWith(3);
    sheet.to[0]!.run();
    expect(a.moveTo).toHaveBeenLastCalledWith(-1);
    expect(labels(watchSheet(LIST, 0, a).to)).toEqual(["A", "B"]);
    expect(watchSheet(["a", "b"], 0, a).to).toEqual([]);
    expect(labels(sheet.rest)).toEqual(["Add section above", "Remove from watchlist"]);
  });

  it("moves, renames and removes a section", () => {
    const a = actions();
    const sheet = watchSheet(LIST, 3, a);
    expect(sheet.steps.map((s) => !s.disabled)).toEqual([true, false]);
    sheet.steps[0]!.run();
    expect(a.move).toHaveBeenLastCalledWith(-1);
    expect(sheet.to).toEqual([]);
    expect(labels(sheet.rest)).toEqual([
      "Rename section",
      "Remove section, keep symbols",
    ]);
  });
});

it("compared symbols: hide or show, settings, own chart, remove", () => {
  const a = { show: vi.fn(), settings: vi.fn(), openChart: vi.fn(), remove: vi.fn() };
  const list = compareMenu(true, a);
  expect(labels(list)).toEqual([
    "Hide",
    "Colour and scale…",
    "Open its chart",
    "-",
    "Remove",
  ]);
  find(list, "Hide").run();
  expect(a.show).toHaveBeenLastCalledWith(false);
  find(compareMenu(false, a), "Show").run();
  expect(a.show).toHaveBeenLastCalledWith(true);
});
