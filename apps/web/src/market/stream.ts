// One WebSocket to /api/v1/ws carrying every market subscription of the app
// (docs/api-market.md "Real time"). Subscriptions are reference counted so the
// chart, the watchlist and the details panel can all watch the same symbol.
import { createSignal } from "solid-js";
import { api } from "../api";
import type { Bar, Realtime } from "../api/types";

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
  | { type: "error"; id?: number; code: string; message: string; symbol?: string }
  | { type: "pong"; id?: number };

/** What a subscriber gets: messages for its symbol, plus `lagged` broadcasts. */
export type StreamEvent = ServerMessage | { type: "lagged" };
export type StreamListener = (event: StreamEvent) => void;

export type ConnectionState = "idle" | "connecting" | "live" | "offline";

/** Key of one server-side subscription: symbol alone (trades) or symbol + timeframe. */
const subKey = (symbol: string, timeframe?: string) =>
  `${symbol}\u0000${timeframe ?? ""}`;

const REAUTH_MARGIN_MS = 60_000;
const MAX_BACKOFF_MS = 30_000;

export class MarketStream {
  private ws: WebSocket | null = null;
  private authed = false;
  private nextId = 1;
  private backoff = 1_000;
  private reconnectTimer: ReturnType<typeof setTimeout> | undefined;
  private reauthTimer: ReturnType<typeof setTimeout> | undefined;
  /** Server-side subscriptions and how many local subscribers need each. */
  private readonly counts = new Map<string, number>();
  private readonly listeners = new Map<string, Set<StreamListener>>();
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

  /** Closes the socket and forgets every subscription (sign-out). */
  reset(): void {
    this.counts.clear();
    this.listeners.clear();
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
    if (this.ws || this.reconnectTimer !== undefined || this.counts.size === 0) return;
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
      this.authed = false;
      clearTimeout(this.reauthTimer);
      if (this.counts.size === 0) {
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
    let msg: ServerMessage;
    try {
      msg = JSON.parse(data) as ServerMessage;
    } catch {
      return;
    }
    switch (msg.type) {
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
        }
        return;
      }
      case "error":
        if (msg.code === "lagged") {
          for (const set of this.listeners.values())
            for (const l of set) l({ type: "lagged" });
          return;
        }
        if (msg.symbol) this.dispatch(msg.symbol, msg);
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

  private dispatch(symbol: string, msg: StreamEvent) {
    const set = this.listeners.get(symbol);
    if (set) for (const l of [...set]) l(msg);
  }
}

function defaultUrl(): string {
  const base = import.meta.env.VITE_API_URL as string | undefined;
  const origin = base ? new URL(base) : new URL(location.href);
  const scheme = origin.protocol === "https:" ? "wss:" : "ws:";
  return `${scheme}//${origin.host}/api/v1/ws`;
}

/** The app-wide stream. */
export const marketStream = new MarketStream(defaultUrl);
api.onSession((user) => {
  if (user === null) marketStream.reset();
});
