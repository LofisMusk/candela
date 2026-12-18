// Strategy tester state. A strategy is a chart indicator whose script declares
// `strategy(...)` (its plots are drawn like any indicator; inputs, hide and
// remove go through the usual indicator menu). The tester backtests one of them,
// the selected one, else the last added, with `runStrategy` on the bars the
// chart shows (chart/series.ts), and re-runs when the bars, the symbol, the
// timeframe, the script context or the inputs change. The report's fills become
// the chart's trade markers (ChartView sets them).
import { librariesRevision } from "../pine/libraries";
import {
  createEffect,
  createMemo,
  createRoot,
  createSignal,
  onCleanup,
  untrack,
} from "solid-js";
import { chartSeries, seriesVersion } from "../chart/series";
import { scriptContext } from "../chart/scriptContext";
import { quotes } from "../market/quotes";
import { inputsJson, validOverrides } from "../pine/inputs";
import type { ChartIndicator, IndicatorRef } from "../pine/storage";
import { chartIndicators, pineEngine } from "../pine/store";
import type { PineDiagnostic } from "../pine/types";
import { symbol, timeframe } from "../state/workspace";
import { scriptKindCache } from "./format";
import type { StrategyReport, TradeMarkerJson } from "./types";

/** Re-run this long after the last change (typing in the inputs form, history pages). */
const DEBOUNCE_MS = 250;

export function refSource(ref: IndicatorRef): string | undefined {
  return ref.kind === "builtin"
    ? pineEngine()?.builtinIndicatorSource(ref.id)
    : ref.source;
}

const kindOf = scriptKindCache((source) => pineEngine()?.compilePine(source));

/** Whether an indicator reference is a strategy (its script declares `strategy()`). */
export function isStrategyRef(ref: IndicatorRef): boolean {
  return kindOf(refSource(ref)) === "strategy";
}

export interface TesterResult {
  status: "idle" | "waiting" | "ok" | "error";
  report?: StrategyReport;
  /** Compile or runtime errors. */
  diagnostics?: PineDiagnostic[];
  /** Anything else that went wrong (engine missing, bad JSON). */
  error?: string;
  symbol?: string;
  timeframe?: string;
  bars?: number;
  firstTime?: number;
  lastTime?: number;
  /** Milliseconds the backtest took. */
  took?: number;
}

const [selectedUid, setSelectedUid] = createSignal<string | null>(null);
const [result, setResult] = createSignal<TesterResult>({ status: "idle" });
export { result as testerResult };

/** Asks the shell to show the tester (desktop: the bottom tab). */
const [testerRequest, setTesterRequest] = createSignal(0);
export { testerRequest };
export const showTester = () => setTesterRequest((n) => n + 1);

const root = createRoot(() => {
  const strategies = createMemo<ChartIndicator[]>(() =>
    chartIndicators().filter((i) => isStrategyRef(i.ref)),
  );
  const active = createMemo<ChartIndicator | undefined>(() => {
    const list = strategies();
    return list.find((i) => i.uid === selectedUid()) ?? list.at(-1);
  });
  // Only what the backtest depends on, so unrelated store changes do not re-run it.
  const job = createMemo(() => {
    const a = active();
    if (!a) return undefined;
    return JSON.stringify({ uid: a.uid, ref: a.ref, inputs: a.inputs });
  });
  const context = createMemo(() =>
    JSON.stringify(scriptContext(symbol(), timeframe(), quotes[symbol()])),
  );

  createEffect(() => {
    const key = job();
    const ctx = context();
    seriesVersion();
    const sym = symbol();
    const tf = timeframe();
    const engine = pineEngine();
    librariesRevision(); // a strategy that imports a library may compile now
    if (!key) {
      setResult({ status: "idle" });
      return;
    }
    const prev = untrack(result);
    const sameSeries = prev.symbol === sym && prev.timeframe === tf;
    // Keep the last report on screen while re-running the same series.
    if (!sameSeries) setResult({ status: "waiting", symbol: sym, timeframe: tf });
    const timer = setTimeout(() => {
      if (!engine) {
        setResult({
          status: "error",
          error: "The chart engine is not built (pnpm wasm).",
        });
        return;
      }
      if (
        chartSeries.symbol !== sym ||
        chartSeries.timeframe !== tf ||
        chartSeries.length === 0
      ) {
        setResult({ status: "waiting", symbol: sym, timeframe: tf });
        return;
      }
      const { ref, inputs } = JSON.parse(key) as Pick<ChartIndicator, "ref" | "inputs">;
      const source = refSource(ref);
      if (!source) {
        setResult({ status: "error", error: "The strategy's source is not available." });
        return;
      }
      const bars = chartSeries.bars();
      const base = {
        symbol: sym,
        timeframe: tf,
        bars: chartSeries.length,
        firstTime: bars[0],
        lastTime: bars[bars.length - 6],
      };
      try {
        const compiled = engine.compilePine(source);
        const overrides = compiled.ok ? validOverrides(compiled.inputs, inputs) : {};
        const t0 = performance.now();
        const run = engine.runStrategy(source, inputsJson(overrides), bars, ctx);
        const took = performance.now() - t0;
        setResult(
          run.ok
            ? { status: "ok", report: run.report, took, ...base }
            : { status: "error", diagnostics: run.diagnostics, ...base },
        );
      } catch (err) {
        setResult({
          status: "error",
          error: err instanceof Error ? err.message : String(err),
          ...base,
        });
      }
    }, DEBOUNCE_MS);
    onCleanup(() => clearTimeout(timer));
  });

  /** Trade markers of the active strategy (none while it is hidden or has no report). */
  const markers = createMemo<TradeMarkerJson[]>(() => {
    const r = result();
    const engine = pineEngine();
    if (!engine || r.status !== "ok" || !r.report || !active()?.visible) return [];
    try {
      return engine.tradeMarkersFromFills(JSON.stringify(r.report.fills));
    } catch {
      return [];
    }
  });

  return { strategies, active, markers };
});

/** Strategies on the chart, in the order they were added. */
export const chartStrategies = root.strategies;
/** The strategy the tester shows. */
export const activeStrategy = root.active;
export const strategyMarkers = root.markers;

export function selectStrategy(uid: string): void {
  setSelectedUid(uid);
}
