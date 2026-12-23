import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { ALL_TOOLS } from "../drawings/tools";
import { CHART_KEYS, hasOwnUndo, helpGroups, isShortcut } from "./keymap";

const press = (key: string, code: string, mods: Partial<KeyboardEvent> = {}) => ({
  key,
  code,
  altKey: false,
  ctrlKey: false,
  metaKey: false,
  shiftKey: false,
  ...mods,
});
const ctrl = { ctrlKey: true };
const cmd = { metaKey: true };
const shift = { shiftKey: true };

describe("undo and redo keys", () => {
  it("are Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z", () => {
    expect(isShortcut("undo", press("z", "KeyZ", ctrl), false)).toBe(true);
    expect(isShortcut("redo", press("y", "KeyY", ctrl), false)).toBe(true);
    const shiftZ = press("Z", "KeyZ", { ...ctrl, ...shift });
    expect(isShortcut("redo", shiftZ, false)).toBe(true);
    expect(isShortcut("undo", shiftZ, false)).toBe(false);
    expect(isShortcut("undo", press("z", "KeyZ"), false)).toBe(false);
  });

  it("are Cmd+Z and Cmd+Shift+Z on Apple platforms", () => {
    expect(isShortcut("undo", press("z", "KeyZ", cmd), true)).toBe(true);
    expect(isShortcut("redo", press("z", "KeyZ", { ...cmd, ...shift }), true)).toBe(true);
    expect(isShortcut("redo", press("y", "KeyY", cmd), true)).toBe(false);
    expect(isShortcut("undo", press("z", "KeyZ", ctrl), true)).toBe(false);
  });

  it("follow the letter on the key, not its place", () => {
    // QWERTZ: Z and Y change places.
    expect(isShortcut("undo", press("z", "KeyY", ctrl), false)).toBe(true);
    expect(isShortcut("redo", press("z", "KeyY", ctrl), false)).toBe(false);
    // A Cyrillic layout has no Z: the place decides.
    expect(isShortcut("undo", press("я", "KeyZ", ctrl), false)).toBe(true);
  });

  it("stay with text fields and the Pine editor", () => {
    expect(hasOwnUndo(null)).toBe(false);
    expect(hasOwnUndo({ tagName: "BODY" })).toBe(false);
    expect(hasOwnUndo({ tagName: "INPUT", type: "range" })).toBe(false);
    expect(hasOwnUndo({ tagName: "INPUT", type: "search" })).toBe(true);
    expect(hasOwnUndo({ tagName: "TEXTAREA" })).toBe(true);
    expect(hasOwnUndo({ tagName: "DIV", isContentEditable: true })).toBe(true);
    const inEditor = { tagName: "BUTTON", closest: (s: string) => s === ".pe" };
    expect(hasOwnUndo(inEditor)).toBe(true);
  });
});

it("tells Shift with an arrow from the arrow", () => {
  const right = press("ArrowRight", "ArrowRight");
  expect(isShortcut("replayNext", { ...right, ...shift })).toBe(true);
  expect(isShortcut("replayNext", right)).toBe(false);
});

describe("the chart's keys", () => {
  const rust = readFileSync(
    new URL("../../../../crates/chart/src/keymap.rs", import.meta.url),
    "utf8",
  );
  const matches = (re: RegExp) => [...rust.matchAll(re)].map((m) => m.slice(1));

  it("list every action of keymap.rs", () => {
    const body = /pub enum Action \{([\s\S]*?)\n\}/.exec(rust)![1]!;
    const actions = [...body.matchAll(/^ {4}(\w+)[,(]/gm)].map((m) => m[1]);
    // Tools are listed from the drawing toolbar, below.
    expect([...CHART_KEYS.map((k) => k.action), "SelectTool"].sort()).toEqual(
      actions.sort(),
    );
  });

  it("have the Alt letters of keymap.rs", () => {
    const alt = matches(/'(\w)' => Some\(Action::(\w+)\)/g);
    expect(alt.length).toBeGreaterThan(3);
    for (const [letter, action] of alt)
      expect(CHART_KEYS.find((k) => k.action === action)?.keys).toEqual([
        `Alt+${letter!.toUpperCase()}`,
      ]);
  });

  it("have the tool letters of keymap.rs", () => {
    const draw = matches(/'(\w)' => draw\(DrawingKind::(\w+)\)/g);
    const wanted = draw.map(([letter, kind]) => [
      kind!.replace(/(?!^)([A-Z])/g, "_$1").toLowerCase(),
      `Alt+${letter!.toUpperCase()}`,
    ]);
    const listed = ALL_TOOLS.filter((t) => /^Alt\+\w$/.test(t.shortcut ?? ""));
    expect(listed.map((t) => [t.tool as string, t.shortcut]).sort()).toEqual(
      wanted.sort(),
    );
  });
});

it("lists each key once in Help", () => {
  const keys = helpGroups(false).flatMap((g) => g.rows.flatMap((r) => r.keys));
  expect(keys).toContain("Ctrl+Z");
  expect(new Set(keys).size).toBe(keys.length);
  expect(helpGroups(true)[0]!.rows.find((r) => r.label === "Redo")?.keys).toEqual([
    "⌘⇧Z",
  ]);
});
