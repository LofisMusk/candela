import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "../api/errors";
import type { ErrorCode } from "../api/types";
import {
  NoAnswer,
  SLOW_MS,
  SeriesLoad,
  describeProblem,
  type LoadProblem,
  type LoadStatus,
} from "./seriesLoad";

const api = (status: number, code: ErrorCode, retryAfter?: number, provider?: string) =>
  new ApiError(status, code, "Title", [], retryAfter, undefined, provider);

describe("describeProblem", () => {
  it.each([
    ["the provider the server names", api(502, "provider_error", undefined, "YAHOO")],
    ["the symbol's provider otherwise", api(502, "provider_error")],
  ])("names %s", (_, err) => {
    expect(describeProblem(err, "Yahoo").text).toBe("Yahoo did not answer.");
  });

  it("prefers the server's word to the symbol's", () => {
    const err = api(502, "provider_error", undefined, "DATABENTO");
    expect(describeProblem(err, "Yahoo").text).toBe("Databento did not answer.");
  });

  it("does without a name", () => {
    expect(describeProblem(api(502, "provider_error")).text).toBe(
      "The data provider did not answer.",
    );
  });

  it("does not blame the provider for the server", () => {
    for (const err of [ApiError.network(new TypeError()), new NoAnswer()])
      expect(describeProblem(err, "Yahoo").text).toBe(
        "The Candela server did not answer.",
      );
    expect(describeProblem(api(500, "internal"), "Yahoo").text).toBe(
      "The Candela server has a problem.",
    );
  });

  it.each<[string, unknown, boolean, boolean]>([
    ["no connection", ApiError.network(new TypeError()), true, true],
    ["no answer", new NoAnswer(), true, true],
    ["provider down", api(502, "provider_error"), true, true],
    ["provider limit", api(503, "provider_rate_limited"), true, true],
    ["our limit", api(429, "rate_limited"), true, true],
    ["server error", api(500, "internal"), true, true],
    ["rejected key", api(403, "provider_unauthorized"), false, true],
    ["unknown symbol", api(404, "unknown_symbol"), false, false],
    ["budget used up", api(402, "databento_budget_exceeded"), false, false],
    ["a bug of ours", new TypeError("x is undefined"), false, true],
  ])("%s", (_, err, temporary, again) => {
    expect(describeProblem(err)).toMatchObject({ temporary, again });
  });
});

