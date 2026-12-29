// The practice account of a bar replay. The engine has the account and all of its money
// (crates/paper/src/practice.rs); this keeps the copy the screens show, says when the
// account can take orders and asks before a move of the replay that it cannot follow.
// Nothing here reaches the server or the user's paper accounts. `practiceStore.ts` wires it.
import { batch, createSignal } from "solid-js";
import { createStore, reconcile } from "solid-js/store";
import type {
  PaperAccount,
  PaperAccountConfig,
  PaperEventRecord,
  PaperFill,
  PaperOrder,
  PaperOrderModify,
  PaperOrderRequest,
  PaperSide,
} from "../api/types";
import { splitSymbol } from "../market/format";
import { formatDecimal, formatQty } from "./decimal";

/** The last price the account knows: the close of the last replayed bar. */
export interface PracticePrice {
  symbol: string;
  price: string;
  /** When that bar closed, UTC ms. */
  time: number;
}

export interface PracticeState {
  config: PaperAccountConfig;
  summary: PaperAccount["summary"];
  positions: PaperAccount["positions"];
  orders: PaperOrder[];
  last: PracticePrice | null;
  /** An order was placed: the settings are fixed. */
  used: boolean;
}

/** A position from flat to flat; amounts are decimal strings. */
export interface PracticeTrade {
  symbol: string;
  /** buy = long, sell = short. */
  side: PaperSide;
  quantity: string;
  entry_time: number;
  entry_price: string;
  /** null while it is open. */
  exit_time: number | null;
  exit_price: string | null;
  commission: string;
  /** After commission; the open part at the last price. */
  profit: string;
  liquidated: boolean;
}

export interface PracticeReport {
  currency: string;
  starting_balance: string;
  equity: string;
  net_profit: string;
  net_profit_percent: string | null;
  open_profit: string;
  commission: string;
  closed_trades: number;
  winning_trades: number;
  win_rate: string | null;
  profit_factor: string | null;
  max_drawdown: string;
  max_drawdown_percent: string;
  trades: PracticeTrade[];
}

/** `PracticeAccount` of candela-wasm (crates/AGENTS.md). */
export interface PracticeEngine {
  setConfig(configJson: string): void;
  advance(symbol: string, contextJson: string, flat: Float64Array, time: number): void;
  state(): PracticeState;
  placeOrder(json: string): PaperOrder;
  modifyOrder(id: number, json: string): PaperOrder;
  cancelOrder(id: number): void;
  closePosition(symbol: string): PaperOrder | null;
  flatten(): void;
  fills(): PaperFill[];
  takeEvents(): PaperEventRecord[];
  report(): PracticeReport;
  free(): void;
}

/** What the chart shows: the bars of `symbol` up to the replay time. */
export interface PracticeBars {
  symbol: string;
  /** JSON of the script context (timeframe, trading hours, tick size). */
  context: string;
  flat: Float64Array;
  time: number;
}

/** A move of the replay that needs the user's word first. */
export interface PracticeQuestion {
  /** `back`: the account starts over. `gap`: the bars up to there are not loaded. */
  kind: "back" | "gap";
  go: () => void;
}

export const DEFAULT_CONFIG: PaperAccountConfig = {
  currency: "USD",
  starting_balance: "10000",
};

/** Where the replay and the chart are. */
export interface PracticeClock {
  /** The replay time; undefined without a replay. */
  time(): number | undefined;
  /** The symbol of the chart that leads the replay: the one the account trades. */
  symbol(): string;
  /** Whether all bars from the replay time to `time` are loaded. */
  covers(time: number): boolean;
}

interface PracticeView {
  account?: PaperAccount;
  last?: PracticePrice;
  used: boolean;
  /** Newest first. */
  fills: PaperFill[];
}

const EMPTY: PracticeView = {
  account: undefined,
  last: undefined,
  used: false,
  fills: [],
};

export class PracticeControl {
  private readonly store = createStore<PracticeView>({ ...EMPTY });
  private readonly questionSignal = createSignal<PracticeQuestion>();
  private readonly reportSignal = createSignal<PracticeReport>();
  private readonly balanceSignal = createSignal<string>();
  private readonly syncedSignal = createSignal<number>();
  private open: ((configJson: string) => PracticeEngine) | undefined;
  private engine: PracticeEngine | undefined;
  private bars: PracticeBars | undefined;
  private base = DEFAULT_CONFIG;
  private opened = 0;

