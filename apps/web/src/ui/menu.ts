// Pure parts of the context menu (ContextMenu.tsx): entries, placement, keys.
import type { IconName } from "./Icon";

export interface MenuItem {
  label: string;
  icon?: IconName;
  /** Shortcut hint in docs/keybindings.md notation ("Alt+A"); works while the menu is open. */
  keys?: string;
  /** Set for items with a check mark (on or off). */
  checked?: boolean;
  /** Removes something: drawn in red. */
  danger?: boolean;
  disabled?: boolean;
  run: () => void;
}

/** A checkbox in a menu. It does not close the menu. */
export interface MenuCheck {
  label: string;
  /** Read again after every change: give it as a getter. */
  readonly checked: boolean;
  disabled?: boolean;
  toggle: (on: boolean) => void;
}

/** Checkboxes under a heading. */
export interface MenuChecks {
  heading: string;
  checks: MenuCheck[];
}

export type MenuEntry = MenuItem | MenuChecks | "separator";

export const isMenuItem = (e: MenuEntry): e is MenuItem =>
  e !== "separator" && "run" in e;

/** Drops absent entries, and separators at the ends or next to each other. */
export function menuEntries(
  list: readonly (MenuEntry | false | undefined)[],
): MenuEntry[] {
  const out: MenuEntry[] = [];
  for (const e of list) {
    if (!e) continue;
    if (e === "separator" && (!out.length || out[out.length - 1] === "separator"))
      continue;
    out.push(e);
  }
  if (out[out.length - 1] === "separator") out.pop();
  return out;
}

const MARGIN = 4;

/** Left/top (one axis) that keeps a menu of `size` on screen, preferring the pointer. */
export function clampToViewport(at: number, size: number, viewport: number): number {
  return Math.max(MARGIN, Math.min(at, viewport - size - MARGIN));
}

/** Index focused after an arrow key; -1 = nothing focused yet. Wraps around. */
export function nextIndex(
  key: "ArrowDown" | "ArrowUp" | "Home" | "End",
  current: number,
  count: number,
): number {
  if (count === 0) return -1;
  if (key === "Home") return 0;
  if (key === "End") return count - 1;
  if (key === "ArrowDown") return (current + 1) % count;
  return current <= 0 ? count - 1 : current - 1;
}

type KeyInput = Pick<
  KeyboardEvent,
  "key" | "code" | "altKey" | "ctrlKey" | "metaKey" | "shiftKey"
>;

const ARROWS: Readonly<Record<string, string>> = {
  "←": "ArrowLeft",
  "→": "ArrowRight",
  "↑": "ArrowUp",
  "↓": "ArrowDown",
};

/** Whether a key press is the shortcut `keys` ("Alt+A", "Shift+→", "Del", "/"). */
export function matchesKeys(keys: string, e: KeyInput, apple: boolean): boolean {
  const parts = keys.split("+");
  const key = parts.pop()!;
  const mod = parts.includes("Mod");
  if (
    e.altKey !== parts.includes("Alt") ||
    e.ctrlKey !== (mod && !apple) ||
    e.metaKey !== (mod && apple)
  )
    return false;
  // Where "/" is depends on the keyboard layout, so Shift may be part of typing it.
  if (!/^[A-Z←→↑↓]$|^Del$/.test(key)) return e.key === key;
  if (e.shiftKey !== parts.includes("Shift")) return false;
  if (key in ARROWS) return e.key === ARROWS[key];
  if (key === "Del") return e.key === "Delete" || e.key === "Backspace";
  // The letter on the key (Ctrl+Z on a QWERTZ keyboard); its place where that types
  // something else: Alt+A is "å" on macOS, and other alphabets have no such letter.
  return !e.altKey && /^[a-z]$/i.test(e.key)
    ? e.key.toUpperCase() === key
    : e.code === `Key${key}`;
}
