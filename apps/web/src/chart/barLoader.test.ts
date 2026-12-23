import { describe, expect, it, vi } from "vitest";

vi.mock("../market/api", () => ({ getBars: () => undefined }));

import type { BarsResponse } from "../api/types";
import type { BarsQuery } from "../market/api";
import { sharedLoader } from "./barLoader";

function setUp() {
  const asked: { q: BarsQuery; answer: (r: BarsResponse) => void }[] = [];
  let now = 0;
  const load = sharedLoader(
    (q) => new Promise((answer) => asked.push({ q, answer })),
    () => now,
  );
  return { asked, load, wait: (ms: number) => (now += ms) };
}
const series = { symbol: "X:A", timeframe: "60", limit: 100 };
const answer = { bars: [] } as unknown as BarsResponse;

describe("sharedLoader", () => {
  it("asks once for charts with the same series", async () => {
    const { asked, load } = setUp();
    const both = Promise.all([load(series), load({ ...series })]);
    void load({ ...series, timeframe: "D" });
    expect(asked.map(({ q }) => q.timeframe)).toEqual(["60", "D"]);
    asked[0]!.answer(answer);
    expect(await both).toEqual([answer, answer]);
    void load(series);
    expect(asked).toHaveLength(3);
  });

  it("does not join a request up to now that could miss a live bar", () => {
    const { asked, load, wait } = setUp();
    void load(series);
    void load({ ...series, to: -500 });
    wait(500);
    void load(series);
    void load({ ...series, to: -500 });
    expect(asked.map(({ q }) => q.to)).toEqual([undefined, -500, undefined]);
  });

  it("takes ends that are all the present for the same", () => {
    const { asked, load, wait } = setUp();
    wait(1000);
    void load({ ...series, from: 1, to: 1000 });
    wait(5);
    void load({ ...series, from: 1, to: 1005 });
    void load({ ...series, from: 1, to: 700 });
    expect(asked.map(({ q }) => q.to)).toEqual([1000, 700]);
  });

  it("cancels the request when the last chart stops waiting", async () => {
    const { asked, load } = setUp();
    const [a, b] = [new AbortController(), new AbortController()];
    const first = load({ ...series, signal: a.signal });
    const second = load({ ...series, signal: b.signal });
    a.abort();
    await expect(first).rejects.toBe(a.signal.reason);
    expect(asked[0]!.q.signal!.aborted).toBe(false);
    b.abort();
    await expect(second).rejects.toBe(b.signal.reason);
    expect(asked[0]!.q.signal!.aborted).toBe(true);
    // The next one does not get the cancelled answer.
    void load(series);
    expect(asked).toHaveLength(2);
    await expect(load({ ...series, signal: a.signal })).rejects.toBe(a.signal.reason);
  });
});
