import { describe, expect, it } from "vitest";
import {
  isSaved,
  literalTitle,
  MAX_NAME,
  MAX_SCRIPTS,
  planScripts,
  uniqueName,
  type Compile,
} from "./scripts";

/** Stands in for the engine: sources with "bad" do not compile. */
const compile: Compile = (source) =>
  source.includes("bad")
    ? { ok: false, diagnostics: [{ message: "unexpected token", line: 2 }] }
    : { ok: true, title: literalTitle(source) ?? "" };
const script = (title: string, body = "plot(close)") => `indicator("${title}")\n${body}`;

describe("planScripts", () => {
  it("names scripts after their title, else the file, and makes names unique", () => {
    const plan = planScripts(
      [
        { name: "one.pine", text: script("RSI") },
        { name: "two.pine", text: script("RSI", "plot(open)") },
        { name: "three.txt", text: "plot(close)" },
      ],
      [{ name: "RSI", source: "older" }],
      compile,
    );
    expect(plan.map((p) => [p.name, p.status])).toEqual([
      ["RSI (2)", "ok"],
      ["RSI (3)", "ok"],
      ["three", "ok"],
    ]);
  });

  it("keeps scripts that do not compile, with the first error", () => {
    const [p] = planScripts([{ name: "a.pine", text: script("A", "bad") }], [], compile);
    expect(p).toMatchObject({
      name: "A",
      status: "error",
      detail: "Line 2: unexpected token",
    });
    expect(isSaved(p!)).toBe(true);
  });

  it("skips copies of saved scripts and copies within the files", () => {
    const text = script("A");
    const plan = planScripts(
      [
        { name: "a.pine", text: `\ufeff${text.replace("\n", "\r\n")}\n` },
        { name: "b.pine", text: script("B") },
        { name: "b copy.pine", text: script("B") },
      ],
      [{ name: "Mine", source: text }],
      compile,
    );
    expect(plan.map((p) => [p.status, p.detail])).toEqual([
      ["copy", "Mine"],
      ["ok", undefined],
      ["copy", "B"],
    ]);
    expect(plan.filter(isSaved)).toHaveLength(1);
  });

  it("stops at the server's limit of scripts", () => {
    const existing = Array.from({ length: MAX_SCRIPTS - 1 }, (_, i) => ({
      name: `S${i}`,
      source: `s${i}`,
    }));
    const files = [
      { name: "a.pine", text: script("A") },
      { name: "b.pine", text: script("B") },
      { name: "copy.pine", text: "s1" },
    ];
    expect(planScripts(files, existing, compile).map((p) => p.status)).toEqual([
      "ok",
      "limit",
      "copy",
    ]);
  });

  it("says so when there is no engine", () => {
    const [p] = planScripts([{ name: "a.pine", text: script("A") }], [], undefined);
    expect(p).toMatchObject({ name: "A", status: "unchecked" });
  });
});

describe("names", () => {
  it("fit the server's limit with the number", () => {
    const long = "x".repeat(150);
    const first = uniqueName(long, new Set());
    expect(first).toHaveLength(MAX_NAME);
    const second = uniqueName(long, new Set([first]));
    expect(second).toHaveLength(MAX_NAME);
    expect(second.endsWith(" (2)")).toBe(true);
  });
  it("have no control characters and are never empty", () => {
    expect(uniqueName(" a\n\tb ", new Set())).toBe("a b");
    expect(uniqueName("\n", new Set())).toBe("Imported script");
  });
  it("come from literal titles only", () => {
    expect(
      literalTitle('//@version=5\nindicator(title = "A \\"b\\"", overlay=true)'),
    ).toBe('A "b"');
    expect(literalTitle("library('Lib')")).toBe("Lib");
    expect(literalTitle("indicator(name)")).toBeUndefined();
    expect(literalTitle('// indicator("No")')).toBeUndefined();
  });
});
