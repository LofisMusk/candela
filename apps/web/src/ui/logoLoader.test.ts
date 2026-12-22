import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { LogoLoader, type LoadLogo } from "./logoLoader";

/** A server whose answers the test gives one by one. */
function server() {
  const calls: { symbol: string; freeOnly: boolean; answer: (url?: string) => void }[] =
    [];
  const load: LoadLogo = (symbol, freeOnly) =>
    new Promise((answer) => calls.push({ symbol, freeOnly, answer }));
  return { calls, load, symbols: () => calls.map((c) => c.symbol) };
}

const settle = () => vi.advanceTimersByTimeAsync(0);

describe("LogoLoader", () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());

  it("asks once for a symbol shown in several places, then answers from memory", async () => {
    const s = server();
    const loader = new LogoLoader(s.load);
    const seen: string[] = [];
    loader.watch("A", false, (u) => seen.push(`1:${u}`));
    loader.watch("A", false, (u) => seen.push(`2:${u}`));
    expect(s.symbols()).toEqual(["A"]);
    s.calls[0]!.answer("data:a");
    await settle();
    loader.watch("A", true, (u) => seen.push(`3:${u}`));
    expect(seen).toEqual(["1:data:a", "2:data:a", "3:data:a"]);
    expect(loader.peek("A")).toBe("data:a");
    expect(s.calls).toHaveLength(1);
  });

  it("limits parallel requests and skips rows that are gone", async () => {
    const s = server();
    const loader = new LogoLoader(s.load, { parallel: 2 });
    const stop = ["A", "B", "C", "D"].map((x) => loader.watch(x, false, () => {}));
    expect(s.symbols()).toEqual(["A", "B"]);
    stop[2]!();
    s.calls[0]!.answer();
    await settle();
    expect(s.symbols()).toEqual(["A", "B", "D"]);
  });

  it("asks again for a missing logo while it is on screen, a few times", async () => {
    const s = server();
    const load = vi.fn<LoadLogo>().mockRejectedValueOnce(new Error("offline"));
    load.mockResolvedValue(undefined);
    const loader = new LogoLoader(load, { retryMs: [100, 1000] });
    const stop = loader.watch("A", false, () => {});
    await settle();
    expect(load).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(100);
    expect(load).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(1000);
    expect(load).toHaveBeenCalledTimes(3);
    await vi.advanceTimersByTimeAsync(1e7);
    expect(load).toHaveBeenCalledTimes(3);
    stop();

    // Off screen nothing is asked again.
    loader.watch("B", false, () => {})();
    await vi.advanceTimersByTimeAsync(1e7);
    expect(load.mock.calls.filter(([x]) => x === "B").length).toBeLessThanOrEqual(1);
    expect(s.calls).toHaveLength(0);
  });

  it("spends credits only when someone asks for that", async () => {
    const s = server();
    const loader = new LogoLoader(s.load);
    const seen: string[] = [];
    loader.watch("A", true, (u) => seen.push(u));
    // Wanted in full while the free answer is on its way: asked again at once.
    loader.watch("A", false, (u) => seen.push(u));
    s.calls[0]!.answer();
    await settle();
    // Wanted in full after the free answer.
    loader.watch("B", true, (u) => seen.push(u));
    s.calls[2]!.answer();
    await settle();
    loader.watch("B", false, (u) => seen.push(u));
    expect(s.calls.map((c) => [c.symbol, c.freeOnly])).toEqual([
      ["A", true],
      ["A", false],
      ["B", true],
      ["B", false],
    ]);
    s.calls[1]!.answer("a");
    s.calls[3]!.answer("b");
    await settle();
    expect(seen).toEqual(["a", "a", "b", "b"]);
  });

  it("keeps a limited number, the least recently used go first", async () => {
    const loader = new LogoLoader((x) => Promise.resolve(`data:${x}`), { max: 2 });
    for (const x of ["A", "B"]) loader.watch(x, false, () => {});
    await settle();
    loader.peek("A");
    loader.watch("C", false, () => {});
    await settle();
    expect(["A", "B", "C"].map((x) => loader.peek(x) !== undefined)).toEqual([
      true,
      false,
      true,
    ]);
  });

  it("forgets everything on clear, answers on their way included", async () => {
    const s = server();
    const loader = new LogoLoader(s.load);
    const onLogo = vi.fn();
    const stop = loader.watch("A", false, onLogo);
    loader.clear();
    s.calls[0]!.answer("data:a");
    await settle();
    expect(onLogo).not.toHaveBeenCalled();
    expect(loader.peek("A")).toBeUndefined();
    // Stopping the old row does not touch a new one.
    const again = vi.fn();
    loader.watch("A", false, again);
    stop();
    s.calls[1]!.answer("data:a2");
    await settle();
    expect(again).toHaveBeenCalledWith("data:a2");
  });
});
