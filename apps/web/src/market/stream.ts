// One WebSocket to /api/v1/ws carrying every market subscription of the app
// (docs/api-market.md "Real time"). Subscriptions are reference counted so the
// chart, the watchlist and the details panel can all watch the same symbol.
import { createSignal } from "solid-js";
import { api } from "../api";
import { apiBase } from "../api/server";
import { wsUrl } from "../api/serverUrl";
import type { Bar, PaperAccount, PaperEventRecord, Realtime } from "../api/types";
import type { AlertsMessage } from "../alerts/model";

export type ServerMessage =
  | { type: "ready"; user_id: string; expires_at: number }
  | {
      type: "subscribed";
      id?: number;
      symbol: string;
      source: string;
      timeframe?: string | null;
      realtime: Realtime;
    }
  | { type: "unsubscribed"; id?: number; symbol: string; timeframe?: string | null }
  | { type: "trade"; symbol: string; time: number; price: number; size: number }
  | {
      type: "quote";
      symbol: string;
      time: number;
      bid: number;
      bid_size: number;
      ask: number;
      ask_size: number;
    }
  | { type: "bar"; symbol: string; timeframe: string; bar: Bar; closed: boolean }
  | { type: "status"; symbol: string; state: "live" | "reconnecting" | "closed" }
  | {
      type: "error";
      id?: number;
      code: string;
      message: string;
      symbol?: string;
      account?: string;
    }
  | { type: "pong"; id?: number };

/** Paper account updates (docs/api-paper.md "Real-time updates"). */
export type AccountMessage =
  | { type: "account_subscribed"; id?: number; account: string }
  | { type: "account_unsubscribed"; id?: number; account: string }
  | { type: "account"; account: PaperAccount }
  | { type: "account_events"; account: string; events: PaperEventRecord[] }
  | { type: "account_deleted"; account: string }
  | { type: "error"; id?: number; code: string; message: string; account: string };

/** Drawings notifications (docs/api-drawings.md "Real-time"). */
export type DrawingsMessage =
  | { type: "drawings_subscribed"; id?: number }
  | { type: "drawings_unsubscribed"; id?: number }
  | { type: "drawings_changed"; symbol: string; version: number; count: number }
  | { type: "drawings_lagged"; dropped: number };
export type DrawingsListener = (event: DrawingsMessage) => void;
/** Pine script notifications (docs/api-scripts.md "Real-time"). */
export type ScriptsMessage =
  | { type: "scripts_subscribed"; id?: number }
  | { type: "scripts_unsubscribed"; id?: number }
  | { type: "scripts_changed"; id: string; version: number; deleted: boolean }
  | { type: "scripts_lagged"; dropped: number };
export type ScriptsListener = (event: ScriptsMessage) => void;

/** Watchlist and layout notifications (docs/api-workspace.md "Real-time"). */
export type WorkspaceMessage =
  | { type: "workspace_subscribed"; id?: number }
  | { type: "workspace_unsubscribed"; id?: number }
  | {
      type: "workspace_changed";
      kind: "watchlist" | "layout";
      id: string;
      version: number;
      deleted: boolean;
    }
  | { type: "workspace_lagged"; dropped: number };
export type WorkspaceListener = (event: WorkspaceMessage) => void;

/** Alert notices (docs/api-alerts.md "Real time"). */
export type AlertsListener = (event: AlertsMessage) => void;

/** What an account subscriber gets; `lagged`: reload anything derived from events. */
export type AccountEvent = AccountMessage | { type: "lagged" };
export type AccountListener = (event: AccountEvent) => void;

/** What a subscriber gets: messages for its symbol, plus `lagged` broadcasts. */
export type StreamEvent = ServerMessage | { type: "lagged" };
export type StreamListener = (event: StreamEvent) => void;

export type ConnectionState = "idle" | "connecting" | "live" | "offline";

type AnyMessage =
  | ServerMessage
  | AccountMessage
  | DrawingsMessage
  | ScriptsMessage
  | WorkspaceMessage
  | AlertsMessage;

/** Key of one server-side subscription: symbol alone (trades) or symbol + timeframe. */
const subKey = (symbol: string, timeframe?: string) =>
  `${symbol}\u0000${timeframe ?? ""}`;

const REAUTH_MARGIN_MS = 60_000;
const MAX_BACKOFF_MS = 30_000;

