// Price alerts drawn as draggable lines on the chart. The chart has one set of
// trading lines, so paper/linesSync.ts merges these into it and hands the
// events of `alert:` lines here (dragging moves the level, "×" pauses).
import { createSignal } from "solid-js";
import { errorText } from "../api";
import type { TradingLineEvent, TradingLineJson } from "../paper/lines";
import { alertLineAction, alertLines } from "./model";
import { alerts, patchAlert, pauseAlert } from "./store";

const [pending, setPending] = createSignal<ReadonlyMap<string, number>>(new Map());
const setPendingPrice = (id: string, price: number | undefined) =>
  setPending((m) => {
    const next = new Map(m);
    if (price === undefined) next.delete(id);
    else next.set(id, price);
    return next;
  });

/** The alert lines for `symbol` (reactive). */
export const chartAlertLines = (symbol: string): TradingLineJson[] =>
  alertLines(alerts(), symbol, pending());

/** Carries out a line event; reports failures through `onError`. */
export async function handleAlertLineEvent(
  e: TradingLineEvent,
  onError: (message: string) => void,
): Promise<void> {
  const action = alertLineAction(alerts(), e);
  if (action.type === "none") {
    onError(action.reason);
    return;
  }
  try {
    if (action.type === "pause") await pauseAlert(action.id);
    else {
      setPendingPrice(action.lineId, action.price);
      await patchAlert(action.id, action.body);
    }
  } catch (err) {
    onError(errorText(err));
  } finally {
    if (action.type === "update") setPendingPrice(action.lineId, undefined);
  }
}
