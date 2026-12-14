import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { manifest } from "./pwa-plugin";

const tokens = JSON.parse(
  readFileSync(new URL("../../../docs/design-tokens.json", import.meta.url), "utf8"),
) as { color: Record<string, { dark: string; light: string }> };

describe("web app manifest", () => {
  const m = manifest();

  it("is an installable standalone app at /", () => {
    expect(m.name).toBe("Candela");
    expect(m.display).toBe("standalone");
    expect(m.start_url).toBe("/");
    expect(m.scope).toBe("/");
  });

  it("takes its colours from the design tokens", () => {
    expect(m.theme_color).toBe(tokens.color["bg.toolbar"]!.dark);
    expect(m.background_color).toBe(tokens.color["bg.panel"]!.dark);
  });

  it("lists icons that exist, with a maskable one", () => {
    for (const icon of m.icons) {
      expect(() =>
        readFileSync(new URL(`../public${icon.src}`, import.meta.url)),
      ).not.toThrow();
    }
    expect(m.icons.some((i) => i.purpose === "maskable" && i.sizes === "512x512")).toBe(
      true,
    );
    expect(m.icons.some((i) => i.sizes === "192x192")).toBe(true);
  });

  it("lives under the base path on GitHub Pages", () => {
    const p = manifest("/candela/");
    expect(p.id).toBe("/candela/");
    expect(p.start_url).toBe("/candela/");
    expect(p.scope).toBe("/candela/");
    for (const icon of p.icons) {
      expect(icon.src.startsWith("/candela/icons/")).toBe(true);
      expect(() =>
        readFileSync(
          new URL(`../public${icon.src.slice("/candela".length)}`, import.meta.url),
        ),
      ).not.toThrow();
    }
  });
});
