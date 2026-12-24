import { describe, expect, it, vi } from "vitest";
import { LiveFeed, type LiveBar } from "./liveFeed";
import type { StreamEvent } from "../market/stream";

const H = 3_600_000;

function bar(t: number, close: number, closed = false, timeframe = "60"): StreamEvent {
  return {
    type: "bar",
    symbol: "BINANCE:BTCUSDT",
    timeframe,
    bar: {
      time: t,
      open: 1,
      high: Math.max(1, close),
      low: Math.min(1, close),
      close,
      volume: 5,
    },
    closed,
  };
}

function setup() {
  const calls: { bar: LiveBar; closed: boolean | undefined }[] = [];
  const chart = {
    updateLastBar: vi.fn((...args: [...LiveBar, boolean?]) => {
      const [t, o, h, l, c, v, closed] = args;
      calls.push({ bar: [t, o, h, l, c, v], closed });
      return true;
    }),
  };
  let last = -Infinity;
  const series = {
    update: vi.fn((t: number) => {
      if (t < last) return "ignored" as const;
      const kind = t === last ? ("update" as const) : ("append" as const);
      last = t;
      return kind;
    }),
  };
  const hooks = { reload: vi.fn(), barOpened: vi.fn(), invalidate: vi.fn() };
  const feed = new LiveFeed(chart, series, "60", hooks);
  return { feed, calls, hooks, series };
}

describe("LiveFeed", () => {
  it("passes ticks unconfirmed and the closing update as closed", () => {
    const { feed, calls, hooks } = setup();
    feed.loaded();
    feed.onEvent(bar(0, 2));
    feed.onEvent(bar(0, 3));
    feed.onEvent(bar(0, 3, true));
    feed.onEvent(bar(H, 4));
    expect(calls.map((c) => [c.bar[0], c.bar[4], c.closed])).toEqual([
      [0, 2, false],
      [0, 3, false],
      [0, 3, true],
      [H, 4, false],
    ]);
    // The strategy tester re-runs per bar, not per tick.
    expect(hooks.barOpened).toHaveBeenCalledTimes(2);
    expect(hooks.invalidate).toHaveBeenCalledTimes(4);
  });

  it("drops live bars and reloads nothing while a window of the past is shown", () => {
    const { feed, calls, hooks } = setup();
    feed.loaded();
    feed.detach();
    feed.onEvent(bar(0, 2));
    feed.onEvent({ type: "lagged" } as StreamEvent);
    expect(calls).toEqual([]);
    expect(hooks.reload).not.toHaveBeenCalled();
    // The window reached the present: buffer, then apply.
    feed.loading();
    feed.onEvent(bar(H, 3));
    feed.loaded();
    expect(calls).toHaveLength(1);
  });

  it("ignores other timeframes of the symbol", () => {
    const { feed, calls } = setup();
    feed.loaded();
    feed.onEvent(bar(0, 2, false, "1D"));
    expect(calls).toEqual([]);
  });

  it("buffers bars while history loads and applies them in order", () => {
    const { feed, calls, hooks } = setup();
    feed.loading();
    feed.onEvent(bar(0, 2));
    feed.onEvent(bar(H, 2, true));
    expect(calls).toEqual([]);
    feed.loaded();
    expect(calls.map((c) => c.closed)).toEqual([false, true]);
    expect(hooks.invalidate).not.toHaveBeenCalled();
  });

  it("buffers a forming bar once, however long loading takes", () => {
    const { feed, calls } = setup();
    feed.loading();
    feed.onEvent(bar(0, 1));
    feed.onEvent(bar(0, 2));
    feed.onEvent(bar(0, 3, true));
    feed.onEvent(bar(H, 4));
    feed.onEvent(bar(H, 5));
    feed.loaded();
    expect(calls.map((c) => [c.bar[0], c.closed])).toEqual([
      [0, true],
      [H, false],
    ]);
  });

  it("reloads after lost updates and drops what was buffered", () => {
    const { feed, calls, hooks } = setup();
    feed.loaded();
    feed.onEvent(bar(0, 2));
    feed.onEvent({ type: "lagged" });
    expect(hooks.reload).toHaveBeenCalledTimes(1);
    // Until the reload finishes, updates wait.
    feed.onEvent(bar(2 * H, 5));
    expect(calls).toHaveLength(1);
    feed.loaded();
    expect(calls.map((c) => c.bar[0])).toEqual([0, 2 * H]);
  });
});
