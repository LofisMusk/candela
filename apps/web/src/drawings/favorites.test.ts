import { describe, expect, it } from "vitest";
import {
  DEFAULT_BAR,
  favoritesKey,
  knownTools,
  readFavorites,
  withBar,
  withFavorite,
} from "./favorites";

const tools = (text: string | null) => readFavorites(text)?.tools;

describe("favorite tools", () => {
  it("are kept per user and server", () => {
    expect(favoritesKey(undefined, "")).toBe("candela.favorite-tools.v1");
    const keys = [
      favoritesKey("u1", ""),
      favoritesKey("u2", ""),
      favoritesKey("u1", "https://a.example"),
    ];
    expect(new Set(keys).size).toBe(3);
  });

  it("keep the order in which they were added", () => {
    let text = withFavorite(null, "ray", true);
    text = withFavorite(text, "fib_retracement", true);
    text = withFavorite(text, "brush", true);
    // Added already: stays where it is.
    text = withFavorite(text, "ray", true);
    expect(tools(text)).toEqual(["ray", "fib_retracement", "brush"]);
    text = withFavorite(text, "ray", false);
    expect(tools(text)).toEqual(["fib_retracement", "brush"]);
    expect(tools(withFavorite(text, "ray", true))).toEqual([
      "fib_retracement",
      "brush",
      "ray",
    ]);
  });

  it("keep tools this version does not know, without showing them", () => {
    const stored = JSON.stringify({ version: 1, tools: ["ray", "spiral", "brush"] });
    const next = withFavorite(stored, "ray", false);
    expect(tools(next)).toEqual(["spiral", "brush"]);
    expect(knownTools(tools(next)!).map((t) => t.tool)).toEqual(["brush"]);
    expect(tools(withBar(stored, { vertical: true }))).toContain("spiral");
  });

  it("change the bar and the tools apart from each other", () => {
    let text = withFavorite(null, "ray", true);
    expect(readFavorites(text)?.bar).toEqual(DEFAULT_BAR);
    const x = { side: "end", offset: 20 } as const;
    text = withBar(withBar(text, { x }), { collapsed: true });
    text = withFavorite(text, "brush", true);
    expect(readFavorites(text)).toEqual({
      tools: ["ray", "brush"],
      bar: { ...DEFAULT_BAR, x, collapsed: true },
    });
  });

  it("survive broken values", () => {
    const empty = { tools: [], bar: DEFAULT_BAR };
    for (const text of [null, "", "{", "[]", "5", '{"tools":{},"bar":[]}'])
      expect(readFavorites(text)).toEqual(empty);
    const text = JSON.stringify({
      version: 1,
      tools: ["ray", 5, null, "ray"],
      bar: {
        x: { side: "middle", offset: 3 },
        y: { side: "end", offset: "9" },
        collapsed: "yes",
        vertical: true,
      },
    });
    expect(readFavorites(text)).toEqual({
      tools: ["ray"],
      bar: { ...DEFAULT_BAR, vertical: true },
    });
  });

  it("are neither used nor overwritten when a newer version wrote them", () => {
    const newer = JSON.stringify({ version: 2, tools: ["ray"] });
    expect(readFavorites(newer)).toBeUndefined();
    expect(withFavorite(newer, "brush", true)).toBe(newer);
    expect(withBar(newer, { collapsed: true })).toBe(newer);
  });
});
