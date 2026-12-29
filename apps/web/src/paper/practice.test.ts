import { beforeEach, describe, expect, it } from "vitest";
import type { PaperEventRecord, PaperFill, PaperOrder } from "../api/types";
import {
  DEFAULT_CONFIG,
  PracticeControl,
  eventNotice,
  type PracticeEngine,
  type PracticeReport,
  type PracticeState,
} from "./practice";

const A = "TEST:A";
const B = "TEST:B";

/** Knows closes only: an order fills at the next one of its symbol. */
class FakeEngine implements PracticeEngine {
  static all: FakeEngine[] = [];
  freed = false;
  config: PracticeState["config"];
  used = false;
  last: PracticeState["last"] = null;
  orders: PaperOrder[] = [];
  position: { symbol: string } | undefined;
  done: PaperFill[] = [];
  events: PaperEventRecord[] = [];
  constructor(config: string) {
    this.config = this.parse(config);
    FakeEngine.all.push(this);
  }
  private parse(config: string) {
    const next = JSON.parse(config) as PracticeState["config"];
    if (!(Number(next.starting_balance) > 0)) throw new Error("bad balance");
    return next;
  }
  setConfig(config: string) {
    if (this.used) throw new Error("used");
    this.config = this.parse(config);
  }
  private fill(o: PaperOrder, price: string, time: number) {
    this.orders = this.orders.filter((x) => x !== o);
    this.position = o.reduce_only ? undefined : { symbol: o.symbol };
    const seq = this.done.length + 1;
    const fill = { ...o, id: seq, order_id: o.id, price } as unknown as PaperFill["fill"];
    this.done.push({ seq, time, fill });
    const event = { type: "filled", fill };
    this.events.push({ seq, time, event } as unknown as PaperEventRecord);
  }
  advance(symbol: string, _context: string, flat: Float64Array, time: number) {
    for (let i = 0; i < flat.length; i += 6) {
      const at = flat[i]!;
      const seen = this.last?.symbol === symbol;
      if (at > time || (seen && at <= this.last!.time)) continue;
      const price = String(flat[i + 4]);
      this.last = { symbol, price, time: at };
      if (!seen) continue;
      for (const o of this.orders) if (o.symbol === symbol) this.fill(o, price, at);
    }
  }
  state(): PracticeState {
    return {
      config: this.config,
      summary: { stats: { fills: this.done.length } } as PracticeState["summary"],
      positions: (this.position
        ? [{ position: this.position }]
        : []) as unknown as PracticeState["positions"],
      orders: this.orders,
      last: this.last,
      used: this.used,
    };
  }
  private add(symbol: string, reduceOnly: boolean) {
    this.used = true;
    const order = {
      id: this.done.length + this.orders.length + 1,
      symbol,
      side: reduceOnly ? "sell" : "buy",
      quantity: "1",
      reduce_only: reduceOnly,
    } as PaperOrder;
    this.orders = [...this.orders, order];
    return order;
  }
  placeOrder(json: string) {
    return this.add((JSON.parse(json) as { symbol: string }).symbol, false);
  }
  modifyOrder(): PaperOrder {
    throw new Error("unknown order");
  }
  cancelOrder(id: number) {
    this.orders = this.orders.filter((o) => o.id !== id);
  }
  closePosition(symbol: string) {
    return this.add(symbol, true);
  }
  flatten() {
    this.orders = [];
    if (this.position) this.add(this.position.symbol, true);
    for (const o of this.orders) this.fill(o, this.last!.price, this.last!.time);
  }
  fills() {
    return [...this.done];
  }
  takeEvents() {
    return this.events.splice(0);
  }
  report() {
    return { closed_trades: this.done.length } as PracticeReport;
  }
  free() {
    this.freed = true;
  }
}

