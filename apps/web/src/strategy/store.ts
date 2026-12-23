// Strategy tester state. A strategy is a chart indicator whose script declares
// `strategy(...)` (its plots are drawn like any indicator; inputs, hide and
// remove go through the usual indicator menu). The tester backtests one of them,
// the selected one, else the last added, with `runStrategy` on the bars the
// chart shows (its `series`), and re-runs when the bars, the symbol, the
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
import { chartSpan } from "../chart/chartSpan";
import { replay } from "../chart/replay";
import { flattenBars, getBars } from "../market/api";
import { scriptContext } from "../chart/scriptContext";
import { quotes } from "../market/quotes";
import { inputsJson, validOverrides } from "../pine/inputs";
import type { ChartIndicator, IndicatorRef } from "../pine/storage";
import { chartIndicators, pineEngine } from "../pine/store";
import type { DataRequest, PineDiagnostic } from "../pine/types";
import type { ChartState } from "../state/chartState";
import { activeChart } from "../state/workspace";
import { scriptKindCache } from "./format";
import { RequestDataCache } from "./requestData";
import type { StrategyReport, TradeMarkerJson } from "./types";

/** Re-run this long after the last change (typing in the inputs form, history pages). */
const DEBOUNCE_MS = 250;

/** Series of `request.security` calls, loaded for the backtest. */
const requestData = new RequestDataCache((q) =>
  getBars(q).then((r) => flattenBars(r.bars)),
);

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

/** Asks the shell to show the tester (desktop: the bottom tab). */
const [testerRequest, setTesterRequest] = createSignal(0);
export { testerRequest };
export const showTester = () => setTesterRequest((n) => n + 1);

/** The tester of one chart: which strategy it runs, and the result. */
const createTester = (chart: ChartState) => {
  const { symbol, timeframe, series: chartSeries, seriesVersion } = chart;
  const [selectedUid, setSelectedUid] = createSignal<string | null>(null);
  const [result, setResult] = createSignal<TesterResult>({ status: "idle" });

  const strategies = createMemo<ChartIndicator[]>(() =>
    chartIndicators(chart).filter((i) => isStrategyRef(i.ref)),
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

  let jumps = 0;
  let lastRun = 0;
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
    // A replay that started, jumped or ended: the old report may know what comes next.
    const jumped = jumps !== (jumps = replay.jumps());
    const sameSeries = !jumped && prev.symbol === sym && prev.timeframe === tf;
    // Keep the last report on screen while re-running the same series.
    if (!sameSeries) setResult({ status: "waiting", symbol: sym, timeframe: tf });
    let cancelled = false;
    const run = async () => {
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
      lastRun = Date.now();
      // The bars end at the replay time already.
      const replayTime = untrack(replay.time);
      const span = chartSpan(chart);
      // A copy: loading requested series is async and live bars change the buffer.
      const bars = chartSeries.bars().slice();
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
        const json = inputsJson(overrides);
        // request.security: load the requested series first (and those found
        // only while running, reported as missingRequests), then run again.
        const found = engine.pineRequests(source, json, ctx, base.lastTime);
        let requests: DataRequest[] = found.ok ? found.requests : [];
        let data = "";
        let took = 0;
        let res: ReturnType<typeof engine.runStrategy> | undefined;
        for (let attempt = 0; attempt < 4; attempt++) {
          if (requests.length) {
            const series = await requestData.load(requests, span);
            if (cancelled) return;
            data = JSON.stringify({ series });
          }
          const t0 = performance.now();
          res = engine.runStrategy(source, json, bars, ctx, data, replayTime);
          took = performance.now() - t0;
          const missing = res.ok ? [] : (res.missingRequests ?? []);
          if (!missing.length) break;
          requests = [...requests, ...missing];
        }
        if (!res) return;
        setResult(
          res.ok
            ? { status: "ok", report: res.report, took, ...base }
            : { status: "error", diagnostics: res.diagnostics, ...base },
        );
      } catch (err) {
        if (cancelled) return;
        setResult({
          status: "error",
          error: err instanceof Error ? err.message : String(err),
          ...base,
        });
      }
    };
    // A playing replay adds bars faster than the delay: run at that pace anyway.
    const wait = untrack(replay.playing)
      ? Math.max(0, lastRun + DEBOUNCE_MS - Date.now())
      : DEBOUNCE_MS;
    const timer = setTimeout(() => void run(), wait);
    onCleanup(() => {
      cancelled = true;
      clearTimeout(timer);
    });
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

  return { strategies, active, result, markers, select: setSelectedUid };
};

const testers = new WeakMap<ChartState, ReturnType<typeof createTester>>();

/** Every chart has its own tester, made when it is first asked for. */
function testerOf(chart: ChartState) {
  let tester = testers.get(chart);
  if (!tester) {
    tester = createRoot(() => createTester(chart), null);
    testers.set(chart, tester);
  }
  return tester;
}

/** Strategies on the active chart, in the order they were added. */
export const chartStrategies = () => testerOf(activeChart()).strategies();
/** The strategy the tester shows. */
export const activeStrategy = () => testerOf(activeChart()).active();
export const testerResult = () => testerOf(activeChart()).result();
/** The trades to draw on `chart`. */
export const strategyMarkers = (chart: ChartState) => testerOf(chart).markers();

export function selectStrategy(uid: string): void {
  testerOf(activeChart()).select(uid);
}
