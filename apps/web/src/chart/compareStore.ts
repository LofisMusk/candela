// Changes to the compared symbols, with the price scale that goes with them.
import { splitSymbol } from "../market/format";
import { comparison, setComparison, symbol } from "../state/workspace";
import {
  MAX_COMPARED,
  changeComparison,
  withSymbol,
  type CompareItem,
  type CompareScale,
} from "./compare";
import { showNotice } from "./notice";
import { priceScale } from "./priceScale";

export const compared = () => comparison().items;

function apply(items: readonly CompareItem[]) {
  const { next, mode } = changeComparison(comparison(), items, priceScale.state().mode);
  setComparison(next);
  if (mode) priceScale.setMode(mode);
}

export function addCompared(sym: string, scale: CompareScale): void {
  const ticker = splitSymbol(sym).ticker;
  if (sym === symbol()) return showNotice(`${ticker} is already on the chart.`);
  const next = withSymbol(compared(), sym, scale);
  if (next !== compared()) apply(next);
  else if (next.length >= MAX_COMPARED)
    showNotice(`At most ${MAX_COMPARED} symbols can be compared.`);
}

export function patchCompared(
  sym: string,
  patch: Partial<Omit<CompareItem, "symbol">>,
): void {
  apply(compared().map((i) => (i.symbol === sym ? { ...i, ...patch } : i)));
}

export function removeCompared(sym: string): void {
  apply(compared().filter((i) => i.symbol !== sym));
}
