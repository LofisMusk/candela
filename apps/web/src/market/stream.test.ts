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
    return this.sent.map((m) => [m.op, m.symbol, m.timeframe].filter(Boolean).join(" "));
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
});