export class MarketStream {
  private ws: WebSocket | null = null;
  private authed = false;
  /**
   * A live socket was lost: whatever was streamed while it was down is missing, so the
   * next session tells symbol and account listeners `lagged` (reload from REST).
   */
  private dropped = false;
  private nextId = 1;
  private backoff = 1_000;
  private reconnectTimer: ReturnType<typeof setTimeout> | undefined;
  private reauthTimer: ReturnType<typeof setTimeout> | undefined;
  /** Server-side subscriptions and how many local subscribers need each. */
  private readonly counts = new Map<string, number>();
  private readonly listeners = new Map<string, Set<StreamListener>>();
  /** Paper account subscriptions (counted like symbols) and their listeners. */
  private readonly accountCounts = new Map<string, number>();
  private readonly accountListeners = new Map<string, Set<AccountListener>>();
  /** Listeners of the user's drawings notifications (one server subscription). */
  private readonly drawingsListeners = new Set<DrawingsListener>();
  /** Listeners of the user's script notifications (one server subscription). */
  private readonly scriptsListeners = new Set<ScriptsListener>();
  /** Listeners of the user's watchlist and layout notifications (one subscription). */
  private readonly workspaceListeners = new Set<WorkspaceListener>();
  /** Listeners of the user's alert notices (one server subscription). */
  private readonly alertsListeners = new Set<AlertsListener>();
  private readonly stateSignal = createSignal<ConnectionState>("idle");
  readonly state = this.stateSignal[0];
  private readonly setState = this.stateSignal[1];

  constructor(private readonly url: () => string) {}

  /**
   * Watches `symbol` (trades/quotes) and, with `timeframe`, its bars. Returns the
   * function that undoes exactly this subscription.
   */
  subscribe(symbol: string, timeframe: string | undefined, listener: StreamListener) {
    let set = this.listeners.get(symbol);
    if (!set) this.listeners.set(symbol, (set = new Set()));
    set.add(listener);

    const key = subKey(symbol, timeframe);
    const n = this.counts.get(key) ?? 0;
    this.counts.set(key, n + 1);
    if (n === 0) this.sendSubscribe(symbol, timeframe);
    this.ensureConnected();

    let done = false;
    return () => {
      if (done) return;
      done = true;
      set.delete(listener);
      if (set.size === 0) this.listeners.delete(symbol);
      const left = (this.counts.get(key) ?? 1) - 1;
      if (left > 0) {
        this.counts.set(key, left);
        return;
      }
      this.counts.delete(key);
      this.sendUnsubscribe(symbol, timeframe);
    };
  }

  /**
   * Live updates of paper account `account`: its state on subscribe and after
   * every change, the new events, and `account_deleted`. Returns the function
   * that undoes exactly this subscription.
   */
  subscribeAccount(account: string, listener: AccountListener) {
    let set = this.accountListeners.get(account);
    if (!set) this.accountListeners.set(account, (set = new Set()));
    set.add(listener);
    const n = this.accountCounts.get(account) ?? 0;
    this.accountCounts.set(account, n + 1);
    if (n === 0 && this.authed)
      this.send({ op: "account_subscribe", id: this.nextId++, account });
    this.ensureConnected();

    let done = false;
    return () => {
      if (done) return;
      done = true;
      set.delete(listener);
      if (set.size === 0 && this.accountListeners.get(account) === set)
        this.accountListeners.delete(account);
      const count = this.accountCounts.get(account);
      if (count === undefined) return; // deleted on the server
      const left = count - 1;
      if (left > 0) {
        this.accountCounts.set(account, left);
        return;
      }
      this.accountCounts.delete(account);
      if (this.authed)
        this.send({ op: "account_unsubscribe", id: this.nextId++, account });
    };
  }

  /**
   * Drawings notifications of the signed-in user. `drawings_subscribed` arrives
   * after every (re)connect: compare versions then, as messages may have been
   * missed. Returns the function that undoes exactly this subscription.
   */
  subscribeDrawings(listener: DrawingsListener) {
    const first = this.drawingsListeners.size === 0;
    this.drawingsListeners.add(listener);
    if (first && this.authed) this.send({ op: "drawings_subscribe", id: this.nextId++ });
    this.ensureConnected();
    let done = false;
    return () => {
      if (done) return;
      done = true;
      this.drawingsListeners.delete(listener);
      if (this.drawingsListeners.size === 0 && this.authed)
        this.send({ op: "drawings_unsubscribe", id: this.nextId++ });
    };
  }

  /**
   * Script notifications of the signed-in user. `scripts_subscribed` arrives
   * after every (re)connect: compare versions then, as notices may have been
   * missed. Returns the function that undoes exactly this subscription.
   */
  subscribeScripts(listener: ScriptsListener) {
    const first = this.scriptsListeners.size === 0;
    this.scriptsListeners.add(listener);
    if (first && this.authed) this.send({ op: "scripts_subscribe", id: this.nextId++ });
    this.ensureConnected();
    let done = false;
    return () => {
      if (done) return;
      done = true;
      this.scriptsListeners.delete(listener);
      if (this.scriptsListeners.size === 0 && this.authed)
        this.send({ op: "scripts_unsubscribe", id: this.nextId++ });
    };
  }

