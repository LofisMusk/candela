import { describe, expect, it } from "vitest";
import {
  choicesFor,
  effectiveValue,
  inputsJson,
  joinColor,
  layoutInputs,
  optionLabel,
  overridesFrom,
  parseNumberField,
  parseTimeField,
  sameValue,
  splitColor,
  timeFieldText,
  validOverrides,
} from "./inputs";
import type { PineInput } from "./types";

const input = (p: Partial<PineInput> & Pick<PineInput, "id" | "kind">): PineInput => ({
  title: `in${p.id}`,
  defval: null,
  options: [],
  ...p,
});

const len = input({ id: 0, kind: "int", defval: 14, min: 1, max: 500 });
const mult = input({ id: 1, kind: "float", defval: 2 });
const col = input({ id: 2, kind: "color", defval: "#2962FFFF" });
const src = input({ id: 3, kind: "source", defval: "close" });
const flag = input({ id: 4, kind: "bool", defval: true });

describe("parseNumberField", () => {
  it("accepts integers for int inputs within min/max", () => {
    expect(parseNumberField("21", len)).toEqual({ ok: true, value: 21 });
    expect(parseNumberField(" 7 ", len)).toEqual({ ok: true, value: 7 });
  });
  it("ignores bounds the script left as na", () => {
    const open = input({ id: 5, kind: "int", defval: 1, min: null, max: null });
    expect(parseNumberField("100000", open)).toEqual({ ok: true, value: 100000 });
  });
  it("rejects fractions, bounds and junk", () => {
    expect(parseNumberField("2.5", len)).toEqual({ ok: false, error: "Whole number" });
    expect(parseNumberField("0", len)).toEqual({ ok: false, error: "Minimum 1" });
    expect(parseNumberField("501", len)).toEqual({ ok: false, error: "Maximum 500" });
    expect(parseNumberField("", len)).toEqual({ ok: false, error: "Enter a number" });
    expect(parseNumberField("12px", len)).toEqual({ ok: false, error: "Not a number" });
    expect(parseNumberField("0x10", mult).ok).toBe(false);
  });
  it("accepts decimals, a decimal comma and exponents for floats", () => {
    expect(parseNumberField("2.5", mult)).toEqual({ ok: true, value: 2.5 });
    expect(parseNumberField("0,1", mult)).toEqual({ ok: true, value: 0.1 });
    expect(parseNumberField(".5", mult)).toEqual({ ok: true, value: 0.5 });
    expect(parseNumberField("1e-3", mult)).toEqual({ ok: true, value: 0.001 });
    expect(parseNumberField("-3", mult)).toEqual({ ok: true, value: -3 });
  });
});

describe("colours", () => {
  it("splits #RRGGBBAA and #RRGGBB", () => {
    expect(splitColor("#2962FFFF")).toEqual({ rgb: "#2962ff", opacity: 100 });
    expect(splitColor("#FF000080")).toEqual({ rgb: "#ff0000", opacity: 50 });
    expect(splitColor("#00ff00")).toEqual({ rgb: "#00ff00", opacity: 100 });
    expect(splitColor(null)).toEqual({ rgb: "#000000", opacity: 100 });
  });
  it("joins to the engine format", () => {
    expect(joinColor("#2962ff", 100)).toBe("#2962FFFF");
    expect(joinColor("#ff0000", 50)).toBe("#FF000080");
    expect(joinColor("#ff0000", 0)).toBe("#FF000000");
    expect(joinColor("#ff0000", 150)).toBe("#FF0000FF");
    expect(joinColor("bad", 100)).toBe("#000000FF");
  });
  it("compares colours by value", () => {
    expect(sameValue(col, "#2962ffff", "#2962FFFF")).toBe(true);
    expect(sameValue(col, "#2962ff", "#2962FFFF")).toBe(true);
    expect(sameValue(col, "#2962FF80", "#2962FFFF")).toBe(false);
  });
});

