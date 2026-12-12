// Pure helpers for the strategy tester: telling strategies from indicators, and
// turning a StrategyReport into the rows the panel shows (Overview metrics,
// Performance summary, List of trades, Properties). Kept free of Solid so the
// formatting is unit-tested.
import type { PineCompileResult, PineDiagnostic, PineScriptKind } from "../pine/types";
import type { StrategyPerf, StrategyProps, StrategyReport, StrategyTrade } from "./types";

/**
 * `compilePine(source).kind`, memoised per source text so the lists that
 * filter strategies out (Indicators dialog, tester) compile each script once.
 * `compile` returns `undefined` while the engine is not loaded; that answer
 * (`null`) is not cached.
 */
export function scriptKindCache(
  compile: (source: string) => PineCompileResult | undefined,
  max = 256,
): (source: string | undefined) => PineScriptKind | null {
  const cache = new Map<string, PineScriptKind | null>();
  return (source) => {
    if (!source) return null;
    const hit = cache.get(source);
    if (hit !== undefined) return hit;
    const result = compile(source);
    if (!result) return null;
    if (cache.size >= max) cache.delete(cache.keys().next().value!);
    cache.set(source, result.kind);
    return result.kind;
  };
}

/** Shown for undefined values (`null`, NaN). */
export const NONE = "—";

const finite = (v: number | null | undefined): v is number =>
  typeof v === "number" && Number.isFinite(v);

function grouped(v: number, decimals: number): string {
  return v.toLocaleString("en-US", {
    minimumFractionDigits: decimals,
    maximumFractionDigits: decimals,
  });
}

/** `1,234.56 USD`, `−12.30 USD`; `signed` adds `+` to positive values. */
export function money(
  v: number | null | undefined,
  currency: string,
  signed = false,
): string {
  if (!finite(v)) return NONE;
  const abs = grouped(Math.abs(v), 2);
  const sign = v < 0 && abs !== "0.00" ? "−" : signed && v > 0 ? "+" : "";
  return currency ? `${sign}${abs} ${currency}` : `${sign}${abs}`;
}

/** `12.34%`, signed like `money`. */
export function percent(v: number | null | undefined, signed = false): string {
  if (!finite(v)) return NONE;
  const abs = grouped(Math.abs(v), 2);
  const sign = v < 0 && abs !== "0.00" ? "−" : signed && v > 0 ? "+" : "";
  return `${sign}${abs}%`;
}

/** A ratio with 3 decimals (profit factor, Sharpe). */
export function ratio(v: number | null | undefined): string {
  return finite(v) ? grouped(v, 3).replace("-", "−") : NONE;
}

/** Whole numbers (trade counts, bars). */
export function count(v: number | null | undefined): string {
  return finite(v) ? grouped(Math.round(v), 0) : NONE;
}

/** Quantity without trailing zeros (up to 8 decimals). */
export function qty(v: number | null | undefined): string {
  if (!finite(v)) return NONE;
  return v.toLocaleString("en-US", { maximumFractionDigits: 8 });
}

/** A price at `decimals`, else auto (up to 8 significant decimals). */
export function price(v: number | null | undefined, decimals?: number): string {
  if (!finite(v)) return NONE;
  if (decimals !== undefined) return grouped(v, decimals);
  return v.toLocaleString("en-US", { maximumFractionDigits: 8 });
}

/** `2025-03-14 09:30` in UTC or the given IANA zone. */
export function dateTime(ms: number | null | undefined, timeZone = "UTC"): string {
  if (!finite(ms)) return NONE;
  const parts = new Intl.DateTimeFormat("en-GB", {
    timeZone,
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
  }).formatToParts(new Date(ms));
  const p = (t: string) => parts.find((x) => x.type === t)?.value ?? "";
  return `${p("year")}-${p("month")}-${p("day")} ${p("hour")}:${p("minute")}`;
}

/** Up (+1), down (−1) or neither (0), for colouring a number. */
export const tone = (v: number | null | undefined): -1 | 0 | 1 =>
  !finite(v) || v === 0 ? 0 : v > 0 ? 1 : -1;

export interface Metric {
  label: string;
  value: string;
  /** Secondary value (percent next to money). */
  sub?: string;
  tone: -1 | 0 | 1;
}

