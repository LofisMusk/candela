// The bar replay, and what the rest of the app has to know about it: live prices
// that would give the replay away, and actions that work on the live market.
import { createEffect, createRoot, on } from "solid-js";
import { pickTool } from "../drawings/store";
import { quotes, type Quote } from "../market/quotes";
import type { ChartState } from "../state/chartState";
import { activeChart, chartList } from "../state/workspace";
import { showNotice } from "./notice";
import { ReplayControl } from "./replayControl";

/** The replay of the page: one time for all charts. */
export const replay = new ReplayControl(showNotice, Date.now, () => activeChart().id);

/** The chart that leads the replay, whose symbol the practice account trades. */
export const replayChart = (): ChartState =>
  chartList.charts().find((c) => c.id === replay.leader()) ?? activeChart();

/**
 * Drops the bars a chart kept from when it was last on screen: they may be later than the
 * replay, and what reads them (the strategy tester) shows as soon as the chart does.
 */
export function forgetHiddenBars(charts: readonly ChartState[], leader: ChartState) {
  for (const c of charts) {
    if (c === leader || c.mounted() || !c.series.length) continue;
    c.series.clear();
    c.seriesChanged();
  }
}
createRoot(() =>
  createEffect(
    on(replay.jumps, () => {
      if (replay.time() !== undefined)
        forgetHiddenBars(chartList.charts(), replayChart());
    }),
  ),
);

/** The toolbar button: pick a start, stop picking, or leave. */
export function toggleReplay(): void {
  if (replay.time() !== undefined) replay.leave();
  else {
    if (!replay.picking()) pickTool(null);
    replay.pick(!replay.picking());
  }
}

/** Fields of a quote that would tell what happened after the replay time. */
const PRICES = {
  last: undefined,
  prevClose: undefined,
  dayTime: undefined,
  dayOpen: undefined,
  dayHigh: undefined,
  dayLow: undefined,
  dayVolume: undefined,
} satisfies Partial<Quote>;

/** Charts on screen; on phones only the active one is, and only on its tab. */
const visibleCharts = () => {
  const always = [activeChart(), replayChart()];
  return chartList.shown().filter((c) => c.mounted() || always.includes(c));
};

/** Whether live prices of `sym` would give away the replay on one of the charts. */
export const hiddenByReplay = (sym: string) =>
  replay.time() !== undefined &&
  visibleCharts().some(
    (c) => sym === c.symbol() || c.comparison().items.some((i) => i.symbol === sym),
  );

/** The live quote of `sym`; without prices while a chart replays that symbol. */
export function visibleQuote(sym: string): Quote | undefined {
  const q = quotes[sym];
  return q && hiddenByReplay(sym) ? { ...q, ...PRICES } : q;
}

/** For what works on the live market only: says so and returns `true` in a replay. */
export function blockedByReplay(what: string): boolean {
  if (!replay.active()) return false;
  showNotice(`${what} the live market. Exit bar replay first.`);
  return true;
}
