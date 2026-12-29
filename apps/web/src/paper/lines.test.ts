import { describe, expect, it } from "vitest";
import type { PaperAccount, PaperOrder } from "../api/types";
import {
  accountLines,
  lineAction,
  moveBody,
  optimisticPrice,
  withOrder,
  withoutOrder,
  orderIdOf,
  positionSymbolOf,
  priceString,
} from "./lines";

const SYM = "BINANCE:BTCUSDT";

function order(id: number, o: Partial<PaperOrder>): PaperOrder {
  return {
    id,
    symbol: SYM,
    side: "buy",
    quantity: "2",
    filled_quantity: "0",
    filled_notional: "0",
    commission: "0",
    created_at: 0,
    kind: { type: "limit", limit_price: "100" },
    reduce_only: false,
    time_in_force: "gtc",
    triggered: false,
    ...o,
  };
}

function account(over: Partial<PaperAccount> = {}): PaperAccount {
  return {
    id: "acc",
    name: "Main",
    created_at: 0,
    positions: [
      {
        position: {
          symbol: SYM,
          quantity: "1.5",
          average_price: "100.25",
          opened_at: 0,
        },
        mark_price: "110",
        unrealized_pnl: "14.625",
        notional: "165",
        margin: "165",
      },
      {
        position: {
          symbol: "ALPACA:AAPL",
          quantity: "-3",
          average_price: "200",
          opened_at: 0,
        },
        mark_price: "190",
        unrealized_pnl: "30",
        notional: "570",
        margin: "570",
      },
    ],
    orders: [
      order(1, { kind: { type: "limit", limit_price: "95.5" }, filled_quantity: "0.5" }),
      order(2, { kind: { type: "market" } }),
      order(3, {
        side: "sell",
        kind: { type: "stop", stop_price: "90" },
        leg: "stop_loss",
        parent: 1,
      }),
      order(4, {
        side: "sell",
        kind: { type: "limit", limit_price: "120" },
        reduce_only: true,
      }),
      order(5, {
        kind: { type: "stop_limit", stop_price: "105", limit_price: "106" },
      }),
      order(6, {
        kind: { type: "stop_limit", stop_price: "105", limit_price: "106" },
        triggered: true,
      }),
      order(7, { symbol: "ALPACA:AAPL" }),
    ],
    ...over,
  } as PaperAccount;
}

describe("accountLines", () => {
  it("maps positions and priced orders of the symbol", () => {
    expect(accountLines(account(), SYM)).toEqual([
      {
        id: `pos:${SYM}`,
        kind: "position",
        side: "buy",
        price: 100.25,
        qty: 1.5,
        pnl: 14.625,
        draggable: true,
        cancellable: true,
      },
      {
        id: "ord:1",
        kind: "order",
        side: "buy",
        price: 95.5,
        qty: 1.5, // remaining after a partial fill
        label: "BUY LMT",
        draggable: true,
        cancellable: true,
      },
      // ord:2 is a market order: no price, no line
      {
        id: "ord:3",
        kind: "stopLoss",
        side: "sell",
        price: 90,
        qty: 2,
        label: undefined,
        draggable: true,
        cancellable: true,
        pnlFrom: 100.25, // the long position's exits: P&L from its average price
      },
      {
        id: "ord:4",
        kind: "takeProfit",
        side: "sell",
        price: 120,
        qty: 2,
        label: undefined,
        draggable: true,
        cancellable: true,
        pnlFrom: 100.25,
      },
      expect.objectContaining({ id: "ord:5", price: 105, label: "BUY STP LMT" }),
      expect.objectContaining({ id: "ord:6", price: 106 }),
    ]);
  });

  it("shows a short position as a sell line", () => {
    const lines = accountLines(account(), "ALPACA:AAPL");
    expect(lines[0]).toMatchObject({ kind: "position", side: "sell", qty: 3, pnl: 30 });
  });

  it("puts pending (optimistic) prices over the server's", () => {
    const lines = accountLines(account(), SYM, new Map([["ord:1", 97]]));
    expect(lines.find((l) => l.id === "ord:1")?.price).toBe(97);
  });

  it("is empty without an account", () => {
    expect(accountLines(undefined, SYM)).toEqual([]);
  });
});

describe("line ids", () => {
  it("round-trips order ids and position symbols", () => {
    expect(orderIdOf("ord:42")).toBe(42);
    expect(orderIdOf("ord:x")).toBeUndefined();
    expect(orderIdOf(`pos:${SYM}`)).toBeUndefined();
    expect(positionSymbolOf(`pos:${SYM}`)).toBe(SYM);
    expect(positionSymbolOf("ord:1")).toBeUndefined();
  });
});

