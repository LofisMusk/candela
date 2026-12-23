// What a chart shows, in words: the status line's title and the screenshot's caption.
import { splitSymbol, symbolVenue, timeframeLabel } from "../market/format";
import { quotes } from "../market/quotes";
import type { ChartState } from "../state/chartState";
import { chartTypeSuffix } from "./look";
import { replay } from "./replay";

/** `BTCUSDT · 1h · Renko · BINANCE`, with `Replay` at the end during one. */
export function chartTitle(chart: ChartState): string {
  const sym = chart.symbol();
  const venue = symbolVenue(sym, quotes[sym]?.exchange).join(" · ");
  const type = chartTypeSuffix(chart.activeLook().type);
  const replayed = replay.time() === undefined ? "" : " · Replay";
  return `${splitSymbol(sym).ticker} · ${timeframeLabel(chart.timeframe())}${type} · ${venue}${replayed}`;
}
