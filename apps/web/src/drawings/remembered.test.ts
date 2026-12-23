import { describe, expect, it } from "vitest";
import { drawingDefaults, rememberedKey, withRemembered } from "./remembered";
import type { DrawingKind, KindInfo } from "./types";

const info = (kind: DrawingKind) =>
  [
    kind,
    { kind, options: ["color", "line"], style: { width: 1 } } as unknown as KindInfo,
  ] as const;
const kinds = new Map([info("ray"), info("trend_line")]);
const defaults = (text: string | null) => JSON.parse(drawingDefaults(text, kinds));

describe("remembered styles", () => {
  it("are kept per user and server", () => {
    expect(rememberedKey(undefined, "")).toBe("candela.drawing-styles.v1");
    const keys = [
      rememberedKey("u1", ""),
      rememberedKey("u2", ""),
      rememberedKey("u1", "https://a.example"),
    ];
    expect(new Set(keys).size).toBe(3);
  });

  it("remember and forget one kind, leaving the others", () => {
    let text = withRemembered(null, "ray", { style: { width: 3 } });
    text = withRemembered(text, "trend_line", { style: { color: "#F23645FF" } });
    expect(defaults(text)).toEqual({
      ray: { style: { width: 3 } },
      trend_line: { style: { color: "#F23645FF" } },
    });
    expect(defaults(withRemembered(text, "ray", undefined))).toEqual({
      trend_line: { style: { color: "#F23645FF" } },
    });
  });

  it("survive broken and unknown entries", () => {
    for (const text of [null, "", "{", "[]", "5", '{"kinds":[]}'])
      expect(defaults(text)).toEqual({});
    const stored = JSON.stringify({
      version: 1,
      kinds: { spiral: { style: { turns: 3 } }, ray: { style: { width: "x", glow: 1 } } },
    });
    expect(defaults(stored)).toEqual({ ray: { style: {} } });
    const next = JSON.parse(withRemembered(stored, "ray", { style: { width: 2 } })!);
    expect(next.kinds.spiral).toEqual({ style: { turns: 3 } });
  });

  it("are left alone when a newer version wrote them", () => {
    const newer = JSON.stringify({ version: 2, kinds: { ray: { style: { width: 3 } } } });
    expect(defaults(newer)).toEqual({});
    expect(withRemembered(newer, "ray", { style: { width: 5 } })).toBe(newer);
  });
});
