// Everything that belongs to one chart: its symbol, timeframe, look, comparison and price
// scale, the bars it shows, and what its engine reports. A chart view draws one of these
// (`ChartView`); the rest of the app mostly works on the active one through
// state/workspace.ts. Indicators are in pine/store.ts under this chart's id, drawings in
// drawings/store.ts under the symbol.
import { batch, createSignal } from "solid-js";
import { parseComparison, type Comparison } from "../chart/compare";
import type { MountedChart } from "../chart/engine";
import { parseLook, type ChartLook, type ChartTypeId } from "../chart/look";
import { PriceScaleControls } from "../chart/priceScale";
import { BarSeries } from "../chart/series";
import { findRange } from "../market/ranges";
import type { IndicatorView } from "../pine/store";
import type { PineLog } from "../pine/types";
import { jsonEqual } from "./json";

/** The volume columns on the price pane: shown, hidden (still listed) or removed. */
export type VolumePref = "shown" | "hidden" | "removed";

/** What is saved of a chart, besides its indicators and its price scale. */
export interface SavedChart {
  symbol: string;
  timeframe: string;
  volume: VolumePref;
  look: ChartLook;
  compare: Comparison;
}

export const DEFAULT_CHART: Readonly<SavedChart> = {
  symbol: "BINANCE:BTCUSDT",
  timeframe: "1D",
  volume: "shown",
  look: parseLook(undefined),
  compare: { items: [] },
};

/** Reads a saved chart; everything missing or invalid is the default. */
export function parseChart(v: Partial<Record<keyof SavedChart, unknown>>): SavedChart {
  return {
    symbol: typeof v.symbol === "string" ? v.symbol : DEFAULT_CHART.symbol,
    timeframe: typeof v.timeframe === "string" ? v.timeframe : DEFAULT_CHART.timeframe,
    volume: v.volume === "hidden" || v.volume === "removed" ? v.volume : "shown",
    look: parseLook(v.look),
    compare: parseComparison(v.compare),
  };
}

export type ChartState = ReturnType<typeof createChartState>;

/** `id` names the chart's indicators, price scale and undo steps in the stores. */
export function createChartState(
  id: string,
  initial: SavedChart,
  storage: Pick<Storage, "getItem" | "setItem"> | undefined,
) {
  const [symbol, setSymbol] = createSignal(initial.symbol);
  const [timeframe, setTimeframe] = createSignal(initial.timeframe);
  const [volumePref, setVolumePref] = createSignal<VolumePref>(initial.volume);
  const [comparison, setComparison] = createSignal<Comparison>(initial.compare);
  const [chartLook, setChartLook] = createSignal<ChartLook>(initial.look);
  const [lookPreview, setLookPreview] = createSignal<ChartLook>();
  const [dateRequest, setDateRequest] = createSignal<{ time: number }>();
  const [pendingRange, setPendingRange] = createSignal<string | null>(null);
  const [mounted, setMounted] = createSignal<MountedChart>();
  const [seriesVersion, setSeriesVersion] = createSignal(0);
  const [indicatorViews, setIndicatorViews] = createSignal<Record<string, IndicatorView>>(
    {},
  );
  const [logReader, setLogReader] = createSignal<(uid: string) => PineLog[]>(() => []);

  const activeLook = () => lookPreview() ?? chartLook();

  return {
    id,
    symbol,
    setSymbol,
    timeframe,
    setTimeframe,
    volumePref,
    setVolumePref,
    /** Symbols drawn over the chart's own; change them through chart/compareStore.ts. */
    comparison,
    setComparison,

    /** Chart type, its settings and the colours, as saved. */
    chartLook,
    setChartLook,
    /** What the open settings dialog shows on the chart; not saved. */
    setLookPreview,
    /** The look in effect. */
    activeLook,
    setChartType: (type: ChartTypeId) => setChartLook({ ...chartLook(), type }),
    /** For the elements around and over the canvas: the background the user picked. */
    chartBackgroundVar: () => {
      const color = activeLook().appearance.background;
      return color ? { "--c-bg-chart": color } : undefined;
    },

    /** "Go to date": the chart centres the bar at `time` (UTC ms), loading it if needed. */
    dateRequest,
    goToDate: (time: number) => setDateRequest({ time }),
    /**
     * A range button the chart still has to apply ("1M", "All", …): set together with the
     * timeframe, applied by the chart once bars of that timeframe are loaded. Not saved.
     */
    pendingRange,
    setPendingRange,
    /** Range button: switch to the range's timeframe and show that period. */
    selectRange: (label: string) => {
      const range = findRange(label);
      if (!range) return;
      setPendingRange(label);
      setTimeframe(range.timeframe);
    },

    priceScale: new PriceScaleControls(storage, id),

    /** The engine, while a view shows this chart. */
    mounted,
    setMounted,

    /**
     * A copy of the bars on the chart. It keeps the last ones when the view goes away: on
     * phones the strategy tester reads them on another tab.
     */
    series: new BarSeries(),
    /**
     * Bumped when bars are replaced, prepended or a new bar opens. Ticks inside the last
     * bar do not count: consumers that re-run on every change (the strategy tester) would
     * otherwise recompute several times a second.
     */
    seriesVersion,
    seriesChanged: () => {
      setSeriesVersion((v) => v + 1);
    },

    /** What the engine says about each indicator, by uid. */
    indicatorViews,
    setIndicatorViews,
    /** Reads the `log.*()` messages of an indicator. */
    logReader,
    setLogReader,

    /** Takes what another tab or device has. What is the same stays untouched. */
    restore: (next: SavedChart) =>
      batch(() => {
        setSymbol(next.symbol);
        setTimeframe(next.timeframe);
        setVolumePref(next.volume);
        if (!jsonEqual(chartLook(), next.look)) setChartLook(next.look);
        if (!jsonEqual(comparison(), next.compare)) setComparison(next.compare);
      }),

    saved: (): SavedChart => ({
      symbol: symbol(),
      timeframe: timeframe(),
      volume: volumePref(),
      look: chartLook(),
      compare: comparison(),
    }),
  };
}
