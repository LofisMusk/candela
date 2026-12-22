import { describe, expect, it } from "vitest";
import {
  CHART_TYPES,
  DEFAULT_LOOK,
  chartTypeJson,
  chartTypeSuffix,
  parseLook,
  suggestedBoxSize,
  type ChartLook,
} from "./look";

describe("parseLook", () => {
  it("falls back to the defaults", () => {
    for (const v of [undefined, null, 5, "x", [], {}, { type: "nope", types: 1 }])
      expect(parseLook(v)).toEqual(DEFAULT_LOOK);
  });

  it("keeps what is valid and ignores the rest", () => {
    const look = parseLook({
      type: "renko",
      types: {
        baseline: { level: 120 },
        renko: { size: { kind: "fixed", value: 0.25 }, wicks: false },
        lineBreak: { lines: 2.5 },
        kagi: { reversal: { kind: "fixed", value: 0 } },
        pointFigure: { size: { kind: "atr", length: 9999 }, reversal: 1 },
      },
      appearance: {
        grid: false,
        wick: "no",
        bodyUp: "#12abEF",
        bodyDown: "red",
        background: 5,
        other: "#000000",
      },
    });
    expect(look).toEqual({
      type: "renko",
      types: {
        ...DEFAULT_LOOK.types,
        renko: { size: { kind: "fixed", value: 0.25 }, wicks: false },
        pointFigure: { size: { kind: "atr", length: 14 }, reversal: 1 },
      },
      appearance: { ...DEFAULT_LOOK.appearance, grid: false, bodyUp: "#12abEF" },
    });
  });

  it("reads back what it wrote", () => {
    const look: ChartLook = {
      type: "baseline",
      types: { ...DEFAULT_LOOK.types, baseline: { level: 0 } },
      appearance: { ...DEFAULT_LOOK.appearance, border: false, gridColor: "#010203" },
    };
    expect(parseLook(JSON.parse(JSON.stringify(look)))).toEqual(look);
  });
});

describe("chart types", () => {
  it("lists fifteen different types", () => {
    expect(CHART_TYPES.length).toBe(15);
    expect(new Set(CHART_TYPES.map((t) => t.id)).size).toBe(15);
    expect(new Set(CHART_TYPES.map((t) => t.icon)).size).toBe(15);
  });

  it("sends a type with its own settings only", () => {
    expect(JSON.parse(chartTypeJson(DEFAULT_LOOK))).toEqual({ type: "candles" });
    expect(JSON.parse(chartTypeJson({ ...DEFAULT_LOOK, type: "pointFigure" }))).toEqual({
      type: "pointFigure",
      size: { kind: "atr", length: 14 },
      reversal: 3,
    });
  });

  it("names the types that do not show the real bars", () => {
    expect(chartTypeSuffix("area")).toBe("");
    expect(chartTypeSuffix("heikinAshi")).toBe(" · Heikin Ashi");
    expect(chartTypeSuffix("pointFigure")).toBe(" · Point & figure");
  });
});

it("suggests round box sizes", () => {
  expect(suggestedBoxSize(97_000)).toBe(500);
  expect(suggestedBoxSize(250)).toBe(1);
  expect(suggestedBoxSize(0.4)).toBe(0.002);
  expect(suggestedBoxSize(1.99)).toBe(0.01);
  expect(suggestedBoxSize(undefined)).toBe(1);
  expect(suggestedBoxSize(0)).toBe(1);
});
