// The strategy tester contract of candela-wasm (crates/AGENTS.md, "TypeScript
// contract: strategies" and "trading overlays"). Numbers are plain numbers in
// the account currency; `null` is undefined (e.g. no losing trades).
import type { DataRequest, PineDiagnostic } from "../pine/types";

export interface StrategyProps {
  initialCapital: number;
  currency: string;
  defaultQtyType: "fixed" | "cash" | "percent_of_equity";
  defaultQtyValue: number;
  pyramiding: number;
  commissionType: "percent" | "cash_per_contract" | "cash_per_order";
  commissionValue: number;
  slippage: number;
  marginLong: number;
  marginShort: number;
  processOrdersOnClose: boolean;
  calcOnEveryTick: boolean;
  calcOnOrderFills: boolean;
  closeEntriesRule: "FIFO" | "ANY";
  backtestFillLimitsAssumption: number;
  riskFreeRate: number;
  qtyStep: number | null;
}

export interface StrategyTrade {
  tradeNum: number;
  direction: "long" | "short";
  open: boolean;
  entryId: string;
  entryComment: string;
  entryBarIndex: number;
  entryTime: number;
  entryPrice: number;
  exitId: string | null;
  exitComment: string | null;
  exitBarIndex: number | null;
  exitTime: number | null;
  exitPrice: number | null;
  qty: number;
  profit: number;
  profitPercent: number;
  commission: number;
  cumulativeProfit: number | null;
  runUp: number;
  runUpPercent: number;
  drawdown: number;
  drawdownPercent: number;
  barsInTrade: number;
}

export interface StrategyFill {
  barIndex: number;
  time: number;
  price: number;
  side: "buy" | "sell";
  id: string;
  comment: string;
  qty: number;
  positionAfter: number;
}

export interface StrategyEquityPoint {
  barIndex: number;
  time: number;
  equity: number;
  drawdown: number;
  drawdownPercent: number;
  buyHoldEquity: number;
}

export interface StrategyPerf {
  netProfit: number;
  netProfitPercent: number;
  grossProfit: number;
  grossProfitPercent: number;
  grossLoss: number;
  grossLossPercent: number;
  profitFactor: number | null;
  commissionPaid: number;
  maxContractsHeld: number;
  openPl: number;
  openPlPercent: number;
  totalClosedTrades: number;
  totalOpenTrades: number;
  winningTrades: number;
  losingTrades: number;
  evenTrades: number;
  percentProfitable: number | null;
  avgTrade: number | null;
  avgTradePercent: number | null;
  avgWinningTrade: number | null;
  avgWinningTradePercent: number | null;
  avgLosingTrade: number | null;
  avgLosingTradePercent: number | null;
  ratioAvgWinLoss: number | null;
  largestWinningTrade: number | null;
  largestWinningTradePercent: number | null;
  largestLosingTrade: number | null;
  largestLosingTradePercent: number | null;
  avgBarsInTrades: number | null;
  avgBarsInWinningTrades: number | null;
  avgBarsInLosingTrades: number | null;
}

export interface StrategyReport {
  currency: string;
  props: StrategyProps;
  initialCapital: number;
  finalEquity: number;
  performance: { all: StrategyPerf; long: StrategyPerf; short: StrategyPerf };
  maxDrawdown: number;
  maxDrawdownPercent: number;
  maxRunUp: number;
  maxRunUpPercent: number;
  sharpeRatio: number | null;
  sortinoRatio: number | null;
  buyHoldReturn: number;
  buyHoldReturnPercent: number;
  trades: StrategyTrade[];
  fills: StrategyFill[];
  equity: StrategyEquityPoint[];
}

export type RunStrategyResult =
  | { ok: true; report: StrategyReport }
  | {
      ok: false;
      diagnostics: PineDiagnostic[];
      /** Requested series that were not passed in `requestDataJson`. */
      missingRequests?: DataRequest[];
    };

export interface TradeMarkerJson {
  time: number;
  price: number;
  side: "buy" | "sell";
  kind: "entry" | "exit";
  label?: string;
  qty?: number;
}
