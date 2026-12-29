// On-chart order and position lines (crates/AGENTS.md, "TypeScript contract:
// trading overlays"): the selected paper account's state for the chart's symbol
// becomes `TradingLineJson[]`, and what the user does to a line becomes a paper
// API action. Pure, so both directions are unit-tested; `linesSync.ts` wires it.
//
// "Confirm by setting": the chart keeps a moved line at its new price until the
// next `setTradingLines`. The host keeps the requested price as a pending
// override (so the line does not flicker back on the next P&L tick), sends the
// request, and drops the override when the request ends: from then on the
// server's state wins.
import type { PaperAccount, PaperOrder, PaperOrderModify, PaperSide } from "../api/types";

export interface TradingLineJson {
  id: string;
  kind: "position" | "order" | "takeProfit" | "stopLoss";
  side: "buy" | "sell";
  price: number;
  qty: number;
  label?: string;
  pnl?: number | null;
  draggable?: boolean;
  cancellable?: boolean;
  /** Not placed yet (the order ticket's draft): drawn fainter. */
  preview?: boolean;
  /** Entry price the chart computes the P&L from (also while dragging). */
  pnlFrom?: number;
}

export type TradingLineEvent =
  | { type: "move"; id: string; price: number }
  | { type: "cancel"; id: string }
  | {
      type: "createBracket";
      id: string;
      kind: "takeProfit" | "stopLoss";
      price: number;
    };

const POS = "pos:";
const ORD = "ord:";

export const positionLineId = (symbol: string) => `${POS}${symbol}`;
export const orderLineId = (id: number) => `${ORD}${id}`;

/** The order id of an order line id, else undefined. */
export function orderIdOf(lineId: string): number | undefined {
  if (!lineId.startsWith(ORD)) return undefined;
  const n = Number(lineId.slice(ORD.length));
  return Number.isSafeInteger(n) ? n : undefined;
}

/** The symbol of a position line id, else undefined. */
export const positionSymbolOf = (lineId: string): string | undefined =>
  lineId.startsWith(POS) ? lineId.slice(POS.length) : undefined;

/**
 * Which line an order is: bracket legs and reduce-only exits are take profit
 * (limit) or stop loss (stop, stop-limit); everything else is an order.
 */
export function orderLineKind(o: PaperOrder): TradingLineJson["kind"] {
  if (o.leg === "take_profit") return "takeProfit";
  if (o.leg === "stop_loss") return "stopLoss";
  if (o.reduce_only) {
    if (o.kind.type === "limit") return "takeProfit";
    if (o.kind.type === "stop" || o.kind.type === "stop_limit") return "stopLoss";
  }
  return "order";
}

/**
 * The price an order's line sits at: limit price, stop price, or the limit of a
 * triggered stop-limit. Market orders have none (they fill at the next trade).
 */
export function orderLinePrice(o: PaperOrder): string | undefined {
  switch (o.kind.type) {
    case "limit":
      return o.kind.limit_price;
    case "stop":
      return o.kind.stop_price;
    case "stop_limit":
      return o.triggered ? o.kind.limit_price : o.kind.stop_price;
    default:
      return undefined;
  }
}

const TYPE_LABEL: Record<string, string> = {
  limit: "LMT",
  stop: "STP",
  stop_limit: "STP LMT",
};

const remaining = (o: PaperOrder) => Number(o.quantity) - Number(o.filled_quantity);

/**
 * The lines for `symbol` in `account`. `pending` holds prices the user dragged a
 * line to while the request is in flight (keyed by line id).
 */
export function accountLines(
  account: PaperAccount | undefined,
  symbol: string,
  pending: ReadonlyMap<string, number> = new Map(),
): TradingLineJson[] {
  if (!account) return [];
  const lines: TradingLineJson[] = [];
  for (const p of account.positions) {
    const q = Number(p.position.quantity);
    if (p.position.symbol !== symbol || !q) continue;
    lines.push({
      id: positionLineId(symbol),
      kind: "position",
      side: q > 0 ? "buy" : "sell",
      price: Number(p.position.average_price),
      qty: Math.abs(q),
      pnl: Number(p.unrealized_pnl),
      draggable: true,
      cancellable: true,
    });
  }
  // Exits of the open position show their P&L from its average price.
  const pos = account.positions.find(
    (p) => p.position.symbol === symbol && Number(p.position.quantity),
  );
  const posQty = Number(pos?.position.quantity ?? 0);
  const exitSide = posQty > 0 ? "sell" : "buy";
  for (const o of account.orders) {
    if (o.symbol !== symbol) continue;
    const at = orderLinePrice(o);
    if (at === undefined) continue;
    const id = orderLineId(o.id);
    const kind = orderLineKind(o);
    lines.push({
      id,
      kind,
      side: o.side,
      price: pending.get(id) ?? Number(at),
      qty: remaining(o),
      label:
        kind === "order"
          ? `${o.side.toUpperCase()} ${TYPE_LABEL[o.kind.type] ?? ""}`.trim()
          : undefined,
      draggable: true,
      cancellable: true,
      ...(pos && kind !== "order" && o.side === exitSide
        ? { pnlFrom: Number(pos.position.average_price) }
        : {}),
    });
  }
  return lines;
}

