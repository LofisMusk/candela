// The chart's bar replay, and what the rest of the app has to know about it: live prices
// that would give the replay away, and actions that work on the live market.
import { pickTool } from "../drawings/store";
import { quotes, type Quote } from "../market/quotes";
import { comparison, symbol } from "../state/workspace";
import { showNotice } from "./notice";
import { ReplayControl } from "./replayControl";

/** The chart's replay (one chart per page). */
export const replay = new ReplayControl(showNotice);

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

/** Whether live prices of `sym` would give away the replay on the chart. */
export const hiddenByReplay = (sym: string) =>
  replay.time() !== undefined &&
  (sym === symbol() || comparison().items.some((i) => i.symbol === sym));

/** The live quote of `sym`; without prices while the chart replays that symbol. */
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
