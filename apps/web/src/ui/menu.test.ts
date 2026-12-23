import { describe, expect, it } from "vitest";
import {
  clampToViewport,
  isMenuItem,
  matchesKeys,
  menuEntries,
  nextIndex,
  type MenuEntry,
} from "./menu";

const item = (label: string): MenuEntry => ({ label, run: () => {} });

it("drops absent entries and needless separators", () => {
  const [a, b] = [item("a"), item("b")];
  expect(
    menuEntries([
      "separator",
      a,
      "separator",
      false,
      "separator",
      b,
      undefined,
      "separator",
    ]),
  ).toEqual([a, "separator", b]);
  expect(menuEntries(["separator", false])).toEqual([]);
  const sync: MenuEntry = { heading: "Sync", checks: [] };
  expect(menuEntries([a, "separator", sync])).toEqual([a, "separator", sync]);
  expect([a, "separator" as const, sync].map(isMenuItem)).toEqual([true, false, false]);
});

it("keeps the menu on screen", () => {
  expect(clampToViewport(100, 200, 1000)).toBe(100);
  expect(clampToViewport(950, 200, 1000)).toBe(796);
  expect(clampToViewport(0, 200, 1000)).toBe(4);
  // larger than the window: the top stays reachable
  expect(clampToViewport(50, 1200, 1000)).toBe(4);
});

it("moves the focus with the arrow keys", () => {
  expect(nextIndex("ArrowDown", -1, 3)).toBe(0);
  expect(nextIndex("ArrowUp", -1, 3)).toBe(2);
  expect(nextIndex("ArrowDown", 2, 3)).toBe(0);
  expect(nextIndex("ArrowUp", 0, 3)).toBe(2);
  expect(nextIndex("ArrowUp", 2, 3)).toBe(1);
  expect(nextIndex("Home", 2, 3)).toBe(0);
  expect(nextIndex("End", 0, 3)).toBe(2);
  expect(nextIndex("ArrowDown", -1, 0)).toBe(-1);
});

describe("shortcuts", () => {
  const press = (key: string, code: string, mods: Partial<KeyboardEvent> = {}) => ({
    key,
    code,
    altKey: false,
    ctrlKey: false,
    metaKey: false,
    shiftKey: false,
    ...mods,
  });

  it("matches the key and exactly its modifiers", () => {
    const altA = press("å", "KeyA", { altKey: true });
    expect(matchesKeys("Alt+A", altA, true)).toBe(true);
    expect(matchesKeys("Alt+A", { ...altA, shiftKey: true }, true)).toBe(false);
    expect(matchesKeys("Alt+A", press("a", "KeyA"), false)).toBe(false);
    expect(matchesKeys("Shift+B", press("B", "KeyB", { shiftKey: true }), false)).toBe(
      true,
    );
    expect(matchesKeys("Shift+B", press("b", "KeyB"), false)).toBe(false);
  });

  it("knows Del and symbols", () => {
    expect(matchesKeys("Del", press("Delete", "Delete"), false)).toBe(true);
    expect(matchesKeys("Del", press("Backspace", "Backspace"), true)).toBe(true);
    expect(matchesKeys("/", press("/", "Slash"), false)).toBe(true);
    // Shift+7 on a German keyboard
    expect(matchesKeys("/", press("/", "Digit7", { shiftKey: true }), false)).toBe(true);
  });

  it("uses the platform's Mod key", () => {
    const ctrlC = press("c", "KeyC", { ctrlKey: true });
    expect(matchesKeys("Mod+C", ctrlC, false)).toBe(true);
    expect(matchesKeys("Mod+C", ctrlC, true)).toBe(false);
  });
});