/** The Overview strip: the numbers people look at first. */
export function overviewMetrics(r: StrategyReport): Metric[] {
  const a = r.performance.all;
  const c = r.currency;
  return [
    {
      label: "Net profit",
      value: money(a.netProfit, c, true),
      sub: percent(a.netProfitPercent, true),
      tone: tone(a.netProfit),
    },
    {
      label: "Total closed trades",
      value: count(a.totalClosedTrades),
      tone: 0,
    },
    {
      label: "Percent profitable",
      value: percent(a.percentProfitable),
      sub: `${count(a.winningTrades)}/${count(a.totalClosedTrades)}`,
      tone: 0,
    },
    { label: "Profit factor", value: ratio(a.profitFactor), tone: 0 },
    {
      label: "Max drawdown",
      value: money(r.maxDrawdown, c),
      sub: percent(r.maxDrawdownPercent),
      tone: r.maxDrawdown > 0 ? -1 : 0,
    },
    {
      label: "Avg trade",
      value: money(a.avgTrade, c, true),
      sub: percent(a.avgTradePercent, true),
      tone: tone(a.avgTrade),
    },
    { label: "Avg # bars in trades", value: count(a.avgBarsInTrades), tone: 0 },
  ];
}

export interface PerfRow {
  label: string;
  /** All, long, short. */
  cells: [Cell, Cell, Cell];
}
export interface Cell {
  value: string;
  sub?: string;
  tone: -1 | 0 | 1;
}

type PerfCell = (p: StrategyPerf, currency: string) => Cell;

const m =
  (
    k: keyof StrategyPerf,
    pk?: keyof StrategyPerf,
    signed = false,
    neg = false,
  ): PerfCell =>
  (p, c) => {
    const v = p[k] as number | null;
    return {
      value: money(v, c, signed),
      sub: pk ? percent(p[pk] as number | null, signed) : undefined,
      tone: neg ? (finite(v) && v > 0 ? -1 : 0) : signed ? tone(v) : 0,
    };
  };
const n =
  (k: keyof StrategyPerf, f: (v: number | null) => string = count): PerfCell =>
  (p) => ({ value: f(p[k] as number | null), tone: 0 });

const PERF_ROWS: [string, PerfCell][] = [
  ["Net profit", m("netProfit", "netProfitPercent", true)],
  ["Gross profit", m("grossProfit", "grossProfitPercent")],
  ["Gross loss", m("grossLoss", "grossLossPercent", false, true)],
  ["Commission paid", m("commissionPaid")],
  ["Open P&L", m("openPl", "openPlPercent", true)],
  ["Max contracts held", n("maxContractsHeld", qty)],
  ["Total closed trades", n("totalClosedTrades")],
  ["Total open trades", n("totalOpenTrades")],
  ["Winning trades", n("winningTrades")],
  ["Losing trades", n("losingTrades")],
  ["Even trades", n("evenTrades")],
  ["Percent profitable", n("percentProfitable", percent)],
  ["Profit factor", n("profitFactor", ratio)],
  ["Avg trade", m("avgTrade", "avgTradePercent", true)],
  ["Avg winning trade", m("avgWinningTrade", "avgWinningTradePercent")],
  ["Avg losing trade", m("avgLosingTrade", "avgLosingTradePercent", false, true)],
  ["Ratio avg win / avg loss", n("ratioAvgWinLoss", ratio)],
  ["Largest winning trade", m("largestWinningTrade", "largestWinningTradePercent")],
  [
    "Largest losing trade",
    m("largestLosingTrade", "largestLosingTradePercent", false, true),
  ],
  ["Avg # bars in trades", n("avgBarsInTrades")],
  ["Avg # bars in winning trades", n("avgBarsInWinningTrades")],
  ["Avg # bars in losing trades", n("avgBarsInLosingTrades")],
];

/** Performance summary: all / long / short, plus the account-wide numbers. */
export function performanceRows(r: StrategyReport): {
  rows: PerfRow[];
  account: Metric[];
} {
  const { all, long, short } = r.performance;
  const c = r.currency;
  return {
    rows: PERF_ROWS.map(([label, f]) => ({
      label,
      cells: [f(all, c), f(long, c), f(short, c)],
    })),
    account: [
      { label: "Initial capital", value: money(r.initialCapital, c), tone: 0 },
      { label: "Final equity", value: money(r.finalEquity, c), tone: 0 },
      {
        label: "Buy & hold return",
        value: money(r.buyHoldReturn, c, true),
        sub: percent(r.buyHoldReturnPercent, true),
        tone: tone(r.buyHoldReturn),
      },
      {
        label: "Max run-up",
        value: money(r.maxRunUp, c),
        sub: percent(r.maxRunUpPercent),
        tone: 0,
      },
      {
        label: "Max drawdown",
        value: money(r.maxDrawdown, c),
        sub: percent(r.maxDrawdownPercent),
        tone: r.maxDrawdown > 0 ? -1 : 0,
      },
      { label: "Sharpe ratio", value: ratio(r.sharpeRatio), tone: 0 },
      { label: "Sortino ratio", value: ratio(r.sortinoRatio), tone: 0 },
    ],
  };
}

