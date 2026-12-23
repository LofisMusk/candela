import { describe, expect, it } from "vitest";
import { changesSettings, readSettings, settingsPatch } from "./style";
import type { DrawingOption, DrawingStyle } from "./types";

const kind = (options: DrawingOption[], style: DrawingStyle = {}) => ({
  options,
  style: { width: 1, lineStyle: "solid" as const, ...style },
});
const ray = kind(["color", "line", "extend"], { extendLeft: false, extendRight: true });
const note = kind(["color", "text"], { fontSize: 14 });
const polyline = kind(["color", "line", "fill", "closed"]);
const long = kind(["fill", "position"]);
const fib = kind(["color", "levels", "labels"], { hideLabels: false });

describe("settings of a drawing", () => {
  it("keeps the style, never the content", () => {
    const d = {
      id: "a",
      points: [{ time: 1, price: 2 }],
      locked: true,
      visible: false,
      style: { color: "#F23645FF", fontSize: 20, text: "secret", width: 3 },
    };
    expect(readSettings(note, d)).toEqual({
      style: { color: "#F23645FF", fontSize: 20 },
    });
    expect(readSettings(polyline, { style: { width: 2, closed: true } })).toEqual({
      style: { width: 2 },
    });
  });

  it("leaves out what is broken, newer or of no use to the kind", () => {
    const style = {
      color: "red",
      width: "wide",
      lineStyle: "wavy",
      extendLeft: 1,
      extendRight: false,
      glow: 3,
      levels: [{ value: 1 }],
    };
    expect(readSettings(ray, { style, shadow: true, position: {} })).toEqual({
      style: { extendRight: false },
    });
    for (const raw of [undefined, null, 5, [], {}, { style: [] }])
      expect(readSettings(ray, raw)).toEqual({ style: {} });
  });

  it("reads levels as a whole", () => {
    const read = (levels: unknown) =>
      readSettings(fib, { style: { levels } }).style.levels;
    expect(read([{ value: 0.5, color: "#00000080", x: 1 }, { value: 1 }])).toEqual([
      { value: 0.5, color: "#00000080", visible: true },
      { value: 1, visible: true },
    ]);
    expect(read([])).toEqual([]);
    expect(read([{ value: 1 }, { value: "2" }])).toBeUndefined();
    expect(read(Array(41).fill({ value: 1 }))).toBeUndefined();
  });

  it("reads the account of a position", () => {
    const position = { accountSize: 500, risk: 2, riskUnit: "amount" };
    expect(readSettings(long, { style: {}, position })).toEqual({ style: {}, position });
    expect(readSettings(long, { position: { ...position, risk: -1 } })).toEqual({
      style: {},
    });
  });
});

describe("applying settings", () => {
  it("sets every field: the kind's default, or null for the theme's", () => {
    expect(settingsPatch(ray, { style: { width: 4 } })).toEqual({
      style: {
        color: null,
        width: 4,
        lineStyle: "solid",
        extendLeft: false,
        extendRight: true,
      },
    });
    expect(settingsPatch(long, { style: {} })).toEqual({
      style: { fillColor: null },
      position: null,
    });
  });

  it("knows which changes count", () => {
    expect(changesSettings(ray, { style: { color: null } })).toBe(true);
    expect(changesSettings(long, { position: { risk: 1 } })).toBe(true);
    expect(changesSettings(ray, { locked: true })).toBe(false);
    expect(changesSettings(note, { style: { text: "x" } })).toBe(false);
    expect(changesSettings(polyline, { style: { closed: true } })).toBe(false);
  });
});
