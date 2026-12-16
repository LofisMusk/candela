import { describe, expect, it } from "vitest";
import {
  NONE,
  dateTime,
  diagnosticText,
  money,
  overviewMetrics,
  percent,
  performanceRows,
  propertyRows,
  ratio,
  scriptKindCache,
  tradeRows,
} from "./format";
import type { PineCompileResult, PineScriptKind } from "../pine/types";
import type { StrategyPerf, StrategyReport, StrategyTrade } from "./types";

describe("scriptKindCache", () => {
  // Stands in for compilePine: the kind comes from the engine, not the source text.
  const fakeCompile = (kinds: Record<string, PineScriptKind | null>) => {
    const calls: string[] = [];
    const compile = (source: string): PineCompileResult => {
      calls.push(source);
      const kind = kinds[source] ?? null;
      return kind === "indicator" || kind === "strategy"
        ? { ok: true, diagnostics: [], upgraded: false, kind, ...info }
        : { ok: false, kind, diagnostics: [] };
    };
    return { calls, compile };
  };
  const info = {
    title: "t",
    shortTitle: "t",
    overlay: false,
    precision: null,
    format: "inherit",
    inputs: [],
    outputs: [],
    alertConditions: [],
  };

  it("returns compilePine's kind, also for failed compiles", () => {
    const { compile } = fakeCompile({ s: "strategy", i: "indicator", l: "library" });
    const kindOf = scriptKindCache(compile);
    expect(kindOf("s")).toBe("strategy");
    expect(kindOf("i")).toBe("indicator");
    expect(kindOf("l")).toBe("library");
    expect(kindOf("none")).toBeNull();
    expect(kindOf("")).toBeNull();
    expect(kindOf(undefined)).toBeNull();
  });

  it("compiles each source once", () => {
    const { calls, compile } = fakeCompile({ s: "strategy" });
    const kindOf = scriptKindCache(compile);
    kindOf("s");
    kindOf("s");
    kindOf("none");
    kindOf("none");
    expect(calls).toEqual(["s", "none"]);
  });

  it("does not cache while the engine is missing", () => {
    let engine: ((s: string) => PineCompileResult) | undefined;
    const kindOf = scriptKindCache((s) => engine?.(s));
    expect(kindOf("s")).toBeNull();
    engine = fakeCompile({ s: "strategy" }).compile;
    expect(kindOf("s")).toBe("strategy");
  });

  it("evicts the oldest source past the limit", () => {
    const { calls, compile } = fakeCompile({});
    const kindOf = scriptKindCache(compile, 2);
    kindOf("a");
    kindOf("b");
    kindOf("c"); // evicts "a"
    kindOf("b");
    kindOf("a");
    expect(calls).toEqual(["a", "b", "c", "a"]);
  });
});

describe("number formats", () => {
  it("formats money with a real minus and optional plus", () => {
    expect(money(1234.5, "USD")).toBe("1,234.50 USD");
    expect(money(-12.3, "USD")).toBe("−12.30 USD");
    expect(money(12.3, "USD", true)).toBe("+12.30 USD");
    expect(money(-0.001, "USD", true)).toBe("0.00 USD");
    expect(money(5, "")).toBe("5.00");
    expect(money(null, "USD")).toBe(NONE);
  });

  it("formats percent, ratios and missing values", () => {
    expect(percent(12.345)).toBe("12.35%");
    expect(percent(-3, true)).toBe("−3.00%");
    expect(percent(NaN)).toBe(NONE);
    expect(ratio(1.23456)).toBe("1.235");
    expect(ratio(-0.5)).toBe("−0.500");
    expect(ratio(null)).toBe(NONE);
  });

  it("formats dates in UTC by default", () => {
    expect(dateTime(Date.UTC(2025, 2, 14, 9, 30))).toBe("2025-03-14 09:30");
    expect(dateTime(Date.UTC(2025, 2, 14, 9, 30), "America/New_York")).toBe(
      "2025-03-14 05:30",
    );
    expect(dateTime(null)).toBe(NONE);
  });

  it("describes diagnostics", () => {
    const d = {
      severity: "error" as const,
      message: "Division by zero",
      line: 4,
      column: 1,
      endLine: 4,
      endColumn: 2,
      from: 0,
      to: 1,
      byteStart: 0,
      byteEnd: 1,
    };
    expect(diagnosticText(d)).toBe("Line 4: Division by zero");
    expect(diagnosticText({ ...d, barIndex: 120 })).toBe(
      "Line 4: Division by zero (at bar 120)",
    );
  });
});

