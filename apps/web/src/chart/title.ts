// What the chart shows, in words: the status line's title and the screenshot's caption.
import { splitSymbol, symbolVenue, timeframeLabel } from "../market/format";
import { quotes } from "../market/quotes";
import { activeLook, symbol, timeframe } from "../state/workspace";
import { chartTypeSuffix } from "./look";
import { replay } from "./replay";

/** `BTCUSDT · 1h · Renko · BINANCE`, with `Replay` at the end during one. */
export function chartTitle(): string {
  const sym = symbol();
  const venue = symbolVenue(sym, quotes[sym]?.exchange).join(" · ");
  const type = chartTypeSuffix(activeLook().type);
  const replayed = replay.time() === undefined ? "" : " · Replay";
  return `${splitSymbol(sym).ticker} · ${timeframeLabel(timeframe())}${type} · ${venue}${replayed}`;
}