describe("PracticeControl", () => {
  let now: { time: number | undefined; symbol: string; loadedTo: number };
  let practice: PracticeControl;
  let notices: string[];
  /** The replay goes to `to`, as `ReplayControl.jump`; says whether at once. */
  const jump = (to: number) => {
    const go = () => {
      now.time = to;
    };
    const free = practice.moving(to, now.time, go);
    if (free) go();
    return free;
  };
  /** The chart has the bars 1, 2, ... up to the replay time. */
  const sync = (time = now.time!, symbol = now.symbol) => {
    const flat = Float64Array.from(
      Array.from({ length: time }, (_, i) => [i + 1, 0, 0, 0, 101 + i, 0]).flat(),
    );
    practice.sync({ symbol, context: "{}", flat, time });
  };
  const step = () => {
    now.time!++;
    sync();
  };
  const id = () => practice.account()!.id;
  const buy = (symbol = now.symbol) =>
    practice.placeOrder(id(), {
      symbol,
      side: "buy",
      quantity: "1",
      kind: { type: "market" },
    });

  beforeEach(() => {
    FakeEngine.all = [];
    notices = [];
    now = { time: undefined, symbol: A, loadedTo: 100 };
    practice = new PracticeControl(
      {
        time: () => now.time,
        symbol: () => now.symbol,
        covers: (time) => time <= now.loadedTo,
      },
      (text) => notices.push(text),
    );
    practice.bind((config) => new FakeEngine(config));
  });

  it("opens with the chart's first bars and the settings of the paper account", () => {
    practice.configure({ currency: "EUR", starting_balance: "500", leverage: "5" });
    expect(jump(5)).toBe(true);
    expect([practice.account(), practice.ready()]).toEqual([undefined, false]);
    sync();
    expect(practice.account()?.config).toEqual({
      currency: "EUR",
      starting_balance: "500",
      leverage: "5",
    });
    expect(practice.last()).toEqual({ symbol: A, price: "105", time: 5 });
    expect(practice.ready()).toBe(true);
  });

  it("uses the defaults without a paper account", () => {
    jump(5);
    sync();
    expect(practice.account()?.config).toEqual(DEFAULT_CONFIG);
  });

  it("changes the settings only before the first order", () => {
    jump(5);
    sync();
    practice.setBalance("2500");
    practice.configure({ currency: "EUR", starting_balance: "500" });
    const balance = () => practice.account()?.config.starting_balance;
    expect([practice.account()?.config.currency, balance()]).toEqual(["EUR", "2500"]);
    expect(() => practice.setBalance("0")).toThrow("bad balance");
    expect(balance()).toBe("2500");
    buy();
    expect(practice.used()).toBe(true);
    expect(() => practice.setBalance("1")).toThrow(/Reset/);
    practice.configure(DEFAULT_CONFIG);
    expect(practice.account()?.config.currency).toBe("EUR");
    // The balance stays for this replay; the next one starts with the account's.
    practice.reset();
    expect([practice.used(), balance()]).toEqual([false, "2500"]);
    practice.ended();
    now.time = undefined;
    jump(5);
    sync();
    expect(balance()).toBe("500");
  });

  it("fills on the bars that follow and says so", () => {
    jump(5);
    sync();
    buy();
    sync();
    expect(practice.fills()).toEqual([]);
    step();
    expect(practice.fills().map((f) => [f.time, f.fill.price])).toEqual([[6, "106"]]);
    expect(notices).toEqual(["Replay: Bought 1 A at 106."]);
    practice.closePosition(id(), A);
    step();
    expect(practice.fills().map((f) => f.fill.price)).toEqual(["107", "106"]);
    expect(practice.account()?.positions).toEqual([]);
  });

  it("takes no order while bars are missing or for another symbol", () => {
    jump(5);
    sync();
    jump(50);
    expect(practice.ready()).toBe(false);
    expect(() => buy()).toThrow(/loading/);
    sync();
    expect(() => buy(B)).toThrow(/trades A/);
    buy();
    expect(practice.account()?.orders).toHaveLength(1);
  });

  it("never acts for an account that is gone", () => {
    jump(5);
    sync();
    const old = id();
    practice.reset();
    expect(id()).not.toBe(old);
    expect(() => practice.cancelOrder(old, 1)).toThrow(/closed/);
    expect(FakeEngine.all.map((e) => e.freed)).toEqual([true, false]);
  });

  it("starts over when the replay goes back, and asks first if there was trading", () => {
    jump(5);
    sync();
    expect(jump(3)).toBe(true);
    expect(practice.account()).toBeUndefined();
    sync();
    buy();
    step();
    expect(jump(2)).toBe(false);
    expect(practice.question()?.kind).toBe("back");
    practice.answer(false);
    expect([now.time, practice.fills().length]).toEqual([4, 1]);
    expect(practice.question()).toBeUndefined();
    jump(2);
    practice.answer(true);
    expect([now.time, practice.fills().length]).toEqual([2, 0]);
    sync();
    expect([practice.used(), practice.ready()]).toEqual([false, true]);
  });

  it("goes forward with the account as long as the bars are loaded", () => {
    jump(5);
    sync();
    buy();
    expect(jump(20)).toBe(true);
    sync();
    expect(practice.fills().map((f) => f.time)).toEqual([6]);
    expect(jump(200)).toBe(false);
    expect(practice.question()?.kind).toBe("gap");
    practice.answer(true);
    expect(now.time).toBe(200);
    // Closed at the last price from before the gap.
    expect(practice.fills().map((f) => [f.time, f.fill.price])).toEqual([
      [20, "120"],
      [6, "106"],
    ]);
    // Without anything open there is nothing to follow.
    now.loadedTo = 0;
    expect(jump(300)).toBe(true);
  });

  it("keeps the account over a symbol change only when nothing is open", () => {
    jump(5);
    sync();
    now.symbol = B;
    expect(practice.conflict()).toBeUndefined();
    expect(practice.ready()).toBe(false);
    sync();
    expect(practice.ready()).toBe(true);
    buy();
    step();

    now.symbol = A;
    sync();
    expect(practice.conflict()).toBe(B);
    expect(practice.last()?.symbol).toBe(B);
    expect(practice.ready()).toBe(false);
    // Back again: as if nothing happened.
    now.symbol = B;
    sync();
    expect([practice.conflict(), practice.ready()]).toEqual([undefined, true]);
    // Closing goes on with the bars of the new symbol that came meanwhile.
    now.symbol = A;
    sync();
    practice.flatten();
    expect(practice.conflict()).toBeUndefined();
    expect([practice.last()?.symbol, practice.ready()]).toEqual([A, true]);
    expect(practice.fills()).toHaveLength(2);
  });

  it("shows the results after the end, if there were trades", () => {
    jump(5);
    sync();
    practice.ended();
    now.time = undefined;
    expect([practice.report(), practice.account()]).toEqual([undefined, undefined]);
    jump(5);
    sync();
    buy();
    step();
    practice.ended();
    now.time = undefined;
    expect(practice.report()).toEqual({ closed_trades: 1 });
    expect([practice.account(), practice.fills()]).toEqual([undefined, []]);
    practice.closeReport();
    expect(practice.report()).toBeUndefined();
  });
});

describe("eventNotice", () => {
  const event = (e: object) =>
    ({ seq: 1, time: 1, event: e }) as unknown as PaperEventRecord;
  const filled = event({
    type: "filled",
    fill: { side: "sell", quantity: "2.50", symbol: A, price: "10.10" },
  });
  const cancelled = (reason: string) =>
    event({ type: "order_cancelled", order_id: 7, reason });

  it("tells the worst of what happened", () => {
    expect(eventNotice([])).toBeUndefined();
    expect(eventNotice([filled])).toBe("Replay: Sold 2.5 A at 10.1.");
    expect(eventNotice([filled, cancelled("oco")])).toContain("Sold");
    expect(eventNotice([cancelled("insufficient_margin"), filled])).toBe(
      "Replay: order #7 was cancelled, not enough free margin.",
    );
    expect(eventNotice([event({ type: "liquidated" }), filled])).toContain("liquidated");
    expect(eventNotice([cancelled("expired")], "Paper")).toBe(
      "Paper: order #7 was cancelled, the trading day ended.",
    );
  });
});