  constructor(
    private readonly clock: PracticeClock,
    private readonly notify: (text: string) => void = () => undefined,
  ) {}

  /** The account as the paper API would send it, undefined until the chart has bars. */
  readonly account = () => this.store[0].account;
  readonly last = () => this.store[0].last;
  readonly used = () => this.store[0].used;
  readonly fills = () => this.store[0].fills;
  /** Shown in a dialog until answered. */
  readonly question = this.questionSignal[0];
  /** How the replay went, from its end until the user closes it. */
  readonly report = this.reportSignal[0];

  /** The account can be opened once the engine is loaded. */
  bind(open: (configJson: string) => PracticeEngine): void {
    this.open = open;
  }

  // ---- settings ----

  private config(): PaperAccountConfig {
    const own = this.balanceSignal[0]();
    return own ? { ...this.base, starting_balance: own } : this.base;
  }

  /** The settings to start with; ignored once an order was placed. */
  configure(config: PaperAccountConfig): void {
    if (this.used()) return;
    this.base = config;
    this.applyConfig();
  }

  /** Another starting balance, before the first order. Throws for an impossible one. */
  setBalance(balance: string): void {
    if (this.used()) throw new Error("Reset the replay account to change its balance.");
    const before = this.balanceSignal[0]();
    this.balanceSignal[1](balance);
    try {
      this.applyConfig();
    } catch (err) {
      this.balanceSignal[1](before);
      throw err;
    }
  }

  private applyConfig(): void {
    if (!this.engine) return;
    this.engine.setConfig(JSON.stringify(this.config()));
    this.refresh();
  }

  // ---- the replay ----

  /**
   * The chart's bars at the replay time. Call it whenever they change, but only with every
   * bar up to that time: one that is missing now would never be traded.
   */
  sync(bars: PracticeBars): void {
    if (!this.open || !bars.flat.length) return;
    this.bars = bars;
    // The account stays on its symbol until its positions there are closed.
    if (this.elsewhere(bars.symbol)) return;
    if (!this.engine) {
      this.engine = this.open(JSON.stringify(this.config()));
      this.opened++;
    }
    try {
      this.engine.advance(bars.symbol, bars.context, bars.flat, bars.time);
    } catch (err) {
      console.error("practice account", err);
    }
    this.syncedSignal[1](bars.time);
    this.refresh();
    this.tell(this.engine.takeEvents());
  }

  /** Whether orders for the leading chart's symbol can be placed now. */
  ready(): boolean {
    const time = this.clock.time();
    return (
      time !== undefined &&
      this.syncedSignal[0]() === time &&
      this.last()?.symbol === this.clock.symbol()
    );
  }

  /** The symbol with a position or orders that the leading chart no longer shows. */
  conflict(): string | undefined {
    return this.clock.time() === undefined
      ? undefined
      : this.elsewhere(this.clock.symbol());
  }

  private elsewhere(symbol: string): string | undefined {
    const a = this.account();
    return (
      a?.positions.find((p) => p.position.symbol !== symbol)?.position.symbol ??
      a?.orders.find((o) => o.symbol !== symbol)?.symbol
    );
  }

  private exposed(): boolean {
    const a = this.account();
    return !!a && a.positions.length + a.orders.length > 0;
  }

  /** `ReplayWatcher.moving`. */
  moving(to: number, from: number | undefined, go: () => void): boolean {
    this.questionSignal[1](undefined);
    if (from === undefined) {
      this.balanceSignal[1](undefined);
      this.drop();
      return true;
    }
    if (to < from) {
      if (this.fills().length || this.exposed()) return this.ask("back", go);
      this.drop();
      return true;
    }
    const followed = this.clock.covers(to) && !this.conflict();
    if (to > from && this.exposed() && !followed) return this.ask("gap", go);
    return true;
  }

  private ask(kind: PracticeQuestion["kind"], go: () => void): boolean {
    this.questionSignal[1]({ kind, go });
    return false;
  }

  /** The answer to `question`: go there, or stay. */
  answer(go: boolean): void {
    const q = this.question();
    this.questionSignal[1](undefined);
    if (!q || !go) return;
    if (q.kind === "back") this.drop();
    else this.flatten();
    q.go();
  }

  /** `ReplayWatcher.ended`: the account is gone, its results stay to be read. */
  ended(): void {
    this.questionSignal[1](undefined);
    if (this.engine && this.fills().length) this.reportSignal[1](this.engine.report());
    this.drop();
  }

