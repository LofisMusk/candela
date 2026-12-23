import { describe, expect, it } from "vitest";
import type { ChartIndicator } from "./storage";
import { applyTemplate, freeName, parseTemplate, templateDocument } from "./templates";

const ema: ChartIndicator = {
  uid: "a",
  ref: { kind: "builtin", id: "ema" },
  inputs: { "0": 21 },
  visible: true,
};
const own: ChartIndicator = {
  uid: "b",
  ref: {
    kind: "script",
    scriptId: "s1",
    community: { id: "c1", version: 3, title: "Mine", author: "bob" },
    source: "//@version=6\nindicator('x')",
  },
  inputs: {},
  visible: false,
};
let n = 0;
const id = () => `new${++n}`;

describe("indicator templates", () => {
  it("keeps sources, inputs, visibility, order and volume, but no uids", () => {
    const doc = JSON.parse(JSON.stringify(templateDocument([own, ema], "hidden")));
    expect(JSON.stringify(doc)).not.toContain("uid");
    const t = parseTemplate(doc, id);
    expect(t.volume).toBe("hidden");
    expect(t.skipped).toBe(0);
    expect(t.indicators.map((i) => ({ ...i, uid: "" }))).toEqual([
      { ...own, uid: "" },
      { ...ema, uid: "" },
    ]);
    expect(new Set(t.indicators.map((i) => i.uid)).size).toBe(2);
  });

  it("skips what it does not know", () => {
    const t = parseTemplate([{ ref: { kind: "compare" } }, null, ema], id);
    expect(t.skipped).toBe(2);
    expect(t.indicators).toHaveLength(1);
    expect(t.volume).toBe("removed");
    expect(parseTemplate({}, id).indicators).toEqual([]);
  });

  it("replaces or adds", () => {
    const t = parseTemplate(templateDocument([own], "removed"), id);
    const chart = { indicators: [ema], volume: "shown" as const };
    expect(applyTemplate(chart, t, "replace")).toEqual({
      indicators: t.indicators,
      volume: "removed",
    });
    expect(applyTemplate(chart, t, "add")).toEqual({
      indicators: [ema, ...t.indicators],
      volume: "shown",
    });
    const vol = parseTemplate(templateDocument([], "shown"), id);
    expect(applyTemplate({ indicators: [], volume: "removed" }, vol, "add").volume).toBe(
      "shown",
    );
  });

  it("finds a free name", () => {
    expect(freeName("Trend", [])).toBe("Trend");
    expect(freeName("Trend", ["trend", "Trend (2)"])).toBe("Trend (3)");
  });
});
