// Display helpers that combine decimal strings with what the app knows about a
// symbol (price precision from its quote).
import { quotes } from "../market/quotes";
import { formatDecimal } from "./decimal";

/** A price string at the symbol's precision when its quote is known. */
export function formatSymbolPrice(symbol: string, value: string | null | undefined) {
  const d = quotes[symbol]?.decimals;
  return d === undefined
    ? formatDecimal(value, { maxDecimals: 8 })
    : formatDecimal(value, { decimals: d });
}

/** `14:03:21` today, else `Dec 9 14:03` (local time). */
export function formatTime(ms: number, now = Date.now()): string {
  const d = new Date(ms);
  const sameDay = new Date(now).toDateString() === d.toDateString();
  const time = d.toLocaleTimeString("en-GB", { hour12: false });
  if (sameDay) return time;
  const date = d.toLocaleDateString("en-US", {
    month: "short",
    day: "numeric",
    ...(new Date(now).getFullYear() !== d.getFullYear() ? { year: "numeric" } : {}),
  });
  return `${date} ${time.slice(0, 5)}`;
}

/** Unrealised P&L in percent of the entry value, or undefined. */
export function pnlPercent(pnl: string, avg: string, qty: string): number | undefined {
  const cost = Math.abs(Number(avg) * Number(qty));
  if (!(cost > 0)) return undefined;
  return (Number(pnl) / cost) * 100;
}