  /** Forgets the account and its results. */
  discard(): void {
    this.questionSignal[1](undefined);
    this.reportSignal[1](undefined);
    this.drop();
  }

  closeReport(): void {
    this.reportSignal[1](undefined);
  }

  /** Starts over at the replay time with the same settings. */
  reset(): void {
    const { bars } = this;
    this.drop();
    this.bars = bars;
    this.resume();
  }

  private drop(): void {
    batch(() => {
      this.engine?.free();
      this.engine = undefined;
      this.bars = undefined;
      this.syncedSignal[1](undefined);
      this.store[1](reconcile({ ...EMPTY }));
    });
  }

  // ---- orders; `id` is the account the caller shows ----

  private use(id: string): PracticeEngine {
    if (!this.engine || this.account()?.id !== id)
      throw new Error("This replay account is closed.");
    return this.engine;
  }

  private act<T>(id: string, run: (engine: PracticeEngine) => T): T {
    const engine = this.use(id);
    const result = run(engine);
    // The events are the user's own doing: nothing to tell.
    engine.takeEvents();
    this.refresh();
    this.resume();
    return result;
  }

  placeOrder(id: string, order: PaperOrderRequest): PaperOrder {
    return this.act(id, (engine) => {
      if (order.symbol !== this.clock.symbol())
        throw new Error(
          `This replay account trades ${splitSymbol(this.clock.symbol()).ticker}.`,
        );
      if (!this.ready())
        throw new Error("The chart is still loading bars. Try again in a moment.");
      return engine.placeOrder(JSON.stringify(order));
    });
  }

  modifyOrder(id: string, orderId: number, change: PaperOrderModify): PaperOrder {
    return this.act(id, (engine) => engine.modifyOrder(orderId, JSON.stringify(change)));
  }

  cancelOrder(id: string, orderId: number): void {
    this.act(id, (engine) => engine.cancelOrder(orderId));
  }

  closePosition(id: string, symbol: string): void {
    this.act(id, (engine) => engine.closePosition(symbol));
  }

  /** Closes everything at the last price. */
  flatten(): void {
    if (!this.engine) return;
    this.engine.flatten();
    this.engine.takeEvents();
    this.refresh();
    this.resume();
  }

  /** Goes on with the chart's symbol once nothing is open on another one. */
  private resume(): void {
    const { bars } = this;
    if (bars && bars.symbol !== this.last()?.symbol && bars.time === this.clock.time())
      this.sync(bars);
  }

  // ---- what the screens show ----

  private refresh(): void {
    if (!this.engine) return;
    const { last, used, ...state } = this.engine.state();
    const account: PaperAccount = {
      // Another one after a reset, so a dialog left open cannot act on the new account.
      id: `replay-${this.opened}`,
      name: "Replay",
      created_at: 0,
      ...state,
    };
    const { engine } = this;
    batch(() => {
      this.store[1]("account", reconcile(account));
      this.store[1]("last", reconcile(last ?? undefined));
      this.store[1]("used", used);
      if (account.summary.stats.fills !== this.fills().length)
        this.store[1]("fills", engine.fills().reverse());
    });
  }

  private tell(events: readonly PaperEventRecord[]): void {
    const text = eventNotice(events);
    if (text) this.notify(text);
  }
}

const CANCELLED: Partial<Record<string, string>> = {
  insufficient_margin: "not enough free margin",
  shorting_disabled: "short selling is off for this account",
  expired: "the trading day ended",
};

/**
 * One line about what happened to the account (the last bars of a replay, or the
 * server's events of a paper account), the worst news first. `where` starts it.
 */
export function eventNotice(
  events: readonly PaperEventRecord[],
  where = "Replay",
): string | undefined {
  let notice: string | undefined;
  for (const { event: e } of events) {
    if (e.type === "liquidated")
      return `${where}: the account was liquidated, all positions are closed.`;
    if (e.type === "order_cancelled") {
      const why = CANCELLED[e.reason];
      if (why) notice = `${where}: order #${e.order_id} was cancelled, ${why}.`;
    } else if (e.type === "filled" && !notice?.includes("cancelled")) {
      const { side, quantity, symbol, price } = e.fill;
      const what = `${side === "buy" ? "Bought" : "Sold"} ${formatQty(quantity)}`;
      notice = `${where}: ${what} ${splitSymbol(symbol).ticker} at ${formatDecimal(price)}.`;
    }
  }
  return notice;
}
