import { describe, expect, it } from "vitest";
import {
  DRAWINGS_KEY,
  entriesForSave,
  loadDrawings,
  migrateDrawings,
  parseDrawingPrefs,
  saveSymbolDrawings,
  type StoredDrawing,
} from "./storage";
import type { DrawingJson } from "./types";

class MemStorage {
  map = new Map<string, string>();
  getItem(k: string) {
    return this.map.get(k) ?? null;
  }
  setItem(k: string, v: string) {
    this.map.set(k, v);
  }
}

const line = (id: string): DrawingJson => ({
  version: 1,
  id,
  kind: "trend_line",
  points: [
    { time: 1, price: 10 },
    { time: 2, price: 11 },
  ],
  style: {},
  locked: false,
  visible: true,
});

describe("migrateDrawings", () => {
  it("keeps valid entries as-is and drops broken ones", () => {
    const { data, writable } = migrateDrawings({
      version: 1,
      symbols: {
        "BINANCE:BTCUSDT": [
          line("a"),
          { kind: "ray" },
          null,
          line("a"),
          { id: "b", x: 1 },
        ],
        "X:Y": "nope",
        "X:Z": [],
      },
    });
    expect(writable).toBe(true);
    expect(Object.keys(data.symbols)).toEqual(["BINANCE:BTCUSDT"]);
    expect(data.symbols["BINANCE:BTCUSDT"]!.map((d) => d.id)).toEqual(["a", "b"]);
    // unknown fields survive (a newer drawing format is the engine's business)
    expect(data.symbols["BINANCE:BTCUSDT"]![1]).toEqual({ id: "b", x: 1 });
  });

  it("opens a newer version read-only", () => {
    const res = migrateDrawings({ version: 2, symbols: { A: [line("a")] } });
    expect(res.writable).toBe(false);
    expect(res.data.symbols.A).toHaveLength(1);
  });

  it("treats garbage as empty and writable", () => {
    expect(migrateDrawings("x")).toEqual({
      data: { version: 1, symbols: {} },
      writable: true,
    });
  });
});

describe("saveSymbolDrawings", () => {
  it("re-reads storage so other symbols written by another tab survive", () => {
    const s = new MemStorage();
    s.setItem(DRAWINGS_KEY, JSON.stringify({ version: 1, symbols: { B: [line("b")] } }));
    expect(saveSymbolDrawings(s, "A", [line("a") as unknown as StoredDrawing])).toBe(
      true,
    );
    const back = loadDrawings(s).data.symbols;
    expect(Object.keys(back).sort()).toEqual(["A", "B"]);
  });

  it("removes a symbol without drawings", () => {
    const s = new MemStorage();
    saveSymbolDrawings(s, "A", [line("a") as unknown as StoredDrawing]);
    saveSymbolDrawings(s, "A", []);
    expect(loadDrawings(s).data.symbols).toEqual({});
  });

  it("never overwrites a newer version", () => {
    const s = new MemStorage();
    const newer = JSON.stringify({ version: 9, symbols: {} });
    s.setItem(DRAWINGS_KEY, newer);
    expect(saveSymbolDrawings(s, "A", [line("a") as unknown as StoredDrawing])).toBe(
      false,
    );
    expect(s.getItem(DRAWINGS_KEY)).toBe(newer);
  });

  it("survives corrupt JSON", () => {
    const s = new MemStorage();
    s.setItem(DRAWINGS_KEY, "{");
    expect(loadDrawings(s).writable).toBe(true);
    expect(saveSymbolDrawings(s, "A", [])).toBe(true);
  });
});

describe("entriesForSave", () => {
  it("keeps entries the engine skipped unless replaced", () => {
    const future = { id: "f", version: 2, kind: "spiral" } as StoredDrawing;
    const replaced = { id: "r", version: 2 } as StoredDrawing;
    const out = entriesForSave(
      [line("a"), line("r")],
      [future, replaced, line("old") as unknown as StoredDrawing],
      new Set(["f", "r"]),
    );
    expect(out.map((d) => d.id)).toEqual(["a", "r", "f"]);
    expect(out[1]).toEqual(line("r"));
  });
});

describe("parseDrawingPrefs", () => {
  it("validates every field", () => {
    expect(
      parseDrawingPrefs(
        JSON.stringify({
          magnet: "strong",
          magnetOn: "strong",
          stay: true,
          locked: "yes",
          hidden: true,
          last: { lines: "ray", fib: "spiral" },
        }),
      ),
    ).toEqual({
      magnet: "strong",
      magnetOn: "strong",
      stay: true,
      locked: false,
      hidden: true,
      last: { lines: "ray" },
    });
    expect(parseDrawingPrefs("nope").magnet).toBe("off");
    expect(parseDrawingPrefs(null).stay).toBe(false);
  });
});
