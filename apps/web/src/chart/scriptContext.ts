// What Pine scripts see as `syminfo.*` and `timeframe.period`.
import { splitSymbol } from "../market/format";
import type { Quote } from "../market/quotes";
import type { ScriptContext } from "../pine/types";

/** Pine's `syminfo.type` for our instrument kinds. */
const PINE_TYPES: Record<string, string> = {
  stock: "stock",
  fund: "fund",
  index: "index",
  futures: "futures",
  forex: "forex",
  crypto: "crypto",
  // Perpetual swaps trade like crypto pairs; Pine has no separate type for them.
  perpetual: "crypto",
};

export function scriptContext(
  symbol: string,
  timeframe: string,
  q: Quote | undefined,
): ScriptContext {
  const { provider, ticker } = splitSymbol(symbol);
  const ctx: ScriptContext = {
    ticker,
    prefix: q?.exchange || provider,
    timeframe,
    pointValue: 1,
  };
  if (q?.name) ctx.description = q.name;
  if (q?.currency) ctx.currency = q.currency;
  if (q?.baseCurrency) ctx.baseCurrency = q.baseCurrency;
  if (q?.kind) ctx.type = PINE_TYPES[q.kind] ?? "other";
  if (q?.tickSize) ctx.mintick = q.tickSize;
  if (q?.timezone) ctx.timezone = q.timezone;
  if (q?.session) ctx.session = q.session;
  return ctx;
}
