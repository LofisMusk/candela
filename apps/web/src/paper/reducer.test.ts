import { describe, expect, it } from "vitest";
import type { PaperAccount, PaperEventRecord, PaperFill, PaperOrder } from "../api/types";
import {
  estimateCommission,
  estimateOrder,
  fillTitle,
  fillTrade,
  fillsFromEvents,
  marginShortfall,
  mergeFills,
  modifiable,
  orderLabel,
  pickAccount,
  removeAccount,
  upsertAccount,
} from "./reducer";

const acc = (id: string, name = id): PaperAccount =>
  ({ id, name, config: { currency: "USD", starting_balance: "1000" } }) as PaperAccount;

const fillData = (id: number, side: "buy" | "sell", after: string) => ({
  id,
  side,
  symbol: "BINANCE:BTCUSDT",
  quantity: "1",
  price: "100",
  commission: "0",
  realized_pnl: "0",
  position_after: after,
  liquidation: false,
  order_id: id,
});

const fill = (seq: number): PaperFill => ({
  seq,
  time: seq * 1000,
  fill: fillData(seq, "buy", "1"),
});

describe("accounts", () => {
  it("upserts in place and appends new ones", () => {
    const list = [acc("a"), acc("b")];
    expect(upsertAccount(list, acc("b", "B2")).map((a) => a.name)).toEqual(["a", "B2"]);
    expect(upsertAccount(list, acc("c")).map((a) => a.id)).toEqual(["a", "b", "c"]);
    expect(removeAccount(list, "a").map((a) => a.id)).toEqual(["b"]);
  });

  it("keeps the preferred account while it exists", () => {
    const list = [acc("a"), acc("b")];
    expect(pickAccount(list, "b")).toBe("b");
    expect(pickAccount(list, "gone")).toBe("a");
    expect(pickAccount([], "b")).toBeNull();
  });
});

describe("fills", () => {
  it("extracts filled events newest first", () => {
    const events = [
      { seq: 5, time: 1, event: { type: "order_accepted", order: {} } },
      { seq: 6, time: 2, event: { type: "filled", fill: fillData(1, "buy", "1") } },
      { seq: 7, time: 3, event: { type: "filled", fill: fillData(2, "sell", "0") } },
    ] as PaperEventRecord[];
    expect(fillsFromEvents(events).map((f) => f.seq)).toEqual([7, 6]);
  });

  it("merges without duplicates", () => {
    expect(
      mergeFills([fill(3), fill(1)], [fill(4), fill(3), fill(2)]).map((f) => f.seq),
    ).toEqual([4, 3, 2, 1]);
  });

  it("titles a fill from what it did to the position", () => {
    expect(fillTitle(fillData(1, "buy", "1"), "BTCUSDT")).toBe("Open long BTCUSDT");
    expect(fillTitle(fillData(1, "sell", "0"), "BTCUSDT")).toBe("Close long BTCUSDT");
    expect(fillTrade(fillData(1, "sell", "0"))).toEqual({ opening: false, long: true });
    expect(fillTrade(fillData(1, "sell", "-1"))).toEqual({ opening: true, long: false });
    expect(fillTitle(fillData(1, "sell", "-2"), "BTCUSDT")).toBe("Open short BTCUSDT");
    expect(fillTitle(fillData(1, "buy", "-1"), "BTCUSDT")).toBe("Close short BTCUSDT");
  });
});

describe("orders", () => {
  const order = (kind: PaperOrder["kind"], extra: Partial<PaperOrder> = {}) =>
    ({ kind, triggered: false, ...extra }) as PaperOrder;

  it("labels legs and kinds", () => {
    expect(
      orderLabel(order({ type: "limit", limit_price: "1" }, { leg: "take_profit" })),
    ).toBe("Take profit");
    expect(
      orderLabel(order({ type: "stop_limit", stop_price: "1", limit_price: "1" })),
    ).toBe("Stop limit");
  });

  it("knows which prices can be modified", () => {
    expect(modifiable(order({ type: "market" }))).toEqual({ limit: false, stop: false });
    expect(modifiable(order({ type: "stop", stop_price: "1" }))).toEqual({
      limit: false,
      stop: true,
    });
    expect(
      modifiable(
        order(
          { type: "stop_limit", stop_price: "1", limit_price: "1" },
          { triggered: true },
        ),
      ),
    ).toEqual({ limit: true, stop: false });
  });
});

describe("estimates", () => {
  it("clamps the commission per order", () => {
    const c = {
      per_order: "1",
      percent: "0.1",
      per_unit: "0",
      minimum: "2",
      maximum: "10",
    };
    expect(estimateCommission(c, 1, 100)).toBe(2); // 1 + 0.1 → min 2
    expect(estimateCommission(c, 10, 500)).toBe(6); // 1 + 5
    expect(estimateCommission(c, 100, 500)).toBe(10); // 1 + 50 → max 10
    expect(estimateCommission(null, 1, 1)).toBe(0);
  });

  it("computes notional and margin with leverage", () => {
    const a = { config: { currency: "USD", starting_balance: "1", leverage: "5" } };
    expect(estimateOrder(a, 2, 50)).toEqual({ notional: 100, margin: 20, commission: 0 });
    expect(estimateOrder(a, 0, 50)).toBeUndefined();
    expect(estimateOrder(a, 1, undefined)).toBeUndefined();
  });
});

describe("margin check", () => {
  const config = { currency: "USD", starting_balance: "1000", leverage: "2" };
  const flat = {
    config,
    summary: { equity: "1000", margin_used: "0" },
    positions: [],
  } as unknown as PaperAccount;
  const long20 = {
    config,
    summary: { equity: "1000", margin_used: "1000" },
    positions: [{ margin: "1000", position: { symbol: "A", quantity: "20" } }],
  } as unknown as PaperAccount;

  it("refuses what the engine refuses", () => {
    expect(marginShortfall(flat, "A", "buy", 25, 100)).toEqual({
      needed: 1250,
      equity: 1000,
    });
    expect(marginShortfall(flat, "A", "buy", 20, 100)).toBeUndefined();
    expect(marginShortfall(flat, "A", "buy", 25, 80)).toBeUndefined();
    expect(marginShortfall(flat, "A", "buy", 25, undefined)).toBeUndefined();
  });

  it("lets reducing orders through and checks flips", () => {
    expect(marginShortfall(long20, "A", "sell", 20, 100)).toBeUndefined();
    expect(marginShortfall(long20, "A", "buy", 5, 100, true)).toBeUndefined();
    expect(marginShortfall(long20, "A", "sell", 50, 100)).toEqual({
      needed: 1500,
      equity: 1000,
    });
    // Another symbol adds to the margin already used.
    expect(marginShortfall(long20, "B", "buy", 1, 10)).toEqual({
      needed: 1005,
      equity: 1000,
    });
  });
});
