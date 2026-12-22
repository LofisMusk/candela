// Edits of a drawing's levels (fib ratios, Gann slopes, deviations). A drawing
// without `style.levels` uses the engine's defaults for its kind; the first edit
// writes the whole list, because a merge patch replaces arrays.
import type { FibLevel } from "./types";

/** As many as the engine accepts (`MAX_LEVELS` in candela-chart). */
export const MAX_LEVELS = 40;

/** The levels in effect. */
export const levelsOf = (
  own: readonly FibLevel[] | undefined,
  defaults: readonly FibLevel[],
): FibLevel[] => (own ?? defaults).map((l) => ({ ...l }));

/** `list` with `patch` on level `i`; `color: undefined` follows the drawing again. */
export function setLevel(
  list: readonly FibLevel[],
  i: number,
  patch: Partial<FibLevel>,
): FibLevel[] {
  return list.map((l, k) => {
    if (k !== i) return { ...l };
    const next = { ...l, ...patch };
    if (next.color === undefined) delete next.color;
    return next;
  });
}

export const removeLevel = (list: readonly FibLevel[], i: number): FibLevel[] =>
  list.filter((_, k) => k !== i).map((l) => ({ ...l }));

/** Adds a level one above the largest. */
export function addLevel(list: readonly FibLevel[]): FibLevel[] {
  if (list.length >= MAX_LEVELS) return list.map((l) => ({ ...l }));
  const top = list.reduce((m, l) => Math.max(m, l.value), -1);
  return [...list.map((l) => ({ ...l })), { value: Math.floor(top) + 1, visible: true }];
}

/** Reads a typed number (`0,618` too); undefined when it is not one. */
export function parseNumber(text: string): number | undefined {
  const t = text.trim().replace(/\s/g, "").replace(",", ".");
  if (!/^[+-]?(\d+\.?\d*|\.\d+)$/.test(t)) return undefined;
  const n = Number(t);
  return Number.isFinite(n) ? n : undefined;
}

/** Up to three decimals, like the labels on the chart. */
export const formatLevel = (v: number): string => String(Math.round(v * 1000) / 1000);

/** `color` ("#RRGGBBAA") with another opacity (0..1). */
export function withOpacity(color: string, opacity: number): string {
  const a = Math.round(Math.min(1, Math.max(0, opacity)) * 255);
  return `${color.slice(0, 7)}${a.toString(16).padStart(2, "0").toUpperCase()}`;
}

/** Opacity (0..1) of "#RRGGBB" or "#RRGGBBAA". */
export const opacityOf = (color: string): number =>
  color.length >= 9 ? parseInt(color.slice(7, 9), 16) / 255 : 1;