const perf = (over: Partial<StrategyPerf> = {}): StrategyPerf => ({
  netProfit: 0,
  netProfitPercent: 0,
  grossProfit: 0,
  grossProfitPercent: 0,
  grossLoss: 0,
  grossLossPercent: 0,
  profitFactor: null,
  commissionPaid: 0,
  maxContractsHeld: 0,
  openPl: 0,
  openPlPercent: 0,
  totalClosedTrades: 0,
  totalOpenTrades: 0,
  winningTrades: 0,
  losingTrades: 0,
  evenTrades: 0,
  percentProfitable: null,
  avgTrade: null,
  avgTradePercent: null,
  avgWinningTrade: null,
  avgWinningTradePercent: null,
  avgLosingTrade: null,
  avgLosingTradePercent: null,
  ratioAvgWinLoss: null,
  largestWinningTrade: null,
  largestWinningTradePercent: null,
  largestLosingTrade: null,
  largestLosingTradePercent: null,
  avgBarsInTrades: null,
  avgBarsInWinningTrades: null,
  avgBarsInLosingTrades: null,
  ...over,
});

const trade = (over: Partial<StrategyTrade>): StrategyTrade => ({
  tradeNum: 1,
  direction: "long",
  open: false,
  entryId: "Long",
  entryComment: "",
  entryBarIndex: 10,
  entryTime: Date.UTC(2025, 0, 2),
  entryPrice: 100,
  exitId: "Exit",
  exitComment: "",
  exitBarIndex: 15,
  exitTime: Date.UTC(2025, 0, 7),
  exitPrice: 110,
  qty: 1,
  profit: 9.5,
  profitPercent: 9.5,
  commission: 0.5,
  cumulativeProfit: 9.5,
  runUp: 12,
  runUpPercent: 12,
  drawdown: 2,
  drawdownPercent: 2,
  barsInTrade: 5,
  ...over,
});

const report: StrategyReport = {
  currency: "USD",
  props: {
    initialCapital: 10000,
    currency: "NONE",
    defaultQtyType: "percent_of_equity",
    defaultQtyValue: 10,
    pyramiding: 1,
    commissionType: "percent",
    commissionValue: 0.1,
    slippage: 2,
    marginLong: 100,
    marginShort: 100,
    processOrdersOnClose: false,
    calcOnEveryTick: false,
    calcOnOrderFills: true,
    closeEntriesRule: "FIFO",
    backtestFillLimitsAssumption: 0,
    riskFreeRate: 2,
    qtyStep: null,
  },
  initialCapital: 10000,
  finalEquity: 10042.25,
  performance: {
    all: perf({
      netProfit: 42.25,
      netProfitPercent: 0.4225,
      totalClosedTrades: 3,
      winningTrades: 2,
      percentProfitable: 66.6667,
      profitFactor: 2.5,
      avgTrade: 14.0833,
      avgTradePercent: 1.2,
      avgBarsInTrades: 4.6,
      grossLoss: 7,
    }),
    long: perf({ netProfit: 50 }),
    short: perf({ netProfit: -7.75 }),
  },
  maxDrawdown: 12.5,
  maxDrawdownPercent: 0.125,
  maxRunUp: 60,
  maxRunUpPercent: 0.6,
  sharpeRatio: null,
  sortinoRatio: 0.81234,
  buyHoldReturn: -100,
  buyHoldReturnPercent: -1,
  trades: [
    trade({ tradeNum: 1 }),
    trade({ tradeNum: 2, direction: "short", profit: -7.75, cumulativeProfit: 1.75 }),
    trade({
      tradeNum: 3,
      open: true,
      exitId: null,
      exitTime: null,
      exitPrice: null,
      cumulativeProfit: null,
      entryComment: "Breakout",
    }),
  ],
  fills: [],
  equity: [],
};