/** What a line event asks the paper API to do. */
export type LineAction =
  | { type: "modify"; orderId: number; body: PaperOrderModify }
  | { type: "cancel"; orderId: number }
  | { type: "close"; symbol: string }
  | {
      type: "createExit";
      order: {
        symbol: string;
        side: PaperSide;
        quantity: string;
        reduce_only: true;
        kind:
          { type: "limit"; limit_price: string } | { type: "stop"; stop_price: string };
      };
    }
  | { type: "none"; reason: string };

/** A price as a decimal string without float noise (the server rounds to the tick). */
export function priceString(v: number): string {
  if (!Number.isFinite(v)) return "0";
  // 12 significant digits drop binary noise like 0.30000000000000004.
  const s = Number(v.toPrecision(12)).toString();
  if (!/e/i.test(s)) return s;
  return Number(v.toPrecision(12))
    .toFixed(12)
    .replace(/\.?0+$/, "");
}

/** The PATCH body that moves an order's line to `price`. */
export function moveBody(o: PaperOrder, price: number): PaperOrderModify | undefined {
  const p = priceString(price);
  switch (o.kind.type) {
    case "limit":
      return { limit_price: p };
    case "stop":
      return { stop_price: p };
    case "stop_limit": {
      if (o.triggered) return { limit_price: p };
      // Keep the stop-limit's offset: move both prices together.
      const delta = price - Number(o.kind.stop_price);
      return {
        stop_price: p,
        limit_price: priceString(Number(o.kind.limit_price) + delta),
      };
    }
    default:
      return undefined;
  }
}

/** Maps one chart event to a paper API action for `account`. */
export function lineAction(
  account: PaperAccount | undefined,
  e: TradingLineEvent,
): LineAction {
  if (!account) return { type: "none", reason: "No paper account selected." };
  const orderId = orderIdOf(e.id);
  const posSymbol = positionSymbolOf(e.id);

  if (e.type === "cancel") {
    if (orderId !== undefined) return { type: "cancel", orderId };
    if (posSymbol !== undefined) return { type: "close", symbol: posSymbol };
    return { type: "none", reason: "Unknown line." };
  }

  if (e.type === "move") {
    const o =
      orderId === undefined ? undefined : account.orders.find((x) => x.id === orderId);
    if (!o) return { type: "none", reason: "The order is no longer open." };
    const body = moveBody(o, e.price);
    return body
      ? { type: "modify", orderId: o.id, body }
      : { type: "none", reason: "This order has no price to move." };
  }

  // createBracket: drag out of a position. Move the existing exit of that kind,
  // else place a reduce-only exit for the whole position.
  if (posSymbol === undefined) return { type: "none", reason: "Unknown line." };
  const pos = account.positions.find((p) => p.position.symbol === posSymbol);
  const q = Number(pos?.position.quantity ?? 0);
  if (!pos || !q) return { type: "none", reason: "The position is closed." };
  const exitSide: PaperSide = q > 0 ? "sell" : "buy";
  const existing = account.orders.find(
    (o) =>
      o.symbol === posSymbol &&
      o.side === exitSide &&
      orderLineKind(o) === e.kind &&
      orderLinePrice(o) !== undefined,
  );
  if (existing) {
    const body = moveBody(existing, e.price);
    if (body) return { type: "modify", orderId: existing.id, body };
  }
  const p = priceString(e.price);
  return {
    type: "createExit",
    order: {
      symbol: posSymbol,
      side: exitSide,
      quantity: pos.position.quantity.replace(/^-/, ""),
      reduce_only: true,
      kind:
        e.kind === "takeProfit"
          ? { type: "limit", limit_price: p }
          : { type: "stop", stop_price: p },
    },
  };
}

/** The line id whose price an action changes optimistically, with that price. */
export function optimisticPrice(
  e: TradingLineEvent,
  a: LineAction,
): [string, number] | undefined {
  if (a.type !== "modify" || e.type === "cancel") return undefined;
  return [orderLineId(a.orderId), e.price];
}

/**
 * The account with `order` as the server returned it (modified or new), so a
 * confirmed line stays put until the next WebSocket state replaces it.
 */
export function withOrder(acc: PaperAccount, order: PaperOrder): PaperAccount {
  const i = acc.orders.findIndex((o) => o.id === order.id);
  const orders = acc.orders.slice();
  if (i < 0) orders.push(order);
  else orders[i] = order;
  return { ...acc, orders };
}

/** The account without a cancelled order. */
export const withoutOrder = (acc: PaperAccount, orderId: number): PaperAccount => ({
  ...acc,
  orders: acc.orders.filter((o) => o.id !== orderId),
});
