// That a name used in a table or component exists is checked by its type (`IconName`).
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { ICONS, LUCIDE_VERSION, markup } from "../../scripts/lucide";
import { iconStroke } from "./iconStroke";
import { LUCIDE } from "./lucide";
import { OWN } from "./ownIcons";

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");

describe("icons", () => {
  it("generates what the table lists (else run `pnpm lucide`)", () => {
    const generated = read("./lucide.ts");
    const listed = [...generated.matchAll(/^ {2}\/\*\* (\S+) \*\/\n {2}"?([\w-]+)"?:/gm)];
    expect(Object.fromEntries(listed.map(([, theirs, ours]) => [ours, theirs]))).toEqual(
      ICONS,
    );
    expect(Object.keys(LUCIDE)).toEqual(Object.keys(ICONS));
    expect(generated).toContain(`lucide-static ${LUCIDE_VERSION}.`);
  });

  it("does not draw an icon that comes from Lucide", () => {
    expect(Object.keys(OWN).filter((name) => name in LUCIDE)).toEqual([]);
  });

  it.each(Object.entries({ ...LUCIDE, ...OWN }))("%s is plain shapes", (_, svg) => {
    expect(svg).toMatch(
      /^(<(path|circle|ellipse|rect|line|polyline|polygon)( [\w-]+="[^"<>]+")+\/>)+$/,
    );
    expect(svg).not.toMatch(/NaN|undefined|stroke/);
  });

  it("ships the licences of Lucide and Feather", () => {
    const notice = read("../../public/third-party-notices.txt");
    expect(notice).toContain(`Lucide ${LUCIDE_VERSION}`);
    expect(notice).toContain("Copyright (c) 2026 Lucide Icons and Contributors");
    expect(notice).toContain("Copyright (c) 2013-present Cole Bemis");
  });

  it("refuses anything but shapes from the package", () => {
    expect(markup("x", [["path", { d: "M0 0", key: "k" }]])).toBe('<path d="M0 0"/>');
    expect(() => markup("x", [["script", {}]])).toThrow();
    expect(() => markup("x", [["path", { onload: "x" }]])).toThrow();
    expect(() => markup("x", [["path", { d: '"><script>' }]])).toThrow();
  });

  it("keeps the stroke at 1.5 px on screen", () => {
    expect(iconStroke(24)).toBe(1.5);
    expect(iconStroke(18)).toBe(2);
    expect(iconStroke(14)).toBe(2);
  });
});
