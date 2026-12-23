import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../api", () => ({
  api: {
    accessToken: vi.fn(async () => ({ token: "tok", expiresAt: Date.now() + 900_000 })),
    onSession: vi.fn(),
  },
}));

const { MarketStream } = await import("./stream");

/** Minimal WebSocket stand-in that records what the client sends. */
class FakeSocket {
  static OPEN = 1;
  static last: FakeSocket | undefined;
  readyState = 0;
  sent: Record<string, unknown>[] = [];
  onopen: (() => void) | null = null;
  onmessage: ((e: { data: string }) => void) | null = null;
  onclose: ((e: { code: number }) => void) | null = null;
  constructor(public url: string) {
    FakeSocket.last = this;
  }
  send(data: string) {
    this.sent.push(JSON.parse(data) as Record<string, unknown>);
  }
  close() {
    this.readyState = 3;
  }
  open() {
    this.readyState = 1;
    this.onopen?.();
  }
  receive(msg: object) {
    this.onmessage?.({ data: JSON.stringify(msg) });
  }
  ops() {
    return this.sent.map((m) =>
      [m.op, m.symbol, m.timeframe, m.account].filter(Boolean).join(" "),
    );
  }
}

const flush = () => new Promise((r) => setTimeout(r, 0));

describe("MarketStream", () => {
  beforeEach(() => {
    vi.stubGlobal("WebSocket", FakeSocket);
  });
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  async function connected() {
    const stream = new MarketStream(() => "ws://test/api/v1/ws");
    const listener = vi.fn();
    const off = stream.subscribe("BINANCE:BTCUSDT", "1D", listener);
    const ws = FakeSocket.last!;
    ws.open();
    await flush();
    ws.receive({ type: "ready", user_id: "u", expires_at: Date.now() + 900_000 });
    return { stream, ws, listener, off };
  }

  it("authenticates first, then sends pending subscriptions", async () => {
    const { stream, ws } = await connected();
    expect(ws.ops()).toEqual(["auth", "subscribe BINANCE:BTCUSDT 1D"]);
    expect(stream.state()).toBe("live");
  });

  it("shares a subscription and unsubscribes when the last user leaves", async () => {
    const { stream, ws, off } = await connected();
    const off2 = stream.subscribe("BINANCE:BTCUSDT", "1D", vi.fn());
    expect(ws.ops()).toHaveLength(2); // no second subscribe
    off();
    expect(ws.ops()).toHaveLength(2);
    off2();
    expect(ws.ops().at(-1)).toBe("unsubscribe BINANCE:BTCUSDT");
  });

  it("subscribes once to watchlist and layout notices", async () => {
    const { stream, ws } = await connected();
    const [a, b] = [vi.fn(), vi.fn()];
    const offA = stream.subscribeWorkspace(a);
    const offB = stream.subscribeWorkspace(b);
    const notice = {
      type: "workspace_changed",
      kind: "layout",
      id: "default",
      version: 3,
      deleted: false,
    };
    ws.receive(notice);
    expect([a.mock.lastCall, b.mock.lastCall]).toEqual([[notice], [notice]]);
    offA();
    offB();
    expect(ws.ops().slice(2)).toEqual(["workspace_subscribe", "workspace_unsubscribe"]);
  });

  it("only drops a timeframe while other subscriptions of the symbol remain", async () => {
    const { stream, ws, off } = await connected();
    const off5 = stream.subscribe("BINANCE:BTCUSDT", "5", vi.fn());
    expect(ws.ops().at(-1)).toBe("subscribe BINANCE:BTCUSDT 5");
    off5();
    expect(ws.ops().at(-1)).toBe("unsubscribe BINANCE:BTCUSDT 5");
    off();
    expect(ws.ops().at(-1)).toBe("unsubscribe BINANCE:BTCUSDT");
  });

  it("routes messages by symbol and broadcasts lagged", async () => {
    const { stream, ws, listener } = await connected();
    const other = vi.fn();
    stream.subscribe("BINANCE:ETHUSDT", undefined, other);
    const barMsg = {
      type: "bar",
      symbol: "BINANCE:BTCUSDT",
      timeframe: "1D",
      bar: { time: 1, open: 1, high: 1, low: 1, close: 1, volume: 1 },
      closed: false,
    };
    ws.receive(barMsg);
    expect(listener).toHaveBeenCalledWith(barMsg);
    expect(other).not.toHaveBeenCalled();
    ws.receive({ type: "error", code: "lagged", message: "slow" });
    expect(listener).toHaveBeenCalledWith({ type: "lagged" });
    expect(other).toHaveBeenCalledWith({ type: "lagged" });
  });

  it("resubscribes after a reconnect", async () => {
    const { ws } = await connected();
    vi.useFakeTimers();
    try {
      ws.onclose?.({ code: 1006 });
      await vi.advanceTimersByTimeAsync(1_000);
      const ws2 = FakeSocket.last!;
      expect(ws2).not.toBe(ws);
      ws2.open();
      await vi.advanceTimersByTimeAsync(0);
      ws2.receive({ type: "ready", user_id: "u", expires_at: Date.now() + 900_000 });
      expect(ws2.ops()).toEqual(["auth", "subscribe BINANCE:BTCUSDT 1D"]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("tells subscribers to reload after a live socket was lost", async () => {
    const { ws, listener } = await connected();
    expect(listener).not.toHaveBeenCalledWith({ type: "lagged" });
    vi.useFakeTimers();
    try {
      ws.onclose?.({ code: 1006 });
      await vi.advanceTimersByTimeAsync(1_000);
      const ws2 = FakeSocket.last!;
      ws2.open();
      await vi.advanceTimersByTimeAsync(0);
      expect(listener).not.toHaveBeenCalledWith({ type: "lagged" });
      ws2.receive({ type: "ready", user_id: "u", expires_at: Date.now() + 900_000 });
      expect(listener).toHaveBeenCalledTimes(1);
      expect(listener).toHaveBeenCalledWith({ type: "lagged" });
      // Re-authenticating on the same socket is not a gap.
      ws2.receive({ type: "ready", user_id: "u", expires_at: Date.now() + 900_000 });
      expect(listener).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("does not report a gap for a socket that never went live", async () => {
    const stream = new MarketStream(() => "ws://test/api/v1/ws");
    const listener = vi.fn();
    stream.subscribe("BINANCE:BTCUSDT", "1D", listener);
    const ws = FakeSocket.last!;
    vi.useFakeTimers();
    try {
      ws.onclose?.({ code: 1006 });
      await vi.advanceTimersByTimeAsync(1_000);
      const ws2 = FakeSocket.last!;
      ws2.open();
      await vi.advanceTimersByTimeAsync(0);
      ws2.receive({ type: "ready", user_id: "u", expires_at: Date.now() + 900_000 });
      expect(listener).not.toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });

  describe("drawings", () => {
    it("subscribes once, routes its messages and re-subscribes on a new socket", async () => {
      const { stream, ws } = await connected();
      const a = vi.fn();
      const b = vi.fn();
      const offA = stream.subscribeDrawings(a);
      const offB = stream.subscribeDrawings(b);
      expect(ws.ops().slice(2)).toEqual(["drawings_subscribe"]);
      const changed = {
        type: "drawings_changed",
        symbol: "BINANCE:BTCUSDT",
        version: 3,
        count: 1,
      };
      ws.receive(changed);
      ws.receive({ type: "drawings_lagged", dropped: 2 });
      expect(a).toHaveBeenCalledWith(changed);
      expect(b).toHaveBeenCalledWith({ type: "drawings_lagged", dropped: 2 });

      // A re-auth `ready` on the same socket keeps the subscription.
      ws.receive({ type: "ready", user_id: "u", expires_at: Date.now() + 900_000 });
      expect(ws.ops().filter((o) => o === "drawings_subscribe")).toHaveLength(1);

      vi.useFakeTimers();
      try {
        ws.onclose?.({ code: 1006 });
        await vi.advanceTimersByTimeAsync(1_000);
        const ws2 = FakeSocket.last!;
        ws2.open();
        await vi.advanceTimersByTimeAsync(0);
        ws2.receive({ type: "ready", user_id: "u", expires_at: Date.now() + 900_000 });
        expect(ws2.ops()).toEqual([
          "auth",
          "subscribe BINANCE:BTCUSDT 1D",
          "drawings_subscribe",
        ]);
        offA();
        expect(ws2.ops().at(-1)).toBe("drawings_subscribe");
        offB();
        expect(ws2.ops().at(-1)).toBe("drawings_unsubscribe");
      } finally {
        vi.useRealTimers();
      }
    });
  });

  describe("alerts", () => {
    it("subscribes once, routes alert notices and re-subscribes on a new socket", async () => {
      const { stream, ws } = await connected();
      const a = vi.fn();
      const b = vi.fn();
      const offA = stream.subscribeAlerts(a);
      const offB = stream.subscribeAlerts(b);
      expect(ws.ops().slice(2)).toEqual(["alerts_subscribe"]);
      const msgs = [
        { type: "alerts_subscribed", id: 2 },
        { type: "alert_deleted", alert_id: "x" },
        { type: "alerts_lagged", dropped: 3 },
        { type: "alert_state", alert: { id: "x" } },
        { type: "alert_triggered", alert_id: "x", trigger: { id: 1 } },
      ];
      for (const m of msgs) ws.receive(m);
      for (const m of msgs) {
        expect(a).toHaveBeenCalledWith(m);
        expect(b).toHaveBeenCalledWith(m);
      }
      vi.useFakeTimers();
      try {
        ws.onclose?.({ code: 1006 });
        await vi.advanceTimersByTimeAsync(1_000);
        const ws2 = FakeSocket.last!;
        ws2.open();
        await vi.advanceTimersByTimeAsync(0);
        ws2.receive({ type: "ready", user_id: "u", expires_at: Date.now() + 900_000 });
        expect(ws2.ops()).toEqual([
          "auth",
          "subscribe BINANCE:BTCUSDT 1D",
          "alerts_subscribe",
        ]);
        offA();
        expect(ws2.ops().at(-1)).toBe("alerts_subscribe");
        offB();
        expect(ws2.ops().at(-1)).toBe("alerts_unsubscribe");
      } finally {
        vi.useRealTimers();
      }
    });

    it("keeps the socket open for alerts alone", async () => {
      const stream = new MarketStream(() => "ws://test/api/v1/ws");
      stream.subscribeAlerts(vi.fn());
      const ws = FakeSocket.last!;
      ws.open();
      await flush();
      ws.receive({ type: "ready", user_id: "u", expires_at: Date.now() + 900_000 });
      expect(ws.ops()).toEqual(["auth", "alerts_subscribe"]);
    });
  });

  describe("paper accounts", () => {
    const account = (id: string) => ({ id, name: "A" });

    it("subscribes once per account and routes its messages", async () => {
      const { stream, ws } = await connected();
      const a = vi.fn();
      const a2 = vi.fn();
      const b = vi.fn();
      const offA = stream.subscribeAccount("acc-a", a);
      const offA2 = stream.subscribeAccount("acc-a", a2);
      stream.subscribeAccount("acc-b", b);
      expect(ws.ops().slice(2)).toEqual([
        "account_subscribe acc-a",
        "account_subscribe acc-b",
      ]);
      ws.receive({ type: "account", account: account("acc-a") });
      ws.receive({ type: "account_events", account: "acc-a", events: [] });
      expect(a).toHaveBeenCalledTimes(2);
      expect(a2).toHaveBeenCalledTimes(2);
      expect(b).not.toHaveBeenCalled();
      ws.receive({ type: "error", code: "not_found", message: "x", account: "acc-b" });
      expect(b).toHaveBeenCalledWith(expect.objectContaining({ code: "not_found" }));
      offA();
      expect(ws.ops().at(-1)).toBe("account_subscribe acc-b");
      offA2();
      expect(ws.ops().at(-1)).toBe("account_unsubscribe acc-a");
    });

    it("sends pending account subscriptions after auth and on reconnect", async () => {
      const stream = new MarketStream(() => "ws://test/api/v1/ws");
      stream.subscribeAccount("acc-a", vi.fn());
      const ws = FakeSocket.last!;
      ws.open();
      await flush();
      expect(ws.ops()).toEqual(["auth"]);
      ws.receive({ type: "ready", user_id: "u", expires_at: Date.now() + 900_000 });
      expect(ws.ops()).toEqual(["auth", "account_subscribe acc-a"]);
      vi.useFakeTimers();
      try {
        ws.onclose?.({ code: 1006 });
        await vi.advanceTimersByTimeAsync(1_000);
        const ws2 = FakeSocket.last!;
        ws2.open();
        await vi.advanceTimersByTimeAsync(0);
        ws2.receive({ type: "ready", user_id: "u", expires_at: Date.now() + 900_000 });
        expect(ws2.ops()).toEqual(["auth", "account_subscribe acc-a"]);
      } finally {
        vi.useRealTimers();
      }
    });

    it("forgets a deleted account and passes lagged on", async () => {
      const { stream, ws } = await connected();
      const a = vi.fn();
      const off = stream.subscribeAccount("acc-a", a);
      ws.receive({ type: "error", code: "lagged", message: "slow" });
      expect(a).toHaveBeenCalledWith({ type: "lagged" });
      ws.receive({ type: "account_deleted", account: "acc-a" });
      expect(a).toHaveBeenCalledWith({ type: "account_deleted", account: "acc-a" });
      const n = ws.sent.length;
      off(); // already gone on the server: nothing to send
      expect(ws.sent.length).toBe(n);
    });
  });
});