describe("overrides", () => {
  const inputs = [len, mult, col, src, flag];

  it("keeps only values that differ from the defaults", () => {
    expect(
      overridesFrom(inputs, {
        "0": 14,
        "1": 2.5,
        "2": "#2962ffff",
        "3": "hl2",
        "4": true,
      }),
    ).toEqual({ "1": 2.5, "3": "hl2" });
    expect(overridesFrom(inputs, { "2": "#ff000080" })).toEqual({ "2": "#FF000080" });
  });

  it("falls back to the default for missing overrides", () => {
    expect(effectiveValue(len, { "0": 30 })).toBe(30);
    expect(effectiveValue(mult, { "0": 30 })).toBe(2);
  });

  it("drops overrides that no longer fit the script", () => {
    expect(
      validOverrides(inputs, {
        "0": 2.5,
        "1": 3,
        "2": "red",
        "3": "close",
        "4": "yes",
        "9": 1,
      }),
    ).toEqual({ "1": 3, "3": "close" });
  });

  it("serialises to the engine's inputs JSON", () => {
    expect(inputsJson({})).toBe("");
    expect(inputsJson({ "0": 21 })).toBe('{"0":21}');
  });
});

describe("layoutInputs", () => {
  it("groups by first appearance and puts inline inputs on one row", () => {
    const a = input({ id: 0, kind: "int" });
    const b = input({ id: 1, kind: "color", group: "Style", inline: "l1" });
    const c = input({ id: 2, kind: "int", group: "Style", inline: "l1" });
    const d = input({ id: 3, kind: "bool" });
    const e = input({ id: 4, kind: "int", group: "Style" });
    const sections = layoutInputs([a, b, c, d, e]);
    expect(sections.map((s) => s.group)).toEqual([undefined, "Style", undefined]);
    expect(sections[0]!.rows).toEqual([[a]]);
    expect(sections[1]!.rows).toEqual([[b, c], [e]]);
    expect(sections[2]!.rows).toEqual([[d]]);
  });
});

describe("choices", () => {
  it("uses options, then sources and timeframes", () => {
    expect(choicesFor(input({ id: 0, kind: "string", options: ["A", "B"] }))).toEqual([
      "A",
      "B",
    ]);
    expect(choicesFor(src)).toContain("hlc3");
    expect(choicesFor(input({ id: 0, kind: "timeframe" }))?.[0]).toBe("");
    expect(choicesFor(len)).toBeUndefined();
  });
  it("labels the chart timeframe and na", () => {
    expect(optionLabel(input({ id: 0, kind: "timeframe" }), "")).toBe("Chart");
    expect(optionLabel(len, null)).toBe("na");
  });
});

describe("time and price inputs", () => {
  const when = input({ id: 5, kind: "time", defval: Date.UTC(2024, 0, 2, 9, 30) });
  const level = input({ id: 6, kind: "price", defval: 101.5 });

  it("shows and parses times in UTC", () => {
    expect(timeFieldText(when.defval)).toBe("2024-01-02T09:30");
    expect(parseTimeField("2024-01-02T09:30")).toEqual({
      ok: true,
      value: Date.UTC(2024, 0, 2, 9, 30),
    });
    expect(parseTimeField("2024-01-02T09:30:15")).toEqual({
      ok: true,
      value: Date.UTC(2024, 0, 2, 9, 30, 15),
    });
    expect(parseTimeField("").ok).toBe(false);
    expect(timeFieldText(null)).toBe("");
  });

  it("validates overrides by kind", () => {
    expect(validOverrides([when, level], { "5": 1.5, "6": 99 })).toEqual({ "6": 99 });
    expect(validOverrides([when, level], { "5": 1700000000000, "6": "x" })).toEqual({
      "5": 1700000000000,
    });
    expect(parseNumberField("100.25", level)).toEqual({ ok: true, value: 100.25 });
  });
});
