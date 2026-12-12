import { describe, expect, it } from "vitest";
import {
  entriesForSave,
  migrateDrawings,
  parseDrawingPrefs,
  type StoredDrawing,
} from "./storage";
import type { DrawingJson } from "./types";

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