describe("priceString", () => {
  it("drops float noise", () => {
    expect(priceString(0.1 + 0.2)).toBe("0.3");
    expect(priceString(97123.5)).toBe("97123.5");
    expect(priceString(0.00000123)).toBe("0.00000123");
  });
});

describe("moveBody", () => {
  it("changes the price field of the order type", () => {
    const acc = account();
    const o = (id: number) => acc.orders.find((x) => x.id === id)!;
    expect(moveBody(o(1), 96)).toEqual({ limit_price: "96" });
    expect(moveBody(o(3), 91)).toEqual({ stop_price: "91" });
    // untriggered stop-limit: both prices move, keeping the 1.0 offset
    expect(moveBody(o(5), 104)).toEqual({ stop_price: "104", limit_price: "105" });
    expect(moveBody(o(6), 107)).toEqual({ limit_price: "107" });
    expect(moveBody(o(2), 1)).toBeUndefined();
  });
});

describe("lineAction", () => {
  const acc = account();

  it("modifies a moved order", () => {
    const e = { type: "move", id: "ord:1", price: 96.5 } as const;
    const a = lineAction(acc, e);
    expect(a).toEqual({ type: "modify", orderId: 1, body: { limit_price: "96.5" } });
    expect(optimisticPrice(e, a)).toEqual(["ord:1", 96.5]);
  });

  it("cancels orders and closes positions", () => {
    expect(lineAction(acc, { type: "cancel", id: "ord:3" })).toEqual({
      type: "cancel",
      orderId: 3,
    });
    const close = { type: "cancel", id: `pos:${SYM}` } as const;
    expect(lineAction(acc, close)).toEqual({ type: "close", symbol: SYM });
    expect(optimisticPrice(close, lineAction(acc, close))).toBeUndefined();
  });

  it("moves the existing exit when a bracket is dragged out of the position", () => {
    // ord:3 is the stop loss leg, ord:4 a reduce-only take profit
    expect(
      lineAction(acc, {
        type: "createBracket",
        id: `pos:${SYM}`,
        kind: "stopLoss",
        price: 92,
      }),
    ).toEqual({ type: "modify", orderId: 3, body: { stop_price: "92" } });
    expect(
      lineAction(acc, {
        type: "createBracket",
        id: `pos:${SYM}`,
        kind: "takeProfit",
        price: 125,
      }),
    ).toEqual({ type: "modify", orderId: 4, body: { limit_price: "125" } });
  });

  it("places a reduce-only exit for the whole position otherwise", () => {
    expect(
      lineAction(acc, {
        type: "createBracket",
        id: "pos:ALPACA:AAPL",
        kind: "takeProfit",
        price: 180,
      }),
    ).toEqual({
      type: "createExit",
      order: {
        symbol: "ALPACA:AAPL",
        side: "buy",
        quantity: "3",
        reduce_only: true,
        kind: { type: "limit", limit_price: "180" },
      },
    });
    expect(
      lineAction(acc, {
        type: "createBracket",
        id: "pos:ALPACA:AAPL",
        kind: "stopLoss",
        price: 210,
      }),
    ).toMatchObject({
      type: "createExit",
      order: { side: "buy", kind: { type: "stop", stop_price: "210" } },
    });
  });

  it("does nothing for lines that are gone", () => {
    expect(lineAction(acc, { type: "move", id: "ord:99", price: 1 })).toMatchObject({
      type: "none",
    });
    expect(
      lineAction(acc, {
        type: "createBracket",
        id: "pos:X:Y",
        kind: "stopLoss",
        price: 1,
      }),
    ).toMatchObject({ type: "none" });
    expect(lineAction(undefined, { type: "cancel", id: "ord:1" })).toMatchObject({
      type: "none",
    });
    expect(lineAction(acc, { type: "move", id: "ord:2", price: 1 })).toMatchObject({
      type: "none",
    });
  });
});

describe("withOrder / withoutOrder", () => {
  it("replaces, appends and removes orders without touching the input", () => {
    const acc = account();
    const moved = {
      ...acc.orders[0]!,
      kind: { type: "limit" as const, limit_price: "96" },
    };
    const a = withOrder(acc, moved);
    expect(a.orders[0]!.kind).toEqual({ type: "limit", limit_price: "96" });
    expect(acc.orders[0]!.kind).toEqual({ type: "limit", limit_price: "95.5" });
    expect(withOrder(acc, order(50, {})).orders.at(-1)!.id).toBe(50);
    expect(withoutOrder(acc, 1).orders.map((o) => o.id)).toEqual([2, 3, 4, 5, 6, 7]);
  });
});
