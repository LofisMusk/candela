// The charts of the page: which are on screen, which one is active and what they share.
// workspace.ts holds the live one; what is saved is described in layout.ts.
import { batch, createMemo, createRoot, createSignal } from "solid-js";
import {
  SCALE_PREFS_KEY,
  parseScalePrefs,
  serializeScalePrefs,
  type ScalePrefs,
} from "../chart/priceScale";
import { createChartState, type ChartState, type SavedChart } from "./chartState";
import {
  FIRST_CHART,
  MAX_CHARTS,
  layoutInfo,
  pickShown,
  type LayoutKind,
  type LayoutSync,
  type SavedLayout,
} from "./layout";

type PrefsStorage = Pick<Storage, "getItem" | "setItem">;

export interface SetKindOptions {
  /** Charts that must stay on screen, before the active one. */
  keep?: readonly ChartState[];
  /** Copies what other stores hold of `from` to the new chart, before it shows. */
  copy?: (from: ChartState, to: ChartState) => void;
}

export interface RestoredLayout {
  kind: LayoutKind;
  shown: readonly string[];
  sync: LayoutSync;
  /** Every chart, the first one first. */
  charts: readonly ({ id: string; scale: ScalePrefs } & SavedChart)[];
}

export function createChartList(
  first: SavedChart,
  saved: SavedLayout,
  storage: PrefsStorage | undefined,
) {
  const all = [
    createChartState(FIRST_CHART, first, storage),
    ...saved.charts.map((c) => createChartState(c.id, c, storage)),
  ];
  const [charts, setCharts] = createSignal<readonly ChartState[]>(all);
  const [kind, setKindSignal] = createSignal<LayoutKind>(saved.kind);
  const [shownIds, setShownIds] = createSignal<readonly string[]>(saved.shown);
  const [activeId, setActiveId] = createSignal(saved.active);
  const [sync, setSyncSignal] = createSignal<LayoutSync>(saved.sync);

  const shown = createRoot(() =>
    createMemo(() => charts().filter((c) => shownIds().includes(c.id))),
  );
  const active = createRoot(() =>
    createMemo(() => charts().find((c) => c.id === activeId()) ?? charts()[0]!),
  );

  /** The charts that change together with `chart` for a switch that is on. */
  const together = (what: "symbol" | "interval", chart: ChartState) =>
    sync()[what] && shown().includes(chart) ? shown() : [chart];

  /** Gives the charts on screen what the active one has, where that is shared. */
  const align = () => {
    const from = active();
    for (const c of shown()) {
      if (sync().symbol) c.setSymbol(from.symbol());
      if (sync().interval) c.setTimeframe(from.timeframe());
    }
  };

  /** Another chart like `from`, not on screen yet. */
  const add = (from: ChartState, copy: SetKindOptions["copy"]): ChartState => {
    const ids = charts().map((c) => c.id);
    let n = 2;
    while (ids.includes(`chart-${n}`)) n++;
    const id = `chart-${n}`;
    const raw = storage?.getItem(SCALE_PREFS_KEY) ?? null;
    try {
      storage?.setItem(
        SCALE_PREFS_KEY,
        serializeScalePrefs(raw, parseScalePrefs(raw, from.id), id),
      );
    } catch {
      // Private mode or full storage: the new chart starts with the normal scale.
    }
    const chart = createChartState(id, from.saved(), storage);
    copy?.(from, chart);
    setCharts((list) => [...list, chart]);
    return chart;
  };

  return {
    /** Every chart, also those a smaller split hides. */
    charts,
    /** The charts on screen, in the order of their places. */
    shown,
    /** What the toolbar, the panels and the shortcuts work on. */
    active,
    kind,
    sync,

    activate(chart: ChartState): void {
      if (shown().includes(chart)) setActiveId(chart.id);
    },

    /**
     * Another split. New places get the hidden charts back, or copies of the active one;
     * charts without a place are hidden, not deleted.
     */
    setKind(next: LayoutKind, { keep = [], copy }: SetKindOptions = {}): void {
      const slots = Math.min(layoutInfo(next).slots, MAX_CHARTS);
      batch(() => {
        const from = active();
        while (charts().length < slots) add(from, copy);
        const first = [...keep, from].map((c) => c.id);
        const ids = pickShown(
          charts().map((c) => c.id),
          slots,
          first,
          shownIds(),
        );
        setKindSignal(next);
        setShownIds(ids);
        if (!ids.includes(from.id)) setActiveId(ids[0]!);
        align();
      });
    },

    /** Turning a switch on gives the other charts what the active one has. */
    setSync(what: keyof LayoutSync, on: boolean): void {
      batch(() => {
        setSyncSignal((s) => ({ ...s, [what]: on }));
        align();
      });
    },

    setSymbol(symbol: string, chart = active()): void {
      batch(() => together("symbol", chart).forEach((c) => c.setSymbol(symbol)));
    },
    setTimeframe(timeframe: string, chart = active()): void {
      batch(() => together("interval", chart).forEach((c) => c.setTimeframe(timeframe)));
    },
    selectRange(label: string, chart = active()): void {
      batch(() => {
        chart.selectRange(label);
        together("interval", chart).forEach((c) => c.setTimeframe(chart.timeframe()));
      });
    },

    /**
     * Takes the charts and the split of another tab or device. The active chart is this
     * device's own; it only changes when it is not on screen any more.
     */
    restore(next: RestoredLayout): void {
      batch(() => {
        const list = next.charts.map((c) => {
          const chart =
            charts().find((o) => o.id === c.id) ?? createChartState(c.id, c, storage);
          chart.restore(c);
          chart.priceScale.restore(c.scale);
          return chart;
        });
        setCharts(list);
        setKindSignal(next.kind);
        setShownIds(next.shown);
        setSyncSignal(next.sync);
        if (!next.shown.includes(activeId())) setActiveId(next.shown[0]!);
      });
    },

    saved: (): SavedLayout => ({
      kind: kind(),
      active: active().id,
      shown: shown().map((c) => c.id),
      sync: sync(),
      charts: charts()
        .slice(1)
        .map((c) => ({ id: c.id, ...c.saved() })),
    }),
  };
}

export type ChartList = ReturnType<typeof createChartList>;