  /**
   * Watchlist and layout notifications of the signed-in user. `workspace_subscribed`
   * arrives after every (re)connect: compare versions then, as notices may have been
   * missed. Returns the function that undoes exactly this subscription.
   */
  subscribeWorkspace(listener: WorkspaceListener) {
    const first = this.workspaceListeners.size === 0;
    this.workspaceListeners.add(listener);
    if (first && this.authed) this.send({ op: "workspace_subscribe", id: this.nextId++ });
    this.ensureConnected();
    let done = false;
    return () => {
      if (done) return;
      done = true;
      this.workspaceListeners.delete(listener);
      if (this.workspaceListeners.size === 0 && this.authed)
        this.send({ op: "workspace_unsubscribe", id: this.nextId++ });
    };
  }

  /**
   * Alert notices of the signed-in user. `alerts_subscribed` arrives after every
   * (re)connect: reload the list then, as notices may have been missed. Returns
   * the function that undoes exactly this subscription.
   */
  subscribeAlerts(listener: AlertsListener) {
    const first = this.alertsListeners.size === 0;
    this.alertsListeners.add(listener);
    if (first && this.authed) this.send({ op: "alerts_subscribe", id: this.nextId++ });
    this.ensureConnected();
    let done = false;
    return () => {
      if (done) return;
      done = true;
      this.alertsListeners.delete(listener);
      if (this.alertsListeners.size === 0 && this.authed)
        this.send({ op: "alerts_unsubscribe", id: this.nextId++ });
    };
  }

  private hasSubscriptions() {
    return (
      this.counts.size > 0 ||
      this.accountCounts.size > 0 ||
      this.drawingsListeners.size > 0 ||
      this.scriptsListeners.size > 0 ||
      this.workspaceListeners.size > 0 ||
      this.alertsListeners.size > 0
    );
  }

  /** Closes the socket and forgets every subscription (sign-out). */
  reset(): void {
    this.counts.clear();
    this.listeners.clear();
    this.accountCounts.clear();
    this.accountListeners.clear();
    this.drawingsListeners.clear();
    this.scriptsListeners.clear();
    this.workspaceListeners.clear();
    this.alertsListeners.clear();
    this.close();
    this.setState("idle");
  }

  private sendSubscribe(symbol: string, timeframe?: string) {
    if (!this.authed) return; // sent on `ready`
    this.send({
      op: "subscribe",
      id: this.nextId++,
      symbol,
      ...(timeframe ? { timeframe } : {}),
    });
  }

  private sendUnsubscribe(symbol: string, timeframe?: string) {
    if (!this.authed) return;
    const stillWatched = [...this.counts.keys()].some((k) =>
      k.startsWith(`${symbol}\u0000`),
    );
    if (!stillWatched) {
      // Nothing else needs the symbol: drop trades and every timeframe at once.
      this.send({ op: "unsubscribe", symbol });
    } else if (timeframe) {
      this.send({ op: "unsubscribe", symbol, timeframe });
    }
    // A symbol-only subscription that ends while timeframes remain needs no message:
    // the timeframe subscriptions keep delivering trades.
  }

  private send(msg: object) {
    if (this.ws?.readyState === WebSocket.OPEN) this.ws.send(JSON.stringify(msg));
  }

  private ensureConnected() {
    if (this.ws || this.reconnectTimer !== undefined || !this.hasSubscriptions()) return;
    this.connect();
  }

  private connect() {
    this.setState("connecting");
    const ws = new WebSocket(this.url());
    this.ws = ws;
    this.authed = false;
    ws.onopen = () => void this.authenticate();
    ws.onmessage = (e) => this.onMessage(e.data);
    ws.onclose = (e) => {
      if (this.ws !== ws) return;
      this.ws = null;
      if (this.authed) this.dropped = true;
      this.authed = false;
      clearTimeout(this.reauthTimer);
      if (!this.hasSubscriptions()) {
        this.setState("idle");
        return;
      }
      this.setState("offline");
      // 4401: token rejected. The next attempt fetches a fresh token anyway.
      const delay = e.code === 4401 ? 500 : this.backoff;
      this.backoff = Math.min(this.backoff * 2, MAX_BACKOFF_MS);
      this.reconnectTimer = setTimeout(() => {
        this.reconnectTimer = undefined;
        this.ensureConnected();
      }, delay);
    };
  }

  private close() {
    clearTimeout(this.reconnectTimer);
    clearTimeout(this.reauthTimer);
    this.reconnectTimer = undefined;
    const ws = this.ws;
    this.ws = null;
    this.authed = false;
    ws?.close();
  }

  private async authenticate() {
    try {
      const { token } = await api.accessToken();
      this.send({ op: "auth", token });
    } catch {
      // Signed out: the session listener resets the stream.
      this.close();
      this.setState("offline");
    }
  }