describe("SeriesLoad", () => {
  beforeEach(() => void vi.useFakeTimers({ now: 0 }));
  afterEach(() => void vi.useRealTimers());

  /** A load whose answers the test gives by hand. */
  function setup(failed?: (p: LoadProblem) => boolean | void) {
    const seen: LoadStatus[] = [];
    const load = new SeriesLoad((s) => seen.push(s));
    const calls: {
      signal: AbortSignal;
      retry: boolean;
      answer: (v: string) => Promise<void>;
      fail: (err: unknown) => Promise<void>;
    }[] = [];
    const settle = () => vi.advanceTimersByTimeAsync(0);
    const steps = {
      request: (signal: AbortSignal, retry: boolean) =>
        new Promise<string>((resolve, reject) => {
          calls.push({
            signal,
            retry,
            answer: async (v) => (resolve(v), void (await settle())),
            fail: async (err) => (reject(err), void (await settle())),
          });
        }),
      done: vi.fn<(v: string) => void>(),
      slow: vi.fn(),
      describe: (err: unknown) => describeProblem(err, "Yahoo"),
      failed: vi.fn(failed ?? (() => {})),
    };
    return { load, steps, calls, seen, status: () => seen.at(-1)! };
  }
  const down = () => api(502, "provider_error");
  const wait = (ms: number) => vi.advanceTimersByTimeAsync(ms);

  it("says nothing about a quick load", async () => {
    const t = setup();
    t.load.start(t.steps);
    expect(t.status()).toEqual({ busy: true });
    await wait(SLOW_MS - 1);
    await t.calls[0]!.answer("bars");
    expect(t.steps.done).toHaveBeenCalledWith("bars");
    expect(t.status()).toEqual({});
    await wait(600_000);
    expect(t.steps.slow).not.toHaveBeenCalled();
    expect(t.calls).toHaveLength(1);
  });

  it("says that it waits, and stops saying so", async () => {
    const t = setup();
    t.load.start(t.steps);
    await wait(SLOW_MS);
    expect(t.status()).toEqual({ busy: true, slow: true });
    expect(t.steps.slow).toHaveBeenCalledTimes(1);
    await t.calls[0]!.answer("bars");
    expect(t.status()).toEqual({});
  });

  it("retries with growing pauses of at most a minute", async () => {
    const t = setup();
    t.load.start(t.steps);
    for (const pause of [2, 4, 8, 16, 32, 60, 60]) {
      const n = t.calls.length;
      await t.calls.at(-1)!.fail(down());
      expect(t.status().retryAt).toBe(Date.now() + pause * 1000);
      await wait(pause * 1000 - 1);
      expect(t.calls).toHaveLength(n);
      await wait(1);
      expect(t.calls).toHaveLength(n + 1);
      // The reason stays while it tries again.
      expect(t.status()).toMatchObject({ busy: true, problem: { temporary: true } });
    }
    expect(t.calls.map((c) => c.retry).slice(0, 3)).toEqual([false, true, true]);
    await t.calls.at(-1)!.answer("bars");
    expect(t.steps.done).toHaveBeenCalledTimes(1);
    expect(t.status()).toEqual({});
  });

  it("waits as long as the server asks", async () => {
    const t = setup();
    t.load.start(t.steps);
    await t.calls[0]!.fail(api(503, "provider_rate_limited", 90));
    expect(t.status().retryAt).toBe(90_000);
    await wait(89_999);
    expect(t.calls).toHaveLength(1);
    await wait(1);
    expect(t.calls).toHaveLength(2);
    // A shorter wish does not shorten our own pause.
    await t.calls[1]!.fail(api(503, "provider_rate_limited", 1));
    expect(t.status().retryAt).toBe(Date.now() + 4000);
  });

  it("does not repeat what cannot get better", async () => {
    const t = setup();
    t.load.start(t.steps);
    await t.calls[0]!.fail(api(404, "unknown_symbol"));
    expect(t.status()).toEqual({
      problem: { text: "Title.", hint: undefined, temporary: false, again: false },
    });
    await wait(600_000);
    expect(t.calls).toHaveLength(1);
  });

  it("tries again at once when asked, but only once", async () => {
    const t = setup();
    t.load.start(t.steps);
    await t.calls[0]!.fail(down());
    t.load.retry();
    t.load.retry();
    expect(t.calls).toHaveLength(2);
    // The timer of the pause is gone too.
    await wait(SLOW_MS);
    expect(t.calls).toHaveLength(2);
    // Said once: the problem is on screen already.
    expect(t.status().slow).toBeUndefined();
  });

  it("gives up on a request without any answer", async () => {
    const t = setup();
    t.load.start(t.steps);
    await wait(120_000);
    expect(t.calls[0]!.signal.aborted).toBe(true);
    expect(t.status().problem?.text).toBe("The Candela server did not answer.");
    await wait(2000);
    expect(t.calls).toHaveLength(2);
    // The late answer to the first request changes nothing.
    await t.calls[0]!.answer("old");
    expect(t.steps.done).not.toHaveBeenCalled();
  });

  it("forgets the old series when another one starts", async () => {
    const a = setup();
    a.load.start(a.steps);
    await a.calls[0]!.fail(down());
    const b = setup();
    a.load.start(b.steps);
    expect(a.status()).toEqual({ busy: true, problem: undefined });
    await wait(60_000);
    expect(a.calls).toHaveLength(1);
    // Its pauses start from the beginning.
    await b.calls[0]!.fail(down());
    expect(a.status().retryAt).toBe(Date.now() + 2000);
  });

  it("drops answers and errors that come after a new start", async () => {
    const t = setup();
    t.load.start(t.steps);
    t.load.start(t.steps);
    expect(t.calls[0]!.signal.aborted).toBe(true);
    await t.calls[0]!.answer("old");
    await t.calls[1]!.answer("new");
    expect(t.steps.done.mock.calls).toEqual([["new"]]);
    expect(t.steps.failed).not.toHaveBeenCalled();
  });

  it("stops for good", async () => {
    const t = setup();
    t.load.start(t.steps);
    await t.calls[0]!.fail(down());
    t.load.stop();
    expect(t.status()).toEqual({});
    t.load.retry();
    await wait(600_000);
    expect(t.calls).toHaveLength(1);
  });

  it("lets the chart load something else instead", async () => {
    const other = setup();
    const t = setup(() => {
      t.load.start(other.steps);
      return false;
    });
    t.load.start(t.steps);
    await t.calls[0]!.fail(down());
    expect(t.status()).toEqual({ busy: true, problem: undefined });
    await other.calls[0]!.answer("latest");
    expect(other.steps.done).toHaveBeenCalledWith("latest");
    expect(t.calls).toHaveLength(1);
  });

  it("does not end a load that `done` started", async () => {
    const other = setup();
    const t = setup();
    t.steps.done.mockImplementation(() => t.load.start(other.steps));
    t.load.start(t.steps);
    await t.calls[0]!.answer("empty");
    expect(t.status()).toMatchObject({ busy: true });
    expect(other.calls[0]!.signal.aborted).toBe(false);
  });

  it("reports bars that cannot be shown, without a loop", async () => {
    const log = vi.spyOn(console, "error").mockImplementation(() => {});
    const t = setup();
    t.steps.done.mockImplementation(() => {
      throw new Error("engine");
    });
    t.load.start(t.steps);
    await t.calls[0]!.answer("bars");
    expect(t.status().problem?.text).toBe("Could not load bars.");
    await wait(600_000);
    expect(t.calls).toHaveLength(1);
    log.mockRestore();
  });
});
