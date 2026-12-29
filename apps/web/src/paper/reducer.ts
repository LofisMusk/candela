// Pure state updates for paper trading: account lists, fill history and the
// WebSocket messages. Kept free of Solid and the network so they are easy to test.
import type {
  PaperAccount,
  PaperCommission,
  PaperEventRecord,
  PaperFill,
  PaperOrder,
  PaperOrderKind,
} from "../api/types";

/** Replaces the account with the same id or appends it (list stays oldest first). */
export function upsertAccount(list: readonly PaperAccount[], acc: PaperAccount) {
  const i = list.findIndex((a) => a.id === acc.id);
  if (i < 0) return [...list, acc];
  const next = list.slice();
  next[i] = acc;
  return next;
}

export const removeAccount = (list: readonly PaperAccount[], id: string) =>
  list.filter((a) => a.id !== id);

/** The account to show: the preferred one if it still exists, else the first. */
export function pickAccount(
  list: readonly PaperAccount[],
  preferred: string | null | undefined,
): string | null {
  if (preferred && list.some((a) => a.id === preferred)) return preferred;
  return list[0]?.id ?? null;
}

/** Fills from `filled` events, newest first. */
export function fillsFromEvents(events: readonly PaperEventRecord[]): PaperFill[] {
  const out: PaperFill[] = [];
  for (const r of events)
    if (r.event.type === "filled")
      out.push({ seq: r.seq, time: r.time, fill: r.event.fill });
  return out.sort((a, b) => b.seq - a.seq);
}

/** Merges fills (by log sequence), newest first, without duplicates. */
export function mergeFills(
  existing: readonly PaperFill[],
  incoming: readonly PaperFill[],
): PaperFill[] {
  const bySeq = new Map<number, PaperFill>();
  for (const f of existing) bySeq.set(f.seq, f);
  for (const f of incoming) bySeq.set(f.seq, f);
  return [...bySeq.values()].sort((a, b) => b.seq - a.seq);
}

/** Readable order type. */
export function kindLabel(kind: PaperOrderKind): string {
  switch (kind.type) {
    case "market":
      return "Market";
    case "limit":
      return "Limit";
    case "stop":
      return "Stop";
    case "stop_limit":
      return "Stop limit";
  }
}

export const limitPrice = (k: PaperOrderKind) =>
  k.type === "limit" || k.type === "stop_limit" ? k.limit_price : undefined;
export const stopPrice = (k: PaperOrderKind) =>
  k.type === "stop" || k.type === "stop_limit" ? k.stop_price : undefined;

/** "Take profit", "Stop loss" or the order type. */
export function orderLabel(o: PaperOrder): string {
  if (o.leg === "take_profit") return "Take profit";
  if (o.leg === "stop_loss") return "Stop loss";
  return kindLabel(o.kind);
}

/** What the server accepts in `PATCH …/orders/{id}` for this order. */
export function modifiable(o: PaperOrder): { limit: boolean; stop: boolean } {
  return {
    limit: o.kind.type === "limit" || o.kind.type === "stop_limit",
    stop: o.kind.type === "stop" || (o.kind.type === "stop_limit" && !o.triggered),
  };
}

/** Estimated commission of one order (same rule as crates/paper: clamped per order). */
export function estimateCommission(
  c: PaperCommission | null | undefined,
  qty: number,
  price: number,
): number {
  if (!c) return 0;
  const n = (s: string | null | undefined) => (s ? Number(s) : 0);
  const raw = n(c.per_order) + n(c.per_unit) * qty + (n(c.percent) / 100) * qty * price;
  const min = n(c.minimum);
  const max = c.maximum ? Number(c.maximum) : Infinity;
  return Math.min(Math.max(raw, min), max);
}

export interface OrderEstimate {
  notional: number;
  margin: number;
  commission: number;
}

/** Notional, initial margin and commission of an order at `price` (display only). */
export function estimateOrder(
  account: Pick<PaperAccount, "config"> | undefined,
  qty: number,
  price: number | undefined,
): OrderEstimate | undefined {
  if (!account || !(qty > 0) || price === undefined || !(price > 0)) return undefined;
  const notional = qty * price;
  const leverage = Number(account.config.leverage ?? "1") || 1;
  return {
    notional,
    margin: notional / leverage,
    commission: estimateCommission(account.config.commission, qty, price),
  };
}

/** Plain-text summary of a fill for a journal entry title. */
export function fillTrade(f: PaperFill["fill"]): { opening: boolean; long: boolean } {
  const pos = Number(f.position_after);
  // A buy that leaves a long position opened or added to it; otherwise it closed a short.
  const opening = f.side === "buy" ? pos > 0 : pos < 0;
  return { opening, long: (f.side === "buy") === opening };
}

export function fillTitle(f: PaperFill["fill"], ticker: string): string {
  const { opening, long } = fillTrade(f);
  return `${opening ? "Open" : "Close"} ${long ? "long" : "short"} ${ticker}`;
}

/**
 * The engine's check when an order is placed (crates/paper `check_margin`), from
 * what the client knows: an order that opens, grows or flips a position must leave
 * equity at or above the margin of every position. `needed` and `equity` when it
 * would not; undefined when it fits, reduces, or the price is not known.
 */
export function marginShortfall(
  account: Pick<PaperAccount, "config" | "summary" | "positions"> | undefined,
  symbol: string,
  side: "buy" | "sell",
  qty: number,
  price: number | undefined,
  reduceOnly = false,
): { needed: number; equity: number } | undefined {
  if (!account || reduceOnly || !(qty > 0) || price === undefined || !(price > 0))
    return undefined;
  const pos = account.positions.find((p) => p.position.symbol === symbol);
  const before = pos ? Number(pos.position.quantity) : 0;
  const after = before + (side === "buy" ? qty : -qty);
  const grows =
    Math.abs(after) > Math.abs(before) || Math.sign(after) * Math.sign(before) < 0;
  if (!grows) return undefined;
  const leverage = Number(account.config.leverage ?? "1") || 1;
  const others = Number(account.summary.margin_used) - (pos ? Number(pos.margin) : 0);
  const needed = others + (Math.abs(after) * price) / leverage;
  const commission = estimateCommission(account.config.commission, qty, price);
  const equity = Number(account.summary.equity) - commission;
  return equity < needed ? { needed, equity } : undefined;
}