describe("overviewMetrics", () => {
  it("lists the headline numbers", () => {
    const m = overviewMetrics(report);
    expect(m.map((x) => [x.label, x.value, x.sub ?? "", x.tone])).toEqual([
      ["Net profit", "+42.25 USD", "+0.42%", 1],
      ["Total closed trades", "3", "", 0],
      ["Percent profitable", "66.67%", "2/3", 0],
      ["Profit factor", "2.500", "", 0],
      ["Max drawdown", "12.50 USD", "0.13%", -1],
      ["Avg trade", "+14.08 USD", "+1.20%", 1],
      ["Avg # bars in trades", "5", "", 0],
    ]);
  });
});

describe("performanceRows", () => {
  it("has all / long / short columns and account numbers", () => {
    const { rows, account } = performanceRows(report);
    const net = rows.find((r) => r.label === "Net profit")!;
    expect(net.cells.map((c) => [c.value, c.tone])).toEqual([
      ["+42.25 USD", 1],
      ["+50.00 USD", 1],
      ["−7.75 USD", -1],
    ]);
    const loss = rows.find((r) => r.label === "Gross loss")!;
    expect(loss.cells[0]).toMatchObject({ value: "7.00 USD", tone: -1 });
    expect(rows.find((r) => r.label === "Profit factor")!.cells[1].value).toBe(NONE);
    expect(account.map((a) => [a.label, a.value])).toEqual([
      ["Initial capital", "10,000.00 USD"],
      ["Final equity", "10,042.25 USD"],
      ["Buy & hold return", "−100.00 USD"],
      ["Max run-up", "60.00 USD"],
      ["Max drawdown", "12.50 USD"],
      ["Sharpe ratio", NONE],
      ["Sortino ratio", "0.812"],
    ]);
  });
});

describe("tradeRows", () => {
  it("lists trades newest first with signals, prices and P&L", () => {
    const rows = tradeRows(report, { decimals: 2 });
    expect(rows.map((r) => r.num)).toEqual([3, 2, 1]);
    expect(rows[0]).toMatchObject({
      open: true,
      entry: { signal: "Breakout", time: "2025-01-02 00:00", price: "100.00" },
      exit: { signal: "Open", time: NONE, price: NONE },
      cumulative: { value: NONE, tone: 0 },
    });
    expect(rows[1]).toMatchObject({
      direction: "Short",
      profit: { value: "−7.75 USD", tone: -1 },
      cumulative: { value: "+1.75 USD", tone: 1 },
    });
    expect(rows[2]).toMatchObject({
      direction: "Long",
      entry: { signal: "Long" },
      exit: { signal: "Exit", time: "2025-01-07 00:00", price: "110.00" },
      profit: { value: "+9.50 USD", sub: "+9.50%" },
      runUp: { value: "12.00 USD" },
      drawdown: { value: "2.00 USD", tone: -1 },
      bars: "5",
    });
  });
});

describe("propertyRows", () => {
  it("describes the effective strategy() settings", () => {
    const rows = Object.fromEntries(propertyRows(report));
    expect(rows).toMatchObject({
      "Initial capital": "10,000.00 USD",
      Currency: "USD (symbol)",
      "Order size": "10 % of equity",
      Pyramiding: "1 order",
      Commission: "0.1%",
      Slippage: "2 ticks",
      "Recalculate after order fills": "On",
      "Quantity step": "Auto",
    });
    const cash = propertyRows({
      ...report,
      props: {
        ...report.props,
        defaultQtyType: "cash",
        defaultQtyValue: 500,
        commissionType: "cash_per_order",
        commissionValue: 1,
      },
    });
    expect(Object.fromEntries(cash)).toMatchObject({
      "Order size": "500.00 USD",
      Commission: "1.00 USD per order",
    });
  });
});