  private scheduleReauth(expiresAt: number) {
    clearTimeout(this.reauthTimer);
    const delay = Math.max(5_000, expiresAt - Date.now() - REAUTH_MARGIN_MS);
    this.reauthTimer = setTimeout(() => void this.authenticate(), delay);
  }

  private onMessage(data: unknown) {
    if (typeof data !== "string") return;
    let msg: AnyMessage;
    try {
      msg = JSON.parse(data) as AnyMessage;
    } catch {
      return;
    }
    switch (msg.type) {
      case "drawings_subscribed":
      case "drawings_unsubscribed":
      case "drawings_changed":
      case "drawings_lagged":
        for (const l of [...this.drawingsListeners]) l(msg);
        return;
      case "scripts_subscribed":
      case "scripts_unsubscribed":
      case "scripts_changed":
      case "scripts_lagged":
        for (const l of [...this.scriptsListeners]) l(msg);
        return;
      case "workspace_subscribed":
      case "workspace_unsubscribed":
      case "workspace_changed":
      case "workspace_lagged":
        for (const l of [...this.workspaceListeners]) l(msg);
        return;
      case "alerts_subscribed":
      case "alerts_unsubscribed":
      case "alert_triggered":
      case "alert_state":
      case "alert_deleted":
      case "alerts_lagged":
        for (const l of [...this.alertsListeners]) l(msg);
        return;
      case "account":
        this.dispatchAccount(msg.account.id, msg);
        return;
      case "account_subscribed":
      case "account_unsubscribed":
      case "account_events":
      case "account_deleted":
        this.dispatchAccount(msg.account, msg);
        if (msg.type === "account_deleted") {
          // The server dropped the subscription; forget it so it is not renewed.
          this.accountCounts.delete(msg.account);
          this.accountListeners.delete(msg.account);
        }
        return;
      case "ready": {
        const first = !this.authed;
        this.authed = true;
        this.backoff = 1_000;
        this.setState("live");
        this.scheduleReauth(msg.expires_at);
        if (first) {
          for (const key of this.counts.keys()) {
            const [symbol, tf] = key.split("\u0000") as [string, string];
            this.sendSubscribe(symbol, tf || undefined);
          }
          for (const account of this.accountCounts.keys())
            this.send({ op: "account_subscribe", id: this.nextId++, account });
          if (this.drawingsListeners.size)
            this.send({ op: "drawings_subscribe", id: this.nextId++ });
          if (this.scriptsListeners.size)
            this.send({ op: "scripts_subscribe", id: this.nextId++ });
          if (this.workspaceListeners.size)
            this.send({ op: "workspace_subscribe", id: this.nextId++ });
          if (this.alertsListeners.size)
            this.send({ op: "alerts_subscribe", id: this.nextId++ });
          if (this.dropped) {
            // Bars, ticks and account events of the gap never arrived (tab asleep, network
            // down): subscribers reload history and recompute instead of carrying on with
            // a hole in the series.
            this.dropped = false;
            this.broadcastLagged();
          }
        }
        return;
      }
      case "error":
        if (msg.code === "lagged") {
          this.broadcastLagged();
          return;
        }
        if ("account" in msg && msg.account) {
          this.dispatchAccount(msg.account, msg as AccountMessage);
          return;
        }
        if ("symbol" in msg && msg.symbol) this.dispatch(msg.symbol, msg);
        return;
      case "status":
        if (msg.state === "closed") {
          // The server ended it (keys changed): subscribe again.
          for (const key of this.counts.keys()) {
            const [symbol, tf] = key.split("\u0000") as [string, string];
            if (symbol === msg.symbol) this.sendSubscribe(symbol, tf || undefined);
          }
        }
        this.dispatch(msg.symbol, msg);
        return;
      case "pong":
        return;
      default:
        this.dispatch(msg.symbol, msg);
    }
  }

  /** Tells every symbol and account listener that messages were lost. */
  private broadcastLagged() {
    for (const set of this.listeners.values())
      for (const l of [...set]) l({ type: "lagged" });
    for (const set of this.accountListeners.values())
      for (const l of [...set]) l({ type: "lagged" });
  }

  private dispatchAccount(account: string, msg: AccountEvent) {
    const set = this.accountListeners.get(account);
    if (set) for (const l of [...set]) l(msg);
  }

  private dispatch(symbol: string, msg: StreamEvent) {
    const set = this.listeners.get(symbol);
    if (set) for (const l of [...set]) l(msg);
  }
}

/** `wss://<server>/api/v1/ws` for the current server, read on every connect. */
const defaultUrl = (): string => wsUrl(apiBase(), location.href);

/** The app-wide stream. */
export const marketStream = new MarketStream(defaultUrl);
api.onSession((user) => {
  if (user === null) marketStream.reset();
});
