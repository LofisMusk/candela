import { describe, expect, it } from "vitest";
import {
  DrawingsCache,
  MIGRATED_KEY,
  cacheKey,
  importLegacyDrawings,
  parseCache,
} from "./cache";
import { DRAWINGS_KEY, type StoredDrawing } from "./storage";

class MemStorage {
  map = new Map<string, string>();
  getItem(k: string) {
    return this.map.get(k) ?? null;
  }
  setItem(k: string, v: string) {
    this.map.set(k, v);
  }
  removeItem(k: string) {
    this.map.delete(k);
  }
}

const d = (id: string, price = 10): StoredDrawing => ({
  version: 1,
  id,
  kind: "horizontal_line",
  points: [{ time: 1, price }],
  style: {},
  locked: false,
  visible: true,
});

describe("parseCache", () => {
  it("keeps valid symbols and drops broken ones", () => {
    const out = parseCache({
      version: 1,
      symbols: {
        A: { baseVersion: 3, base: [d("a")], local: [d("a"), { nope: 1 }], stale: true },
        B: { baseVersion: "3", base: [], local: [] },
        C: { baseVersion: 0, base: [], local: [], rejected: [d("r")], migrate: "yes" },
      },
    });
    expect(out).toEqual({
      A: { baseVersion: 3, base: [d("a")], local: [d("a")], stale: true },
      C: { baseVersion: 0, base: [], local: [], rejected: [d("r")] },
    });
  });

  it("refuses a newer version", () => {
    expect(parseCache({ version: 2, symbols: {} })).toBeUndefined();
  });
});

describe("DrawingsCache", () => {
  it("is per user and keeps symbols written by another tab", () => {
    const s = new MemStorage();
    const a = new DrawingsCache(s, "u1");
    const other = new DrawingsCache(s, "u1");
    a.set("A", { baseVersion: 1, base: [d("a")], local: [d("a")] });
    other.set("B", { baseVersion: 2, base: [], local: [d("b")] });
    expect(Object.keys(a.load()).sort()).toEqual(["A", "B"]);
    expect(new DrawingsCache(s, "u2").load()).toEqual({});
    expect(s.getItem(cacheKey("u1"))).toContain('"version":1');
  });

  it("is per server: the same user id on another server is another cache", () => {
    const s = new MemStorage();
    new DrawingsCache(s, "u1").set("A", { baseVersion: 1, base: [], local: [d("a")] });
    const remote = new DrawingsCache(s, "u1", "https://c.example");
    expect(remote.load()).toEqual({});
    remote.set("B", { baseVersion: 1, base: [], local: [d("b")] });
    expect(cacheKey("u1")).toBe("candela.drawings.cache.v1.u1");
    expect(cacheKey("u1", "https://c.example")).toBe(
      "candela.drawings.cache.v1.u1@https://c.example",
    );
    expect(s.getItem(cacheKey("u1", "https://c.example"))).toContain('"B"');
    expect(Object.keys(new DrawingsCache(s, "u1").load())).toEqual(["A"]);
  });

  it("never overwrites a newer version", () => {
    const s = new MemStorage();
    const newer = JSON.stringify({ version: 9, symbols: {} });
    s.setItem(cacheKey("u"), newer);
    const c = new DrawingsCache(s, "u");
    expect(c.writable).toBe(false);
    c.set("A", { baseVersion: 0, base: [], local: [d("a")] });
    expect(c.get("A")?.local).toEqual([d("a")]);
    expect(s.getItem(cacheKey("u"))).toBe(newer);
  });
});

describe("importLegacyDrawings", () => {
  const legacy = (version = 1) =>
    JSON.stringify({ version, symbols: { "BINANCE:BTCUSDT": [d("a"), d("b")], E: [] } });

  it("imports version 1 once, into the first user, and renames the key", () => {
    const s = new MemStorage();
    s.setItem(DRAWINGS_KEY, legacy());
    const first = new DrawingsCache(s, "first");
    expect(importLegacyDrawings(s, first, () => "x")).toEqual(["BINANCE:BTCUSDT"]);
    expect(first.get("BINANCE:BTCUSDT")).toEqual({
      baseVersion: 0,
      base: [],
      local: [d("a"), d("b")],
      migrate: true,
      legacy: true,
    });
    expect(s.getItem(DRAWINGS_KEY)).toBeNull();
    expect(s.getItem(MIGRATED_KEY)).toBe(legacy());

    const second = new DrawingsCache(s, "second");
    expect(importLegacyDrawings(s, second, () => "x")).toEqual([]);
    expect(second.load()).toEqual({});
  });

  it("leaves a newer legacy store untouched", () => {
    const s = new MemStorage();
    s.setItem(DRAWINGS_KEY, legacy(2));
    expect(importLegacyDrawings(s, new DrawingsCache(s, "u"), () => "x")).toEqual([]);
    expect(s.getItem(DRAWINGS_KEY)).toBe(legacy(2));
    expect(s.getItem(MIGRATED_KEY)).toBeNull();
  });

  it("adds to a symbol this user already has cached", () => {
    const s = new MemStorage();
    s.setItem(DRAWINGS_KEY, legacy());
    const c = new DrawingsCache(s, "u");
    c.set("BINANCE:BTCUSDT", { baseVersion: 4, base: [d("a", 5)], local: [d("a", 5)] });
    importLegacyDrawings(s, c, () => "a2");
    expect(c.get("BINANCE:BTCUSDT")).toEqual({
      baseVersion: 4,
      base: [d("a", 5)],
      local: [d("a", 5), { ...d("a"), id: "a2" }, d("b")],
    });
  });
});