export interface TradeRow {
  key: string;
  num: number;
  direction: "Long" | "Short";
  open: boolean;
  entry: { signal: string; time: string; price: string };
  exit: { signal: string; time: string; price: string };
  qty: string;
  profit: Cell;
  cumulative: Cell;
  runUp: Cell;
  drawdown: Cell;
  bars: string;
}

/** List of trades, newest first (the report lists closed trades, then open ones). */
export function tradeRows(
  r: StrategyReport,
  opts: { decimals?: number; timeZone?: string } = {},
): TradeRow[] {
  const c = r.currency;
  const z = opts.timeZone ?? "UTC";
  const label = (id: string | null, comment: string | null) =>
    comment ? comment : (id ?? "");
  return r.trades
    .map((t: StrategyTrade): TradeRow => ({
      key: `${t.tradeNum}:${t.open ? "o" : "c"}`,
      num: t.tradeNum,
      direction: t.direction === "long" ? "Long" : "Short",
      open: t.open,
      entry: {
        signal: label(t.entryId, t.entryComment),
        time: dateTime(t.entryTime, z),
        price: price(t.entryPrice, opts.decimals),
      },
      exit: t.open
        ? { signal: "Open", time: NONE, price: NONE }
        : {
            signal: label(t.exitId, t.exitComment),
            time: dateTime(t.exitTime, z),
            price: price(t.exitPrice, opts.decimals),
          },
      qty: qty(t.qty),
      profit: {
        value: money(t.profit, c, true),
        sub: percent(t.profitPercent, true),
        tone: tone(t.profit),
      },
      cumulative: {
        value: money(t.cumulativeProfit, c, true),
        tone: tone(t.cumulativeProfit),
      },
      runUp: { value: money(t.runUp, c), sub: percent(t.runUpPercent), tone: 0 },
      drawdown: {
        value: money(t.drawdown, c),
        sub: percent(t.drawdownPercent),
        tone: t.drawdown > 0 ? -1 : 0,
      },
      bars: count(t.barsInTrade),
    }))
    .sort((a, b) => b.num - a.num || Number(a.open) - Number(b.open));
}

const QTY_TYPES: Record<StrategyProps["defaultQtyType"], string> = {
  fixed: "contracts",
  cash: "",
  percent_of_equity: "% of equity",
};
const COMMISSION: Record<StrategyProps["commissionType"], string> = {
  percent: "%",
  cash_per_contract: "per contract",
  cash_per_order: "per order",
};

/** Properties: the effective strategy() settings, one label/value pair each. */
export function propertyRows(r: StrategyReport): [string, string][] {
  const p = r.props;
  const cur = r.currency;
  const size =
    p.defaultQtyType === "cash"
      ? money(p.defaultQtyValue, cur)
      : `${qty(p.defaultQtyValue)} ${QTY_TYPES[p.defaultQtyType]}`;
  const commission =
    p.commissionType === "percent"
      ? `${qty(p.commissionValue)}%`
      : `${money(p.commissionValue, cur)} ${COMMISSION[p.commissionType]}`;
  const yes = (b: boolean) => (b ? "On" : "Off");
  return [
    ["Initial capital", money(p.initialCapital, cur)],
    ["Currency", p.currency === "NONE" ? `${cur || NONE} (symbol)` : p.currency],
    ["Order size", size],
    ["Pyramiding", `${count(p.pyramiding)} ${p.pyramiding === 1 ? "order" : "orders"}`],
    ["Commission", commission],
    ["Slippage", `${count(p.slippage)} ${p.slippage === 1 ? "tick" : "ticks"}`],
    ["Margin for long positions", `${qty(p.marginLong)}%`],
    ["Margin for short positions", `${qty(p.marginShort)}%`],
    ["Verify price for limit orders", `${count(p.backtestFillLimitsAssumption)} ticks`],
    ["Process orders on close", yes(p.processOrdersOnClose)],
    ["Recalculate on every tick", yes(p.calcOnEveryTick)],
    ["Recalculate after order fills", yes(p.calcOnOrderFills)],
    ["Close entries rule", p.closeEntriesRule],
    ["Risk-free rate", `${qty(p.riskFreeRate)}%`],
    ["Quantity step", p.qtyStep === null ? "Auto" : qty(p.qtyStep)],
  ];
}

/** One line per diagnostic: `Line 3: message` (`at bar 120` for runtime errors). */
export function diagnosticText(d: PineDiagnostic): string {
  const bar = d.barIndex !== undefined ? ` (at bar ${d.barIndex})` : "";
  return `Line ${d.line}: ${d.message}${bar}`;
}
