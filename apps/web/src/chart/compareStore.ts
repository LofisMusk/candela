// Changes to the compared symbols, with the price scale that goes with them. All of it is
// about the active chart unless another one is given.
import { splitSymbol } from "../market/format";
import { activeChart } from "../state/workspace";
import {
  MAX_COMPARED,
  changeComparison,
  withSymbol,
  type CompareItem,
  type CompareScale,
} from "./compare";
import { showNotice } from "./notice";

export const compared = (chart = activeChart()) => chart.comparison().items;

function apply(items: readonly CompareItem[], chart = activeChart()) {
  const { priceScale } = chart;
  const { next, mode } = changeComparison(
    chart.comparison(),
    items,
    priceScale.state().mode,
  );
  chart.setComparison(next);
  if (mode) priceScale.setMode(mode);
}

export function addCompared(sym: string, scale: CompareScale): void {
  const ticker = splitSymbol(sym).ticker;
  if (sym === activeChart().symbol())
    return showNotice(`${ticker} is already on the chart.`);
  const next = withSymbol(compared(), sym, scale);
  if (next !== compared()) apply(next);
  else if (next.length >= MAX_COMPARED)
    showNotice(`At most ${MAX_COMPARED} symbols can be compared.`);
}

export function patchCompared(
  sym: string,
  patch: Partial<Omit<CompareItem, "symbol">>,
  chart = activeChart(),
): void {
  apply(
    compared(chart).map((i) => (i.symbol === sym ? { ...i, ...patch } : i)),
    chart,
  );
}

export function removeCompared(sym: string, chart = activeChart()): void {
  apply(
    compared(chart).filter((i) => i.symbol !== sym),
    chart,
  );
}
